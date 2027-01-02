use super::*;
use crate::llm_scheduler::ROUTINE_TTL;
use tokio::time::Instant;

/// How urgently an event needs LLM attention. Ordered most urgent first, so
/// `min` picks the one that decides a batch.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum EventUrgency {
    /// Must be processed immediately (combat damage to self, death, direct chat, kicked)
    Urgent,
    /// Can wait and be batched with next prompt (world state changes, xp, spawns)
    Routine,
    /// Does not trigger a turn (background conversation or state-only updates).
    Noise,
}

use onlinerpg_shared::fishing::{
    auto_stance, FishingAction, FishingOutcome, HOOK_REACTION_MS, STANCE_REACTION_MS,
};
use onlinerpg_shared::messages::WatchNote;
use onlinerpg_shared::notice_board::NoticeBoardRef;
use std::ops::RangeInclusive;
use std::time::Duration;

/// The guard is told to grumble once every this many stretches shovelled.
const SNOW_GRUMBLE_EVERY: u32 = 6;

impl SharedState {
    pub(crate) fn active_maid_post(&self) -> Option<&onlinerpg_shared::maid::MaidPosting> {
        use onlinerpg_shared::maid::{shift_number, shift_of};
        self.maid_posting.as_ref().filter(|post| {
            self.game_hour
                .is_none_or(|h| shift_of(shift_number(f64::from(h) * 60.0)) == post.shift)
        })
    }

    pub(crate) fn drain_sickbed_guests(&mut self) -> Vec<BedGuest> {
        self.sickbed_guests.drain(..).collect()
    }

    /// Hand the queued chair seatings to the driver, emptying the queue.
    pub fn drain_recent_seatings(&mut self) -> Vec<PlayerId> {
        self.recent_seatings.drain(..).collect()
    }

    /// Hand the queued chair leavings to the driver, emptying the queue.
    pub fn drain_recent_risings(&mut self) -> Vec<(PlayerId, bool)> {
        self.recent_risings.drain(..).collect()
    }

    /// Classify how urgent a server event is for LLM processing.
    pub fn classify_event(&self, msg: &ServerMessage) -> EventUrgency {
        if self.dialogue_ignores_event(msg) {
            return EventUrgency::Noise;
        }
        let self_id = self.self_player_id.as_ref();
        match msg {
            // Urgent: we are being attacked or we died
            ServerMessage::MonsterAttackedPlayer { player_id, .. } => {
                if self_id == Some(player_id) {
                    EventUrgency::Urgent
                } else {
                    EventUrgency::Routine
                }
            }
            ServerMessage::MonsterSkillStruck { victims, .. } => {
                if victims.iter().any(|v| self_id == Some(&v.player_id)) {
                    EventUrgency::Urgent
                } else {
                    EventUrgency::Routine
                }
            }
            ServerMessage::PlayerDead { player_id } => {
                if self_id == Some(player_id) {
                    EventUrgency::Urgent
                } else {
                    EventUrgency::Routine
                }
            }
            ServerMessage::ChatMessage { player_id, message } => {
                if self_id == Some(player_id) {
                    EventUrgency::Noise
                } else if self
                    .nearby_players
                    .get(player_id)
                    .is_some_and(|p| p.is_official_npc)
                {
                    if self.in_meeting_scene() {
                        EventUrgency::Urgent
                    } else {
                        EventUrgency::Noise
                    }
                } else if crate::driver::player_within_event_range(self, player_id) {
                    if self.self_player.as_ref().is_some_and(|p| {
                        crate::shop_info::chat_mentions(&p.name, message)
                    }) {
                        EventUrgency::Urgent
                    } else {
                        EventUrgency::Routine
                    }
                } else {
                    EventUrgency::Noise
                }
            }
            // Urgent: a whisper is always addressed to us; the echo of our
            // own outgoing whisper is the Noise case.
            ServerMessage::WhisperMessage { from, .. } => {
                let self_name = self.self_player.as_ref().map(|p| p.name.as_str());
                if Some(from.as_str()) == self_name {
                    EventUrgency::Noise
                } else {
                    EventUrgency::Urgent
                }
            }
            // A shout carries far: only one naming us wakes us.
            ServerMessage::ShoutMessage { from, message, .. } => {
                match self.self_player.as_ref() {
                    Some(me)
                        if me.name != *from
                            && crate::shop_info::chat_mentions(&me.name, message) =>
                    {
                        EventUrgency::Urgent
                    }
                    _ => EventUrgency::Noise,
                }
            }
            // Party chat is addressed to our group, so it wakes us like a
            // whisper; the own-echo Noise rule is the same.
            ServerMessage::PartyChatMessage { from, .. }
            | ServerMessage::FamilyChatMessage { from, .. } => {
                let self_name = self.self_player.as_ref().map(|p| p.name.as_str());
                if Some(from.as_str()) == self_name {
                    EventUrgency::Noise
                } else {
                    EventUrgency::Urgent
                }
            }
            // The captain's roll answers him: he speaks from its verdict.
            ServerMessage::WatchVerdict { note, .. } => match note {
                WatchNote::TakenOn { .. } => EventUrgency::Routine,
                _ => EventUrgency::Urgent,
            },
            // Routine: feedback on our own command (/who output, whisper
            // errors) — worth seeing, not worth an immediate wakeup.
            ServerMessage::SystemMessage { .. } => EventUrgency::Routine,
            // Urgent: an invite to answer while it is live, or the verdict
            // on our own invite.
            ServerMessage::PartyInviteReceived { .. }
            | ServerMessage::PartyInviteResult { .. }
            | ServerMessage::PartySummonReceived { .. } => EventUrgency::Urgent,
            // Urgent: a friend request to answer while it is live, and the
            // answer to our own friends_online ask.
            ServerMessage::FriendRequestReceived { .. } | ServerMessage::FriendsOnline { .. } => {
                EventUrgency::Urgent
            }
            // Urgent: a family invite or merge offer to answer while it is live.
            ServerMessage::FamilyInviteReceived { .. }
            | ServerMessage::FamilyMergeProposal { .. } => EventUrgency::Urgent,
            // State-only: the roster is re-sent on every member login and
            // logout; chest contents come back as agent events.
            ServerMessage::FamilyState { .. }
            | ServerMessage::FamilyStorageLog { .. }
            | ServerMessage::EstateChestState { .. } => EventUrgency::Noise,
            // Urgent: someone opened their trade window on us — a person is
            // standing there waiting for an answer.
            ServerMessage::ShopState { .. } => EventUrgency::Urgent,
            ServerMessage::PartyState { .. } => EventUrgency::Routine,
            // Urgent: kicked
            ServerMessage::Kicked { .. } => EventUrgency::Urgent,

            // Urgent: verdict on our haggling offer — the NPC should follow
            // up in the ongoing conversation (e.g. correct a clamped price).
            ServerMessage::DealResult { .. } => EventUrgency::Urgent,

            // Urgent: a player traded with us, or our trade request failed —
            // both deserve an in-character reaction.
            ServerMessage::TradeNotice { .. }
            | ServerMessage::FurnitureSelectionNotice { .. }
            | ServerMessage::MergerRiteCue { .. }
            | ServerMessage::TradeError { .. }
            | ServerMessage::WatchMarker { .. } => EventUrgency::Urgent,

            // State-only: tracked on SharedState, shown in the world state.
            ServerMessage::GoldUpdate { .. }
            | ServerMessage::Bookmarks { .. }
            | ServerMessage::ManaUpdate { .. }
            | ServerMessage::TempHealthUpdate { .. }
            | ServerMessage::AbilityCooldowns { .. }
            | ServerMessage::BuffUpdate { .. }
            | ServerMessage::GoldGained { .. }
            | ServerMessage::InventoryState { .. }
            | ServerMessage::InventoryUpdated { .. }
            | ServerMessage::BundleContents { .. }
            | ServerMessage::BundleClosed { .. }
            | ServerMessage::BundleTaken { .. }
            | ServerMessage::GroundItemSpawned { .. }
            | ServerMessage::GroundItemAppeared { .. }
            | ServerMessage::GroundItemRemoved { .. }
            | ServerMessage::GroundItemQuantityChanged { .. }
            | ServerMessage::GroundItemClaimEnded { .. }
            | ServerMessage::TradeBusy { .. }
            | ServerMessage::WatchCamera { .. } => EventUrgency::Noise,
            ServerMessage::FenceVisibility { .. }
            | ServerMessage::EstateChestVisibility { .. } => EventUrgency::Noise,

            // Urgent: another player attacks a monster (so we can join in)
            ServerMessage::PlayerAttacked { player_id, .. } => {
                if self_id != Some(player_id) {
                    EventUrgency::Urgent
                } else {
                    EventUrgency::Routine
                }
            }

            ServerMessage::MonsterSpawned { monster } => {
                if monster.is_dead() {
                    EventUrgency::Noise
                } else {
                    EventUrgency::Routine
                }
            }
            // Routine: world state changes
            ServerMessage::JoinSuccess { .. }
            | ServerMessage::GameState { .. }
            | ServerMessage::PlayerJoined { .. }
            | ServerMessage::PlayerLeft { .. }
            | ServerMessage::PlayerAppeared { .. }
            | ServerMessage::PlayerDisappeared { .. }
            | ServerMessage::MonsterDead { .. }
            | ServerMessage::MonsterRemoved { .. }
            | ServerMessage::XpGained { .. }
            | ServerMessage::PlayerHealthUpdate { .. }
            | ServerMessage::PlayerGearChanged { .. }
            | ServerMessage::PlayerTitleChanged { .. }
            | ServerMessage::PlayerAppearanceChanged { .. }
            | ServerMessage::PlayerFamilyChanged { .. }
            | ServerMessage::TitleEarned { .. }
            | ServerMessage::PlayerTitles { .. }
            // Feedback on our own request.
            | ServerMessage::BookmarkRefused { .. }
            | ServerMessage::BlessResult { .. }
            | ServerMessage::FurniturePurchaseResult { .. }
            | ServerMessage::EstateChestEditResult { .. }
            | ServerMessage::FenceEditResult { error: Some(_) }
            | ServerMessage::LandscapeEditResult { .. }
            | ServerMessage::LandscapingMode { .. }
            | ServerMessage::LandscapingPaletteUnlocked { .. }
            | ServerMessage::InspectionResult { .. }
            | ServerMessage::RespawnOptions { .. } => EventUrgency::Routine,
            ServerMessage::FenceEditResult { error: None } => EventUrgency::Noise,

            // Being relocated invalidates our walk targets and floor
            // assumptions; someone else being relocated does not.
            ServerMessage::PlayerTeleported { player_id, .. } => {
                if self_id == Some(player_id) {
                    EventUrgency::Urgent
                } else {
                    EventUrgency::Noise
                }
            }
            ServerMessage::PlayerMountChanged { player_id, .. }
            | ServerMessage::PlayerPetChanged { player_id, .. }
            | ServerMessage::PlayerCharged { player_id, .. } => {
                if self_id == Some(player_id) {
                    EventUrgency::Routine
                } else {
                    EventUrgency::Noise
                }
            }
            ServerMessage::MonsterSlowed { .. } => EventUrgency::Noise,
            ServerMessage::HealingPrayed {
                player_id,
                target_player_id,
                ..
            } => {
                if self_id == Some(player_id) || self_id == target_player_id.as_ref() {
                    EventUrgency::Routine
                } else {
                    EventUrgency::Noise
                }
            }
            ServerMessage::PlayerRespawned { player } => {
                if self_id == Some(&player.id) {
                    EventUrgency::Urgent
                } else {
                    EventUrgency::Routine
                }
            }

            // Fishing: only our own outcome is worth an LLM look — recast, eat
            // the catch, or give up. In-flight events are reflex-handled, and
            // another player's ending renders no prompt line (driver/prompt.rs),
            // so both are noise.
            ServerMessage::FishingEnded { player_id, .. } => {
                if self_id == Some(player_id) {
                    EventUrgency::Urgent
                } else {
                    EventUrgency::Noise
                }
            }
            ServerMessage::FishingError { .. } => EventUrgency::Urgent,
            ServerMessage::FishingCasted { .. }
            | ServerMessage::FishingBite { .. }
            | ServerMessage::FishingFight { .. } => EventUrgency::Noise,

            ServerMessage::DungeonLayoutVariants { variants } => {
                self.world_cache
                    .write()
                    .unwrap()
                    .set_dungeon_variants(variants);
                EventUrgency::Noise
            }

            // Noise: high-frequency, irrelevant, or housing updates
            ServerMessage::PlayerMoved { .. }
            | ServerMessage::MonsterMoved { .. }
            | ServerMessage::PartyPositions { .. }
            | ServerMessage::GameTimeSync { .. }
            | ServerMessage::WeatherSync { .. }
            | ServerMessage::PricingNotice(_)
            | ServerMessage::HouseSpawned { .. }
            | ServerMessage::HousesInArea { .. }
            | ServerMessage::HouseUpdated { .. }
            | ServerMessage::HouseRemoved { .. } => EventUrgency::Noise,

            // A refused interaction should reach the LLM at poll priority, not
            // sink to the idle queue behind everything else.
            ServerMessage::InteractionRejected { .. }
            | ServerMessage::PetShelter { .. }
            | ServerMessage::ShelterFeeding { .. }
            | ServerMessage::PlayerAttackRejected { .. } => EventUrgency::Routine,

            // Campfire churn and the grill-cast start are world-state, not
            // events; the outcome (`GrillEnded`) rides the Routine catch-all.
            ServerMessage::CampfireSpawned { .. }
            | ServerMessage::CampfireAppeared { .. }
            | ServerMessage::CampfireRemoved { .. }
            | ServerMessage::StallPlaced { .. }
            | ServerMessage::StallAppeared { .. }
            | ServerMessage::StallRemoved { .. }
            | ServerMessage::InnBill { .. }
            | ServerMessage::InnMealOrdered { .. }
            | ServerMessage::MealPlaced { .. }
            | ServerMessage::MealAppeared { .. }
            | ServerMessage::MealEaten { .. }
            | ServerMessage::MealRemoved { .. }
            | ServerMessage::GrillStarted
            // Cosmetic: only the browser's footprint trail reads it.
            | ServerMessage::PlayerWetToggled { .. }
            | ServerMessage::PlayerPetrifiedToggled { .. }
            | ServerMessage::PlayerDanceSync { .. }
            | ServerMessage::PlayerAttackStopped { .. }
            | ServerMessage::PlayerTradeRequestResult { .. }
            | ServerMessage::PlayerTradeUpdate { .. } => EventUrgency::Noise,
            ServerMessage::PlayerTradeRequested { .. }
            | ServerMessage::PlayerTradeEnded { .. }
            | ServerMessage::PlayerTradeError { .. } => EventUrgency::Urgent,

            // Auth/character events: routine (handled before game entry)
            _ => EventUrgency::Routine,
        }
    }

