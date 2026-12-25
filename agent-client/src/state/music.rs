use super::*;

impl SharedState {
    /// Bag or hands, as the server checks for `/play_music` and Battle Hymn.
    pub(super) fn holds_instrument(&self) -> bool {
        self.self_bag
            .iter()
            .chain(self.self_equipped.values())
            .any(|item| {
                crate::item_defs::get(&item.item_def_id).is_some_and(|def| def.is_instrument())
            })
    }

    /// The pose an interaction holds us in — anything but the music emote
    /// (a bed, a chair). `None` while free or strumming.
    pub(super) fn held_pose(&self) -> Option<&str> {
        self.self_player
            .as_ref()?
            .object_type
            .as_deref()
            .filter(|held| *held != MUSIC_EMOTE)
    }

    /// A tune ended: say so, since the agent heard it start. Silent for
    /// anyone who was not playing.
    pub(super) fn finish_music(&mut self, player_id: &PlayerId) {
        let Some(track) = self.music_performers.remove(player_id) else {
            return;
        };
        let is_self = self.self_player_id.as_ref() == Some(player_id);
        let who = if is_self {
            self.self_performance = None;
            self.recital = None;
            let rest = rand::thread_rng().gen_range(MUSIC_REST_MIN_SECS..=MUSIC_REST_MAX_SECS);
            self.self_music_rest_until =
                Some(std::time::Instant::now() + std::time::Duration::from_secs(rest));
            // The break gets its own allowance: the last song of the evening
            // must not leave the counter stuck with no next song to reset it.
            self.tips_noticed = 0;
            "You".to_string()
        } else {
            self.player_display_name(player_id)
        };
        let line = format!("[PlayMusic] {who} finished \"{track}\".");
        if is_self {
            // No wake yet: the rest ending is what invites the next song, and
            // waking now would only draw a command we would have to refuse.
            self.push_ambient_event_quiet(line);
            // Tips are the exception — the quiet spell is when they get
            // thanked and picked up, and nothing else wakes us before it ends.
            for (_, tip) in std::mem::take(&mut self.pending_tips) {
                self.push_ambient_event(tip);
            }
        } else {
            self.push_ambient_event(line);
        }
    }

    /// Someone took an item a player had put down — a tip snatched, or a
    /// gift collected again. Ordinary loot churn stays silent: the world
    /// state already lists what lies about, and a hunting ground would file
    /// a line for every corpse otherwise.
    pub(super) fn note_pickup(&mut self, item: &GroundItem, picker: &PlayerId) {
        let line = format!(
            "[GroundItem] {} picked up {} [id {}].",
            self.visible_name(picker),
            item.item_def_id,
            item.instance_id
        );
        // Mid-song this is not worth an LLM turn; it rides along with the
        // next prompt, which the end of the song brings soon enough.
        if self.self_performance.is_some() {
            self.push_ambient_event_quiet(line);
        } else {
            self.push_ambient_event(line);
        }
    }

    /// Someone left something at the busker's feet. Announced at once when we
    /// are between songs; held for the end of the song while we are playing.
    /// Only a busker is tipped — a guard's kill drops and a merchant's
    /// neighbours stay ordinary loot — and not while the schedule holds us
    /// in a pose: walking over from a bed would drop it with nothing to
    /// restore it until morning.
    pub(super) fn note_tip(&mut self, item: &GroundItem) {
        let bundle = item.item_def_id == onlinerpg_shared::inventory::GROUND_BUNDLE_ID;
        if !bundle && (item.dropped_by.is_none() || self.self_player_id == item.dropped_by) {
            return;
        }
        let Some(me) = self.self_player.as_ref() else {
            return;
        };
        let posing = self.held_pose().is_some();
        if !self.plays_music
            || posing
            || item.floor_level != self.self_floor_level
            || self.tips_noticed >= MAX_TIPS_PER_SONG
            || item.position.dist_xz_sq(&me.position) > TIP_RADIUS * TIP_RADIUS
        {
            return;
        }
        let note = if let Some(dropper) = item.dropped_by {
            format!(
                "[Tip] {} left {} at your feet [id {}].",
                self.visible_name(&dropper),
                item.item_def_id,
                item.instance_id
            )
        } else {
            format!(
                "[Tip] Someone left a bundle at your feet [id {}].",
                item.instance_id
            )
        };
        self.tips_noticed += 1;
        if self.self_performance.is_some() {
            self.pending_tips.push((item.instance_id, note));
        } else {
            self.push_ambient_event(note);
        }
    }

