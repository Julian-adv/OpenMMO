use super::consent::{answer_consent, PendingConsent};
use crate::dungeon_defs::dungeon_at;
use crate::types::{Player, PlayerId, ServerMessage};
use onlinerpg_shared::messages::LocalizedMessage;
use onlinerpg_shared::messages::{
    PartyMember, PartyMemberPosition, PartyMemberVitals, PARTY_INVITE_TTL, PARTY_SUMMON_TTL,
};
use onlinerpg_shared::xp;
use std::collections::{HashMap, HashSet};
use std::time::Instant;
use tokio::sync::RwLock;
use tracing::{info, warn};

pub(crate) const PARTY_MAX_MEMBERS: usize = 5;

/// Mirrors auth's character-name cap; anything longer cannot be a real name,
/// and rejecting it early keeps oversized input out of the echoed failure.
pub(super) const MAX_TARGET_NAME_CHARS: usize = 32;

/// Outstanding invites one player may have pending at once (spam brake).
const PARTY_PENDING_INVITE_CAP: usize = 5;

pub(crate) struct Party {
    pub leader: PlayerId,
    /// Join order; the leader leaving promotes the earliest remaining member.
    pub members: Vec<PlayerId>,
    /// Mates may take each other's claimed loot at once (`/party loot`).
    pub loot_shared: bool,
}

impl Party {
    fn mates_of(&self, player_id: &PlayerId) -> Vec<PlayerId> {
        self.members
            .iter()
            .filter(|id| *id != player_id)
            .copied()
            .collect()
    }
}

/// All party state behind one lock, so the membership index can never drift
/// from the parties themselves. In-memory only: parties live within one
/// server run, and leaving the world is a leave.
#[derive(Default)]
pub(crate) struct Parties {
    next_id: u64,
    parties: HashMap<u64, Party>,
    member_of: HashMap<PlayerId, u64>,
    /// (inviter, invitee) → pending invite. Swept lazily on the invite paths
    /// and purged with the player, so it stays tiny without its own tick.
    invites: HashMap<(PlayerId, PlayerId), PendingConsent>,
    /// (caster, member) → summon expiry, same lifecycle as `invites`. No
    /// pending cap: the consumed scroll is the spam brake.
    summons: HashMap<(PlayerId, PlayerId), Instant>,
}

impl Parties {
    pub(super) fn party_of(&self, player_id: &PlayerId) -> Option<&Party> {
        self.member_of
            .get(player_id)
            .and_then(|id| self.parties.get(id))
    }

    fn party_of_mut(&mut self, player_id: &PlayerId) -> Option<&mut Party> {
        self.member_of
            .get(player_id)
            .and_then(|id| self.parties.get_mut(id))
    }

    fn sweep_expired_summons(&mut self) {
        let now = Instant::now();
        self.summons.retain(|_, expires_at| *expires_at > now);
    }
}

/// The dungeon a player stands in, by entrance id; `None` above ground.
pub(super) fn dungeon_id_at(player: &Player) -> Option<&'static str> {
    dungeon_at(&player.position, player.floor_level).map(|entrance| entrance.id.as_str())
}

/// What reading a summoning scroll did; only `Called` consumes the scroll.
pub(crate) enum SummonCast {
    Called,
    NoMembers,
    AllInside,
    ChooseMember,
    NotCallable,
    CallStillOut,
}

/// What became of a member's removal, computed under the lock and delivered
/// after it.
enum Removal {
    NotInParty,
    Remaining {
        leader: PlayerId,
        members: Vec<PlayerId>,
    },
    Disbanded {
        last: PlayerId,
    },
}

/// Every member's location, the recipient included — the client filters
/// itself out, so one payload serves the whole party.
fn member_positions(
    players: &HashMap<PlayerId, Player>,
    member_ids: &[PlayerId],
) -> Vec<PartyMemberPosition> {
    member_ids
        .iter()
        .filter_map(|id| {
            players.get(id).map(|p| PartyMemberPosition {
                id: *id,
                x: p.position.x,
                z: p.position.z,
                floor_level: p.floor_level,
            })
        })
        .collect()
}

/// Every member's health; one payload serves the whole party, like
/// `member_positions`.
fn member_vitals(
    players: &HashMap<PlayerId, Player>,
    member_ids: &[PlayerId],
) -> Vec<PartyMemberVitals> {
    member_ids
        .iter()
        .filter_map(|id| {
            players.get(id).map(|p| PartyMemberVitals {
                id: *id,
                hp: p.health,
                max_hp: p.max_health,
            })
        })
        .collect()
}