    /// Schedule one delayed reflex; skip beats while an answer is pending.
    fn react_fishing(&mut self, action: FishingAction, delay_ms: RangeInclusive<u64>) -> bool {
        if self
            .fishing_reaction
            .as_ref()
            .is_some_and(|h| !h.is_finished())
        {
            return false;
        }
        let delay = Duration::from_millis(rand::thread_rng().gen_range(delay_ms));
        let tx = self.cmd_tx.clone();
        self.fishing_reaction = Some(tokio::spawn(async move {
            tokio::time::sleep(delay).await;
            let _ = tx.send(ClientMessage::FishingRespond { action }).await;
        }));
        true
    }

    /// Cancel reactions that could arrive in the next session.
    pub(super) fn set_self_fishing(&mut self, fishing: bool) {
        self.self_fishing = fishing;
        self.fishing_stance = None;
        if let Some(h) = self.fishing_reaction.take() {
            h.abort();
        }
    }

    pub fn can_start_scheduled_fishing(&self) -> bool {
        self.in_game
            && !self.self_fishing
            && !self.trade_busy
            && !self.player_trade_in_progress()
            && self
                .fishing_retry_at
                .is_none_or(|at| tokio::time::Instant::now() >= at)
            && self.self_floor_level == 0
            && self
                .self_player
                .as_ref()
                .is_some_and(|p| p.health > 0 && p.object_type.is_none())
            && self.has_equipped_fishing_rod()
    }

    /// Push an event and update tracked state. Returns the urgency of the event.
    /// Mirror a player's health into both local copies — `self_player` and
    /// the `nearby_players` entry — whichever exist.
    fn set_player_health(&mut self, player_id: &PlayerId, health: u32) {
        if self.self_player_id.as_ref() == Some(player_id) {
            if let Some(p) = self.self_player.as_mut() {
                p.health = health;
            }
        }
        if let Some(p) = self.nearby_players.get_mut(player_id) {
            p.health = health;
        }
    }

    fn sync_respawn_options_request(&mut self) {
        match self.self_player.as_ref() {
            Some(p) if p.health == 0 && !p.is_official_npc => {
                if !self.respawn_options_requested {
                    self.respawn_options_requested = true;
                    self.pending_commands
                        .push(ClientMessage::RequestRespawnOptions);
                }
            }
            Some(p) if p.health > 0 => {
                self.respawn_options = None;
                self.respawn_options_requested = false;
            }
            _ => {}
        }
    }

    pub(crate) fn take_respawn_options_request(&mut self) -> bool {
        if let Some(pos) = self
            .pending_commands
            .iter()
            .position(|cmd| matches!(cmd, ClientMessage::RequestRespawnOptions))
        {
            self.pending_commands.remove(pos);
            true
        } else {
            false
        }
    }

    fn clear_active_monster_skill(
        &mut self,
        monster_id: &str,
        skill: onlinerpg_shared::monster_ai::MonsterSkillId,
    ) -> bool {
        if self
            .active_monster_skills
            .get(monster_id)
            .is_some_and(|c| c.skill == skill)
        {
            self.active_monster_skills.remove(monster_id);
            true
        } else {
            false
        }
    }

    pub(super) fn observe_player_position(
        &mut self,
        id: PlayerId,
        position: Position,
        floor: i8,
        party_update: bool,
    ) {
        let employer_changed_floor = self
            .mercenary_posting
            .as_ref()
            .is_some_and(|p| p.employer_id == id)
            && self
                .mercenary_employer_location()
                .is_none_or(|(_, f)| f != floor);
        if party_update || employer_changed_floor {
            self.party_positions.insert(id, (position, floor));
        }
        if employer_changed_floor {
            self.cancel_follow();
            self.employer_floor_notify.notify_one();
        }
    }

