use super::*;

/// A party invite the agent hasn't answered yet.
pub struct PendingPartyInvite {
    pub inviter_id: PlayerId,
    pub inviter_name: String,
    pub expires_at: std::time::Instant,
}

/// A summoning-scroll consent request the agent hasn't answered yet.
pub struct PendingPartySummon {
    pub caster_id: PlayerId,
    pub caster_name: String,
    pub expires_at: std::time::Instant,
}

/// A friend request the agent hasn't answered yet.
pub struct PendingFriendRequest {
    pub requester_id: PlayerId,
    pub requester_name: String,
    pub expires_at: std::time::Instant,
}

/// An NPC-pushed trade window the agent hasn't answered yet — the web
/// client's offer toast, which also lapses unanswered.
pub struct PushedTrade {
    pub merchant_id: PlayerId,
    pub merchant_name: String,
    pub expires_at: std::time::Instant,
}

impl PushedTrade {
    /// Whether the offer is still answerable.
    pub fn is_live(&self) -> bool {
        self.expires_at > std::time::Instant::now()
    }
}

impl SharedState {
    /// Returns true if any non-NPC (human) player is in `nearby_players`.
    pub fn has_nearby_human_players(&self) -> bool {
        self.players_on_my_floor().any(|(id, p)| {
            self.self_player_id.as_ref() != Some(id) && !p.is_official_npc && self.shares_space(p)
        })
    }

    /// Human players in our space, within sight, excluding ourselves.
    pub(super) fn nearby_human_players(&self) -> impl Iterator<Item = (&PlayerId, &Player)> {
        let self_id = self.self_player_id.as_ref();
        self.players_in_my_space()
            .filter(move |(id, p)| self_id != Some(*id) && !p.is_official_npc)
    }

    /// Emit an agent event for any player that just came into view in our space.
    pub(super) fn check_nearby_player_proximity(&mut self) {
        let self_pos = match self.self_player.as_ref() {
            Some(p) => &p.position,
            None => return,
        };
        let self_id = match self.self_player_id.as_ref() {
            Some(id) => id,
            None => return,
        };

        let arrived: Vec<(PlayerId, String)> = self
            .players_on_my_floor()
            .filter(|(pid, p)| {
                *pid != self_id && !self.seen_nearby_players.contains(pid) && self.shares_space(p)
            })
            .map(|(pid, player)| {
                let dist = crate::geom::PlanarDelta::between(&player.position, self_pos).dist;
                {
                    (
                        *pid,
                        format!(
                            "[PlayerNearby] {} Lv.{} appeared {:.1}m away at ({:.1}, {:.1}, {:.1})",
                            player.name,
                            player.level,
                            dist,
                            player.position.x,
                            player.position.y,
                            player.position.z
                        ),
                    )
                }
            })
            .collect();

        for (pid, event) in arrived {
            self.seen_nearby_players.insert(pid);
            self.push_ambient_event(event);
        }
    }

    /// A name the agent can say out loud, never a raw id: someone who acted
    /// and then walked out of sight is just "Someone".
    pub(super) fn visible_name(&self, player_id: &PlayerId) -> String {
        self.nearby_players
            .get(player_id)
            .map_or_else(|| "Someone".to_string(), |p| p.name.clone())
    }

    /// Display name for a player id, falling back to the raw id for someone
    /// out of sight. The one statement of that contract — prompt rendering
    /// and synthetic events both go through here.
    pub fn player_display_name(&self, player_id: &PlayerId) -> String {
        if self.self_player_id.as_ref() == Some(player_id) {
            if let Some(p) = &self.self_player {
                return p.name.clone();
            }
        }
        if let Some(p) = self.nearby_players.get(player_id) {
            return p.name.clone();
        }
        player_id.to_string()
    }

    /// Arrivals and departures behind walls; judged before the state forgets who left.
    pub(super) fn behind_walls(&self, msg: &ServerMessage) -> bool {
        match msg {
            ServerMessage::PlayerJoined { player } | ServerMessage::PlayerAppeared { player } => {
                self.self_player_id != Some(player.id) && !self.shares_space(player)
            }
            ServerMessage::PlayerLeft { player_id }
            | ServerMessage::PlayerDisappeared { player_id } => self
                .nearby_players
                .get(player_id)
                .is_some_and(|p| !self.shares_space(p)),
            _ => false,
        }
    }

    /// Speech stays within one house (or outdoors). Small talk reaches `SMALL_TALK_RADIUS`;
    /// a line naming us, or an untracked speaker, is always heard.
    pub(super) fn hears(&self, speaker: &PlayerId, message: &str) -> bool {
        if self.self_player_id.as_ref() == Some(speaker) {
            return true;
        }
        let (Some(me), Some(other)) = (&self.self_player, self.nearby_players.get(speaker)) else {
            return true;
        };
        self.shares_space(other)
            && (me.position.dist_xz_sq(&other.position) <= SMALL_TALK_RADIUS.powi(2)
                || crate::shop_info::chat_mentions(&me.name, message))
    }

    /// Previously consumed context, oldest first.
    pub fn chat_history(&self) -> &VecDeque<String> {
        &self.chat_history
    }