impl super::GameState {
    /// Invite `target_name` to the sender's party. Like whisper the target is
    /// resolved by name among online players, wherever they are.
    pub async fn invite_to_party(&self, inviter_id: &PlayerId, target_name: &str) {
        if target_name.chars().count() > MAX_TARGET_NAME_CHARS {
            self.party_invite_failed(inviter_id, "", "that name is too long.".to_string())
                .await;
            return;
        }
        let target_id = self.player_id_by_name(target_name).await;
        let (inviter, target) = {
            let players = self.players.read().await;
            let inviter = players
                .get(inviter_id)
                .map(|p| (p.name.clone(), p.is_official_npc));
            let target = target_id
                .and_then(|id| players.get(&id))
                .map(|p| (p.id, p.name.clone(), p.is_official_npc))
                .ok_or_else(|| format!("no one called {target_name} is online."));
            (inviter, target)
        };
        let Some((inviter_name, inviter_is_npc)) = inviter else {
            return;
        };
        // Both directions: official NPCs neither receive nor send invites.
        if inviter_is_npc {
            self.party_invite_failed(
                inviter_id,
                target_name,
                "parties are for player travelers.".to_string(),
            )
            .await;
            return;
        }
        let (target_id, target_name, target_is_npc) = match target {
            Ok(target) => target,
            Err(reason) => {
                self.party_invite_failed(inviter_id, target_name, reason)
                    .await;
                return;
            }
        };
        if target_id == *inviter_id {
            self.party_invite_failed(inviter_id, &target_name, "that's you.".to_string())
                .await;
            return;
        }
        // Official NPCs stay out of parties, like deals and trade windows.
        if target_is_npc {
            self.party_invite_failed(
                inviter_id,
                &target_name,
                format!("{target_name} is an NPC — parties are for player travelers."),
            )
            .await;
            return;
        }

        // Read, not act on, before the verdict: a block must change ONLY the
        // final delivery, never the computed outcome, or the differences
        // would let a blocked sender detect the block.
        let suppressed = {
            let blocked = self.blocked_names.read().await;
            blocked
                .get(&target_id)
                .is_some_and(|names| names.contains(&inviter_name))
        };

        enum Outcome {
            Deliver,
            /// Same invite already pending: ack again, but don't re-deliver
            /// (each re-send would re-pop the target's toast) or refresh the
            /// TTL.
            AckOnly,
            Fail(String),
        }
        // `players` stays locked through the mutation: a disconnect blocks on
        // it and its party sweep runs strictly afterwards, so no invite can
        // be recorded for a player mid-removal.
        let outcome = {
            let players = self.players.read().await;
            let mut parties = self.parties.write().await;
            let now = Instant::now();
            let mut pending = 0;
            parties.invites.retain(|(from, _), invite| {
                let keep = invite.expires_at > now;
                if keep && from == inviter_id {
                    pending += 1;
                }
                keep
            });
            if !players.contains_key(inviter_id) {
                return;
            }
            if !players.contains_key(&target_id) {
                Outcome::Fail(format!("no one called {target_name} is online."))
            } else {
                let already_pending = parties.invites.contains_key(&(*inviter_id, target_id));
                let same_party = parties.member_of.contains_key(inviter_id)
                    && parties.member_of.get(inviter_id) == parties.member_of.get(&target_id);
                let failure = match parties.party_of(inviter_id) {
                    Some(party) if party.leader != *inviter_id => {
                        Some("only the party leader can invite.".to_string())
                    }
                    Some(party) if party.members.len() >= PARTY_MAX_MEMBERS => {
                        Some(format!("the party is full ({PARTY_MAX_MEMBERS} members)."))
                    }
                    // Being in SOME party is deliberately not checked here:
                    // any answer keyed on it would let anyone poll who is
                    // grouped with whom. The invite is delivered and the
                    // accept path sorts it out.
                    _ if same_party => Some(format!("{target_name} is already in your party.")),
                    _ => None,
                };
                let failure = failure.or_else(|| {
                    (!already_pending && pending >= PARTY_PENDING_INVITE_CAP)
                        .then(|| "you have too many pending invites.".to_string())
                });
                match failure {
                    Some(reason) => Outcome::Fail(reason),
                    None if already_pending => Outcome::AckOnly,
                    None => {
                        parties.invites.insert(
                            (*inviter_id, target_id),
                            PendingConsent::new(PARTY_INVITE_TTL),
                        );
                        Outcome::Deliver
                    }
                }
            }
        };
        match outcome {
            Outcome::Fail(reason) => {
                self.party_invite_failed(inviter_id, &target_name, reason)
                    .await;
            }
            Outcome::AckOnly => {
                self.send_system_message(inviter_id, format!("Party: invited {target_name}."))
                    .await;
            }
            Outcome::Deliver => {
                if !suppressed {
                    self.send_direct_message(
                        &target_id,
                        ServerMessage::PartyInviteReceived {
                            inviter_id: *inviter_id,
                            inviter_name,
                        },
                    )
                    .await;
                }
                self.send_system_message(inviter_id, format!("Party: invited {target_name}."))
                    .await;
            }
        }
    }

    async fn party_invite_failed(&self, inviter_id: &PlayerId, target_name: &str, reason: String) {
        self.send_direct_message(
            inviter_id,
            ServerMessage::PartyInviteResult {
                target_name: target_name.to_string(),
                accepted: false,
                message: format!("Party: {reason}"),
            },
        )
        .await;
    }