    pub fn push_event(&mut self, msg: ServerMessage) -> EventUrgency {
        if let ServerMessage::SystemMessage {
            localization: Some(line),
            ..
        } = &msg
        {
            if matches!(
                line.code.as_str(),
                "server.playerAte" | "server.playerDrank"
            ) && line.params.get("name") != self.self_player.as_ref().map(|p| &p.name)
            {
                return EventUrgency::Noise;
            }
        }
        if let ServerMessage::InnMealOrdered {
            item_def_id,
            guest_id,
            guest_name,
            seat_object_id,
            order_id,
        } = msg
        {
            self.forget_table_speaker(guest_id);
            self.pending_serve
                .retain(|r| r.guest_id != guest_id || r.order_id.is_none());
            self.pending_serve.push(ServeRequest {
                order_id: Some(order_id),
                guest_id,
                guest_name,
                chair_object_id: seat_object_id,
                dishes: vec![item_def_id],
            });
            return EventUrgency::Noise;
        }
        if let ServerMessage::WorldUpdate {
            world_epoch,
            generation,
            sequence,
            position,
            floor_level,
            reset,
            ready,
            events,
        } = &msg
        {
            let new_world = *reset && self.world_view.world_epoch != *world_epoch;
            if !self
                .world_view
                .accept(world_epoch, *generation, *sequence, *reset, events)
            {
                if !self.world_view.synchronized
                    && !self
                        .pending_commands
                        .iter()
                        .any(|msg| matches!(msg, ClientMessage::ResyncWorld))
                {
                    self.pending_commands.push(ClientMessage::ResyncWorld);
                }
                return EventUrgency::Noise;
            }
            if !self
                .world_cache
                .write()
                .unwrap()
                .ensure_world_epoch(world_epoch)
            {
                self.world_view.synchronized = false;
                self.pending_commands.push(ClientMessage::ResyncWorld);
                return EventUrgency::Noise;
            }
            if new_world {
                self.dead_monster_ids.clear();
            }
            self.world_view.synchronized = *ready;
            self.world_view.position = Some(*position);
            self.world_view.floor_level = *floor_level;
            let mut urgency = EventUrgency::Noise;
            if let Some(viewer) = self.self_player_id {
                if *reset {
                    let mut world = self.world_cache.write().unwrap();
                    world.remove_house_view(viewer);
                    world.remove_dungeon_view(viewer);
                    world.remove_fence_view(viewer);
                    world.remove_estate_chest_view(viewer);
                    drop(world);
                    self.nearby_players.clear();
                    self.nearby_monsters.clear();
                    self.clear_combat_tracking();
                    self.recent_monsters.clear();
                    self.active_monster_skills.clear();
                    self.ground_items.clear();
                    self.open_bundle = None;
                    self.campfires.clear();
                    self.stalls.clear();
                    self.open_stall = None;
                    self.open_notice_board = None;
                    self.open_mailbox = None;
                    self.open_family_chest = None;
                    self.last_estate_chest_kind = None;
                    self.tip_hats.clear();
                    self.meals.clear();
                    self.sighted_pois.clear();
                    self.seen_nearby_players.clear();
                    self.pending_terrain.clear();
                    crate::terrain_http::set_world_epoch(world_epoch);
                }
                for event in events {
                    if (event.subject.starts_with("dungeon:") || event.subject.starts_with("prop:"))
                        && !self
                            .world_cache
                            .write()
                            .unwrap()
                            .apply_dungeon_event(viewer, event)
                    {
                        continue;
                    }
                    if event.subject.starts_with("terrain:") {
                        self.pending_terrain.retain(|tile| {
                            format!("terrain:{},{}", tile.x, tile.z) != event.subject
                        });
                        for message in &event.messages {
                            if let ServerMessage::TerrainTileVersion {
                                tile_x,
                                tile_z,
                                files,
                                ..
                            } = message
                            {
                                self.pending_terrain.push(
                                    crate::terrain_snapshots::PendingTerrain {
                                        epoch: world_epoch.clone(),
                                        generation: *generation,
                                        revision: event.revision,
                                        x: *tile_x,
                                        z: *tile_z,
                                        files: files.clone(),
                                    },
                                );
                            }
                        }
                        self.terrain_notify.notify_one();
                        continue;
                    }
                    if event.subject.starts_with("chest:") {
                        self.world_cache
                            .write()
                            .unwrap()
                            .apply_estate_chest_event(viewer, event);
                        continue;
                    }
                    if event.subject.starts_with("fence:") {
                        self.world_cache
                            .write()
                            .unwrap()
                            .apply_fence_event(viewer, event);
                        continue;
                    }
                    if event.subject.starts_with("house:") {
                        self.world_cache.write().unwrap().apply_house_event(
                            viewer,
                            world_epoch,
                            event,
                        );
                    } else {
                        for message in &event.messages {
                            urgency = urgency.min(self.push_event(message.clone()));
                        }
                    }
                }
                if !self
                    .world_cache
                    .read()
                    .unwrap()
                    .view_complete(viewer, &self.world_view)
                {
                    self.world_view.synchronized = false;
                    if !self
                        .pending_commands
                        .iter()
                        .any(|msg| matches!(msg, ClientMessage::ResyncWorld))
                    {
                        self.pending_commands.push(ClientMessage::ResyncWorld);
                    }
                }
            }
            return urgency;
        }
        if self.apply_player_trade_event(&msg) {
            if self.active_auto_attack.is_some() && self.player_trade_in_progress() {
                self.combat_notify.notify_one();
            }
            return self.classify_event(&msg);
        }
        // Feed the spectator panel before mutating, while names still resolve
        if let Some(watch) = self.watch.clone() {
            if let Some(kind) = crate::watch::feed_kind(&msg) {
                let line = crate::watch::feed_fallback(&msg)
                    .or_else(|| crate::driver::format_event(self, &msg));
                if let Some(line) = line {
                    watch.push(kind, line);
                }
            }
        }

        let behind_walls = self.behind_walls(&msg);

        // Update tracked state from certain messages
        let mut slipped: Option<String> = None;
        let mut quiet_hunger_tick = false;
        match &msg {
            ServerMessage::JoinSuccess { player, is_admin } => {
                if let Some(id) = self.self_player_id {
                    let mut world = self.world_cache.write().unwrap();
                    world.remove_fence_view(id);
                    world.remove_estate_chest_view(id);
                }
                self.in_game = true;
                self.self_player_id = Some(player.id);
                self.self_player = Some(player.clone());
                self.self_is_admin = *is_admin;
                self.self_mana = None;
                self.bookmarks.clear();
                self.bookmarks_synced = false;
                self.respawn_options = None;
                self.respawn_options_requested = false;
                self.ability_ready_at.clear();
                self.buff_expires_at.clear();
                self.active_monster_skills.clear();
                self.clear_combat_tracking();
                self.recent_monsters.clear();
                self.dead_monster_ids.clear();
                self.player_trade = Default::default();
                self.set_self_fishing(false);
                self.fishing_retry_at = None;
                self.watch_marker = None;
                self.watch_camera_yaw = DEFAULT_CAMERA_YAW;
                // A character saved underground rejoins there (the server
                // rehydrates it), so adopt the floor instead of assuming 0.
                self.adopt_floor_level(player.floor_level);
            }
            ServerMessage::PlayerMovePath {
                request_id,
                position,
                rotation,
                floor_level,
                ..
            } => {
                if *request_id == self.move_request_id {
                    self.apply_move_progress(*position, *rotation, *floor_level);
                    self.move_status = Some(onlinerpg_shared::messages::MoveStatus::Moving);
                }
                return EventUrgency::Noise;
            }
            ServerMessage::PlayerMoveProgress {
                request_id,
                position,
                rotation,
                floor_level,
                status,
                ..
            } => {
                if *request_id == self.move_request_id {
                    self.apply_move_progress(*position, *rotation, *floor_level);
                    self.move_status = Some(*status);
                }
                return EventUrgency::Noise;
            }
            ServerMessage::PlayerTeleportEffect {
                player_id,
                phase: onlinerpg_shared::messages::TeleportPhase::Cancelled,
                ..
            } => {
                if self.self_player_id.as_ref() == Some(player_id) {
                    self.teleport_pending_until = None;
                }
            }
            ServerMessage::PlayerTeleported {
                player_id,
                position,
                rotation,
                floor_level,
            } => {
                if self.self_player_id.as_ref() == Some(player_id) {
                    tracing::info!(
                        "Server moved us to ({:.1}, {:.1}) floor {floor_level}",
                        position.x,
                        position.z
                    );
                    self.relocate_self(*position, *rotation, *floor_level);
                    // Any teleport settles the pending summons.
                    self.pending_party_summons.clear();
                }
                self.apply_player_pose(player_id, *position, *rotation, *floor_level);
            }
            ServerMessage::PlayerCharged {
                player_id,
                position,
                rotation,
                floor_level,
                ..
            } => {
                if self.self_player_id.as_ref() == Some(player_id) {
                    self.apply_move_progress(*position, *rotation, *floor_level);
                    self.invalidate_position();
                    self.ability_replies += 1;
                }
                self.apply_player_pose(player_id, *position, *rotation, *floor_level);
            }
            ServerMessage::PlayerRespawned { player } => {
                if self.self_player_id.as_ref() == Some(&player.id) {
                    self.self_player = Some(player.clone());
                    self.relocate_self(player.position, player.rotation, player.floor_level);
                } else {
                    if let Some(p) = self.nearby_players.get_mut(&player.id) {
                        *p = player.clone();
                    }
                }
                self.latest_player_moves.remove(&player.id);
            }
            ServerMessage::RespawnOptions {
                estate,
                family_seat,
                nearby,
                estate_maid,
                family_seat_maid,
                nearby_maid,
            } => {
                self.respawn_options = Some(super::RespawnOptions {
                    estate: *estate,
                    family_seat: *family_seat,
                    nearby: nearby.clone(),
                    estate_maid: *estate_maid,
                    family_seat_maid: *family_seat_maid,
                    nearby_maid: *nearby_maid,
                });
                self.respawn_options_replies += 1;
            }
            ServerMessage::DungeonPropState {
                entrance_id,
                depth,
                prop_id,
                active,
                broken,
                opened,
                offset,
            } => {
                let mut cache = self.world_cache.write().unwrap();
                cache.set_dungeon_prop(
                    entrance_id,
                    *depth,
                    *prop_id,
                    *active && *broken,
                    *active && *opened,
                );
                cache.set_dungeon_cart(
                    entrance_id,
                    *depth,
                    *prop_id,
                    if *active { *offset } else { 0 },
                );
            }
            ServerMessage::DoorState { ref door, is_open } => {
                self.world_cache.write().unwrap().set_door(door, *is_open);
                if *is_open == Some(true) {
                    self.door_opened_seq = self.door_opened_seq.wrapping_add(1);
                }
            }
            ServerMessage::DungeonPropsState {
                ref entrance_id,
                depth,
                ref broken,
                ref opened,
            } => {
                let mut cache = self.world_cache.write().unwrap();
                cache.set_dungeon_broken_props(entrance_id, *depth, broken.clone());
                cache.set_dungeon_opened_props(entrance_id, *depth, opened.clone());
            }
            ServerMessage::DungeonPropOpened {
                ref entrance_id,
                depth,
                prop_id,
            } => {
                self.world_cache.write().unwrap().add_dungeon_opened_prop(
                    entrance_id,
                    *depth,
                    *prop_id,
                );
                self.pending_chest_open = None;
                self.interaction_replies += 1;
            }
            // Our own open landed: the chest owes us nothing until nightfall.
            ServerMessage::DungeonChestOpened {
                ref entrance_id,
                player_id,
                ..
            } if self.self_player_id.as_ref() == Some(player_id) => {
                self.treasure_chests_spent.insert(entrance_id.clone());
                self.pending_chest_open = None;
                self.interaction_replies += 1;
            }
            // A rejection means the interaction we recorded never happened:
            // a pending chest open, or a schedule pose adopted on send
            // (occupied bed) that must revert to standing.
            ServerMessage::InteractionRejected { ref reason } => {
                self.interaction_replies += 1;
                if let Some((entrance_id, depth, kind)) = self.pending_chest_open.take() {
                    match kind {
                        crate::dungeon::ChestKind::Prop(prop_id) => {
                            self.world_cache
                                .write()
                                .unwrap()
                                .remove_dungeon_opened_prop(&entrance_id, depth, prop_id);
                        }
                        // "The chest is empty (it refills at nightfall)" — the
                        // other refusals (boss alive, too far) are ours to fix.
                        crate::dungeon::ChestKind::Treasure if reason.contains("empty") => {
                            self.treasure_chests_spent.insert(entrance_id);
                        }
                        crate::dungeon::ChestKind::Treasure => {}
                    }
                } else if self.held_pose().is_some() {
                    self.set_self_pose(None, None);
                }
            }
            ServerMessage::DungeonPropBroken {
                ref entrance_id,
                depth,
                prop_id,
                ..
            } => {
                self.world_cache.write().unwrap().add_dungeon_broken_prop(
                    entrance_id,
                    *depth,
                    *prop_id,
                );
            }
            ServerMessage::DungeonLift {
                ref entrance_id,
                depth,
                state,
                active,
                ..
            } => {
                if *active {
                    self.world_cache
                        .write()
                        .unwrap()
                        .set_dungeon_lift(entrance_id, *depth, *state);
                }
                return EventUrgency::Noise;
            }
            ServerMessage::DungeonKills { entrance_id, kills } => {
                self.dungeon_kills.insert(entrance_id.clone(), *kills);
                return EventUrgency::Noise;
            }
            ServerMessage::DungeonLiftFloor {
                position,
                floor_level,
            } => {
                let rotation = self.self_player.as_ref().map_or(0.0, |p| p.rotation);
                self.apply_move_progress(*position, rotation, *floor_level);
                return EventUrgency::Noise;
            }
            ServerMessage::DungeonCartPushed {
                ref entrance_id,
                depth,
                prop_id,
                offset,
                ..
            } => {
                self.world_cache.write().unwrap().set_dungeon_cart(
                    entrance_id,
                    *depth,
                    *prop_id,
                    *offset,
                );
            }
            ServerMessage::BuybackUpdated {
                merchant_player_id,
                ref buyback,
            } => {
                self.merchant_buyback
                    .insert(*merchant_player_id, buyback.clone());
            }
            ServerMessage::ShopState {
                merchant_player_id,
                ref merchant_name,
                ref buyback,
                ..
            } => {
                self.merchant_buyback
                    .insert(*merchant_player_id, buyback.clone());
                // The agent never sends OpenShop, so a ShopState is always a
                // trade window pushed at us by an NPC's OpenTrade — the offer
                // toast a web player would see. A re-send from the same
                // merchant (a deal changed mid-trade) is not a new offer, but
                // one arriving after the last offer lapsed is.
                let repeat = self
                    .pushed_trade
                    .as_ref()
                    .is_some_and(|t| t.merchant_id == *merchant_player_id && t.is_live());
                self.pushed_trade = Some(PushedTrade {
                    merchant_id: *merchant_player_id,
                    merchant_name: merchant_name.clone(),
                    expires_at: std::time::Instant::now() + TRADE_OFFER_TTL,
                });
                if !repeat {
                    self.push_agent_event(format!(
                        "[TradeOffer] {merchant_name} opened their trade window on you — buy or \
                         sell with them, or wave it off with decline_trade."
                    ));
                }
            }
            ServerMessage::GameState {
                players,
                monsters,
                ground_items,
                campfires,
                stalls,
                tip_hats,
                meals,
            } => {
                self.nearby_players = players.iter().map(|p| (p.id, p.clone())).collect();
                self.nearby_monsters = monsters.clone();
                self.clear_combat_tracking();
                self.recent_monsters.clear();
                self.ground_items.clear();
                self.open_bundle = None;
                for item in ground_items {
                    self.remember_ground_item(item.clone());
                }
                self.campfires.clear();
                for campfire in campfires {
                    self.campfires.insert(campfire.id, campfire.clone());
                }
                self.stalls.clear();
                self.open_stall = None;
                self.open_notice_board = None;
                self.open_mailbox = None;
                for stall in stalls {
                    self.stalls.insert(stall.id, stall.clone());
                }
                self.tip_hats.clear();
                for hat in tip_hats {
                    self.tip_hats.insert(hat.id, hat.clone());
                }
                self.meals.clear();
                for meal in meals {
                    self.meals.insert(meal.id, meal.clone());
                }
                // Update self_player from game state
                if let Some(self_id) = self.self_player_id {
                    if let Some(p) = self.nearby_players.get(&self_id).cloned() {
                        self.self_player = Some(p);
                    }
                }
            }
            ServerMessage::PlayerHealthUpdate {
                player_id,
                health,
                max_health,
            } => {
                if self.self_player_id.as_ref() == Some(player_id) {
                    self.health_replies += 1;
                    let dropped = self
                        .self_player
                        .as_ref()
                        .is_some_and(|p| *health < p.health);
                    if let Some(p) = self.self_player.as_mut() {
                        (p.health, p.max_health) = (*health, *max_health);
                    }
                    if dropped {
                        self.combat_notify.notify_one();
                    }
                }
                if let Some(p) = self.nearby_players.get_mut(player_id) {
                    (p.health, p.max_health) = (*health, *max_health);
                }
            }
            // Monster damage arrives only through these three, so without them
            // `self_player.health` never drops and everything gated on it
            // (auto-respawn, own-monster targeting) reads a live body.
            ServerMessage::MonsterAttackedPlayer {
                monster_id,
                player_id,
                current_health,
                ..
            } => {
                self.set_player_health(player_id, *current_health);
                self.record_combat(monster_id, player_id, true);
                if self.self_player_id == Some(*player_id) {
                    self.combat_notify.notify_one();
                }
            }
            ServerMessage::MonsterSkillStarted {
                monster_id,
                skill,
                rotation,
                range,
                spots,
                spot_radius,
                ..
            } => {
                if let Some(monster) = self.nearby_monsters.get(monster_id) {
                    let strike_ms = onlinerpg_shared::monster_ai::skill_by_id(*skill).strike_ms;
                    self.next_skill_cast_id = self.next_skill_cast_id.wrapping_add(1);
                    let cast = ActiveMonsterSkill {
                        cast_id: self.next_skill_cast_id,
                        monster_id: monster_id.clone(),
                        monster_type: monster.monster_type.clone(),
                        skill: *skill,
                        origin: monster.position,
                        floor_level: monster.floor_level,
                        rotation: *rotation,
                        range: *range,
                        spots: spots.clone(),
                        spot_radius: *spot_radius,
                        strike_at: tokio::time::Instant::now()
                            + Duration::from_secs_f32(strike_ms / 1000.0),
                    };
                    self.active_monster_skills.insert(monster_id.clone(), cast);
                    self.combat_notify.notify_one();
                }
            }
            ServerMessage::MonsterSkillStruck {
                monster_id,
                skill,
                victims,
                burn,
            } => {
                let wake = !*burn && self.clear_active_monster_skill(monster_id, *skill);
                for v in victims {
                    self.set_player_health(&v.player_id, v.current_health);
                }
                if self.record_combat_victims(monster_id, victims.iter().map(|v| &v.player_id))
                    || wake
                {
                    self.combat_notify.notify_one();
                }
            }
            ServerMessage::MonsterSkillReflected {
                monster_id, skill, ..
            } => {
                if self.clear_active_monster_skill(monster_id, *skill) {
                    self.combat_notify.notify_one();
                }
            }
            ServerMessage::PlayerAttacked {
                player_id,
                monster_id,
                dagger_strike,
                ..
            } => {
                self.record_combat(monster_id, player_id, false);
                if self.self_player_id == Some(*player_id) {
                    self.last_player_attack_at = Some(tokio::time::Instant::now());
                    if *dagger_strike != Some(1) {
                        if let Some(count) = self.attack_hit_counts.get_mut(monster_id) {
                            *count = count.saturating_add(1);
                        } else {
                            self.attack_hit_counts.insert(monster_id.clone(), 1);
                        }
                        if self
                            .watch_attack_hits
                            .load(std::sync::atomic::Ordering::Relaxed)
                            > 0
                        {
                            self.combat_notify.notify_one();
                        }
                    }
                    self.last_attack_rejected = None;
                    if self
                        .out_of_range_retries
                        .as_ref()
                        .is_some_and(|(id, _)| id == monster_id)
                    {
                        self.out_of_range_retries = None;
                    }
                }
            }
            ServerMessage::PlayerDead { player_id } => {
                self.set_player_health(player_id, 0);
                self.monster_chasing.retain(|_, pid| pid != player_id);
                if self.self_player_id == Some(*player_id) {
                    self.active_auto_attack = None;
                    self.combat_notify.notify_one();
                }
            }
            // Only ever sent direct to the player who earned (or lost) the XP,
            // so this never describes anyone in `nearby_players`.
            ServerMessage::XpGained {
                player_id,
                new_level,
                max_hp,
                current_hp,
                ..
            } if self.self_player_id.as_ref() == Some(player_id) => {
                if let Some(ref mut p) = self.self_player {
                    p.level = *new_level;
                    p.health = *current_hp;
                    p.max_health = *max_hp;
                }
            }
            ServerMessage::PlayerJoined { player } | ServerMessage::PlayerAppeared { player } => {
                if self.self_player_id == Some(player.id) {
                    self.self_player = Some(player.clone());
                } else {
                    self.observe_player_position(
                        player.id,
                        player.position,
                        player.floor_level,
                        false,
                    );
                    self.nearby_players.insert(player.id, player.clone());
                }
            }
            ServerMessage::SystemMessage { .. } => {
                self.system_message_replies += 1;
            }
            ServerMessage::PlayerMountChanged { player_id, mount } => {
                if let Some(p) = self.nearby_players.get_mut(player_id) {
                    p.mount = *mount;
                }
                if let Some(me) = self.self_player.as_mut().filter(|me| me.id == *player_id) {
                    me.mount = *mount;
                    self.mount_replies += 1;
                }
            }
            ServerMessage::PlayerPetChanged { player_id, pet } => {
                if let Some(p) = self.nearby_players.get_mut(player_id) {
                    p.pet = pet.clone();
                }
                if let Some(me) = self.self_player.as_mut().filter(|me| me.id == *player_id) {
                    me.pet = pet.clone();
                }
            }
            ServerMessage::PlayerPetrifiedToggled {
                player_id,
                petrified,
            } => {
                if let Some(p) = self.nearby_players.get_mut(player_id) {
                    p.petrified = *petrified;
                }
                if let Some(me) = self.self_player.as_mut().filter(|me| me.id == *player_id) {
                    me.petrified = *petrified;
                    if *petrified {
                        self.combat_notify.notify_one();
                    }
                }
            }
            ServerMessage::PlayerTitleChanged { player_id, title } => {
                if let Some(p) = self.nearby_players.get_mut(player_id) {
                    p.title = title.clone();
                }
                if let Some(me) = self.self_player.as_mut().filter(|me| me.id == *player_id) {
                    me.title = title.clone();
                }
            }
            ServerMessage::PlayerAppearanceChanged {
                player_id,
                appearance,
            } => {
                if let Some(p) = self.nearby_players.get_mut(player_id) {
                    p.appearance = *appearance;
                    if p.object_type.as_deref() == Some(SIT_OBJECT_TYPE) {
                        self.restyled.insert(*player_id);
                    }
                }
                if let Some(me) = self.self_player.as_mut().filter(|me| me.id == *player_id) {
                    me.appearance = *appearance;
                }
            }
            ServerMessage::AppearanceChangeResult { price, error } => {
                self.appearance_replies += 1;
                if let Some(err) = error {
                    self.push_agent_event(format!(
                        "[SalonFailed] {}",
                        crate::salon_info::salon_error_text(*err)
                    ));
                } else {
                    let mut out = format!(
                        "[Salon] Restyled for {}",
                        crate::shop_info::format_price(*price)
                    );
                    if let Some(me) = self.self_player.as_ref() {
                        out.push_str(" (");
                        crate::salon_info::write_appearance(
                            &mut out,
                            &me.appearance.for_character(&me.class, me.gender),
                        );
                        out.push(')');
                    }
                    out.push('.');
                    self.push_agent_event(out);
                }
            }
            ServerMessage::PlayerFamilyChanged { player_id, family } => {
                if let Some(p) = self.nearby_players.get_mut(player_id) {
                    p.family = family.clone();
                }
                if let Some(me) = self.self_player.as_mut().filter(|me| me.id == *player_id) {
                    me.family = family.clone();
                }
            }
            ServerMessage::Bookmarks { bookmarks } => {
                self.bookmarks = bookmarks.clone();
                self.bookmarks_synced = true;
                self.bookmark_replies += 1;
            }
            ServerMessage::BookmarkRefused { .. } => {
                self.bookmark_replies += 1;
            }
            ServerMessage::BlessResult { .. } => {
                self.bless_replies += 1;
            }
            ServerMessage::FurniturePurchaseResult { .. }
            | ServerMessage::EstateChestEditResult { .. } => {
                self.furniture_replies += 1;
            }
            ServerMessage::PlayerTitles { titles, active } => {
                self.self_titles = titles.clone();
                if let Some(me) = self.self_player.as_mut() {
                    me.title = active.clone();
                }
            }
            ServerMessage::PlayerLeft { player_id }
            | ServerMessage::PlayerDisappeared { player_id } => {
                self.forget_table_speaker(*player_id);
                self.nearby_players.remove(player_id);
                self.seen_nearby_players.remove(player_id);
                self.monster_chasing.retain(|_, pid| pid != player_id);
                // Out of earshot: the tune is gone, and [PlayerLeft] already
                // says why — no second line about it.
                self.music_performers.remove(player_id);
            }
            ServerMessage::PlayerMusicStarted {
                player_id, track, ..
            } => {
                self.music_performers.insert(*player_id, track.clone());
                if self.self_player_id.as_ref() == Some(player_id) {
                    if self.song_request_sent_at.is_some()
                        && self
                            .song_requests
                            .front()
                            .is_some_and(|(_, song)| song == track)
                    {
                        self.song_requests.pop_front();
                        self.song_request_sent_at = None;
                    }
                    self.bad_song_title_refused = false;
                    self.tips_noticed = 0;
                    push_capped(&mut self.recent_songs, track.clone(), MAX_RECENT_SONGS);
                    self.self_songs_started += 1;
                    self.self_performance = self.self_player.as_ref().map(|me| SelfPerformance {
                        ends_at: std::time::Instant::now() + crate::bgm_defs::duration(track),
                        from: me.position,
                    });
                }
            }
            ServerMessage::TradeDeclined { player_id, .. } => {
                // Prune on insert so the map cannot grow one dead entry per
                // decliner over a long session.
                let now = std::time::Instant::now();
                self.trade_declined_until.retain(|_, until| now < *until);
                self.trade_declined_until
                    .insert(*player_id, now + TRADE_DECLINE_COOLDOWN);
            }
            ServerMessage::SickBedGuest {
                player_id,
                name,
                bed_id,
                estate_id,
            } => {
                let queue = if estate_id.is_some() {
                    &mut self.estate_cot_guests
                } else {
                    &mut self.sickbed_guests
                };
                queue.retain(|g| g.bed_id != *bed_id && g.player_id != *player_id);
                push_capped(
                    queue,
                    BedGuest {
                        player_id: *player_id,
                        name: name.clone(),
                        bed_id: *bed_id,
                    },
                    MAX_SICKBED_GUESTS,
                );
            }
            ServerMessage::MaidRoster {
                entries,
                intro,
                offers,
                contracts,
                ..
            } => {
                use crate::shop_info::format_price;
                use onlinerpg_shared::maid::{
                    office_fee, MAX_DAYS, OFFICE_FEE_PERCENT, OFFICIAL_MAX_DAYS,
                    OFFICIAL_SHIFT_WAGE, SHIFT_WAGE,
                };
                use std::fmt::Write as _;

                self.maid_replies += 1;
                self.maid_offers = offers.iter().map(|offer| offer.offer_id).collect();
                self.maid_contract = contracts.first().map(|c| c.contract_id);
                self.maid_roster = entries
                    .iter()
                    .map(|e| (e.character_id, e.name.clone()))
                    .collect();
                let office_pay = format_price(OFFICIAL_SHIFT_WAGE);
                let shift_pay = format_price(SHIFT_WAGE);
                let applicant_shift_cost = format_price(SHIFT_WAGE + office_fee(SHIFT_WAGE));
                let office_terms = format!("{office_pay}/shift, max {OFFICIAL_MAX_DAYS}d");
                let applicant_terms = format!(
                    "{shift_pay}/shift (+{OFFICE_FEE_PERCENT}% fee = {applicant_shift_cost}/shift), max {MAX_DAYS}d"
                );
                let mut text = String::from("[Maid] Roster: ");
                for (i, e) in entries.iter().enumerate() {
                    if i > 0 {
                        text.push_str("; ");
                    }
                    let terms = if e.official {
                        office_terms.as_str()
                    } else {
                        applicant_terms.as_str()
                    };
                    let _ = write!(
                        text,
                        "{}{} Lv.{} ({terms}; {} shifts, served {}/{}",
                        e.name,
                        if e.official { " [office]" } else { "" },
                        e.level,
                        e.record.shifts,
                        e.record.served,
                        e.record.guests,
                    );
                    if let Some(shift) = e.hired {
                        let _ = write!(text, ", hired {shift:?}");
                    }
                    text.push(')');
                }
                let _ = write!(
                    text,
                    ". Office maids earn {office_pay}/shift (max {OFFICIAL_MAX_DAYS} days, no fee). Player applicants earn {shift_pay}/shift (max {MAX_DAYS} days, +{OFFICE_FEE_PERCENT}% office fee = {applicant_shift_cost}/shift)."
                );
                text.push_str(match intro {
                    Some(_) => " You are on the roster.",
                    None => " You are not on the roster; join with maid_apply.",
                });
                for offer in offers {
                    let pay = format_price(i64::from(offer.days) * SHIFT_WAGE);
                    let _ = write!(
                        text,
                        " Offer #{}: {} ({}), {:?} shift, {} days (pay {pay}) — take it with maid_accept.",
                        offer.offer_id,
                        offer.estate_name,
                        offer.owner_name,
                        offer.shift,
                        offer.days
                    );
                }
                for contract in contracts {
                    write_maid_contract(&mut text, contract);
                }
                self.push_agent_event(text);
            }
            ServerMessage::MaidContracts { contracts } => {
                self.maid_replies += 1;
                self.maid_contract = contracts.first().map(|c| c.contract_id);
                let text = if contracts.is_empty() {
                    "[Maid] No active maid contracts.".to_string()
                } else {
                    let mut out = "[Maid] Active contracts:".to_string();
                    for contract in contracts {
                        write_maid_contract(&mut out, contract);
                    }
                    out
                };
                self.push_agent_event(text);
            }
            ServerMessage::LandAccountState {
                treasury,
                plots,
                monthly_tax,
                next_tax,
                next_due,
                due_in_seconds,
                missed,
                recovery_cost,
                free_months,
                error,
                ..
            } => {
                self.land_account_replies += 1;
                if let Some(err) = error {
                    self.push_agent_event(format!("[LandAccountFailed] {err}"));
                } else {
                    self.push_agent_event(format_land_account(&LandAccountSummary {
                        treasury: *treasury,
                        plots: *plots,
                        monthly_tax: *monthly_tax,
                        next_tax: *next_tax,
                        next_due,
                        due_in_seconds: *due_in_seconds,
                        missed: *missed,
                        recovery_cost: *recovery_cost,
                        free_months: *free_months,
                    }));
                }
            }
            ServerMessage::MaidDuty { duty } => {
                self.maid_replies += 1;
                self.maid_contract = duty.as_ref().map(|d| d.contract_id).or(self.maid_contract);
                if let Some(duty) = duty {
                    let mut text = if duty.on_shift {
                        format!(
                            "[Maid] On shift at {}: served {} of {} guests.",
                            duty.estate_name, duty.served, duty.guests
                        )
                    } else {
                        format!(
                            "[Maid] Contract at {} ({:?} shift) — waiting for shift to begin.",
                            duty.estate_name, duty.shift
                        )
                    };
                    if !duty.on_estate {
                        text.push_str(&format!(
                            " Go to the estate (or use {} from your bag){}.",
                            onlinerpg_shared::maid::MAID_RETURN_SCROLL,
                            if duty.on_shift && !duty.clocked_in {
                                " to clock in"
                            } else {
                                ""
                            }
                        ));
                    }
                    match duty.uniform {
                        onlinerpg_shared::maid::MaidUniformState::NeedDraw => {
                            text.push_str(
                                " Borrow and wear the uniform at the wardrobe (uniform).",
                            );
                        }
                        onlinerpg_shared::maid::MaidUniformState::NeedWear => {
                            text.push_str(" Equip all borrowed uniform pieces.");
                        }
                        onlinerpg_shared::maid::MaidUniformState::NeedReturn => {
                            text.push_str(
                                " Shift ended: return the borrowed uniform at the wardrobe (uniform) to settle your wage.",
                            );
                        }
                        onlinerpg_shared::maid::MaidUniformState::None
                        | onlinerpg_shared::maid::MaidUniformState::Worn => {}
                    }
                    for guest in &duty.waiting {
                        text.push_str(&format!(
                            " {} is on an aid cot: take_soup at the pot, then serve_soup within {} s.",
                            guest.name, guest.secs_left
                        ));
                    }
                    self.push_agent_event(text);
                }
            }
            ServerMessage::UniformWardrobeState { state, error } => {
                self.maid_replies += 1;
                if let Some(err) = error {
                    self.push_agent_event(format!("[Maid] {err}"));
                } else if let Some(view) = state {
                    self.push_agent_event(format!(
                        "[Maid] Wardrobe [furniture_id {}] at {}: {} available, {} borrowed, returnable={}.",
                        view.wardrobe_id,
                        view.estate_name,
                        view.available.len(),
                        view.borrowed.len(),
                        view.returnable
                    ));
                }
            }
            ServerMessage::MaidPosting { posting } => {
                self.maid_replies += 1;
                let old_contract = self.maid_posting.as_ref().map(|post| post.contract_id);
                if old_contract != posting.as_ref().map(|post| post.contract_id) {
                    if old_contract.is_some() {
                        self.estate_cot_guests.clear();
                    }
                    if let Some(post) = posting {
                        let spot_note = if post.pot.is_some() {
                            "your post is beside its soup pot. When someone wakes on one of its \
                             aid cots you bring them soup yourself — no move action needed."
                        } else {
                            "there is no soup pot placed yet, so you wait by the aid cots and \
                             cannot cook soup until the owner places one from ORKEA."
                        };
                        self.push_agent_event(format!(
                            "[Maid] You are hired to work at {}, a player's estate, on the {} \
                             shift. The office brought you there; {spot_note}",
                            post.estate_name,
                            match post.shift {
                                onlinerpg_shared::maid::MaidShift::Day => "day",
                                onlinerpg_shared::maid::MaidShift::Night => "night",
                            }
                        ));
                    } else {
                        self.push_agent_event(
                            "[Maid] Your contract on the estate is over; you are back at the \
                             hiring office."
                                .to_string(),
                        );
                    }
                }
                self.maid_posting = posting.clone();
            }
            ServerMessage::MercenaryRoster {
                entries,
                offers,
                contracts,
                ..
            } => {
                self.maid_replies += 1;
                self.mercenary_offers = offers.iter().map(|o| o.offer_id).collect();
                self.mercenary_roster = entries
                    .iter()
                    .map(|e| (e.character_id, e.name.clone()))
                    .collect();
                if let Some(c) = contracts.first() {
                    self.mercenary_contract = Some(c.contract_id);
                }
                let listed = entries
                    .iter()
                    .map(|e| {
                        let status = if e.hired {
                            "hired"
                        } else if e.online {
                            "online"
                        } else {
                            "offline"
                        };
                        format!(
                            "{}{} {:?} Lv.{} Guard {} {}c ({status})",
                            e.name,
                            if e.official { " [office]" } else { "" },
                            e.class,
                            e.level,
                            e.guard,
                            e.hourly_rate
                        )
                    })
                    .collect::<Vec<_>>()
                    .join("; ");
                self.push_agent_event(format!(
                    "[Mercenary] Roster: {listed}. Offers: {}, active contracts: {}.",
                    offers.len(),
                    contracts.len()
                ));
            }
            ServerMessage::MercenaryOfferReceived { offer } => {
                if !self.mercenary_offers.contains(&offer.offer_id) {
                    self.mercenary_offers.push(offer.offer_id);
                }
                self.push_agent_event(format!(
                    "[Mercenary] Offer #{}: {} (Lv.{}) wants to hire you for {} copper ({}s left). Accept with mercenary_accept.",
                    offer.offer_id,
                    offer.employer_name,
                    offer.employer_level,
                    offer.hourly_rate,
                    offer.expires_in_secs
                ));
            }
            ServerMessage::MercenaryDuty { duty } => {
                self.maid_replies += 1;
                self.mercenary_contract = duty.as_ref().map(|d| d.contract_id);
            }
            ServerMessage::MercenaryPosting { posting } => {
                self.maid_replies += 1;
                if self.mercenary_posting != *posting {
                    if let Some(post) = posting {
                        self.push_agent_event(format!(
                            "[Mercenary] Hired by {} (stance: {}). Your driver follows and fights alongside them automatically.",
                            post.employer_name,
                            post.stance.as_str()
                        ));
                    } else {
                        self.cancel_follow();
                        self.push_agent_event(
                            "[Mercenary] Your escort contract has ended; returning to the hiring office."
                                .to_string(),
                        );
                    }
                }
                self.mercenary_posting = posting.clone();
            }
            ServerMessage::PlayerInteractionChanged {
                player_id,
                object_type,
                object_id,
                position,
                rotation,
                floor_level,
            } => {
                self.apply_player_pose(player_id, *position, *rotation, *floor_level);
                if self.self_player_id.as_ref() == Some(player_id) {
                    self.apply_move_progress(*position, *rotation, *floor_level);
                    self.set_self_pose(object_type.clone(), *object_id);
                    self.self_pose_echoes += 1;
                } else if let Some(p) = self.nearby_players.get_mut(player_id) {
                    // Emotes ride this field too, so only the exact chair
                    // type counts as taking a seat — and only on the
                    // transition, so a re-broadcast can't re-summon the maid.
                    let was_seated = p.object_type.as_deref() == Some(SIT_OBJECT_TYPE);
                    let left_seat =
                        was_seated && (p.object_id != *object_id || p.object_type != *object_type);
                    p.object_type = object_type.clone();
                    p.object_id = *object_id;
                    if left_seat {
                        self.forget_table_speaker(*player_id);
                    }
                    if was_seated && object_type.as_deref() != Some(SIT_OBJECT_TYPE) {
                        let restyled = self.restyled.remove(player_id);
                        push_capped(
                            &mut self.recent_risings,
                            (*player_id, restyled),
                            MAX_RECENT_SEATINGS,
                        );
                    }
                    if !was_seated && object_type.as_deref() == Some(SIT_OBJECT_TYPE) {
                        push_capped(&mut self.recent_seatings, *player_id, MAX_RECENT_SEATINGS);
                    }
                }
                if object_type.as_deref() != Some(MUSIC_EMOTE) {
                    self.finish_music(player_id);
                }
            }
            ServerMessage::MonsterSpawned { monster } => {
                // Respawns get new IDs. A late snapshot must not revive a removed corpse.
                if monster.is_dead() {
                    self.record_monster_death(&monster.id);
                } else if self.dead_monster_ids.contains_key(&monster.id) {
                    return EventUrgency::Noise;
                } else {
                    self.recent_monsters.remove(&monster.id);
                    self.monster_chasing.remove(&monster.id);
                }
                self.nearby_monsters
                    .insert(monster.id.clone(), monster.clone());
            }
            ServerMessage::MonsterDormant {
                monster_id,
                dormant,
            } => {
                if *dormant {
                    self.monster_chasing.remove(monster_id);
                }
                if let Some(monster) = self.nearby_monsters.get_mut(monster_id) {
                    monster.dormant = *dormant;
                }
            }
            ServerMessage::MonsterDead { monster_id, .. } => {
                self.record_monster_death(monster_id);
                if let Some(monster) = self.nearby_monsters.get_mut(monster_id) {
                    monster.health = 0;
                    monster.state = MonsterState::Dead;
                }
            }
            ServerMessage::MonsterRemoved { monster_id } => {
                if self
                    .watch_attack_hits
                    .load(std::sync::atomic::Ordering::Relaxed)
                    == 0
                {
                    self.attack_hit_counts.remove(monster_id);
                }
                let had_skill = self.active_monster_skills.remove(monster_id).is_some();
                if let Some((id, monster)) = self.forget_monster(monster_id) {
                    self.remember_recent_monster(id, monster);
                }
                if had_skill
                    || self
                        .active_auto_attack
                        .as_ref()
                        .is_none_or(|a| a.monster_id == *monster_id)
                {
                    self.combat_notify.notify_one();
                }
            }
            ServerMessage::PlayerAttackRejected { monster_id, reason } => {
                self.last_attack_rejected = Some((monster_id.clone(), *reason));
                if matches!(reason, onlinerpg_shared::AttackRejectReason::InvalidTarget) {
                    self.recent_monsters.remove(monster_id);
                    self.forget_monster(monster_id);
                    self.combat_notify.notify_one();
                }
            }
            ServerMessage::PlayerAttackStopped {
                monster_id,
                request_id,
            } => {
                if self
                    .active_auto_attack
                    .as_ref()
                    .is_some_and(|a| a.request_id == *request_id && a.monster_id == *monster_id)
                {
                    let reason = self
                        .last_attack_rejected
                        .take_if(|(id, _)| id == monster_id)
                        .map(|(_, reason)| reason);
                    self.active_auto_attack = None;
                    self.last_auto_attack_stop = Some(AutoAttackStop {
                        monster_id: monster_id.clone(),
                        reason,
                    });
                    self.combat_notify.notify_one();
                }
            }

            ServerMessage::BundleContents {
                bundle_id,
                version,
                items,
                removed,
            } => {
                if let Some(removed) = removed {
                    if let Some(b) = self.open_bundle.as_mut().filter(|b| b.id == *bundle_id) {
                        if b.version + 1 == *version {
                            b.items.retain(|i| !removed.contains(&i.instance_id));
                            for row in items {
                                if let Some(existing) = b
                                    .items
                                    .iter_mut()
                                    .find(|i| i.instance_id == row.instance_id)
                                {
                                    *existing = row.clone();
                                } else {
                                    b.items.push(row.clone());
                                }
                            }
                            b.version = *version;
                        } else if b.version < *version {
                            self.open_bundle = None;
                            self.push_agent_event(format!(
                                "[Bundle] Reopen {bundle_id} for the latest contents."
                            ));
                        }
                    }
                } else {
                    self.bundle_replies += 1;
                    self.open_bundle = Some(super::OpenBundle {
                        id: *bundle_id,
                        version: *version,
                        items: items.clone(),
                    });
                    self.push_agent_event(format!("[Bundle] {bundle_id} version {version}, {} piles. Check the contents before taking.",items.len()));
                }
            }
            ServerMessage::BundleClosed { bundle_id } => {
                if self
                    .open_bundle
                    .as_ref()
                    .is_some_and(|b| b.id == *bundle_id)
                {
                    self.open_bundle = None;
                }
                self.bundle_replies += 1;
                self.push_agent_event(format!(
                    "[BundleClosed] {bundle_id} is out of reach or gone."
                ));
            }
            ServerMessage::BundleTaken {
                bundle_id,
                items,
                partial,
            } => {
                self.bundle_replies += 1;
                let what = items
                    .iter()
                    .map(|i| format!("{} x{}", i.instance_id, i.qty))
                    .collect::<Vec<_>>()
                    .join(", ");
                let left = if *partial {
                    " Some items did not fit."
                } else {
                    ""
                };
                self.push_agent_event(format!(
                    "[BundleTaken] {bundle_id} slot IDs [{what}].{left}"
                ));
            }
            ServerMessage::GroundItemSpawned { item } => {
                if self.self_fishing && item.dropped_by == self.self_player_id {
                    self.slipped_award = Some(item.item_def_id.clone());
                }
                self.note_tip(item);
                self.remember_ground_item(item.clone());
            }
            // Not a fresh drop, just an item coming into view — never a tip.
            ServerMessage::GroundItemAppeared { item } => {
                self.remember_ground_item(item.clone());
            }
            ServerMessage::GroundItemRemoved {
                instance_id,
                picked_up_by,
                ..
            } => {
                if self
                    .open_bundle
                    .as_ref()
                    .is_some_and(|b| b.id == *instance_id)
                {
                    self.open_bundle = None;
                }
                let removed = self.ground_items.remove(instance_id);
                self.pending_tips.retain(|(id, _)| id != instance_id);
                self.record_self_pickup(
                    *picked_up_by,
                    *instance_id,
                    removed.as_ref().map_or(1, |item| item.quantity),
                    0,
                );
                if let Some(item) = removed.filter(|item| item.dropped_by.is_some()) {
                    if let Some(picker) = picked_up_by.filter(|id| self.self_player_id != Some(*id))
                    {
                        self.note_pickup(&item, &picker);
                    }
                }
            }
            ServerMessage::GroundItemQuantityChanged {
                instance_id,
                quantity,
                picked_up_by,
                ..
            } => {
                let taken = if let Some(item) = self.ground_items.get_mut(instance_id) {
                    let taken = item.quantity.saturating_sub(*quantity);
                    item.quantity = *quantity;
                    taken
                } else {
                    0
                };
                self.record_self_pickup(*picked_up_by, *instance_id, taken, *quantity);
            }
            ServerMessage::GroundItemClaimEnded { instance_id } => {
                if let Some(item) = self.ground_items.get_mut(instance_id) {
                    item.claimed_by = None;
                }
            }
            ServerMessage::CharacterCreated { ref character } => {
                self.characters.push(character.clone());
            }
            ServerMessage::GoldUpdate { gold } => {
                self.self_gold = Some(*gold);
                self.gold_replies += 1;
            }
            ServerMessage::TradeError { .. } => {
                self.trade_error_replies += 1;
            }
            ServerMessage::ManaUpdate { mana, max_mana } => {
                self.self_mana = Some((*mana, *max_mana));
            }
            ServerMessage::TempHealthUpdate { amount } => {
                self.self_temp_health = *amount;
            }
            ServerMessage::EffectiveStatsUpdated { str, .. } => {
                self.self_str = u8::try_from(*str).ok();
            }
            ServerMessage::HungerUpdate {
                satiation,
                state,
                carry_mult,
                ..
            } => {
                use onlinerpg_shared::hunger::SPRINT_WARN_SATIATION;
                let prev = self.self_hunger;
                self.self_hunger = Some((*satiation, *state));
                self.self_carry_mult = *carry_mult;
                if let Some((prev_sat, prev_state)) = prev {
                    let band_changed = prev_state != *state;
                    let crossed_warn =
                        prev_sat > SPRINT_WARN_SATIATION && *satiation <= SPRINT_WARN_SATIATION;
                    let gained = *satiation > prev_sat;
                    if !band_changed && !crossed_warn && !gained {
                        quiet_hunger_tick = true;
                    }
                }
            }
            ServerMessage::DebuffUpdate { ref debuffs } => {
                self.self_debuffs = debuffs.iter().map(|d| d.id.clone()).collect();
            }
            ServerMessage::CampfireSpawned { ref campfire }
            | ServerMessage::CampfireAppeared { ref campfire } => {
                self.campfires.insert(campfire.id, campfire.clone());
            }
            ServerMessage::CampfireRemoved { campfire_id } => {
                self.campfires.remove(campfire_id);
            }
            ServerMessage::StallPlaced { ref stall } => {
                if self.self_player_id == Some(stall.owner) {
                    self.stall_replies += 1;
                }
                self.stalls.insert(stall.id, stall.clone());
            }
            ServerMessage::StallAppeared { ref stall } => {
                self.stalls.insert(stall.id, stall.clone());
            }
            ServerMessage::StallRemoved { stall_id } => {
                if self
                    .stalls
                    .remove(stall_id)
                    .is_some_and(|s| self.self_player_id == Some(s.owner))
                {
                    self.stall_replies += 1;
                }
                if self
                    .open_stall
                    .as_ref()
                    .is_some_and(|panel| panel.stall_id == *stall_id)
                {
                    self.open_stall = None;
                }
            }
            ServerMessage::StallSignChanged { stall_id, sign } => {
                self.stall_replies += 1;
                if let Some(stall) = self.stalls.get_mut(stall_id) {
                    stall.sign.clone_from(sign);
                }
            }
            ServerMessage::NoticeBoard { board, posts } => {
                self.board_replies += 1;
                self.on_notice_board(*board, posts);
            }
            ServerMessage::NoticePostView {
                board,
                post,
                comments,
            } => {
                self.board_replies += 1;
                self.on_notice_post(*board, post, comments);
            }
            ServerMessage::NoticeBoardRefused { reason } => {
                self.board_replies += 1;
                self.push_agent_event(format!(
                    "[BoardFailed] {}.",
                    super::notice_board_refusal_text(*reason)
                ));
            }
            ServerMessage::NoticeBoardPapers { board, papers } => {
                if let NoticeBoardRef::Village { object_id } = board {
                    if papers.iter().any(|p| p.expired) {
                        self.boards_with_expired_notices.insert(*object_id);
                    } else {
                        self.boards_with_expired_notices.remove(object_id);
                    }
                }
                self.on_board_papers(*board, papers);
                return EventUrgency::Noise;
            }
            ServerMessage::Mailbox { mailbox, letters } => {
                self.mail_replies += 1;
                self.on_mailbox(*mailbox, letters);
            }
            ServerMessage::MailLetter { mailbox, letter } => {
                self.mail_replies += 1;
                self.on_mail_letter(*mailbox, letter);
            }
            ServerMessage::MailSent { recipient } => {
                self.mail_replies += 1;
                self.push_agent_event(format!("[Mail] Your letter to {recipient} was sent."));
            }
            ServerMessage::MailRefused { reason } => {
                self.mail_replies += 1;
                self.push_agent_event(format!(
                    "[MailFailed] {}.",
                    super::mail_refusal_text(*reason)
                ));
            }
            ServerMessage::MailNotice { unread } => {
                self.facilities.mailbox = None;
                self.push_ambient_event(format!(
                    "[Mail] {unread} unread letters wait for you; open_mailbox at any mailbox to read them."
                ));
            }
            ServerMessage::PawnshopState { .. }
            | ServerMessage::PawnshopPage { .. }
            | ServerMessage::PawnshopDone { .. }
            | ServerMessage::PawnshopCollected { .. }
            | ServerMessage::PawnshopRefused { .. }
            | ServerMessage::PawnshopNotice { .. } => self.on_pawnshop(&msg),
            ServerMessage::NoticesTakenDown { object_id, count } => {
                self.board_replies += 1;
                self.on_notices_taken_down(*object_id, *count);
            }
            ServerMessage::NoticePostRemoved { board, post_id } => {
                self.board_replies += 1;
                self.on_notice_post_removed(*board, *post_id);
            }
            ServerMessage::StallState {
                stall_id,
                owner_name,
                listings,
                owned,
                buy_orders,
                ..
            } => {
                self.stall_replies += 1;
                self.open_stall = Some(super::stall::StallPanel {
                    stall_id: *stall_id,
                    owner_name: owner_name.clone(),
                    owned: *owned,
                    listings: listings.clone(),
                    buy_orders: buy_orders.clone(),
                });
                self.push_agent_event(format!(
                    "[Stall] Updated offers at {}'s stall [id {}].",
                    owner_name, stall_id
                ));
            }
            ServerMessage::PatrolScouted { target } => {
                self.patrol_target = *target;
                self.patrol_scouts += 1;
            }
            ServerMessage::PatrolRollCalled {
                missing,
                rejoined,
                late,
            } => {
                self.patrol_roll_calls += 1;
                self.patrol_missing = missing.clone();
                self.patrol_rejoined = rejoined.clone();
                self.patrol_late = late.clone();
            }
            ServerMessage::WatchOffered { sergeant, .. } => {
                self.social_replies += 1;
                self.watch_offered = Some(sergeant.clone());
            }
            ServerMessage::WatchVerdict { .. } => {
                self.social_replies += 1;
            }
            ServerMessage::PatrolShovelled { cleared } => {
                self.patrol_shovels += 1;
                self.patrol_shovelled = *cleared;
                if *cleared {
                    if self.patrol_snow_bouts.is_multiple_of(SNOW_GRUMBLE_EVERY) {
                        self.push_ambient_event(
                            "[Patrol] Snow lies on the road and it falls to you to shovel it \
                             clear as you walk your round. It is cold, dull, back-breaking \
                             work. Grumble about it aloud, briefly and in your own voice."
                                .to_string(),
                        );
                    }
                    self.patrol_snow_bouts += 1;
                }
            }
            ServerMessage::PatrolSweepResult { seized } => {
                for seizure in seized {
                    let fate = if seizure.forfeited {
                        "A repeat offence: they are forfeit."
                    } else {
                        "A first offence: Captain Karl holds them at his post in Aldermark, \
                         and the owner may buy them back from him at half price."
                    };
                    if seizure.fences > 0 {
                        self.push_ambient_event(format!(
                            "[Patrol] You and your partner pulled {} of {}'s fences off the \
                             public road. {fate} The owner has been sent a letter. Say so aloud \
                             if anyone is near.",
                            seizure.fences, seizure.owner
                        ));
                    }
                    if seizure.furniture > 0 || seizure.houses > 0 {
                        self.push_ambient_event(format!(
                            "[Patrol] You and your partner cleared {} pieces of furniture and \
                             pulled down {} houses that {} had built on the public road. {fate} \
                             The owner has been sent a letter. Say so aloud if anyone is near.",
                            seizure.furniture, seizure.houses, seizure.owner
                        ));
                    }
                }
            }
            ServerMessage::PatrolBrokeOut { seized, recalled } => {
                self.patrol_breakouts += 1;
                self.patrol_broke_out = *recalled || !seized.is_empty();
                for seizure in seized {
                    self.push_ambient_event(format!(
                        "[Patrol] {} penned you in on duty. You pulled down {} fences and \
                         cleared {} pieces of furniture; they are forfeit and the owner has \
                         been sent a letter. Say so aloud if anyone is near.",
                        seizure.owner, seizure.fences, seizure.furniture
                    ));
                }
                if *recalled {
                    self.push_ambient_event(
                        "[Patrol] You could not get free and were brought back to Aldermark \
                         to resume your duty."
                            .to_string(),
                    );
                }
            }
            ServerMessage::FenceVisibility { added, removed } => {
                if let Some(id) = self.self_player_id {
                    self.world_cache
                        .write()
                        .unwrap()
                        .update_fences(id, added, removed);
                }
            }
            ServerMessage::EstateChestVisibility { added, removed } => {
                if let Some(id) = self.self_player_id {
                    self.world_cache
                        .write()
                        .unwrap()
                        .update_estate_chests(id, added, removed);
                }
            }
            ServerMessage::TradeBusy { busy } => {
                self.trade_busy = *busy;
            }
            ServerMessage::FamilyState { family } => self.on_family_state(family),
            ServerMessage::FamilyInviteReceived {
                inviter_id,
                inviter_name,
                family_name,
            } => self.on_family_invite(*inviter_id, inviter_name, family_name),
            ServerMessage::FamilyMergeProposal { proposal } => self.on_family_merge(proposal),
            ServerMessage::EstateChestState { state, error } => {
                self.on_estate_chest_state(state, error);
            }
            ServerMessage::PartyInviteReceived {
                inviter_id,
                ref inviter_name,
            } => {
                self.prune_expired_party_invites();
                let queue = &mut self.pending_party_invites;
                if queue.len() < MAX_PENDING_PARTY_INVITES
                    && !queue.iter().any(|i| i.inviter_id == *inviter_id)
                {
                    queue.push(PendingPartyInvite {
                        inviter_id: *inviter_id,
                        inviter_name: inviter_name.clone(),
                        expires_at: std::time::Instant::now() + PARTY_INVITE_TTL,
                    });
                }
            }
            ServerMessage::PartySummonReceived {
                caster_id,
                ref caster_name,
            } => {
                self.prune_expired_party_summons();
                // Replace any same-caster entry (always stale: the ack-only
                // cast never re-sends for a live one). No cap — distinct
                // casters bound the queue at the party size.
                let queue = &mut self.pending_party_summons;
                queue.retain(|s| s.caster_id != *caster_id);
                queue.push(PendingPartySummon {
                    caster_id: *caster_id,
                    caster_name: caster_name.clone(),
                    expires_at: std::time::Instant::now() + PARTY_SUMMON_TTL,
                });
            }
            ServerMessage::FriendRequestReceived {
                requester_id,
                ref requester_name,
            } => {
                self.prune_expired_friend_requests();
                let queue = &mut self.pending_friend_requests;
                if queue.len() < MAX_PENDING_FRIEND_REQUESTS
                    && !queue.iter().any(|r| r.requester_id == *requester_id)
                {
                    queue.push(PendingFriendRequest {
                        requester_id: *requester_id,
                        requester_name: requester_name.clone(),
                        expires_at: std::time::Instant::now()
                            + onlinerpg_shared::messages::FRIEND_REQUEST_TTL,
                    });
                }
            }
            ServerMessage::FriendList { ref friends } => {
                // Answering a request settles it; the roster names the verdict.
                self.pending_friend_requests
                    .retain(|r| !friends.iter().any(|f| f.name == r.requester_name));
                self.friends = friends.clone();
            }
            ServerMessage::FriendsOnline { ref friends } => {
                self.social_replies += 1;
                // The answer to our own friends_online ask. Ids map to names
                // through the roster; an id off the roster shows as is.
                if friends.is_empty() {
                    self.push_agent_event(
                        "[FriendsOnline] None of your friends are online right now.".to_string(),
                    );
                } else {
                    let names: Vec<String> = friends
                        .iter()
                        .map(|f| {
                            let name = self
                                .friends
                                .iter()
                                .find(|e| e.character_id == f.character_id)
                                .map(|e| e.name.as_str())
                                .unwrap_or("(unknown)");
                            format!("{name} (Lv.{})", f.level)
                        })
                        .collect();
                    self.push_agent_event(format!(
                        "[FriendsOnline] Online now: {}.",
                        names.join(", ")
                    ));
                }
            }
            ServerMessage::TipHatPlaced { ref tip_hat } => {
                if self.self_player_id == Some(tip_hat.owner) {
                    self.social_replies += 1;
                }
                self.tip_hats.insert(tip_hat.id, tip_hat.clone());
            }
            ServerMessage::TipHatAppeared { ref tip_hat } => {
                self.tip_hats.insert(tip_hat.id, tip_hat.clone());
            }
            ServerMessage::TipHatRemoved { tip_hat_id } => {
                if self
                    .tip_hats
                    .remove(tip_hat_id)
                    .is_some_and(|h| self.self_player_id == Some(h.owner))
                {
                    self.social_replies += 1;
                }
            }
            ServerMessage::SongRequested {
                requester_name,
                track,
            } => {
                if self.plays_music && crate::bgm_defs::knows(track) {
                    self.song_requests
                        .push_back((requester_name.clone(), track.clone()));
                    self.push_agent_event_quiet(format!(
                        "[SongRequest] {requester_name} requested \"{track}\" with a tip. \
                         Queued at position {}. The client will play it automatically in order; \
                         you may thank them, but do not choose a replacement or start a tale.",
                        self.song_requests.len()
                    ));
                }
            }
            ServerMessage::MealPlaced { ref meal } | ServerMessage::MealAppeared { ref meal } => {
                if matches!(msg, ServerMessage::MealPlaced { .. }) {
                    if let Some(pending) = self.awaiting_soup.take_if(|p| {
                        p.player_id == meal.for_player
                            && p.bed_id == meal.seat_object_id
                            && p.dish == meal.item_def_id
                    }) {
                        let _ = pending.confirmed.send(());
                    }
                    if meal.item_def_id == onlinerpg_shared::maid::MAID_SOUP {
                        self.estate_cot_guests.retain(|g| {
                            g.player_id != meal.for_player || g.bed_id != meal.seat_object_id
                        });
                    }
                }
                self.meals.insert(meal.id, meal.clone());
            }
            ServerMessage::MealEaten { meal_id } => {
                self.social_replies += 1;
                if let Some(m) = self.meals.get_mut(meal_id) {
                    m.eaten = true;
                }
            }
            ServerMessage::MealRemoved { meal_id } => {
                self.meals.remove(meal_id);
            }
            ServerMessage::PartyState {
                leader_id,
                ref members,
                ..
            } => {
                self.party_leader = (!members.is_empty()).then_some(*leader_id);
                self.party_members = members.clone();
                self.party_positions
                    .retain(|id, _| members.iter().any(|m| m.id == *id));
                // Joining a party settles whichever invite led to it.
                if !members.is_empty() {
                    self.pending_party_invites.clear();
                }
                // A summons only lives while its caster shares the roster.
                self.pending_party_summons
                    .retain(|s| members.iter().any(|m| m.id == s.caster_id));
            }
            ServerMessage::PartyVitals { ref members } => {
                for vitals in members {
                    if let Some(m) = self.party_members.iter_mut().find(|m| m.id == vitals.id) {
                        m.hp = vitals.hp;
                        m.max_hp = vitals.max_hp;
                    }
                }
            }
            ServerMessage::InventoryState { ref inventory }
            | ServerMessage::InventoryUpdated { ref inventory } => {
                self.self_bag = inventory.bag.clone();
                self.self_equipped = inventory.equipped.clone();
                // The join snapshot only — mid-session hands are the agent's.
                if matches!(msg, ServerMessage::InventoryState { .. }) {
                    self.take_up_instrument();
                } else {
                    self.inventory_replies += 1;
                    if self.active_auto_attack.is_some() && self.missing_ammo().is_some() {
                        self.combat_notify.notify_one();
                    }
                }
            }
            // A player sold to us = we bought a wishlist item (the server
            // only lets residents buy their wishlist): shopping mood
            // satisfied for a while.
            ServerMessage::TradeNotice {
                kind: onlinerpg_shared::messages::DealKind::Sell,
                ..
            } => {
                self.trade_satiated_until =
                    Some(std::time::Instant::now() + WISHLIST_TRADE_COOLDOWN);
            }
            ServerMessage::PlayerMoved {
                player_id,
                position,
                rotation,
                floor_level,
                ..
            } => {
                // Update tracked position for self and nearby players
                if self.self_player_id.as_ref() == Some(player_id) {
                    if let Some(ref mut p) = self.self_player {
                        p.position = *position;
                        // The reply to a turn in place, which `keep_post_facing` checks.
                        p.rotation = *rotation;
                    }
                    self.last_face_rotation = None;
                }
                self.observe_player_position(*player_id, *position, *floor_level, false);
                if let Some(p) = self.nearby_players.get_mut(player_id) {
                    p.position = *position;
                    p.floor_level = *floor_level;
                }
            }
            ServerMessage::MonsterMoved {
                monster_id,
                position,
                rotation,
                state,
                chasing,
                ..
            } => {
                if self.apply_monster_pose(monster_id, *position, *rotation, *state)
                    && self.is_auto_attacking(monster_id)
                    && !self.within_attack_reach(monster_id)
                {
                    self.combat_notify.notify_one();
                }
                self.record_monster_chase(monster_id, *state, chasing.map(|c| c.player_id));
            }
            ServerMessage::HouseSpawned { ref house } => {
                self.world_cache.write().unwrap().add_house(house.clone());
            }
            ServerMessage::HousesInArea { ref houses } => {
                let mut world = self.world_cache.write().unwrap();
                for house in houses {
                    world.add_house(house.clone());
                }
            }
            ServerMessage::HouseUpdated { ref house } => {
                self.world_cache.write().unwrap().add_house(house.clone());
            }
            ServerMessage::HouseRemoved { ref house_id } => {
                self.world_cache.write().unwrap().remove_house(house_id);
            }
            ServerMessage::AbilityCooldowns { cooldowns } => {
                self.ability_ready_at.clear();
                for timer in cooldowns {
                    self.update_ability_cooldown(timer.ability, timer.remaining_ms);
                }
            }
            ServerMessage::BuffUpdate { buffs } => {
                let now = tokio::time::Instant::now();
                self.buff_expires_at = buffs
                    .iter()
                    .filter(|timer| timer.remaining_ms > 0)
                    .map(|timer| {
                        (
                            timer.ability,
                            now + Duration::from_millis(timer.remaining_ms),
                        )
                    })
                    .collect();
            }
            ServerMessage::AbilityUsed { player_id, .. }
            | ServerMessage::HealingPrayed { player_id, .. }
            | ServerMessage::BattleHymnStarted { player_id, .. }
                if self.self_player_id.as_ref() == Some(player_id) =>
            {
                self.ability_replies += 1;
            }
            ServerMessage::AbilityRejected { .. } | ServerMessage::InspectionResult { .. } => {
                self.ability_replies += 1;
            }
            ServerMessage::FenceEditResult { error } => {
                self.fence_edit_replies += 1;
                self.last_fence_edit_failed = error.is_some();
            }
            ServerMessage::LandscapeEditResult { .. } => {
                self.landscape_edit_replies += 1;
            }
            ServerMessage::LandscapingMode { .. } => {
                self.landscaping_mode_replies += 1;
            }
            ServerMessage::LandscapingPaletteUnlocked { .. } => {
                self.landscaping_palette_replies += 1;
            }
            ServerMessage::DaggerDoubleSlashStarted {
                player_id,
                cooldown_ms,
                ..
            } if self.self_player_id.as_ref() == Some(player_id) => {
                self.update_ability_cooldown(AbilityId::DaggerDoubleSlash, *cooldown_ms);
                self.last_player_attack_at = Some(tokio::time::Instant::now());
            }
            ServerMessage::DaggerDoubleSlashRejected { cooldown_ms, .. } if *cooldown_ms > 0 => {
                self.update_ability_cooldown(AbilityId::DaggerDoubleSlash, *cooldown_ms);
            }
            // Fishing reflexes use the same reaction delays as human players.
            ServerMessage::FishingCasted {
                player_id,
                position,
                ..
            } if self.self_player_id.as_ref() == Some(player_id) => {
                if self
                    .self_player
                    .as_ref()
                    .is_some_and(|p| !p.is_official_npc)
                {
                    self.push_agent_event(format!(
                        "[Fishing] Cast at ({:.1}, {:.1}).",
                        position.x, position.z
                    ));
                }
                self.set_self_fishing(true);
                self.fishing_retry_at = None;
                self.fishing_replies += 1;
            }
            ServerMessage::FishingEnded { player_id, outcome }
                if self.self_player_id.as_ref() == Some(player_id) =>
            {
                let dropped = self.slipped_award.take();
                if let FishingOutcome::Caught { item_def_id, .. } = outcome {
                    slipped = dropped.filter(|id| id == item_def_id);
                    self.catch_slipped |= slipped.is_some();
                }
                self.set_self_fishing(false);
                self.fishing_retry_at = Some(tokio::time::Instant::now() + FISHING_RECAST_DELAY);
                self.fishing_replies += 1;
            }
            ServerMessage::FishingError { .. } => {
                self.fishing_replies += 1;
                if !self.self_fishing {
                    self.fishing_retry_at =
                        Some(tokio::time::Instant::now() + FISHING_ERROR_RETRY_DELAY);
                }
            }
            ServerMessage::FishingBite { player_id }
                if self.self_player_id.as_ref() == Some(player_id) =>
            {
                self.react_fishing(FishingAction::Hook, HOOK_REACTION_MS);
            }
            ServerMessage::FishingFight {
                player_id,
                fish_state,
                tension_pct,
                trophy,
                ..
            } if self.self_player_id.as_ref() == Some(player_id) => {
                // Same policy a practiced human plays from the gauge; answered
                // only on change — a stance holds until replaced.
                let stance = auto_stance(*fish_state, *tension_pct, *trophy);
                if self.fishing_stance != Some(stance)
                    && self.react_fishing(stance, STANCE_REACTION_MS)
                {
                    self.fishing_stance = Some(stance);
                }
            }
            ServerMessage::WatchMarker {
                x, z, floor_level, ..
            } => {
                self.watch_marker = Some(WatchMarker {
                    x: *x,
                    z: *z,
                    floor_level: *floor_level,
                    placed_at: tokio::time::Instant::now(),
                });
            }
            ServerMessage::WatchCamera { yaw } if yaw.is_finite() => {
                self.watch_camera_yaw = *yaw;
            }
            _ => {}
        }

        // Check if any player just entered the nearby radius
        match &msg {
            ServerMessage::GameState { .. }
            | ServerMessage::PlayerJoined { .. }
            | ServerMessage::PlayerAppeared { .. }
            | ServerMessage::PlayerMoved { .. } => {
                self.check_nearby_player_proximity();
            }
            _ => {}
        }

        // Check if any POI just entered sight. Only our own relocations
        // matter on the player side — walking (echoed as PlayerMoved),
        // teleports, server corrections; other players never affect what
        // we can see.
        match &msg {
            ServerMessage::GameState { .. }
            | ServerMessage::MonsterSpawned { .. }
            | ServerMessage::MonsterMoved { .. }
            | ServerMessage::GroundItemSpawned { .. }
            | ServerMessage::GroundItemAppeared { .. } => {
                self.check_sightings();
            }
            ServerMessage::PlayerMoved { player_id, .. }
            | ServerMessage::PlayerTeleported { player_id, .. }
            | ServerMessage::PlayerCharged { player_id, .. }
                if self.self_player_id.as_ref() == Some(player_id) =>
            {
                self.check_sightings();
            }
            _ => {}
        }

        if let ServerMessage::ChatMessage { player_id, message } = &msg {
            if !self.hears(player_id, message) {
                return EventUrgency::Noise;
            }
        }
        if behind_walls {
            return EventUrgency::Noise;
        }

        let urgency = self.classify_event(&msg);
        let deadline = (urgency == EventUrgency::Routine).then(|| Instant::now() + ROUTINE_TTL);
        self.remember_conversation(&msg, deadline);
        if self.confirm_chat(&msg) {
            return urgency;
        }
        if matches!(
            msg,
            ServerMessage::ChatMessage { .. } | ServerMessage::ShoutMessage { .. }
        ) && urgency == EventUrgency::Noise
        {
            return urgency;
        }

        // Deduplicate high-frequency movement events: keep only latest per entity
        match &msg {
            ServerMessage::MonsterMoved { monster_id, .. } => {
                self.latest_monster_moves.insert(monster_id.clone(), msg);
                return urgency;
            }
            ServerMessage::PlayerMoved { player_id, .. } => {
                self.latest_player_moves.insert(*player_id, msg);
                return urgency;
            }
            // A pure state flag; it changes movement gating but is not an LLM
            // event in its own right.
            ServerMessage::TradeBusy { .. } => return urgency,
            ServerMessage::WatchCamera { .. } => return urgency,
            ServerMessage::HungerUpdate { .. } if quiet_hunger_tick => return EventUrgency::Noise,
            ServerMessage::PartyPositions { members } => {
                for m in members {
                    let position = Position {
                        x: m.x,
                        y: 0.0,
                        z: m.z,
                    };
                    self.observe_player_position(m.id, position, m.floor_level, true);
                }
                return urgency;
            }
            // Only a browser seeks a clip to the beat.
            ServerMessage::PlayerDanceSync { .. } => return urgency,
            ServerMessage::MonsterSpawned { monster } if monster.is_dead() => {
                return urgency;
            }
            ServerMessage::PlayerAttackStopped { .. }
            | ServerMessage::FenceEditResult { error: None } => return urgency,
            // In-flight fishing beats: the reflex layer above already
            // answered them; the LLM only needs the FishingEnded outcome.
            ServerMessage::FishingCasted { .. }
            | ServerMessage::FishingBite { .. }
            | ServerMessage::FishingFight { .. } => return urgency,
            // Another player's ending renders no prompt line, so buffering it
            // would turn an otherwise-skipped poll into a blank LLM call.
            ServerMessage::FishingEnded { player_id, .. }
            | ServerMessage::PlayerMountChanged { player_id, .. }
            | ServerMessage::PlayerPetChanged { player_id, .. }
                if self.self_player_id.as_ref() != Some(player_id) =>
            {
                return urgency;
            }
            ServerMessage::FishingEnded { .. } if slipped.is_some() => {
                let item_def_id = slipped.unwrap_or_default();
                self.push_ambient_event(format!(
                    "[Fishing] You hauled up a {item_def_id}, but your bag is too heavy — it \
                     slipped to the ground at your feet. Your routine takes the catch to {} \
                     to sell once the bag is nearly full.",
                    crate::driver::CATCH_BUYER
                ));
                return urgency;
            }
            // Ground items churn in and out of the AOI as everyone moves;
            // the world state lists what is nearby each turn instead.
            ServerMessage::GroundItemSpawned { .. }
            | ServerMessage::GroundItemAppeared { .. }
            | ServerMessage::GroundItemRemoved { .. }
            | ServerMessage::GroundItemQuantityChanged { .. }
            | ServerMessage::GroundItemClaimEnded { .. } => return urgency,
            // Campfires likewise live in the world state, and the grill start
            // is answered by GrillEnded a few seconds later.
            ServerMessage::CampfireSpawned { .. }
            | ServerMessage::CampfireAppeared { .. }
            | ServerMessage::CampfireRemoved { .. }
            | ServerMessage::GrillStarted => return urgency,
            ServerMessage::PricingNotice(notice) => {
                self.pricing = Some(notice.clone());
                return urgency;
            }
            ServerMessage::WeatherSync {
                seed,
                bias,
                sectors_tag,
                rain_override,
                ..
            } => {
                self.weather.sync(*seed, *bias, sectors_tag, *rain_override);
                return urgency;
            }
            ServerMessage::GameTimeSync { datetime, is_night } => {
                let dark = onlinerpg_shared::moon::is_serin_dark_day(
                    onlinerpg_shared::moon::game_day_index(datetime),
                );
                if !dark {
                    self.meeting_turns = None;
                }
                self.is_serin_dark_day = Some(dark);
                let prev_night = self.is_night;
                let prev_hour = self.game_hour;
                let hour = datetime.hour as u32;
                let minute = datetime.minute as u32;
                let night = *is_night;
                self.is_night = Some(night);
                self.schedule_period = Some(onlinerpg_shared::schedule::schedule_period(datetime));
                self.game_hour = Some(hour);
                self.game_minute = Some(minute);
                if !self.estate_cot_guests.is_empty() && self.active_maid_post().is_none() {
                    self.estate_cot_guests.clear();
                }
                self.weather.update_time(datetime);
                self.latest_time = Some(msg);
                // Detect day/night transition or hour change → wake driver
                if (prev_night.is_some() && prev_night != self.is_night)
                    || (prev_hour.is_some() && prev_hour != self.game_hour)
                {
                    self.push_ambient_event(format!(
                        "[TimeChange] It is now {hour:02}:{minute:02} ({}).",
                        if night { "night" } else { "day" }
                    ));
                }
                return urgency;
            }
            _ => {}
        }

        self.sync_respawn_options_request();

        let live = self.is_live(&msg, urgency);
        if urgency == EventUrgency::Urgent
            || (urgency == EventUrgency::Routine
                && matches!(msg, ServerMessage::ChatMessage { .. }))
        {
            self.wake(urgency, live);
        } else if live {
            self.live_wake = true;
        }
        self.events.push((deadline, msg));

        // Cap buffer size: drop oldest events
        if self.events.len() > MAX_EVENTS {
            let overflow = self.events.len() - MAX_EVENTS;
            self.events.drain(..overflow);
        }

        urgency
    }