    pub fn pending_chat(&self) -> &VecDeque<String> {
        &self.pending_chat
    }

    pub(super) fn remember_conversation(&mut self, msg: &ServerMessage) {
        if !matches!(
            msg,
            ServerMessage::ChatMessage { .. }
                | ServerMessage::WhisperMessage { .. }
                | ServerMessage::ShoutMessage { .. }
                | ServerMessage::PartyChatMessage { .. }
                | ServerMessage::FamilyChatMessage { .. }
                | ServerMessage::PlayerMusicStarted { .. }
        ) {
            return;
        }
        if let Some(line) = crate::driver::format_event(self, msg) {
            let stamped = match (self.game_hour, self.game_minute) {
                (Some(h), Some(m)) => format!("[{h:02}:{m:02}] {line}"),
                _ => line,
            };
            push_capped(&mut self.pending_chat, stamped, MAX_CHAT_HISTORY);
        }
    }

    pub fn finish_conversation(&mut self) {
        for line in self.pending_chat.drain(..) {
            push_capped(&mut self.chat_history, line, MAX_CHAT_HISTORY);
        }
    }

    /// Apply one favor delta from the LLM. Only a nearby human player
    /// counts — unknown names and NPCs are dropped — and both the step
    /// (±1) and the running total are clamped. Returns whether anything
    /// changed, so the caller knows to persist.
    pub fn apply_favor(&mut self, name: &str, delta: i32) -> bool {
        let delta = delta.clamp(-1, 1);
        if delta == 0 {
            return false;
        }
        let Some((id, is_npc)) = self.resolve_nearby_player(name) else {
            return false;
        };
        if is_npc {
            return false;
        }
        let canonical = self.player_display_name(&id);
        let entry = self.favor.entry(canonical).or_insert(0);
        let next = (*entry + delta).clamp(FAVOR_MIN, FAVOR_MAX);
        let changed = next != *entry;
        *entry = next;
        changed
    }

    /// Whether this player waved off our trade window recently, so
    /// open_trade/offer_deal at them are structurally suppressed until the
    /// cooldown runs out.
    pub fn trade_offer_blocked(&self, player_id: &PlayerId) -> bool {
        self.trade_declined_until
            .get(player_id)
            .is_some_and(|until| std::time::Instant::now() < *until)
    }

    /// Nearby human players whose favor has crossed the trade threshold —
    /// the audience the whole Personal Trading section (wishlist pitches
    /// and keepsake offers alike) is written for. A regular inside the
    /// decline cooldown drops out: they just said not now, so not even
    /// the section should court them.
    pub fn trade_worthy_players(&self) -> Vec<String> {
        self.nearby_human_players()
            .filter(|(id, p)| {
                !self.trade_offer_blocked(id)
                    && self.favor.get(&p.name).copied().unwrap_or(0) >= TRADE_FAVOR_THRESHOLD
            })
            .map(|(_, p)| p.name.clone())
            .collect()
    }

    /// Nearby regulars of our gender who may be offered our outfit for sale,
    /// and those who turned the sale down and may now receive it as a gift.
    /// Players whose standing the server has not told us yet appear in neither.
    pub fn outfit_candidates(&self) -> (Vec<String>, Vec<String>) {
        let (mut sale, mut gift) = (Vec::new(), Vec::new());
        let Some(me) = self.self_player.as_ref() else {
            return (sale, gift);
        };
        if !crate::shop_info::has_outfit(&me.name) {
            return (sale, gift);
        }
        let now = std::time::Instant::now();
        let sold_out = self.outfit_sales_reopen_at.is_some_and(|at| now < at);
        let given_out = self.outfit_gifts_reopen_at.is_some_and(|at| now < at);
        for (_, p) in self
            .nearby_human_players()
            .filter(|(_, p)| p.gender == me.gender)
        {
            let key = p.name.to_lowercase();
            let favor = self.favor.get(&p.name).copied().unwrap_or(0);
            let waiting = self
                .outfit_offered
                .get(&key)
                .is_some_and(|at| now.duration_since(*at) < OUTFIT_ASK_PACE);
            match self.outfit_status.get(&key) {
                Some(OutfitGrant::Declined) if favor >= FAVOR_MAX && !given_out => {
                    gift.push(p.name.clone())
                }
                Some(OutfitGrant::Open)
                    if favor >= TRADE_FAVOR_THRESHOLD && !waiting && !sold_out =>
                {
                    sale.push(p.name.clone())
                }
                _ => {}
            }
        }
        (sale, gift)
    }