    pub async fn respond_to_party_invite(
        &self,
        invitee_id: &PlayerId,
        inviter_id: &PlayerId,
        accept: bool,
    ) {
        let valid = {
            let mut parties = self.parties.write().await;
            answer_consent(&mut parties.invites, (*inviter_id, *invitee_id), accept)
        };
        if !valid {
            self.send_system_message(invitee_id, "Party: that invite has expired.")
                .await;
            return;
        }
        let invitee_name = self.player_name_of(invitee_id).await;
        if !accept {
            self.send_direct_message(
                inviter_id,
                ServerMessage::PartyInviteResult {
                    target_name: invitee_name.clone(),
                    accepted: false,
                    message: format!("Party: {invitee_name} declined."),
                },
            )
            .await;
            return;
        }

        // `players` stays locked through the mutation (see invite_to_party):
        // if either side disconnects mid-accept, their removal sweep runs
        // after this insert and cleans it up, instead of leaving a ghost
        // member no removal will ever find.
        let players = self.players.read().await;
        if !players.contains_key(invitee_id) {
            return;
        }
        if !players.contains_key(inviter_id) {
            drop(players);
            self.send_system_message(invitee_id, "Party: that invite is no longer valid.")
                .await;
            return;
        }
        let result = {
            let mut parties = self.parties.write().await;
            if parties.member_of.contains_key(invitee_id) {
                Err((
                    "you are already in a party.".to_string(),
                    format!("{invitee_name} can't accept a party invite right now."),
                ))
            } else if let Some(party_id) = parties.member_of.get(inviter_id).copied() {
                let party = parties.parties.get_mut(&party_id).expect("indexed party");
                if party.leader != *inviter_id {
                    Err((
                        "that invite is no longer valid.".to_string(),
                        format!("the invite to {invitee_name} is no longer valid."),
                    ))
                } else if party.members.len() >= PARTY_MAX_MEMBERS {
                    Err((
                        "that party is full.".to_string(),
                        "the party is full.".to_string(),
                    ))
                } else {
                    party.members.push(*invitee_id);
                    let roster = (party.leader, party.members.clone());
                    parties.member_of.insert(*invitee_id, party_id);
                    Ok(roster)
                }
            } else {
                // First accept creates the party.
                let party_id = parties.next_id;
                parties.next_id += 1;
                parties.parties.insert(
                    party_id,
                    Party {
                        leader: *inviter_id,
                        members: vec![*inviter_id, *invitee_id],
                        loot_shared: false,
                    },
                );
                parties.member_of.insert(*inviter_id, party_id);
                parties.member_of.insert(*invitee_id, party_id);
                Ok((*inviter_id, vec![*inviter_id, *invitee_id]))
            }
        };
        // Before the sends: broadcast_party_state re-reads `players`, and a
        // second same-task read can deadlock behind a queued writer.
        drop(players);
        match result {
            Err((invitee_msg, inviter_msg)) => {
                self.send_system_message(invitee_id, format!("Party: {invitee_msg}"))
                    .await;
                self.send_direct_message(
                    inviter_id,
                    ServerMessage::PartyInviteResult {
                        target_name: invitee_name,
                        accepted: false,
                        message: format!("Party: {inviter_msg}"),
                    },
                )
                .await;
            }
            Ok((leader, members)) => {
                info!(
                    invitee = %invitee_name,
                    size = members.len(),
                    "party join"
                );
                self.send_direct_message(
                    inviter_id,
                    ServerMessage::PartyInviteResult {
                        target_name: invitee_name.clone(),
                        accepted: true,
                        message: format!("Party: {invitee_name} joined."),
                    },
                )
                .await;
                self.broadcast_party_state(leader, &members).await;
            }
        }
    }

    /// Party members other than `player_id`, online or not.
    pub(super) async fn other_party_member_ids(&self, player_id: &PlayerId) -> Vec<PlayerId> {
        let parties = self.parties.read().await;
        parties
            .party_of(player_id)
            .map(|party| party.mates_of(player_id))
            .unwrap_or_default()
    }

    pub(super) async fn loot_sharing_mate_ids(&self, player_id: &PlayerId) -> Vec<PlayerId> {
        let mates = {
            let parties = self.parties.read().await;
            parties
                .party_of(player_id)
                .filter(|party| party.loot_shared)
                .map(|party| party.mates_of(player_id))
                .unwrap_or_default()
        };
        if mates.is_empty() {
            return mates;
        }
        let employer = self.mercenary_employer_of(player_id);
        match employer {
            Some(emp) => mates.into_iter().filter(|m| *m != emp).collect(),
            None => mates,
        }
    }