    fn record_monster_death(&mut self, id: &str) {
        self.dead_monster_ids.insert(id.to_owned(), ());
        self.combat_monsters.remove(id);
        self.monster_chasing.remove(id);
        self.recent_monsters.remove(id);
        if self.active_monster_skills.remove(id).is_some()
            || self
                .active_auto_attack
                .as_ref()
                .is_none_or(|a| a.monster_id == id)
        {
            self.combat_notify.notify_one();
        }
    }

    pub(crate) fn expire_routine_events(&mut self) {
        let now = Instant::now();
        self.events
            .retain(|(deadline, _)| deadline.is_none_or(|at| at > now));
        self.retire_old_chat(now);
        self.agent_events
            .retain(|line| line.deadline.is_none_or(|at| at > now));
        self.action_result_deadline = self.action_result_deadline.filter(|&at| at > now);
    }

    pub fn drain_events(&mut self) -> Vec<ServerMessage> {
        let mut events: Vec<_> = std::mem::take(&mut self.events)
            .into_iter()
            .map(|(_, event)| event)
            .filter(|event| match event {
                ServerMessage::MonsterSpawned { monster } => {
                    !self.dead_monster_ids.contains_key(&monster.id)
                }
                _ => true,
            })
            .collect();

        // Append latest snapshots
        if let Some(time) = self.latest_time.take() {
            events.push(time);
        }
        events.extend(self.latest_monster_moves.drain().map(|(_, v)| v));
        events.extend(self.latest_player_moves.drain().map(|(_, v)| v));

        events
    }