    /// Validate LLM song choices without interrupting a performance or request queue.
    pub fn refuses_play_command(&mut self, message: &str) -> bool {
        // The same parser the server runs on the other end of this command.
        let Some(query) = onlinerpg_shared::messages::strip_command(message, "/play_music") else {
            return false;
        };
        // An empty query is the server's random pick, and always resolves.
        let query = query.trim();
        if !query.is_empty() && !crate::bgm_defs::knows(query) {
            let event = format!(
                "[PlayMusic] Ignored — there is no song called \"{query}\" in your songbook. \
                 Use a title exactly as the songbook writes it. If you already announced this \
                 one, tell them you had the name wrong and offer a song you do know."
            );
            if self.bad_song_title_refused {
                self.push_agent_event(event);
            } else {
                self.bad_song_title_refused = true;
                self.record_action_progress();
                self.push_urgent_event(event, false);
            }
            return true;
        }
        let now = std::time::Instant::now();
        let why = if let Some(held) = self.held_pose() {
            // Playing would replace the pose the schedule put us in, and
            // nothing would put us back until the next schedule entry.
            format!("you are using the {held} and would have to get up first")
        } else if let Some(perf) = &self.self_performance {
            format!(
                "you are still playing, with about {}s to go",
                perf.ends_at.saturating_duration_since(now).as_secs()
            )
        } else if let Some(rest_until) = self.self_music_rest_until {
            format!(
                "the square is quiet between songs for another {}s",
                rest_until.saturating_duration_since(now).as_secs()
            )
        } else if !self.song_requests.is_empty() {
            "tip-hat requests are queued and will start automatically in order".to_string()
        } else {
            return false;
        };
        self.push_agent_event_quiet(format!(
            "[PlayMusic] Ignored — {why}. One song at a time; wait for the note \
             that says you can start another. If you already announced the \
             title, tell them it is coming rather than leaving the promise \
             hanging."
        ));
        true
    }

    /// Time performances and rest periods, then play queued requests.
    pub fn check_music_finished(&mut self) {
        self.tick_recital();
        if let Some(rest_until) = self.self_music_rest_until {
            if std::time::Instant::now() >= rest_until {
                self.self_music_rest_until = None;
                if self.song_requests.is_empty() {
                    self.push_ambient_event(
                        "[PlayMusic] The square is quiet again — time for another song."
                            .to_string(),
                    );
                }
            }
        }

        let Some(perf) = &self.self_performance else {
            self.start_requested_song();
            return;
        };
        let walked_off = self.self_player.as_ref().is_some_and(|me| {
            perf.from.dist_xz_sq(&me.position) > MUSIC_STAY_PUT_RADIUS * MUSIC_STAY_PUT_RADIUS
        });
        if !walked_off && std::time::Instant::now() < perf.ends_at {
            return;
        }
        self.self_performance = None;
        self.recital = None;
        // A schedule pose (a bed at 2:00) may have replaced the strum before
        // the song's clock ran out; a StopInteraction would only stand us up.
        if self.held_pose().is_none() {
            self.pending_commands.push(ClientMessage::StopInteraction);
        }
    }

    fn start_requested_song(&mut self) {
        use onlinerpg_shared::messages::MoveStatus;

        let Some((requester, track)) = self.song_requests.front() else {
            return;
        };
        if !self.in_game
            || !self.plays_music
            || self.self_music_rest_until.is_some()
            || self.held_pose().is_some()
            || self.self_fishing
            || self.own_tip_hat().is_none()
            || self.self_player.as_ref().is_none_or(|me| me.health == 0)
            || self
                .self_player_id
                .is_some_and(|id| self.music_performers.contains_key(&id))
            || matches!(
                self.move_status,
                Some(MoveStatus::Searching | MoveStatus::Moving)
            )
            || self
                .song_request_sent_at
                .is_some_and(|at| at.elapsed().as_secs() < 10)
        {
            return;
        }
        if !self.holds_instrument() {
            return;
        }
        self.recital = None;
        self.pending_commands.push(ClientMessage::ChatMessage {
            message: format!("/play_music {track}"),
        });
        if self.song_request_sent_at.is_none() {
            self.push_agent_event_quiet(format!(
                "[SongRequest] Automatically starting \"{track}\", requested by {requester}."
            ));
        }
        self.song_request_sent_at = Some(std::time::Instant::now());
    }