    pub(super) async fn can_join_mercenary_party(
        &self,
        employer_id: &PlayerId,
        mercenary_id: &PlayerId,
    ) -> Result<(), &'static str> {
        let parties = self.parties.read().await;
        let emp_party = parties.member_of.get(employer_id).copied();
        if let Some(mp) = parties.member_of.get(mercenary_id).copied() {
            return if Some(mp) == emp_party {
                Ok(())
            } else {
                Err("That mercenary is already in another party.")
            };
        }
        if parties
            .party_of(employer_id)
            .is_some_and(|party| party.members.len() >= PARTY_MAX_MEMBERS)
        {
            return Err("Your party is full.");
        }
        Ok(())
    }

    pub(super) async fn join_mercenary_party(
        &self,
        employer_id: &PlayerId,
        mercenary_id: &PlayerId,
    ) {
        let players = self.players.read().await;
        if !players.contains_key(employer_id) || !players.contains_key(mercenary_id) {
            return;
        }
        let roster = {
            let mut parties = self.parties.write().await;
            if parties.member_of.contains_key(mercenary_id) {
                None
            } else if let Some(ep) = parties.member_of.get(employer_id).copied() {
                let party = parties.parties.get_mut(&ep).expect("indexed party");
                if party.members.len() >= PARTY_MAX_MEMBERS {
                    None
                } else {
                    party.members.push(*mercenary_id);
                    let r = (party.leader, party.members.clone());
                    parties.member_of.insert(*mercenary_id, ep);
                    Some(r)
                }
            } else {
                let party_id = parties.next_id;
                parties.next_id += 1;
                parties.parties.insert(
                    party_id,
                    Party {
                        leader: *employer_id,
                        members: vec![*employer_id, *mercenary_id],
                        loot_shared: false,
                    },
                );
                parties.member_of.insert(*employer_id, party_id);
                parties.member_of.insert(*mercenary_id, party_id);
                Some((*employer_id, vec![*employer_id, *mercenary_id]))
            }
        };
        drop(players);
        if let Some((leader, members)) = roster {
            self.broadcast_party_state(leader, &members).await;
        }
    }

    /// Other party members who are still online.
    pub(crate) async fn other_party_members(&self, player_id: &PlayerId) -> Vec<PlayerId> {
        let ids = self.other_party_member_ids(player_id).await;
        if ids.is_empty() {
            return ids;
        }
        let players = self.players.read().await;
        ids.into_iter()
            .filter(|id| players.contains_key(id))
            .collect()
    }

    /// Party members who share a kill at `position`/`floor_level`: online,
    /// alive, same floor, within the XP share radius. Killer excluded; empty
    /// when the killer is partyless.
    pub(crate) async fn party_members_sharing_kill(
        &self,
        killer_id: &PlayerId,
        position: onlinerpg_shared::Position,
        floor_level: i8,
    ) -> Vec<PlayerId> {
        let ids = self.other_party_member_ids(killer_id).await;
        if ids.is_empty() {
            return ids;
        }
        // One `players` guard covers online, alive, floor and distance.
        let radius_sq = xp::PARTY_XP_SHARE_RADIUS * xp::PARTY_XP_SHARE_RADIUS;
        let players = self.players.read().await;
        ids.into_iter()
            .filter(|id| {
                players.get(id).is_some_and(|p| {
                    p.health > 0
                        && super::combat::reachable_dist_sq(
                            position,
                            floor_level,
                            p.position,
                            p.floor_level,
                        )
                        .is_some_and(|dist_sq| dist_sq <= radius_sq)
                })
            })
            .collect()
    }

    /// Kill XP per recipient. Damage is pooled per party, so a party's cut
    /// matches one member dealing it all. Each cut goes to its dealers plus
    /// the other party members sharing the kill.
    pub(crate) async fn kill_xp_grants(
        &self,
        base_xp: u32,
        damage_by: &[(PlayerId, u32)],
        position: onlinerpg_shared::Position,
        floor_level: i8,
    ) -> Vec<(PlayerId, u32)> {
        let mut pools: Vec<(Option<u64>, Vec<PlayerId>, u32)> = Vec::new();
        {
            let parties = self.parties.read().await;
            for &(dealer, dealt) in damage_by {
                let party = parties.member_of.get(&dealer).copied();
                match pools
                    .iter_mut()
                    .find(|(pool_party, ..)| party.is_some() && *pool_party == party)
                {
                    Some((_, dealers, total)) => {
                        dealers.push(dealer);
                        *total += dealt;
                    }
                    None => pools.push((party, vec![dealer], dealt)),
                }
            }
        }
        let damage: Vec<u32> = pools.iter().map(|&(.., total)| total).collect();
        let mut grants = Vec::new();
        for ((party, mut recipients, _), cut) in pools
            .into_iter()
            .zip(xp::damage_xp_shares(base_xp, &damage))
        {
            if party.is_some() {
                let mut sharers = self
                    .party_members_sharing_kill(&recipients[0], position, floor_level)
                    .await;
                sharers.retain(|id| !recipients.contains(id));
                recipients.extend(sharers);
            }
            let share = xp::party_xp_share(cut, recipients.len() as u32);
            grants.extend(recipients.into_iter().map(|id| (id, share)));
        }
        grants
    }

    /// Teleport hook: the mover can no longer answer the summons aimed at
    /// them, and a lingering entry would block a re-call until it expires.
    pub(crate) async fn void_summons_aimed_at(&self, player_id: &PlayerId) {
        // Summons are rare; skip the write lock while the map is empty.
        if self.parties.read().await.summons.is_empty() {
            return;
        }
        self.parties
            .write()
            .await
            .summons
            .retain(|(_, to), _| to != player_id);
    }

    /// Send one consent request for a summoning scroll: to `target`, or to
    /// the only callable member when none is named. A call already out to
    /// that member is neither refreshed nor re-popped (the invites' ack-only
    /// rule). A block changes only the delivery: the entry stays, the toast
    /// never shows.
    pub(crate) async fn try_cast_party_summon(
        &self,
        caster_id: &PlayerId,
        target: Option<PlayerId>,
    ) -> SummonCast {
        let members = self.other_party_members(caster_id).await;
        if members.is_empty() {
            return SummonCast::NoMembers;
        }
        // Those already inside the caster's dungeon stay where they are.
        let (callable, caster_name) = {
            let players = self.players.read().await;
            let Some(caster) = players.get(caster_id) else {
                return SummonCast::NoMembers;
            };
            let dungeon = dungeon_id_at(caster);
            let callable: Vec<PlayerId> = members
                .into_iter()
                .filter(|id| {
                    dungeon.is_none() || players.get(id).and_then(dungeon_id_at) != dungeon
                })
                .collect();
            (callable, caster.name.clone())
        };
        let member = match target {
            _ if callable.is_empty() => return SummonCast::AllInside,
            Some(id) if callable.contains(&id) => id,
            Some(_) => return SummonCast::NotCallable,
            None if callable.len() == 1 => callable[0],
            None => return SummonCast::ChooseMember,
        };
        let member_name = self.player_name_of(&member).await;
        let suppressed = self
            .blocked_names
            .read()
            .await
            .get(&member)
            .is_some_and(|names| names.contains(&caster_name));
        {
            let mut parties = self.parties.write().await;
            parties.sweep_expired_summons();
            if parties.summons.contains_key(&(*caster_id, member)) {
                return SummonCast::CallStillOut;
            }
            parties
                .summons
                .insert((*caster_id, member), Instant::now() + PARTY_SUMMON_TTL);
        }
        if !suppressed {
            self.send_direct_message(
                &member,
                ServerMessage::PartySummonReceived {
                    caster_id: *caster_id,
                    caster_name,
                },
            )
            .await;
        }
        self.send_system_message(caster_id, format!("Summon: calling {member_name}."))
            .await;
        SummonCast::Called
    }

    pub async fn respond_to_party_summon(
        &self,
        member_id: &PlayerId,
        caster_id: &PlayerId,
        accept: bool,
    ) {
        if !self
            .try_respond_to_party_summon(member_id, caster_id, accept)
            .await
            && accept
        {
            self.cancel_teleport_effect(member_id).await;
        }
    }

    async fn try_respond_to_party_summon(
        &self,
        member_id: &PlayerId,
        caster_id: &PlayerId,
        accept: bool,
    ) -> bool {
        let key = (*caster_id, *member_id);
        let usable = {
            let mut parties = self.parties.write().await;
            parties.sweep_expired_summons();
            parties.summons.contains_key(&key)
        };
        if !usable {
            self.send_system_message(member_id, "Summon: that summons has expired.")
                .await;
            return false;
        }
        if !accept {
            let member_name = self.player_name_of(member_id).await;
            self.parties.write().await.summons.remove(&key);
            self.send_system_message(caster_id, format!("Summon: {member_name} declined."))
                .await;
            return true;
        }
        // Keep refused calls available for a retry until they expire.
        let (member_name, member_dungeon, refusal) = {
            let players = self.players.read().await;
            let Some(member) = players.get(member_id) else {
                return false;
            };
            let refusal = if member.health == 0 {
                Some("not while defeated.")
            } else if Self::in_combat(member) {
                Some("not while in combat.")
            } else {
                None
            };
            (member.name.clone(), dungeon_id_at(member), refusal)
        };
        if let Some(reason) = refusal {
            self.send_system_message(member_id, format!("Summon: {reason}"))
                .await;
            return false;
        }
        // Recheck the caster's party membership, health, and combat state.
        let destination = {
            let players = self.players.read().await;
            let parties = self.parties.read().await;
            let same_party = parties.member_of.contains_key(caster_id)
                && parties.member_of.get(caster_id) == parties.member_of.get(member_id);
            players.get(caster_id).filter(|_| same_party).map(|caster| {
                let refusal = if caster.health == 0 {
                    Some(format!("Summon: {} has fallen.", caster.name))
                } else if Self::in_combat(caster) {
                    Some(format!("Summon: {} is in combat.", caster.name))
                } else {
                    None
                };
                (
                    caster.position,
                    caster.rotation,
                    caster.floor_level,
                    caster.name.clone(),
                    refusal,
                )
            })
        };
        let Some((center, rotation, floor, caster_name, caster_refusal)) = destination else {
            self.parties.write().await.summons.remove(&key);
            self.send_system_message(member_id, "Summon: that summons has faded.")
                .await;
            return false;
        };
        if let Some(message) = caster_refusal {
            self.send_system_message(member_id, message).await;
            return false;
        }
        let entrance = dungeon_at(&center, floor);
        if entrance.is_some() && member_dungeon == entrance.map(|e| e.id.as_str()) {
            self.parties.write().await.summons.remove(&key);
            self.send_system_message(member_id, "Summon: you are already in that dungeon.")
                .await;
            return false;
        }
        let (arrival, facing, arrival_floor, at) = match entrance {
            Some(entrance) => {
                let (arrival, facing) = self.dungeon_entrance_front(member_id, entrance).await;
                (
                    arrival,
                    facing,
                    0,
                    format!(" at the {} entrance", entrance.name),
                )
            }
            None => (
                self.arrival_beside(member_id, &center),
                rotation,
                floor,
                String::new(),
            ),
        };
        info!(
            member = %member_name,
            caster = %caster_name,
            floor,
            entrance = entrance.map(|e| e.id.as_str()),
            "party summon accepted"
        );
        // Teleporting clears every summons aimed at the mover.
        self.teleport_player_with_effects(member_id, arrival, facing, arrival_floor)
            .await;
        self.send_system_message(
            member_id,
            format!("Summon: you answer {caster_name}'s call{at}."),
        )
        .await;
        let beside = if at.is_empty() { " at your side" } else { &at };
        self.send_system_message(caster_id, format!("Summon: {member_name} is{beside}."))
            .await;
        true
    }

    /// Deliver a party-channel line to every online member, the sender's echo
    /// included — one payload, like `PartyPositions`. Members who blocked the
    /// sender are skipped; the echo still arrives, so the block stays
    /// invisible (the whisper rule).
    pub async fn send_party_chat(&self, player_id: &PlayerId, message: String) {
        if message.trim().is_empty() {
            return;
        }
        let Some((sender_name, from_family)) = ({
            let players = self.players.read().await;
            players
                .get(player_id)
                .map(|p| (p.name.clone(), p.family.clone()))
        }) else {
            warn!("Party chat from non-existent player: {}", player_id);
            return;
        };
        if self.refuse_if_muted(player_id, &sender_name, "chat").await {
            return;
        }
        let member_ids = {
            let parties = self.parties.read().await;
            parties
                .party_of(player_id)
                .map(|party| party.members.clone())
                .unwrap_or_default()
        };
        if member_ids.is_empty() {
            self.send_system_message(player_id, "Party: you are not in a party.")
                .await;
            return;
        }
        let recipients = self
            .unblocked_recipients(player_id, &sender_name, member_ids)
            .await;
        // Content stays out of logs like local chat (privacy, F-012).
        info!(from = %sender_name, len = message.len(), "party chat");
        self.send_direct_message_to_players(
            &recipients,
            ServerMessage::PartyChatMessage {
                from: sender_name,
                message,
                from_family,
            },
        )
        .await;
    }

    /// `ids` minus those who blocked `sender_name`; the sender always stays.
    pub(super) async fn unblocked_recipients(
        &self,
        sender: &PlayerId,
        sender_name: &str,
        ids: Vec<PlayerId>,
    ) -> Vec<PlayerId> {
        let blocked = self.blocked_names.read().await;
        ids.into_iter()
            .filter(|id| {
                id == sender
                    || !blocked
                        .get(id)
                        .is_some_and(|names| names.contains(sender_name))
            })
            .collect()
    }

    pub async fn leave_party(&self, player_id: &PlayerId) {
        if self.remove_party_member(player_id).await {
            self.send_system_message(player_id, "Party: you left the party.")
                .await;
        } else {
            self.send_system_message(player_id, "Party: you are not in a party.")
                .await;
        }
    }

    /// Disconnect hook: drop the player's party membership and every invite
    /// involving them, in either direction.
    pub(crate) async fn clear_party_for_player(&self, player_id: &PlayerId) {
        {
            let mut parties = self.parties.write().await;
            parties
                .invites
                .retain(|(from, to), _| from != player_id && to != player_id);
        }
        self.remove_party_member(player_id).await;
    }

    /// Remove a player from its party — promoting the earliest remaining
    /// member if it led, disbanding when one member would remain. Pending
    /// invites are untouched (leaving a party shouldn't void one you
    /// received); pending summons are voided, matching the clients' roster
    /// pruning. Returns false when the player was in no party.
    async fn remove_party_member(&self, player_id: &PlayerId) -> bool {
        let removal = {
            let mut parties = self.parties.write().await;
            parties
                .summons
                .retain(|(from, to), _| from != player_id && to != player_id);
            match parties.member_of.remove(player_id) {
                None => Removal::NotInParty,
                Some(party_id) => {
                    let party = parties.parties.get_mut(&party_id).expect("indexed party");
                    party.members.retain(|m| m != player_id);
                    if party.members.len() < 2 {
                        let last = party.members.first().copied();
                        parties.parties.remove(&party_id);
                        match last {
                            Some(last) => {
                                parties.member_of.remove(&last);
                                Removal::Disbanded { last }
                            }
                            None => Removal::NotInParty,
                        }
                    } else {
                        if party.leader == *player_id {
                            party.leader = party.members[0];
                        }
                        Removal::Remaining {
                            leader: party.leader,
                            members: party.members.clone(),
                        }
                    }
                }
            }
        };
        match removal {
            Removal::NotInParty => false,
            Removal::Remaining { leader, members } => {
                self.send_party_cleared(player_id).await;
                self.broadcast_party_state(leader, &members).await;
                true
            }
            Removal::Disbanded { last } => {
                self.send_party_cleared(player_id).await;
                self.send_party_cleared(&last).await;
                self.send_system_message(&last, "Party: disbanded.").await;
                true
            }
        }
    }

    pub async fn describe_party(&self, player_id: &PlayerId) -> String {
        let (leader, ids, loot_shared) = {
            let parties = self.parties.read().await;
            match parties.party_of(player_id) {
                Some(party) => (party.leader, party.members.clone(), party.loot_shared),
                None => return "Party: you are not in a party. /party <name> invites.".to_string(),
            }
        };
        let players = self.players.read().await;
        let names: Vec<String> = ids
            .iter()
            .map(|id| {
                let name = players.get(id).map_or("?", |p| p.name.as_str());
                if *id == leader {
                    format!("{name} (leader)")
                } else {
                    name.to_string()
                }
            })
            .collect();
        let loot = if loot_shared { "shared" } else { "priority" };
        format!("Party: {} · loot: {loot}", names.join(", "))
    }

    /// Answer a map-open snapshot request: where the sender's party is now.
    /// Steady-state updates ride `tick_party_positions`; rate-limited per
    /// connection before this is called.
    pub async fn send_party_positions(&self, player_id: &PlayerId) {
        let member_ids = {
            let parties = self.parties.read().await;
            parties
                .party_of(player_id)
                .map(|party| party.members.clone())
                .unwrap_or_default()
        };
        let members = {
            let players = self.players.read().await;
            member_positions(&players, &member_ids)
        };
        self.send_direct_message(player_id, ServerMessage::PartyPositions { members })
            .await;
    }

    /// Queue `player_id` for the next party-position push. Called on every
    /// relocation; partyless entries are dropped by the tick.
    pub(crate) async fn mark_party_position_dirty(&self, player_id: &PlayerId) {
        self.party_position_dirty.write().await.insert(*player_id);
    }

    /// Push fresh positions to every party a queued player belongs to.
    pub async fn tick_party_positions(&self) {
        self.tick_party_push(&self.party_position_dirty, member_positions, |members| {
            ServerMessage::PartyPositions { members }
        })
        .await;
    }

    /// Drain a dirty set and push one freshly-built payload per affected
    /// party: one message per party, serialized once for all members. Parties
    /// with no queued change send nothing, and lock traffic is per tick, not
    /// per client (one dirty drain, one `parties` read, one `players` read).
    async fn tick_party_push<T>(
        &self,
        dirty: &RwLock<HashSet<PlayerId>>,
        build: impl Fn(&HashMap<PlayerId, Player>, &[PlayerId]) -> Vec<T>,
        msg: impl Fn(Vec<T>) -> ServerMessage,
    ) {
        let changed: Vec<PlayerId> = {
            let mut dirty = dirty.write().await;
            if dirty.is_empty() {
                return;
            }
            dirty.drain().collect()
        };
        let rosters: Vec<Vec<PlayerId>> = {
            let parties = self.parties.read().await;
            let party_ids: HashSet<u64> = changed
                .iter()
                .filter_map(|id| parties.member_of.get(id).copied())
                .collect();
            party_ids
                .iter()
                .filter_map(|id| parties.parties.get(id).map(|p| p.members.clone()))
                .collect()
        };
        if rosters.is_empty() {
            return;
        }
        let payloads: Vec<(Vec<PlayerId>, Vec<T>)> = {
            let players = self.players.read().await;
            rosters
                .into_iter()
                .map(|ids| {
                    let members = build(&players, &ids);
                    (ids, members)
                })
                .collect()
        };
        for (member_ids, members) in payloads {
            self.send_direct_message_to_players(&member_ids, msg(members))
                .await;
        }
    }

    /// Queue `player_id` for the next party-vitals push. Called on every
    /// health change; partyless entries are dropped by the tick.
    pub(crate) async fn mark_party_vitals_dirty(&self, player_id: &PlayerId) {
        self.party_vitals_dirty.write().await.insert(*player_id);
    }

    /// Push fresh health to every party a queued player belongs to.
    pub async fn tick_party_vitals(&self) {
        self.tick_party_push(&self.party_vitals_dirty, member_vitals, |members| {
            ServerMessage::PartyVitals { members }
        })
        .await;
    }

    /// Leader-only removal of another member. The removal itself is
    /// `remove_party_member`, so succession and disband behave exactly like a
    /// voluntary leave; only the messaging differs.
    pub async fn kick_from_party(&self, kicker_id: &PlayerId, target_id: &PlayerId) {
        let verdict = {
            let parties = self.parties.read().await;
            match parties.party_of(kicker_id) {
                None => Err("you are not in a party."),
                Some(party) if party.leader != *kicker_id => Err("only the party leader can kick."),
                Some(_) if target_id == kicker_id => Err("that's you — /party leave to step out."),
                Some(party) if !party.members.contains(target_id) => {
                    Err("they are not in your party.")
                }
                Some(_) => Ok(()),
            }
        };
        if let Err(reason) = verdict {
            self.send_system_message(kicker_id, format!("Party: {reason}"))
                .await;
            return;
        }
        let target_name = self.player_name_of(target_id).await;
        // The verdict was read-locked, so the target may have left in the
        // gap; the removal returning false is that race, not a bug.
        if !self.remove_party_member(target_id).await {
            self.send_system_message(
                kicker_id,
                format!("Party: {target_name} is no longer in your party."),
            )
            .await;
            return;
        }
        info!(target = %target_name, "party kick");
        self.send_system_message(target_id, "Party: you were removed from the party.")
            .await;
        // After the removal the kicker's roster is the remaining party;
        // disbanded means the kicker is partyless and still gets the line.
        let mut remaining = self.other_party_members(kicker_id).await;
        remaining.push(*kicker_id);
        self.send_direct_message_to_players(
            &remaining,
            ServerMessage::SystemMessage {
                localization: Some(
                    LocalizedMessage::new("server.partyRemoved").with_param("name", &target_name),
                ),
                message: format!("Party: {target_name} was removed."),
            },
        )
        .await;
    }

    /// Leader-only leadership handover. The roster is untouched, so no
    /// removal path applies; the new leader is announced to the whole party.
    pub async fn promote_party_leader(&self, leader_id: &PlayerId, target_id: &PlayerId) {
        let result = {
            let mut parties = self.parties.write().await;
            let party_id = parties.member_of.get(leader_id).copied();
            match party_id.and_then(|id| parties.parties.get_mut(&id)) {
                None => Err("you are not in a party."),
                Some(party) if party.leader != *leader_id => {
                    Err("only the party leader can hand over the lead.")
                }
                Some(_) if target_id == leader_id => Err("you already lead this party."),
                Some(party) if !party.members.contains(target_id) => {
                    Err("they are not in your party.")
                }
                Some(party) => {
                    party.leader = *target_id;
                    Ok((party.leader, party.members.clone()))
                }
            }
        };
        match result {
            Err(reason) => {
                self.send_system_message(leader_id, format!("Party: {reason}"))
                    .await;
            }
            Ok((leader, members)) => {
                let target_name = self.player_name_of(target_id).await;
                info!(target = %target_name, "party promote");
                self.broadcast_party_state(leader, &members).await;
                self.send_direct_message_to_players(
                    &members,
                    ServerMessage::SystemMessage {
                        localization: Some(
                            LocalizedMessage::new("server.partyLeader")
                                .with_param("name", &target_name),
                        ),
                        message: format!("Party: {target_name} is now the party leader."),
                    },
                )
                .await;
            }
        }
    }

    /// Leader-only switch between the top-damage loot priority and loot
    /// shared among mates (`None` toggles); a change is announced to the
    /// whole party, a no-op only to the leader.
    pub async fn set_party_loot(&self, player_id: &PlayerId, mode: Option<bool>) {
        let result = {
            let mut parties = self.parties.write().await;
            match parties.party_of_mut(player_id) {
                None => Err("you are not in a party."),
                Some(party) if party.leader != *player_id => {
                    Err("only the party leader can change the loot rule.")
                }
                Some(party) => {
                    let shared = mode.unwrap_or(!party.loot_shared);
                    let changed = shared != party.loot_shared;
                    party.loot_shared = shared;
                    Ok((shared, changed.then(|| party.members.clone())))
                }
            }
        };
        let (shared, changed_members) = match result {
            Ok(outcome) => outcome,
            Err(reason) => {
                self.send_system_message(player_id, format!("Party: {reason}"))
                    .await;
                return;
            }
        };
        if let Some(members) = &changed_members {
            self.broadcast_party_state(*player_id, members).await;
        }
        let (key, message) = if shared {
            (
                "server.partyLootShared",
                "Party: loot is shared — members can pick up each other's drops at once.",
            )
        } else {
            (
                "server.partyLootPriority",
                "Party: loot priority is on — the top damage dealer gets 30 seconds first.",
            )
        };
        let recipients = changed_members.unwrap_or_else(|| vec![*player_id]);
        self.send_direct_message_to_players(
            &recipients,
            ServerMessage::SystemMessage {
                localization: Some(LocalizedMessage::new(key)),
                message: message.to_string(),
            },
        )
        .await;
    }

    /// Resolve a `/party kick|leader <name>` target among online players.
    pub async fn party_target_by_name(&self, sender_id: &PlayerId, name: &str) -> Option<PlayerId> {
        match self.player_id_by_name(name).await {
            Some(id) => Some(id),
            None => {
                self.send_system_message(
                    sender_id,
                    format!("Party: no one called {name} is online."),
                )
                .await;
                None
            }
        }
    }

    async fn build_party_state_message(
        &self,
        leader_id: PlayerId,
        member_ids: &[PlayerId],
        loot_shared: bool,
    ) -> ServerMessage {
        let members = {
            let players = self.players.read().await;
            member_ids
                .iter()
                .filter_map(|id| {
                    players.get(id).map(|p| PartyMember {
                        id: *id,
                        name: p.name.clone(),
                        hp: p.health,
                        max_hp: p.max_health,
                        class: p.class.clone(),
                        family: p.family.clone(),
                        level: p.level,
                    })
                })
                .collect()
        };
        ServerMessage::PartyState {
            leader_id,
            members,
            loot_shared,
        }
    }

    pub(super) async fn broadcast_party_state(&self, leader_id: PlayerId, member_ids: &[PlayerId]) {
        let loot_shared = self
            .parties
            .read()
            .await
            .party_of(&leader_id)
            .is_some_and(|party| party.loot_shared);
        let msg = self
            .build_party_state_message(leader_id, member_ids, loot_shared)
            .await;
        self.send_direct_message_to_players(member_ids, msg).await;
        self.party_position_dirty
            .write()
            .await
            .extend(member_ids.iter().copied());
    }

    pub(super) async fn party_state_message(&self, player_id: &PlayerId) -> Option<ServerMessage> {
        let (leader_id, member_ids, loot_shared) = {
            let parties = self.parties.read().await;
            let party = parties.party_of(player_id)?;
            (party.leader, party.members.clone(), party.loot_shared)
        };
        Some(
            self.build_party_state_message(leader_id, &member_ids, loot_shared)
                .await,
        )
    }

    pub(super) async fn refresh_party_state(&self, player_id: &PlayerId) {
        let state = {
            let parties = self.parties.read().await;
            parties
                .party_of(player_id)
                .map(|party| (party.leader, party.members.clone(), party.loot_shared))
        };
        if let Some((leader, members, loot_shared)) = state {
            let msg = self
                .build_party_state_message(leader, &members, loot_shared)
                .await;
            self.send_direct_message_to_players(&members, msg).await;
        }
    }

    async fn send_party_cleared(&self, player_id: &PlayerId) {
        self.send_direct_message(
            player_id,
            ServerMessage::PartyState {
                leader_id: PlayerId::from(0),
                members: Vec::new(),
                loot_shared: false,
            },
        )
        .await;
    }
}