    pub fn pending_event_urgency(&self) -> Option<EventUrgency> {
        self.events
            .iter()
            .map(|(_, event)| self.classify_event(event))
            .chain(self.agent_events.iter().map(|line| {
                if line.deadline.is_none() {
                    EventUrgency::Urgent
                } else {
                    EventUrgency::Routine
                }
            }))
            .min()
    }

    /// Drain synthetic agent-side events (e.g. player proximity alerts).
    pub fn drain_agent_events(&mut self) -> Vec<String> {
        self.action_result_deadline = None;
        let events = std::mem::take(&mut self.agent_events);
        events
            .into_iter()
            .filter_map(|line| self.refresh_sighting_line(line.text))
            .collect()
    }

    pub fn action_result_pending(&self) -> bool {
        self.action_result_deadline.is_some()
    }

    /// A live exchange: someone talking or trading with us, a hit on us, or
    /// a fight on a human we can see. Our own results (a catch, a deal
    /// verdict) are not.
    fn is_live(&self, msg: &ServerMessage, urgency: EventUrgency) -> bool {
        if urgency == EventUrgency::Noise {
            return false;
        }
        let self_id = self.self_player_id.as_ref();
        let human_in_sight = |id: &PlayerId| self.nearby_human_players().any(|(p, _)| p == id);
        match msg {
            ServerMessage::ChatMessage { .. }
            | ServerMessage::WhisperMessage { .. }
            | ServerMessage::ShoutMessage { .. }
            | ServerMessage::PartyChatMessage { .. }
            | ServerMessage::FamilyChatMessage { .. }
            | ServerMessage::WatchVerdict { .. }
            | ServerMessage::ShopState { .. }
            | ServerMessage::TradeNotice { .. }
            | ServerMessage::FurnitureSelectionNotice { .. }
            | ServerMessage::MergerRiteCue { .. }
            | ServerMessage::PartyInviteReceived { .. }
            | ServerMessage::PartySummonReceived { .. }
            | ServerMessage::FriendRequestReceived { .. }
            | ServerMessage::FamilyInviteReceived { .. }
            | ServerMessage::FamilyMergeProposal { .. } => true,
            ServerMessage::MonsterAttackedPlayer { player_id, .. } => {
                self_id == Some(player_id) || human_in_sight(player_id)
            }
            ServerMessage::MonsterSkillStruck { victims, .. } => victims
                .iter()
                .any(|v| self_id == Some(&v.player_id) || human_in_sight(&v.player_id)),
            ServerMessage::PlayerAttacked { player_id, .. } => human_in_sight(player_id),
            _ => false,
        }
    }