    /// Nearby regulars of our gender whose outfit standing we should ask the
    /// server about; marks them asked.
    pub fn outfit_queries_due(&mut self) -> Vec<PlayerId> {
        let Some(me) = self.self_player.as_ref() else {
            return Vec::new();
        };
        if !crate::shop_info::has_outfit(&me.name) {
            return Vec::new();
        }
        let now = std::time::Instant::now();
        let due: Vec<(PlayerId, String)> = self
            .nearby_human_players()
            .filter(|(_, p)| {
                let key = p.name.to_lowercase();
                p.gender == me.gender
                    && self.favor.get(&p.name).copied().unwrap_or(0) >= TRADE_FAVOR_THRESHOLD
                    && !self.outfit_status.contains_key(&key)
                    && self
                        .outfit_asked
                        .get(&key)
                        .is_none_or(|at| now.duration_since(*at) >= OUTFIT_ASK_PACE)
            })
            .map(|(id, p)| (*id, p.name.to_lowercase()))
            .collect();
        self.outfit_asked
            .retain(|_, at| now.duration_since(*at) < OUTFIT_ASK_PACE);
        due.into_iter()
            .map(|(id, key)| {
                self.outfit_asked.insert(key, now);
                id
            })
            .collect()
    }

    /// The guard captain, when he is in sight on this floor.
    pub fn nearby_guard_captain(&self) -> Option<PlayerId> {
        self.players_on_my_floor().find_map(|(id, p)| {
            (p.is_official_npc && p.rank.as_deref() == Some("captain")).then_some(*id)
        })
    }

    /// Resolve a same-floor name or id, then an exact visible name with its title.
    pub fn resolve_nearby_player(&self, name_or_id: &str) -> Option<(PlayerId, bool)> {
        let name_or_id = name_or_id.trim();
        let raw_id = name_or_id.parse::<u64>().ok();
        if let Some((id, player)) = self.players_on_my_floor().find(|(id, p)| {
            p.name.eq_ignore_ascii_case(name_or_id) || raw_id.is_some_and(|n| id.get() == n)
        }) {
            return Some((*id, player.is_official_npc));
        }
        if !name_or_id.ends_with('"') {
            return None;
        }

        let mut matches = self.players_on_my_floor().filter(|(id, p)| {
            self.self_player_id.as_ref() != Some(*id)
                && p.title.as_deref().is_some_and(|title| {
                    name_or_id.eq_ignore_ascii_case(&format!(
                        "{} \"{}\"",
                        p.name,
                        crate::title_defs::title_name(title)
                    ))
                })
        });
        let (id, player) = matches.next()?;
        matches
            .next()
            .is_none()
            .then_some((*id, player.is_official_npc))
    }

    pub fn names_self(&self, name_or_id: &str) -> bool {
        name_or_id.eq_ignore_ascii_case("me")
            || name_or_id.eq_ignore_ascii_case("myself")
            || self
                .self_player
                .as_ref()
                .is_some_and(|p| p.name.eq_ignore_ascii_case(name_or_id))
    }

    /// The nearest NPC merchant on our floor, for trade actions that omit a
    /// merchant name. Usually there is exactly one in range, so guessing is
    /// safe and spares the LLM from naming it.
    pub fn nearest_merchant(&self) -> Option<PlayerId> {
        let self_pos = self.self_player.as_ref().map(|p| p.position)?;
        self.players_on_my_floor()
            .filter(|(_, p)| {
                p.is_official_npc && crate::shop_info::merchant_shop(&p.name).is_some()
            })
            .min_by(|(_, a), (_, b)| {
                let da = a.position.dist_xz_sq(&self_pos);
                let db = b.position.dist_xz_sq(&self_pos);
                da.total_cmp(&db)
            })
            .map(|(id, _)| *id)
    }

    /// Build a text summary of current world state for the LLM prompt.
    /// Drop invites past the server-side TTL; call before mutating or
    /// answering the queue.
    pub fn prune_expired_party_invites(&mut self) {
        let now = std::time::Instant::now();
        self.pending_party_invites.retain(|i| i.expires_at > now);
    }

    /// Invites still answerable right now (`format_world_state` is `&self`,
    /// so expired entries are skipped rather than pruned).
    pub fn live_party_invites(&self) -> impl Iterator<Item = &PendingPartyInvite> {
        let now = std::time::Instant::now();
        self.pending_party_invites
            .iter()
            .filter(move |i| i.expires_at > now)
    }

    pub fn prune_expired_party_summons(&mut self) {
        let now = std::time::Instant::now();
        self.pending_party_summons.retain(|s| s.expires_at > now);
    }

    pub fn prune_expired_friend_requests(&mut self) {
        let now = std::time::Instant::now();
        self.pending_friend_requests.retain(|r| r.expires_at > now);
    }

    /// Friend requests still answerable right now, `live_party_invites`'s twin.
    pub fn live_friend_requests(&self) -> impl Iterator<Item = &PendingFriendRequest> {
        let now = std::time::Instant::now();
        self.pending_friend_requests
            .iter()
            .filter(move |r| r.expires_at > now)
    }

    /// Trading with a merchant answers its pushed window, the web client's
    /// "Open" path — no decline goes out, the sale itself tells the NPC.
    pub fn clear_pushed_trade(&mut self, merchant_id: &PlayerId) {
        self.pushed_trade.take_if(|t| t.merchant_id == *merchant_id);
    }

    /// Summons still answerable right now, `live_party_invites`'s twin.
    pub fn live_party_summons(&self) -> impl Iterator<Item = &PendingPartySummon> {
        let now = std::time::Instant::now();
        self.pending_party_summons
            .iter()
            .filter(move |s| s.expires_at > now)
    }
}