    /// A busker plays on a workhorse instrument — never the starter sword,
    /// and never an offerable keepsake: those stay in the bag, the only
    /// place `shop_info::keepsake_section` offers from. On the join
    /// snapshot, anything else in the main hand is swapped for the cheapest
    /// workhorse. Snapshot-only: what to hold mid-session (a fishing rod,
    /// say) stays the agent's own choice.
    pub(super) fn take_up_instrument(&mut self) {
        if !self.plays_music {
            return;
        }
        let keepsakes = &self.keepsake_ids;
        let workhorse_instr = |i: &onlinerpg_shared::inventory::ItemInstance| {
            crate::item_defs::get(&i.item_def_id).is_some_and(|d| d.is_instrument())
                && !keepsakes.contains(&i.item_def_id)
        };
        let price = |i: &onlinerpg_shared::inventory::ItemInstance| {
            crate::item_defs::get(&i.item_def_id)
                .and_then(|d| d.base_price)
                .unwrap_or(0)
        };
        let Some(workhorse) = self
            .self_bag
            .iter()
            .filter(|i| workhorse_instr(i))
            .min_by_key(|i| price(i))
        else {
            return;
        };
        let held_is_workhorse = self
            .self_equipped
            .get(&onlinerpg_shared::inventory::EquipSlot::MainHand)
            .is_some_and(|i| workhorse_instr(i) && price(i) <= price(workhorse));
        if held_is_workhorse {
            return;
        }
        let instance_id = workhorse.instance_id;
        self.pending_commands
            .push(ClientMessage::EquipItem { instance_id });
    }
}

/// Seconds each verse stays up before the next replaces it.
const RECITE_LINE_SECS: u64 = 9;
/// The quickest pace, used when a long tale must fit a short song.
const MIN_RECITE_LINE_SECS: u64 = 4;
/// How long a recital runs with no song of ours playing yet.
const RECITE_GRACE_SECS: u64 = 25;
/// Room for a tale that names a whole raid, at the quickest pace within the
/// shortest song (100 s).
const MAX_RECITE_LINES: usize = 20;
/// The web client's bubble truncates past 300 characters.
const MAX_RECITE_LINE_CHARS: usize = 280;

impl SharedState {
    /// Start reciting: the first verse waits one interval so the opening
    /// line and the song announcement keep their bubbles, then the verses
    /// follow every `RECITE_LINE_SECS`, cycling until our song ends. A new
    /// recital replaces one still running.
    pub fn begin_recital(&mut self, verses: &[String]) -> Result<(), String> {
        if !self.song_requests.is_empty() {
            return Err(
                "tip-hat song requests will play automatically before the next tale".to_string(),
            );
        }
        if let Some(held) = self.held_pose() {
            return Err(format!("you are resting on the {held}"));
        }
        let lines: Vec<String> = verses
            .iter()
            .map(|v| v.trim())
            .filter(|v| !v.is_empty())
            .map(|v| v.chars().take(MAX_RECITE_LINE_CHARS).collect())
            .take(MAX_RECITE_LINES)
            .collect();
        if lines.is_empty() {
            return Err("no verses to recite".to_string());
        }
        let now = std::time::Instant::now();
        self.recital = Some(Recital {
            lines,
            sent: 0,
            next_at: now + std::time::Duration::from_secs(RECITE_LINE_SECS),
            until: now + std::time::Duration::from_secs(RECITE_GRACE_SECS),
        });
        Ok(())
    }

    fn tick_recital(&mut self) {
        let ends_at = self.self_performance.as_ref().map(|p| p.ends_at);
        let Some(recital) = self.recital.as_mut() else {
            return;
        };
        let now = std::time::Instant::now();
        if let Some(ends_at) = ends_at {
            recital.until = ends_at;
        }
        if now >= recital.until {
            self.recital = None;
            return;
        }
        if now < recital.next_at {
            return;
        }
        let first_pass = recital.sent < recital.lines.len();
        let command = if first_pass {
            "/recite"
        } else {
            "/recite_quiet"
        };
        let line = &recital.lines[recital.sent % recital.lines.len()];
        let message = format!("{command} {line}");
        recital.sent += 1;
        recital.next_at = now
            + recite_pace(
                recital,
                ends_at.map(|end| end.saturating_duration_since(now)),
            );
        self.pending_commands
            .push(ClientMessage::ChatMessage { message });
    }
}

/// The wait before the next verse: the usual pace, quickened during the first
/// pass so every verse is sung once before the song ends.
fn recite_pace(recital: &Recital, song_left: Option<std::time::Duration>) -> std::time::Duration {
    let usual = std::time::Duration::from_secs(RECITE_LINE_SECS);
    let unsung = recital.lines.len().saturating_sub(recital.sent);
    match song_left {
        Some(left) if unsung > 0 => (left / (unsung as u32 + 1))
            .clamp(std::time::Duration::from_secs(MIN_RECITE_LINE_SECS), usual),
        _ => usual,
    }
}