    /// Agent events pushed since a mark taken from [`Self::action_progress`].
    pub fn agent_events_from(&self, from: usize) -> &[PendingLine] {
        self.agent_events.get(from..).unwrap_or(&[])
    }

    /// Push a synthetic agent event visible to the LLM. Synthetic events are
    /// feedback on the agent's own actions (arrival, a failed move, a kill),
    /// so they wake the LLM driver instead of waiting out the idle interval.
    /// They wake it at `Routine` though: an agent's own arrival note must
    /// never outrank a human talking to some other NPC in the LLM queue.
    /// Counts as the running action's result — anything no action caused
    /// belongs in [`Self::push_ambient_event`] instead.
    pub fn push_agent_event(&mut self, event: String) {
        self.push_agent_event_inner(event, true, false);
    }

    /// Same, but without waking the driver: the event rides along with
    /// whatever prompt happens next (scenery noted in passing, not danger).
    pub fn push_agent_event_quiet(&mut self, event: String) {
        self.push_agent_event_inner(event, false, false);
    }

    /// An event no action of the agent caused — a clock tick, a sighting, a
    /// tip. Kept out of `action_events_pushed`, or `settle_action` would read
    /// it as the concurrent action's result and rob a dud of its [NoResult].
    pub fn push_ambient_event(&mut self, event: String) {
        self.push_agent_event_inner(event, true, true);
    }

    /// Ambient and quiet: rides along with the next prompt.
    pub fn push_ambient_event_quiet(&mut self, event: String) {
        self.push_agent_event_inner(event, false, true);
    }

    pub(super) fn push_urgent_event(&mut self, event: String, live: bool) {
        self.buffer_agent_event(event, None);
        self.wake(EventUrgency::Urgent, live);
    }

    pub(crate) fn push_urgent_event_quiet(&mut self, event: String) {
        self.buffer_agent_event(event, None);
        if let Some(priority) = &self.queued_llm_priority {
            priority.promote(EventUrgency::Urgent.into());
        }
    }

    fn buffer_agent_event(&mut self, event: String, deadline: Option<Instant>) {
        if let Some(watch) = &self.watch {
            watch.push("agent", event.clone());
        }
        self.agent_events.push(PendingLine {
            seated_speaker: None,
            text: event,
            deadline,
        });
    }

    fn push_agent_event_inner(&mut self, event: String, wake: bool, ambient: bool) {
        let deadline = Instant::now() + ROUTINE_TTL;
        self.buffer_agent_event(event, Some(deadline));
        if !ambient {
            self.action_events_pushed += 1;
            self.action_result_deadline = Some(deadline);
        }
        if wake {
            self.wake(EventUrgency::Routine, false);
        }
    }

    /// Wake the LLM driver, remembering how urgent the reason was. The driver
    /// takes the urgency at wake-up to pick its rate-limit floor and the
    /// prompt's scheduler priority.
    pub(super) fn wake(&mut self, urgency: EventUrgency, live: bool) {
        self.live_wake |= live;
        self.wake_urgency = self.wake_urgency.min(urgency);
        if let Some(priority) = &self.queued_llm_priority {
            priority.promote(urgency.into());
        }
        self.urgent_notify.notify_one();
    }

    /// Take the urgency accumulated since the last wake-up, resetting it.
    pub fn take_wake_urgency(&mut self) -> EventUrgency {
        std::mem::replace(&mut self.wake_urgency, EventUrgency::Noise)
    }

    fn record_self_pickup(
        &mut self,
        picked_up_by: Option<PlayerId>,
        instance_id: u64,
        taken: u32,
        remaining: u32,
    ) {
        if self.self_player_id.is_some() && picked_up_by == self.self_player_id {
            self.last_pickup = Some(super::PickupOutcome {
                instance_id,
                taken: taken.max(1),
                remaining,
            });
        }
    }

    pub fn take_live_wake(&mut self) -> bool {
        std::mem::take(&mut self.live_wake)
    }
}

fn write_maid_contract(out: &mut String, c: &onlinerpg_shared::maid::MaidContractView) {
    use crate::shop_info::format_price;
    use std::fmt::Write as _;

    let _ = write!(out, " Contract #{}", c.contract_id);
    if c.as_owner {
        let _ = write!(out, " (maid {})", c.maid_name);
    }
    let _ = write!(
        out,
        " at {}: {:?} shift, {}/{} shifts worked, paid {}, {} left in escrow.",
        c.estate_name,
        c.shift,
        c.shifts_done,
        c.days,
        format_price(c.paid),
        format_price(c.escrow),
    );
}

struct LandAccountSummary<'a> {
    treasury: i64,
    plots: u32,
    monthly_tax: i64,
    next_tax: i64,
    next_due: &'a onlinerpg_shared::GameDateTime,
    due_in_seconds: u64,
    missed: u32,
    recovery_cost: i64,
    free_months: u32,
}

fn write_copper_with_raw(out: &mut String, copper: i64) {
    use std::fmt::Write as _;

    out.push_str(&crate::shop_info::format_price(copper));
    if copper >= 100 {
        let _ = write!(out, " ({copper}c)");
    }
}

fn format_land_account(a: &LandAccountSummary<'_>) -> String {
    use crate::shop_info::format_price;
    use onlinerpg_shared::land::LAND_FORECLOSURE_MISSED;
    use std::fmt::Write as _;

    let mut out = String::from("[LandAccount] Treasury: ");
    write_copper_with_raw(&mut out, a.treasury);
    out.push('.');
    if a.plots == 0 {
        out.push_str(" No estate claimed (0 plots); no tax is due.");
        return out;
    }
    let plot_word = if a.plots == 1 { "plot" } else { "plots" };
    let _ = write!(
        out,
        " {} {plot_word}, monthly tax {}, next tax {} (due Y{} M{} D{} {:02}:{:02}, ~",
        a.plots,
        format_price(a.monthly_tax),
        format_price(a.next_tax),
        a.next_due.year,
        a.next_due.month,
        a.next_due.day,
        a.next_due.hour,
        a.next_due.minute,
    );
    let hours = a.due_in_seconds.div_ceil(3600);
    if hours >= 24 {
        let _ = write!(out, "{}d {}h", hours / 24, hours % 24);
    } else {
        let _ = write!(out, "{hours}h");
    }
    out.push_str(" real time).");
    if a.free_months > 0 {
        let word = if a.free_months == 1 {
            "payment"
        } else {
            "payments"
        };
        let _ = write!(out, " Next {} tax {word} waived.", a.free_months);
    }
    match a.missed {
        0 if a.treasury < a.next_tax => {
            out.push_str(
                " Status: Current (insufficient funds for next payment; deposit at least ",
            );
            write_copper_with_raw(&mut out, a.next_tax - a.treasury);
            out.push_str(").");
        }
        0 => out.push_str(" Status: Current."),
        missed if missed >= LAND_FORECLOSURE_MISSED => {
            let _ = write!(
                out,
                " Status: Foreclosed ({missed} missed payments; estate is being reclaimed)."
            );
        }
        missed => {
            let status = match missed {
                1 => "Grace period",
                2..=3 => "Abandoned",
                _ => "Ruined",
            };
            let word = if missed == 1 { "payment" } else { "payments" };
            let _ = write!(
                out,
                " Status: {status} ({missed} missed {word}). Restore cost: "
            );
            write_copper_with_raw(&mut out, a.recovery_cost);
            out.push_str("; additional deposit needed: ");
            write_copper_with_raw(&mut out, (a.recovery_cost - a.treasury).max(0));
            out.push('.');
        }
    }
    out
}
