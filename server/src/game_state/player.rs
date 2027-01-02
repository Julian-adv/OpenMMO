use super::localization::PlayerMessage;
use super::{CharacterDeletionChange, KickNotice};
use crate::auth::{AuthError, AuthService, CharacterSaveData, ItemRow};
use crate::types::{CharacterAttributes, Player, PlayerId, Position, ServerMessage};
use crate::world_config::world_config;
use bytes::Bytes;
use onlinerpg_shared::estate_storage::is_estate_storage_item;
use onlinerpg_shared::housing::MAX_FLOOR_LEVEL;
use onlinerpg_shared::inventory::PlayerInventory;
use onlinerpg_shared::respawn::AID_COT;
use onlinerpg_shared::{wrap_world_x, VisibleEquipment};
use std::collections::HashMap;
use tokio::sync::mpsc;
use tracing::{error, info, warn};

/// Arrival ring radius (m) around a teleport's center (`arrival_beside`);
/// golden-angle spacing keeps simultaneous arrivals apart.
const ARRIVAL_RING_RADIUS: f32 = 1.6;

/// Golden angle in radians, spreading arrival spots around the ring.
const GOLDEN_ANGLE_RAD: f32 = 2.399_963;

/// Keep the shared housing limit representable on the signed wire.
const _: () = assert!(MAX_FLOOR_LEVEL <= i8::MAX as u8);

fn exceeds_positive_floor_limit(floor_level: i8) -> bool {
    floor_level > MAX_FLOOR_LEVEL as i8
}

/// Keep legacy out-of-range rows from re-entering live state.
pub(crate) fn restored_floor_level(saved: i8) -> i8 {
    if exceeds_positive_floor_limit(saved) {
        0
    } else {
        saved
    }
}

/// Run a blocking DB save on the blocking pool and report whether it committed.
async fn flush_save<F>(op: F, what: &str) -> bool
where
    F: FnOnce() -> Result<(), AuthError> + Send + 'static,
{
    match tokio::task::spawn_blocking(op).await {
        Ok(Ok(())) => true,
        Ok(Err(e)) => {
            error!("Failed to save {}: {}", what, e);
            false
        }
        Err(e) => {
            error!("spawn_blocking panicked while saving {}: {}", what, e);
            false
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn build_save_data(
    player: &Player,
    character_id: i64,
    xp: u64,
    gold: i64,
    satiation: u32,
    (inn_bill, inn_bill_item): (i64, Option<String>),
    lasting_buff: Option<(String, u32)>,
    active_ammo: Option<String>,
    mana: Option<u32>,
    dungeon_epoch: i64,
    xp_recovery: crate::auth::XpRecoverySave,
) -> CharacterSaveData {
    CharacterSaveData {
        pet: player.pet.clone(),
        character_id,
        x: player.position.x,
        y: player.position.y,
        z: player.position.z,
        rotation: player.rotation,
        xp,
        level: player.level,
        max_hp: player.base_max_health(),
        health: player.health,
        mana,
        floor_level: player.floor_level,
        dungeon_epoch: (player.floor_level < 0).then_some(dungeon_epoch),
        gold,
        satiation,
        inn_bill,
        inn_bill_item,
        lasting_buff,
        active_ammo,
        xp_recovery,
    }
}

const MAX_DEFERRED_SESSIONS_PER_ACCOUNT: usize = 2;

fn account_key(account_name: &str) -> std::borrow::Cow<'_, str> {
    if account_name.bytes().any(|b| b.is_ascii_uppercase()) {
        std::borrow::Cow::Owned(account_name.to_ascii_lowercase())
    } else {
        std::borrow::Cow::Borrowed(account_name)
    }
}

fn send_kick(
    kick_tx: &mpsc::UnboundedSender<KickNotice>,
    player_id: Option<PlayerId>,
    reason: &str,
    close_code: Option<u16>,
) {
    let _ = kick_tx.send(KickNotice {
        keep_open: false,
        message: ServerMessage::Kicked {
            player_id: player_id.unwrap_or(PlayerId::from(0)),
            reason: reason.to_string(),
        },
        close_code,
    });
}

impl super::GameState {
    pub async fn get_or_assign_player_number(&self, player_id: &PlayerId) -> u32 {
        let mut id_state = self.id_state.write().await;
        if let Some(player_number) = id_state.player_numbers.get(player_id).copied() {
            player_number
        } else {
            id_state.next_player_number = id_state.next_player_number.saturating_add(1);
            let player_number = id_state.next_player_number;
            id_state.player_numbers.insert(*player_id, player_number);
            player_number
        }
    }

    pub async fn register_connection_channel(
        &self,
        player_id: &PlayerId,
    ) -> mpsc::UnboundedReceiver<Bytes> {
        let (tx, rx) = mpsc::unbounded_channel();
        let mut channels = self.direct_channels.write().await;
        channels.insert(*player_id, tx);
        drop(channels);
        self.reset_world_view(player_id).await;
        rx
    }

    pub async fn unregister_connection_channel(&self, player_id: &PlayerId) {
        let mut channels = self.direct_channels.write().await;
        channels.remove(player_id);
        self.interest_lock().remove_view(*player_id);
    }

    pub async fn send_direct_message(&self, player_id: &PlayerId, msg: ServerMessage) {
        let Some(bytes) = super::encode_server_msg(&msg) else {
            return;
        };
        let channels = self.direct_channels.read().await;
        if let Some(tx) = channels.get(player_id) {
            let _ = tx.send(bytes);
        }
    }

    /// Private system chat line for one player (command replies, action
    /// feedback).
    pub async fn send_system_message(
        &self,
        player_id: &PlayerId,
        message: impl Into<PlayerMessage>,
    ) {
        let message = message.into();
        self.send_direct_message(
            player_id,
            ServerMessage::SystemMessage {
                localization: message.localization,
                message: message.message,
            },
        )
        .await;
    }

    /// Serializes once and shares the bytes: every connection would otherwise
    /// re-encode the same message, which adds up on move fanout at scale.
    pub async fn send_direct_message_to_players(
        &self,
        player_ids: &[PlayerId],
        msg: ServerMessage,
    ) {
        if player_ids.is_empty() {
            return;
        }
        let Some(bytes) = super::encode_server_msg(&msg) else {
            return;
        };
        let channels = self.direct_channels.read().await;
        for player_id in player_ids {
            if let Some(tx) = channels.get(player_id) {
                let _ = tx.send(bytes.clone());
            }
        }
    }

    pub(crate) async fn publish_nearby(
        &self,
        position: &Position,
        floor_level: i8,
        msg: ServerMessage,
        skip_player_id: Option<&PlayerId>,
    ) {
        {
            let mut interest = self.interest_lock();
            if interest.publish_state(&msg) {
                return;
            }
            interest.publish_effect(
                onlinerpg_shared::interest::SubjectArea::point(*position, floor_level),
                &msg,
                skip_player_id,
            );
        }
        // The actor's own client skips what it already shows; its watchers
        // see it as a bystander would.
        if let Some(actor) = skip_player_id {
            self.tee_to_watchers(actor, &msg);
        }
    }

    pub(crate) async fn publish_effect_with_actor(
        &self,
        actor: &PlayerId,
        position: &Position,
        floor_level: i8,
        msg: ServerMessage,
    ) {
        let Some(bytes) = super::encode_server_msg(&msg) else {
            return;
        };
        {
            let channels = self.direct_channels.read().await;
            if let Some(tx) = channels.get(actor) {
                let _ = tx.send(bytes.clone());
            }
        }
        self.interest_lock().publish_effect_encoded(
            onlinerpg_shared::interest::SubjectArea::point(*position, floor_level),
            &msg,
            &bytes,
            Some(actor),
        );
    }

    pub async fn register_player_character(
        &self,
        player_id: &PlayerId,
        xp: u64,
        attributes: CharacterAttributes,
        gold: i64,
        satiation: Option<u32>,
    ) {
        {
            let mut map = self.player_characters.write().await;
            map.insert(*player_id, (xp, attributes));
        }
        self.combat_audit.register(*player_id);
        if let Some(player) = self.players.read().await.get(player_id) {
            self.combat_audit.observe(player);
        }
        {
            let mut gold_map = self.player_gold.write().await;
            gold_map.insert(*player_id, gold);
        }
        // None = official NPC (exempt).
        if let Some(satiation) = satiation {
            self.register_hunger(player_id, satiation).await;
        }
    }

    pub async fn unregister_player_character(&self, player_id: &PlayerId) {
        self.combat_audit.logout(player_id);
        {
            let mut map = self.player_characters.write().await;
            map.remove(player_id);
        }
        {
            let mut gold_map = self.player_gold.write().await;
            gold_map.remove(player_id);
        }
        self.remove_player_blocks(player_id).await;
        self.remove_player_friends(player_id).await;
        self.remove_player_titles(player_id).await;
        self.remove_dungeon_kills(player_id).await;
        self.forget_whisper_partner(player_id).await;
        self.forget_player_skills(player_id).await;
        self.remove_dungeon_discoveries(player_id).await;
        self.forget_hunger(player_id).await;
        self.forget_xp_recovery(player_id).await;
        self.mana.write().await.remove(player_id);
        self.bed_rest_started.write().await.remove(player_id);
    }

    /// Serializes account replacement and character deletion with game entry.
    pub(crate) async fn lock_character_sessions(&self) -> tokio::sync::MutexGuard<'_, ()> {
        self.character_session_lock.lock().await
    }

    pub(crate) const SESSION_REPLACEMENT_COOLDOWN: std::time::Duration =
        std::time::Duration::from_secs(2);

    pub(crate) fn register_deferred_account_session(
        &self,
        account_name: &str,
        kick_tx: mpsc::UnboundedSender<KickNotice>,
    ) -> u64 {
        use std::sync::atomic::Ordering;

        let id = self.next_account_session.fetch_add(1, Ordering::Relaxed);
        let key = account_key(account_name);
        let evicted = {
            let mut map = self
                .deferred_account_sessions
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            let queue = if let Some(queue) = map.get_mut(key.as_ref()) {
                queue
            } else {
                map.entry(key.into_owned())
                    .or_insert_with(|| Vec::with_capacity(MAX_DEFERRED_SESSIONS_PER_ACCOUNT))
            };
            queue.retain(|session| !session.kick_tx.is_closed());
            let evicted =
                (queue.len() >= MAX_DEFERRED_SESSIONS_PER_ACCOUNT).then(|| queue.remove(0));
            queue.push(super::DeferredAccountSession { id, kick_tx });
            evicted
        };

        if let Some(old) = evicted {
            info!(
                account = account_name,
                "Evicted oldest deferred login session"
            );
            send_kick(
                &old.kick_tx,
                None,
                "Another login session opened for this account",
                None,
            );
        }
        id
    }

    pub(crate) fn has_deferred_account_session(&self, account_name: &str, session_id: u64) -> bool {
        let key = account_key(account_name);
        let map = self
            .deferred_account_sessions
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        map.get(key.as_ref()).is_some_and(|queue| {
            queue
                .iter()
                .any(|session| session.id == session_id && !session.kick_tx.is_closed())
        })
    }

    pub(crate) fn unregister_deferred_account_session(&self, account_name: &str, session_id: u64) {
        let key = account_key(account_name);
        let mut map = self
            .deferred_account_sessions
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let Some(queue) = map.get_mut(key.as_ref()) else {
            return;
        };
        queue.retain(|session| session.id != session_id && !session.kick_tx.is_closed());
        if queue.is_empty() {
            map.remove(key.as_ref());
        }
    }

    fn evict_deferred_account_sessions(
        &self,
        account_name: &str,
        reason: &str,
        close_code: Option<u16>,
    ) {
        let key = account_key(account_name);
        let removed = self
            .deferred_account_sessions
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(key.as_ref());
        let Some(queue) = removed else {
            return;
        };
        for session in queue {
            send_kick(&session.kick_tx, None, reason, close_code);
        }
    }

    fn replacement_cooldown_remaining(
        session: &super::AccountSession,
        now: tokio::time::Instant,
    ) -> Option<std::time::Duration> {
        let replaced_at = session.replaced_at?;
        let elapsed = now.saturating_duration_since(replaced_at);
        (elapsed < Self::SESSION_REPLACEMENT_COOLDOWN)
            .then(|| Self::SESSION_REPLACEMENT_COOLDOWN - elapsed)
    }

    pub(crate) async fn account_replacement_cooldown(
        &self,
        account_name: &str,
    ) -> Option<std::time::Duration> {
        let sessions = self.account_sessions.read().await;
        let session = sessions.get(&account_name.to_ascii_lowercase())?;
        Self::replacement_cooldown_remaining(session, tokio::time::Instant::now())
    }

    #[cfg(test)]
    pub(crate) async fn register_account_session(
        &self,
        account_name: &str,
        kick_tx: mpsc::UnboundedSender<KickNotice>,
        auth: &AuthService,
    ) -> u64 {
        let _sessions = self.character_session_lock.lock().await;
        self.register_account_session_locked(account_name, kick_tx, auth)
            .await
            .expect("test session registration blocked by replacement cooldown")
    }

    /// Body of `register_account_session` for callers already holding
    /// `lock_character_sessions` — the mutex is not reentrant, so a login that
    /// checks a ban under the lock has to register through this.
    pub(crate) async fn register_account_session_locked(
        &self,
        account_name: &str,
        kick_tx: mpsc::UnboundedSender<KickNotice>,
        auth: &AuthService,
    ) -> Result<u64, std::time::Duration> {
        use std::collections::hash_map::Entry;
        use std::sync::atomic::Ordering;

        let key = account_name.to_ascii_lowercase();
        let (session_id, replaced) = {
            let mut sessions = self.account_sessions.write().await;
            match sessions.entry(key) {
                Entry::Occupied(mut entry) => {
                    let now = tokio::time::Instant::now();
                    if let Some(remaining) = Self::replacement_cooldown_remaining(entry.get(), now)
                    {
                        return Err(remaining);
                    }
                    let session_id = self.next_account_session.fetch_add(1, Ordering::Relaxed);
                    let replaced = entry.insert(super::AccountSession {
                        id: session_id,
                        player_id: None,
                        kick_tx,
                        replaced_at: Some(now),
                    });
                    (session_id, Some(replaced))
                }
                Entry::Vacant(entry) => {
                    let session_id = self.next_account_session.fetch_add(1, Ordering::Relaxed);
                    entry.insert(super::AccountSession {
                        id: session_id,
                        player_id: None,
                        kick_tx,
                        replaced_at: None,
                    });
                    (session_id, None)
                }
            }
        };

        if let Some(replaced) = replaced {
            info!("Replacing active session for account '{}'", account_name);
            send_kick(
                &replaced.kick_tx,
                replaced.player_id,
                "Another session logged in with the same account",
                None,
            );
            if let Some(player_id) = replaced.player_id {
                self.end_player_session(&player_id, account_name, auth)
                    .await;
            }
        }

        Ok(session_id)
    }

    /// The account's character in the world, if a session is playing one.
    pub(crate) async fn account_playing(&self, account_name: &str) -> Option<String> {
        let player_id = self
            .account_sessions
            .read()
            .await
            .get(&account_name.to_ascii_lowercase())?
            .player_id?;
        self.players
            .read()
            .await
            .get(&player_id)
            .map(|player| player.name.clone())
    }

    pub(crate) async fn is_current_account_session(
        &self,
        account_name: &str,
        session_id: u64,
    ) -> bool {
        self.account_sessions
            .read()
            .await
            .get(&account_name.to_ascii_lowercase())
            .is_some_and(|session| session.id == session_id)
    }

    pub(crate) async fn attach_player_to_account_session(
        &self,
        account_name: &str,
        session_id: u64,
        player_id: PlayerId,
    ) -> bool {
        let mut sessions = self.account_sessions.write().await;
        let Some(session) = sessions.get_mut(&account_name.to_ascii_lowercase()) else {
            return false;
        };
        if session.id != session_id {
            return false;
        }
        session.player_id = Some(player_id);
        true
    }

    pub(crate) async fn end_account_session(
        &self,
        account_name: &str,
        session_id: u64,
        auth: &AuthService,
    ) {
        let _sessions = self.character_session_lock.lock().await;
        let key = account_name.to_ascii_lowercase();
        let ended = {
            let mut sessions = self.account_sessions.write().await;
            if sessions
                .get(&key)
                .is_some_and(|session| session.id == session_id)
            {
                sessions.remove(&key)
            } else {
                None
            }
        };
        if let Some(player_id) = ended.and_then(|session| session.player_id) {
            self.end_player_session(&player_id, account_name, auth)
                .await;
        }
    }

    /// The owner's own state on entering the game, read from what is
    /// registered for `id`; a resumed body sends its live values.
    pub(crate) async fn owner_state_messages(&self, id: &PlayerId) -> Vec<ServerMessage> {
        let mut messages = vec![self.dungeon_layout_variants_message()];
        let mana = self.mana.read().await.get(id).map(|mana| mana.message());
        messages.extend(mana);
        let datetime = self.current_game_datetime();
        messages.push(ServerMessage::GameTimeSync {
            is_night: Self::is_night(&datetime),
            datetime,
        });
        messages.extend(self.weather_sync_message());
        messages.push(self.road_snow_message());
        if let Some(inventory) = self.get_player_inventory(id).await {
            messages.push(ServerMessage::InventoryState { inventory });
        }
        messages.push(self.effective_stats(id).await.into());
        messages.push(self.ability_cooldown_message(id).await);
        let hymn_until = self.hunger.read().await.get(id).and_then(|d| d.hymn_until);
        let buffs = self.abilities.read().await.buff_message(id, hymn_until);
        messages.push(buffs);
        messages.push(ServerMessage::GoldUpdate {
            gold: self.get_player_gold(id).await,
        });
        let skills = self.player_skills.read().await.get(id).cloned();
        messages.push(ServerMessage::SkillsUpdate {
            skills: skills.unwrap_or_default(),
        });
        let entrance_ids = self
            .dungeon_discoveries
            .read()
            .await
            .get(id)
            .map(|ids| ids.iter().cloned().collect())
            .unwrap_or_default();
        messages.push(ServerMessage::DungeonDiscoveries { entrance_ids });
        let status = self
            .hunger
            .read()
            .await
            .get(id)
            .map(|hunger| hunger.status_msgs(tokio::time::Instant::now()));
        messages.extend(status.into_iter().flatten());
        messages.push(self.friend_list_message(id).await);
        if let Some(party) = self.party_state_message(id).await {
            messages.push(party);
        }
        if let Some(duty) = self.mercenary_duty_message(id).await {
            messages.push(duty);
        }
        messages
    }

    /// Includes a body still lingering after its owner disconnected.
    pub(crate) async fn character_in_game(&self, character_id: i64) -> bool {
        self.player_id_of_character(character_id).await.is_some()
    }

    pub(crate) async fn change_character_deletion(
        &self,
        auth: &AuthService,
        account: &str,
        character_id: i64,
        confirm_name: Option<&str>,
    ) -> Result<CharacterDeletionChange, AuthError> {
        let _sessions = self.character_session_lock.lock().await;
        if self.character_in_game(character_id).await {
            return Err(AuthError::InvalidInput(
                "Cannot delete a character while it is in game",
            ));
        }
        let due = {
            let _persistence = self.persistence_lock.lock().await;
            let auth = auth.clone();
            let account = account.to_string();
            let cancel = confirm_name.is_none();
            let confirm_name = confirm_name.unwrap_or_default().to_string();
            super::auth_db(move || {
                auth.change_character_deletion(&account, character_id, cancel, &confirm_name)
            })
            .await?
        };
        let Some(due) = due else {
            return Ok(CharacterDeletionChange::Cancelled);
        };
        if due > super::super::auth::unix_now() {
            return Ok(CharacterDeletionChange::Scheduled(due));
        }
        match self
            .finalize_character_deletion_locked(auth, account, character_id, false)
            .await
        {
            Ok(true) => Ok(CharacterDeletionChange::Deleted),
            Ok(false) => Ok(CharacterDeletionChange::Scheduled(due)),
            Err(error) => {
                tracing::warn!(%error, %account, character_id, "Failed to delete character immediately; will retry");
                Ok(CharacterDeletionChange::Scheduled(due))
            }
        }
    }

    pub(crate) async fn tick_character_deletions(&self, auth: &AuthService) {
        let auth_copy = auth.clone();
        let due = match super::auth_db(move || auth_copy.due_character_deletions()).await {
            Ok(due) => due,
            Err(error) => {
                tracing::warn!(%error, "Failed to read pending character deletions");
                return;
            }
        };
        for (account, id) in due {
            if let Err(error) = self.delete_character_if_inactive(auth, &account, id).await {
                tracing::warn!(%error, %account, character_id = id, "Failed to finalize character deletion; will retry");
            }
        }
    }

    pub(crate) async fn delete_character_if_inactive(
        &self,
        auth: &AuthService,
        account_name: &str,
        character_id: i64,
    ) -> Result<bool, AuthError> {
        let _sessions = self.character_session_lock.lock().await;
        if self.character_in_game(character_id).await {
            return Ok(false);
        }
        self.finalize_character_deletion_locked(auth, account_name, character_id, true)
            .await
    }

    /// The caller holds `character_session_lock` and has ruled out a live body.
    async fn finalize_character_deletion_locked(
        &self,
        auth: &AuthService,
        account_name: &str,
        character_id: i64,
        notify_session: bool,
    ) -> Result<bool, AuthError> {
        let persistence = self.persistence_lock.lock().await;
        let Some((replacement, estates, removed_furniture)) = ({
            let auth_copy = auth.clone();
            let account_copy = account_name.to_string();
            super::auth_db(move || {
                let character = auth_copy.get_character_for_account(&account_copy, character_id)?;
                if !character
                    .deletion_due_at
                    .is_some_and(|due| due <= super::super::auth::unix_now())
                {
                    return Ok::<_, AuthError>(None);
                }
                let replacement = auth_copy
                    .account_character_ids(character_id)?
                    .into_iter()
                    .find(|id| *id != character_id);
                let (estates, furniture) = if replacement.is_none() {
                    (
                        auth_copy.estates_for_account(&account_copy)?,
                        auth_copy.estate_furniture_ids_for_owner(character_id)?,
                    )
                } else {
                    (Vec::new(), Vec::new())
                };
                Ok(Some((replacement, estates, furniture)))
            })
            .await?
        }) else {
            return Ok(false);
        };
        let owns_house = self
            .housing_io
            .owner_has_house(&character_id.to_string())
            .await
            .map_err(|error| AuthError::Database(error.to_string()))?;
        if let Some(replacement) = replacement.filter(|_| owns_house) {
            for mut house in self
                .housing_io
                .read_all_houses()
                .await
                .map_err(|error| AuthError::Database(error.to_string()))?
            {
                if house.owner_id == character_id.to_string() {
                    house.owner_id = replacement.to_string();
                    self.housing_io
                        .write_house(&house)
                        .await
                        .map_err(|error| AuthError::Database(error.to_string()))?;
                    self.publish_house(&house);
                }
            }
        }
        let removed_estates = replacement.is_none() && (owns_house || !estates.is_empty());
        if removed_estates {
            self.remove_estate_buildings(auth, &estates, &[character_id])
                .await?;
        }
        let impact = {
            let auth_copy = auth.clone();
            let account_copy = account_name.to_string();
            super::auth_db(move || {
                auth_copy.delete_character_with_impact(&account_copy, character_id)
            })
            .await?
        };
        if notify_session {
            if let Some(session) = self
                .account_sessions
                .read()
                .await
                .get(&account_name.to_ascii_lowercase())
            {
                let _ = session.kick_tx.send(KickNotice {
                    keep_open: true,
                    message: ServerMessage::CharacterDeleted { character_id },
                    close_code: None,
                });
            }
        }
        self.remove_estate_furniture(&removed_furniture).await;
        if let Some(replacement) = replacement.filter(|_| impact.chests_reassigned) {
            self.reassign_estate_furniture_owner(character_id, replacement)
                .await;
        }
        self.remove_character_stall(character_id).await;
        self.discard_pending_discovery_saves(character_id).await;
        self.discard_pending_dungeon_kills(character_id).await;
        drop(persistence);
        if impact.had_family {
            self.settle_families(auth).await;
        }
        if impact.fences_affected {
            if let Err(error) = self.refresh_fence_owners(auth).await {
                tracing::warn!(%error, account = account_name, character_id, "Failed to refresh fences after character deletion");
            }
        }
        if removed_estates {
            self.evacuate_estate_occupants().await;
        }
        Ok(true)
    }

    pub async fn get_player_gold(&self, player_id: &PlayerId) -> i64 {
        let gold_map = self.player_gold.read().await;
        gold_map.get(player_id).copied().unwrap_or(0)
    }

    pub(super) async fn gold_balance(&self, player_id: &PlayerId) -> Result<i64, &'static str> {
        self.player_gold
            .read()
            .await
            .get(player_id)
            .copied()
            .ok_or("Gold balance not found.")
    }

    /// Credit (or debit, negative) the live balance after a DB write settled
    /// the same amount, so credits that landed meanwhile are kept.
    pub(super) async fn adjust_gold(&self, player_id: &PlayerId, delta: i64) {
        match self.player_gold.write().await.get_mut(player_id) {
            Some(balance) => *balance = balance.saturating_add(delta),
            None => tracing::warn!(?player_id, delta, "gold balance vanished during a DB write"),
        }
    }

    /// Online player id for a typed name, ignoring ASCII case — names are
    /// unique ignoring case, so at most one player matches. The caller still
    /// validates the id against `players` under its own lock.
    pub(crate) async fn player_id_by_name(&self, name: &str) -> Option<PlayerId> {
        let names = self.player_ids_by_name.read().await;
        names.get(&name.to_ascii_lowercase()).copied()
    }

    /// Character name for logs and player-facing text. Falls back to the raw
    /// id when the player is gone, so log sites stay useful on the paths that
    /// fire precisely because the lookup missed.
    pub(crate) async fn player_name_of(&self, player_id: &PlayerId) -> String {
        let players = self.players.read().await;
        players
            .get(player_id)
            .map(|p| p.name.clone())
            .unwrap_or_else(|| player_id.to_string())
    }

    /// Pose snapshot (position, rotation, floor, name) in one lock read.
    pub(crate) async fn player_pose(
        &self,
        player_id: &PlayerId,
    ) -> Option<(Position, f32, i8, String)> {
        let players = self.players.read().await;
        players
            .get(player_id)
            .map(|p| (p.position, p.rotation, p.floor_level, p.name.clone()))
    }

    pub(super) async fn cleanup_player_session(&self, player_id: &PlayerId, auth: &AuthService) {
        self.lingering_bodies.write().await.remove(player_id);
        self.end_account_activity(player_id, auth).await;
        self.cancel_concentration_if_active(player_id).await;
        self.persist_and_detach_player(player_id, auth).await;
        self.unregister_connection_channel(player_id).await;
        self.player_left_family(player_id, auth).await;
        self.unregister_player_character(player_id).await;
        self.remove_player(player_id).await;
    }

    /// Force-disconnect an online player (admin `/kick`). Ends the account
    /// session the way a replacement login would: the `kick_tx` message makes
    /// the connection loop close the socket, and removing the session first
    /// keeps the disconnect path from cleaning up a second time.
    ///
    /// `close_code` turns the kick into an instruction the client acts on
    /// (reload rather than reconnect); `None` just leaves the reason on screen.
    pub(crate) async fn kick_player(
        &self,
        player_id: &PlayerId,
        reason: &str,
        close_code: Option<u16>,
        auth: &AuthService,
    ) {
        let _sessions = self.character_session_lock.lock().await;
        match self.account_of_player(player_id).await {
            Some(account) => {
                self.evict_account_session_locked(&account, reason, close_code, auth)
                    .await
            }
            // No session row to close, but per-player state still has to go.
            None => self.cleanup_player_session(player_id, auth).await,
        }
    }

    /// Account behind an online player id, read from the session map. `None`
    /// once the session is gone.
    pub(crate) async fn account_of_player(&self, player_id: &PlayerId) -> Option<String> {
        self.account_sessions
            .read()
            .await
            .iter()
            .find_map(|(key, session)| (session.player_id == Some(*player_id)).then(|| key.clone()))
    }

    /// Force-disconnect a whole account, whichever character it is playing — or
    /// none at all, as at character select. The `kick_tx` message makes the
    /// connection loop close the socket, and removing the session first keeps
    /// the disconnect path from cleaning up a second time.
    ///
    /// Assumes `lock_character_sessions` is held, so `/ban` can serialize its
    /// write with the login path.
    pub(crate) async fn evict_account_session_locked(
        &self,
        account_name: &str,
        reason: &str,
        close_code: Option<u16>,
        auth: &AuthService,
    ) {
        let session = self
            .account_sessions
            .write()
            .await
            .remove(&account_name.to_ascii_lowercase());
        self.evict_deferred_account_sessions(account_name, reason, close_code);
        self.close_account_watch(account_name);
        if let Some(body) = self.lingering_body_of_account(account_name).await {
            self.cleanup_player_session(&body.id, auth).await;
        }
        let Some(session) = session else {
            return;
        };
        send_kick(&session.kick_tx, session.player_id, reason, close_code);
        // Only a session that reached the game has per-player state to clear.
        if let Some(player_id) = session.player_id {
            self.cleanup_player_session(&player_id, auth).await;
        }
    }

    /// Save before unregistering; a deployed stall retains its owner's inventory.
    pub async fn persist_and_detach_player(&self, player_id: &PlayerId, auth: &AuthService) {
        let _persistence = self.persistence_lock.lock().await;
        self.flush_dungeon_kills(auth, Some(player_id.character_id()))
            .await;

        let mut characters = Vec::new();
        let mut stall_inventory = None;
        if let Some(save_data) = self.get_player_save_data(player_id).await {
            stall_inventory = self.detach_stall_owner(player_id, &save_data).await;
            self.remove_dirty(player_id).await;
            characters.push(save_data);
        }
        let inventories = Vec::from_iter(match stall_inventory {
            Some(inventory) => Some(inventory),
            None => self.take_player_inventory(player_id).await,
        });
        let skills = Vec::from_iter(self.take_player_skills(player_id).await);
        let auth = auth.clone();
        if flush_save(
            move || auth.save_batch(&characters, &inventories, &skills, &[], None),
            "player state",
        )
        .await
        {
            self.mark_stall_owner_saved(player_id).await;
        }
    }

    /// Persist every connected player plus the world clock in one transaction.
    /// Used by the shutdown drain, where connections skip their own teardown so
    /// 5,000 logouts don't become 5,000 commits.
    pub async fn persist_shutdown_snapshot(&self, auth: &AuthService) {
        {
            let _persistence = self.persistence_lock.lock().await;
            self.flush_offline_stall_owners(auth).await;
        }
        let (characters, inventories) = self.collect_shutdown_snapshot().await;
        let skills = self.collect_all_skill_states().await;
        let discoveries = self.take_pending_discovery_saves().await;
        let character_count = characters.len();
        let inventory_count = inventories.len();
        let datetime = self.current_game_datetime();
        let saved_auth = auth.clone();
        flush_save(
            move || {
                saved_auth.save_batch(
                    &characters,
                    &inventories,
                    &skills,
                    &discoveries,
                    Some(&datetime),
                )?;
                info!(
                    "Saved shutdown snapshot: {} character(s), {} inventory/inventories",
                    character_count, inventory_count
                );
                Ok(())
            },
            "shutdown snapshot",
        )
        .await;
        self.flush_gold_sources(auth, crate::auth::unix_now(), true)
            .await;
        self.flush_gold_sinks(auth, crate::auth::unix_now(), true)
            .await;
        self.flush_weapon_enchant_failures(auth).await;
        self.flush_loot_tally(auth).await;
        self.flush_dungeon_kills(auth, None).await;
        self.flush_field_raid_events(auth).await;
    }

    async fn collect_shutdown_snapshot(
        &self,
    ) -> (Vec<CharacterSaveData>, Vec<(i64, Vec<ItemRow>)>) {
        let _persistence = self.persistence_lock.lock().await;
        let players = self.players.read().await;
        let player_characters = self.player_characters.read().await;
        let xp_recovery = self.xp_recovery.read().await;
        let player_gold = self.player_gold.read().await;
        let hunger = self.hunger.read().await;
        let inventories = self.inventories.read().await;

        let mana = self.mana.read().await;
        let dungeon_epoch = self.dungeon_save_epoch().await;
        let mut characters = Vec::with_capacity(player_characters.len());
        let mut inventory_rows = Vec::with_capacity(player_characters.len());

        for (player_id, (xp, _)) in player_characters.iter() {
            if let Some(player) = players.get(player_id) {
                characters.push(build_save_data(
                    player,
                    player_id.character_id(),
                    *xp,
                    player_gold.get(player_id).copied().unwrap_or(0),
                    super::hunger::satiation_for_save(&hunger, player_id),
                    super::hunger::bill_for_save(&hunger, player_id),
                    super::hunger::lasting_buff_for_save(&hunger, player_id),
                    inventories
                        .get(player_id)
                        .and_then(|inv| inv.active_ammo.clone()),
                    mana.get(player_id).map(|data| data.mana),
                    dungeon_epoch,
                    Self::xp_recovery_for_save(&xp_recovery, player_id),
                ));
            }
            if let Some(inventory) = inventories.get(player_id) {
                inventory_rows.push((
                    player_id.character_id(),
                    super::inventory::serialize_inventory(inventory),
                ));
            }
        }

        characters.sort_by_key(|state| state.character_id);
        inventory_rows.sort_by_key(|(character_id, _)| *character_id);
        (characters, inventory_rows)
    }

    /// Write every dirty character state and inventory. Takes the same lock as
    /// `persist_and_detach_player` so a periodic flush cannot interleave with a
    /// logout's save.
    pub async fn flush_dirty_saves(&self, auth: &AuthService) {
        let _persistence = self.persistence_lock.lock().await;
        self.save_item_ids(auth).await;
        self.flush_offline_stall_owners(auth).await;
        self.flush_weapon_enchant_failures(auth).await;
        self.flush_loot_tally(auth).await;
        self.flush_dungeon_kills(auth, None).await;
        self.flush_field_raid_events(auth).await;
        self.flush_statues(auth).await;

        let (dirty_player_ids, dirty_states) = self.collect_dirty_character_states().await;
        let (dirty_inventory_ids, dirty_inventories) = self.collect_dirty_inventory_states().await;
        let (dirty_skill_ids, dirty_skills) = self.collect_dirty_skill_states().await;
        let dirty_discoveries = self.take_pending_discovery_saves().await;
        if dirty_states.is_empty()
            && dirty_inventories.is_empty()
            && dirty_skills.is_empty()
            && dirty_discoveries.is_empty()
        {
            return;
        }

        let character_count = dirty_states.len();
        let inventory_count = dirty_inventories.len();
        let auth = auth.clone();
        let discoveries = dirty_discoveries.clone();
        let saved = flush_save(
            move || {
                auth.save_batch(
                    &dirty_states,
                    &dirty_inventories,
                    &dirty_skills,
                    &discoveries,
                    None,
                )?;
                info!(
                    "Batch-saved {} character state(s), {} inventory/inventories",
                    character_count, inventory_count
                );
                Ok(())
            },
            "dirty state",
        )
        .await;
        if !saved {
            self.restore_dirty_players(dirty_player_ids).await;
            self.restore_dirty_inventories(dirty_inventory_ids).await;
            self.restore_dirty_skills(dirty_skill_ids).await;
            self.restore_pending_discovery_saves(dirty_discoveries)
                .await;
        }
    }

    /// Register the player and queue their current world snapshot.
    pub async fn add_player(&self, mut player: Player) {
        // Normalize persisted legacy positions before they enter the spatial
        // index or are sent to clients.
        player.position.x = onlinerpg_shared::wrap_world_x(player.position.x);
        let player_id = player.id;
        let player_name = player.name.clone();
        let player_number = self.get_or_assign_player_number(&player_id).await;
        let player_position = player.position;

        {
            let mut players = self.players.write().await;
            self.combat_audit.observe(&player);
            self.goal_moves.register(player_id);
            players.insert(player_id, player.clone());
        }
        {
            let mut names = self.player_ids_by_name.write().await;
            names.insert(player_name.to_ascii_lowercase(), player_id);
        }
        self.insert_player_spatial_cell(&player_id, &player_position)
            .await;

        info!(
            "Player {} ({}) joined the game [#{}]",
            player_name, player_id, player_number
        );

        {
            let mut interest = self.interest_lock();
            if player.invisible {
                interest.set_hidden(player_id, true);
            }
            interest.publish_state(&ServerMessage::PlayerJoined { player });
        }
        self.reset_world_view(&player_id).await;
    }

    pub async fn remove_player(&self, player_id: &PlayerId) {
        self.close_bundle(player_id, None).await;
        self.end_admin_follows_of(player_id).await;
        self.stop_player_attack(player_id).await;
        self.auto_attacks.write().await.remove(player_id);
        self.bed_rest_started.write().await.remove(player_id);
        self.forget_goal_movement(player_id).await;
        self.player_action_versions.write().await.remove(player_id);
        self.music_performances.write().await.remove(player_id);
        self.end_dance_beat(player_id).await;
        self.dance_join_limits
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(player_id);
        self.remove_live_instrument(player_id).await;
        if !self.stall_owner_is_offline(player_id).await {
            self.remove_player_stall(player_id).await;
        }
        self.close_stall(player_id).await;
        self.remove_player_tip_hat(player_id).await;
        self.drop_player_trade(player_id, "They left.").await;
        self.last_player_attacks.write().await.remove(player_id);
        self.player_attack_holds.write().await.remove(player_id);
        self.interest_lock().set_health_viewer(*player_id, false);
        let dungeon_exit = {
            let players = self.players.read().await;
            players
                .get(player_id)
                .filter(|p| p.floor_level < 0)
                .map(|p| (p.floor_level, p.position))
        };
        if let Some((floor, position)) = dungeon_exit {
            self.handle_player_floor_change(player_id, floor, 0, &position, &position)
                .await;
        }

        // Release any trade-window holds: this player may have been shopping
        // with NPCs (free them if it was their last customer) or be a trading
        // NPC itself (forget its entry).
        self.clear_shops_for_player(player_id).await;

        let removed_player_number = {
            let mut id_state = self.id_state.write().await;
            id_state.player_numbers.remove(player_id)
        };

        let removed_player = {
            let mut players = self.players.write().await;
            self.combat_audit.logout(player_id);
            let removed = players.remove(player_id);
            self.goal_moves.remove(player_id);
            removed
        };
        if let Some(player) = &removed_player {
            let key = player.name.to_ascii_lowercase();
            let mut names = self.player_ids_by_name.write().await;
            // Guarded so a same-name replacement session keeps its entry.
            if names.get(&key) == Some(player_id) {
                names.remove(&key);
            }
        }

        // After the roster removal on purpose: party mutations hold the
        // players lock, so an in-flight accept lands before this sweep and
        // gets cleaned up instead of leaving a ghost member.
        self.clear_party_for_player(player_id).await;
        self.clear_buffs(player_id).await;

        if let Some(player) = removed_player {
            self.remove_player_spatial_cell(player_id, &player.position)
                .await;
            self.despawn_monsters_near(&player.position).await;
            info!(
                "Player {} ({}) left the game{}",
                player.name,
                player_id,
                removed_player_number
                    .map(|n| format!(" [#{}]", n))
                    .unwrap_or_default()
            );
            self.publish_subject_change(ServerMessage::PlayerLeft {
                player_id: *player_id,
            });
        } else {
            warn!("Attempted to remove non-existent player: {}", player_id);
        }
    }

    /// Ends the entry grace; true when it was still running.
    pub async fn mark_world_ready(&self, player_id: &PlayerId) -> bool {
        let mut players = self.players.write().await;
        players.get_mut(player_id).is_some_and(|player| {
            let loading = !player.is_ready(Self::now_ms());
            player.ready_at = 0;
            loading
        })
    }

    pub(super) async fn clear_player_movement(&self, id: &PlayerId, _reason: &'static str) {
        self.cancel_goal_movement(id).await;
    }

    pub async fn tick_player_movement(&self, _dt: f32) {
        self.validate_mounts().await;
        self.tick_goal_movement().await;
    }

    /// Serialize trusted relocations with movement.
    pub(super) async fn apply_player_position(
        &self,
        player_id: &PlayerId,
        new_position: Position,
        new_rotation: f32,
        floor_level: i8,
        update_msg: ServerMessage,
    ) {
        let Some(mut movement) = self
            .lock_player_movement(*player_id, &[new_position], 0.0, false, None)
            .await
        else {
            return;
        };
        self.cancel_goal_movement_locked(player_id, &mut movement.state)
            .await;
        let (old_position, old_floor, moved_player) = {
            let mut players = self.players.write().await;
            let Some(player) = players.get_mut(player_id) else {
                warn!("Attempted to move non-existent player: {}", player_id);
                return;
            };
            let old_position = player.position;
            let old_floor = player.floor_level;
            player.position = new_position;
            player.rotation = new_rotation;
            player.floor_level = floor_level;
            player.object_type = None;
            player.object_id = None;
            (old_position, old_floor, player.clone())
        };
        drop(movement.regions);
        self.update_bed_rest(&moved_player).await;
        self.music_performances.write().await.remove(player_id);
        self.end_dance_beat(player_id).await;
        let left_strum =
            movement.player.object_type.as_deref() == Some(onlinerpg_shared::messages::MUSIC_EMOTE);
        if movement.player.object_type.is_some() {
            let mut standing = movement.player;
            standing.object_type = None;
            standing.object_id = None;
            self.publish_nearby(
                &old_position,
                old_floor,
                super::player_interaction::interaction_message(&standing),
                None,
            )
            .await;
        }
        self.finish_position_update(player_id, old_position, old_floor, moved_player, update_msg)
            .await;
        drop(movement.state);
        if left_strum {
            self.interrupt_battle_hymn(player_id).await;
        }
    }

    /// Update spatial state, dungeon occupancy, and nearby clients after relocation.
    pub(super) async fn finish_position_update(
        &self,
        player_id: &PlayerId,
        old_position: Position,
        old_floor: i8,
        moved_player: Player,
        update_msg: ServerMessage,
    ) {
        if old_position != moved_player.position || old_floor != moved_player.floor_level {
            self.cancel_fishing_if_active(player_id).await;
            self.cancel_grill_if_active(player_id).await;
            self.cancel_mining_if_active(player_id).await;
            if moved_player.object_type.as_deref() != Some(onlinerpg_shared::messages::MUSIC_EMOTE)
            {
                self.remove_live_instrument(player_id).await;
            }
        }
        let new_position = moved_player.position;
        let floor_level = moved_player.floor_level;
        self.move_player_spatial_cell(player_id, &old_position, &new_position)
            .await;
        self.mark_dirty(player_id).await;
        // Rotation-only moves are exempt: markers draw x/z and floor.
        if old_position.x != new_position.x
            || old_position.z != new_position.z
            || old_floor != floor_level
        {
            self.mark_party_position_dirty(player_id).await;
        }
        if old_position != new_position {
            self.check_dungeon_discovery(player_id, &new_position).await;
        }
        let changed_dungeon = old_floor < 0
            && floor_level < 0
            && self
                .dungeon_defs
                .entrance_at(old_position.x, old_position.z)
                .zip(
                    self.dungeon_defs
                        .entrance_at(new_position.x, new_position.z),
                )
                .is_some_and(|(old, new)| old.id != new.id);
        if old_floor != floor_level || changed_dungeon {
            self.handle_player_floor_change(
                player_id,
                old_floor,
                floor_level,
                &old_position,
                &new_position,
            )
            .await;
            self.notify_mercenary_floor_change(player_id).await;
        }
        self.fanout_player_position_update(
            player_id,
            &old_position,
            old_floor,
            &moved_player,
            update_msg,
        )
        .await;
    }

    /// A walkable spot on a small ring beside `center` for a teleport
    /// arrival, golden-angle-seeded by the mover's id so simultaneous
    /// arrivals don't stack.
    pub(crate) fn arrival_beside(&self, mover: &PlayerId, center: &Position) -> Position {
        let angle = (mover.get() % 360) as f32 * GOLDEN_ANGLE_RAD;
        self.open_spot_beside(center, angle, ARRIVAL_RING_RADIUS)
    }

    /// A walkable spot at `angle` from `center`, X wrapped to the canonical
    /// range (callers store it directly). A blocked spot (dungeon walls run
    /// 1m from a corridor's center) retries at half radius and finally lands
    /// on `center` itself — a walkable cell by construction.
    pub(crate) fn open_spot_beside(&self, center: &Position, angle: f32, radius: f32) -> Position {
        let cache = self.passability_read();
        let cell_floor = super::passability::authoritative_floor(&cache, center);
        for radius in [radius, radius * 0.5] {
            let candidate = Position {
                x: wrap_world_x(center.x + angle.cos() * radius),
                y: center.y,
                z: center.z + angle.sin() * radius,
            };
            if super::passability::wrapped_block_info(
                &cache,
                center.x,
                center.z,
                candidate.x,
                candidate.z,
                cell_floor,
                center.y,
            )
            .is_none()
            {
                return candidate;
            }
        }
        *center
    }

    pub async fn debug_teleport_player(&self, player_id: &PlayerId, mut position: Position) {
        if !position.is_finite() {
            warn!("Rejected non-finite debug teleport for player {player_id}");
            return;
        }
        let Some((previous, rotation, previous_floor)) = self.get_player_position(player_id).await
        else {
            return;
        };
        position.x = wrap_world_x(position.x);
        let floor_level = self.dungeon_floor_for_position(&position).await;
        if floor_level == 0 {
            let ground = match self
                .height_sampler
                .sample_height(position.x, position.z)
                .await
            {
                Ok(height) if height.is_finite() => height,
                _ => {
                    self.send_system_message(player_id, "Destination terrain could not be loaded.")
                        .await;
                    self.teleport_player(player_id, previous, rotation, previous_floor)
                        .await;
                    return;
                }
            };
            let floor = onlinerpg_shared::pathfinding::get_floor_y_base(
                &self.passability_read(),
                position.x,
                position.z,
                0,
            )
            .unwrap_or(ground);
            position.y = position.y.max(ground).max(floor);
        }
        self.teleport_player(player_id, position, rotation, floor_level)
            .await;
    }

    pub async fn teleport_player(
        &self,
        player_id: &PlayerId,
        mut new_position: Position,
        new_rotation: f32,
        new_floor_level: i8,
    ) {
        // A NaN position would poison the SQLite save batch for everyone.
        if !(new_position.is_finite() && new_rotation.is_finite()) {
            warn!("Rejected non-finite teleport for player {player_id}");
            return;
        }
        new_position.x = wrap_world_x(new_position.x);
        self.stop_bed_rest(player_id).await;
        self.apply_player_position(
            player_id,
            new_position,
            new_rotation,
            new_floor_level,
            ServerMessage::PlayerTeleported {
                player_id: *player_id,
                position: new_position,
                rotation: new_rotation,
                floor_level: new_floor_level,
            },
        )
        .await;
        self.void_summons_aimed_at(player_id).await;
    }

    /// Put a player at the world spawn on the surface.
    pub async fn teleport_to_town(&self, player_id: &PlayerId) {
        let spawn = &world_config().spawn_position;
        self.teleport_player(player_id, spawn.position(), spawn.rotation, 0)
            .await;
    }

    /// Wake the dead in the inn's sick room: lying in the first free bed, or
    /// standing beside them when every bed is taken.
    pub async fn respawn_player(&self, player_id: &PlayerId) {
        self.respawn_player_with(player_id, None).await;
    }

    /// Wake the dead at `shelter`, or in the inn's sick room without one.
    pub(super) async fn respawn_player_with(
        &self,
        player_id: &PlayerId,
        shelter: Option<super::respawn_shelter::ShelterSpot>,
    ) {
        self.clear_stone_corpse(player_id).await;
        let respawn = &world_config().respawn;
        let npc_spawn = self
            .official_npc_def(player_id)
            .await
            .and_then(|def| self.npc_respawn_schedule(&def.npc_name));
        let mut destinations = vec![respawn.position()];
        if let Some(entry) = &npc_spawn {
            destinations.push(Position {
                x: entry.pos[0],
                y: entry.pos[1],
                z: entry.pos[2],
            });
        }
        destinations.extend(self.respawn_beds().iter().map(|bed| Position {
            x: bed.x,
            y: bed.y,
            z: bed.z,
        }));
        let shelter = shelter.filter(|_| npc_spawn.is_none());
        destinations.extend(shelter.map(|spot| spot.position));
        let Some(mut movement) = self
            .lock_player_movement(*player_id, &destinations, 0.0, true, None)
            .await
        else {
            return;
        };
        self.cancel_goal_movement_locked(player_id, &mut movement.state)
            .await;
        let (old_floor, old_position, player) = {
            let mut players = self.players.write().await;
            let Some(player) = players.get(player_id) else {
                warn!("Attempted to respawn non-existent player: {}", player_id);
                return;
            };
            if player.health > 0 {
                info!(
                    "Ignored respawn request for alive player {} ({}) HP: {}/{}",
                    player.name, player.id, player.health, player.max_health
                );
                return;
            }
            let beds = self.respawn_beds();
            let taken: Vec<u32> = players
                .values()
                .filter(|p| p.id != *player_id)
                .filter(|p| !p.object_type.as_deref().is_some_and(is_estate_storage_item))
                .filter_map(|p| p.object_id)
                .collect();
            let free_bed = beds.iter().find(|bed| !taken.contains(&bed.id));
            let shelter_cot = shelter.and_then(|spot| spot.cot).filter(|id| {
                !players.values().any(|other| {
                    other.id != *player_id
                        && other.object_type.as_deref() == Some(AID_COT)
                        && other.object_id == Some(*id)
                })
            });
            let player = players.get_mut(player_id).expect("looked up above");
            let old_health = player.health;
            self.delay_mana_regeneration(player_id).await;
            player.health = player.max_health;
            self.combat_audit.health(old_health, player, "respawn");
            let old_floor = player.floor_level;
            let old_position = player.position;
            player.floor_level = respawn.floor_level;
            match (npc_spawn.as_ref(), shelter, free_bed) {
                (None, Some(spot), _) => {
                    player.position = spot.position;
                    player.rotation = spot.rotation;
                    player.floor_level = spot.floor_level;
                    player.object_type = shelter_cot.map(|_| AID_COT.to_string());
                    player.object_id = shelter_cot;
                }
                (Some(entry), ..) => {
                    player.position = Position {
                        x: entry.pos[0],
                        y: entry.pos[1],
                        z: entry.pos[2],
                    };
                    player.floor_level = entry.floor_level as i8;
                    player.rotation = entry.rotation.to_radians();
                    player.object_type = None;
                    player.object_id = None;
                }
                (None, None, Some(bed)) => {
                    player.position = Position {
                        x: bed.x,
                        y: bed.y,
                        z: bed.z,
                    };
                    player.rotation = bed.rotation_deg.to_radians();
                    player.object_type = Some(bed.type_id.clone());
                    player.object_id = Some(bed.id);
                }
                (None, None, None) => {
                    player.position = respawn.position();
                    player.rotation = respawn.rotation_deg.to_radians();
                    player.object_type = None;
                    player.object_id = None;
                }
            }
            self.update_bed_rest(player).await;
            (old_floor, old_position, player.clone())
        };

        drop(movement.regions);
        self.end_dance_beat(player_id).await;
        info!("Player {} ({}) respawned", player.name, player.id);
        let update_msg = ServerMessage::PlayerRespawned {
            player: player.clone(),
        };
        self.finish_position_update(
            player_id,
            old_position,
            old_floor,
            player.clone(),
            update_msg,
        )
        .await;
        self.start_soup_clock(player_id).await;
        self.call_sickbed_maids(&player).await;
        self.reset_hunger_on_respawn(player_id).await;
        self.mark_party_vitals_dirty(player_id).await;
    }

    /// Revive a defeated player where they fell with `hp_percent` of their
    /// max HP. Position, floor and the already-applied death penalty stay, so
    /// this only announces the new HP — no AOI move. Returns false when the
    /// player is alive or unknown.
    pub async fn revive_in_place(&self, player_id: &PlayerId, hp_percent: u32) -> bool {
        self.clear_stone_corpse(player_id).await;
        let revived = {
            let mut players = self.players.write().await;
            let Some(player) = players.get_mut(player_id).filter(|p| p.health == 0) else {
                return false;
            };
            self.delay_mana_regeneration(player_id).await;
            player.health = (player.max_health * hp_percent / 100).max(1);
            self.combat_audit.health(0, player, "revive");
            // Viewers re-apply the respawned pose, so a dance must go first.
            if player
                .object_type
                .as_deref()
                .is_some_and(super::dance::is_looping_emote)
            {
                player.object_type = None;
                player.object_id = None;
            }
            player.clone()
        };
        info!("Player {} ({}) revived in place", revived.name, revived.id);
        self.start_soup_clock(player_id).await;
        self.mark_dirty(player_id).await;
        self.mark_party_vitals_dirty(player_id).await;
        self.end_dance_beat(player_id).await;
        let (position, floor_level) = (revived.position, revived.floor_level);
        self.publish_nearby(
            &position,
            floor_level,
            ServerMessage::PlayerRespawned { player: revived },
            None,
        )
        .await;
        true
    }

    pub async fn get_player_position(&self, player_id: &PlayerId) -> Option<(Position, f32, i8)> {
        let players = self.players.read().await;
        players
            .get(player_id)
            .map(|p| (p.position, p.rotation, p.floor_level))
    }

    /// Attacking breaks the cloak's invisibility until it is put on again.
    pub(super) fn reveal_locked(&self, player: &mut Player) -> bool {
        if !player.invisible {
            return false;
        }
        player.invisible = false;
        self.interest_lock().set_hidden(player.id, false);
        true
    }

    pub(super) async fn reveal(&self, player_id: &PlayerId) {
        if !self
            .players
            .read()
            .await
            .get(player_id)
            .is_some_and(|p| p.invisible)
        {
            return;
        }
        let revealed = self
            .players
            .write()
            .await
            .get_mut(player_id)
            .is_some_and(|player| self.reveal_locked(player));
        if revealed {
            self.notify_invisibility(player_id, false).await;
        }
    }

    pub(super) async fn notify_invisibility(&self, player_id: &PlayerId, invisible: bool) {
        self.send_direct_message(player_id, ServerMessage::InvisibilityChanged { invisible })
            .await;
    }

    /// Stethoscope wearers see other players' exact HP.
    pub(crate) fn sync_health_viewer(&self, player_id: &PlayerId, inventory: &PlayerInventory) {
        self.interest_lock()
            .set_health_viewer(*player_id, Self::wears_stethoscope(inventory));
    }

    /// The gear others see on this player, cape shown with its family emblem.
    pub async fn shown_gear(
        &self,
        player_id: &PlayerId,
        inventory: &PlayerInventory,
    ) -> VisibleEquipment {
        let mut gear = inventory.visible_equipment();
        gear.cover_cape(self.family_emblem_of(player_id).await);
        gear
    }

    /// Broadcast changed gear, including armor and cape customization.
    pub async fn set_player_gear(&self, player_id: &PlayerId, inventory: &PlayerInventory) {
        let gear = self.shown_gear(player_id, inventory).await;
        let max_hp_per_level = self.equipped_max_health_per_level(inventory);
        let cloaked = self.wears_invisibility(inventory);
        self.sync_health_viewer(player_id, inventory);
        let changed = {
            let mut players = self.players.write().await;
            let Some(player) = players.get_mut(player_id) else {
                return;
            };
            let mut health_changed = false;
            // Equipping never heals; unequipping clamps to the lower max.
            if player.max_health_per_level != max_hp_per_level {
                player.max_health_per_level = max_hp_per_level;
                player.refresh_max_health();
                let old_health = player.health;
                player.health = player.health.min(player.max_health);
                if player.health != old_health {
                    self.combat_audit.health(old_health, player, "max_hp_gear");
                }
                self.interest_lock().refresh_player(player);
                self.publish_subject_change(ServerMessage::PlayerHealthUpdate {
                    player_id: *player_id,
                    health: player.health,
                    max_health: player.max_health,
                });
                health_changed = true;
            }
            // Only a new back item re-cloaks: dye and transfer kits keep the id.
            let invisibility_changed = player.gear.back != gear.back && player.invisible != cloaked;
            if invisibility_changed {
                player.invisible = cloaked;
                self.interest_lock().set_hidden(*player_id, cloaked);
            }
            let gear_changed = if player.gear != gear {
                player.gear = gear.clone();
                Some(ServerMessage::PlayerGearChanged {
                    player_id: *player_id,
                    gear,
                })
            } else {
                None
            };
            if gear_changed.is_none() && !health_changed {
                return;
            }
            (
                player.position,
                player.floor_level,
                gear_changed,
                health_changed,
                invisibility_changed,
            )
        };

        let (position, floor_level, gear_changed, health_changed, invisibility_changed) = changed;
        if invisibility_changed {
            self.notify_invisibility(player_id, cloaked).await;
        }
        if health_changed {
            self.mark_dirty(player_id).await;
            self.mark_party_vitals_dirty(player_id).await;
        }
        if let Some(message) = gear_changed {
            self.publish_nearby(&position, floor_level, message, Some(player_id))
                .await;
        }
    }

    /// End a pose without requiring StopInteraction from the client.
    pub(super) async fn clear_player_pose(&self, player_id: &PlayerId, source: &str) {
        let posed = {
            let players = self.players.read().await;
            players
                .get(player_id)
                .and_then(|p| Some((p.object_type.clone()?, p.name.clone(), p.client_kind)))
        };
        let Some((object_type, name, client_kind)) = posed else {
            return;
        };
        info!("Player {name} ({client_kind:?}) left pose {object_type} on {source}");
        self.set_player_interaction(player_id, None, None).await;
    }

    pub async fn mark_dirty(&self, player_id: &PlayerId) {
        let mut dirty = self.dirty_players.write().await;
        dirty.insert(*player_id);
    }

    async fn restore_dirty_players(&self, ids: Vec<PlayerId>) {
        if !ids.is_empty() {
            self.dirty_players.write().await.extend(ids);
        }
    }

    pub async fn remove_dirty(&self, player_id: &PlayerId) {
        let mut dirty = self.dirty_players.write().await;
        dirty.remove(player_id);
    }

    pub async fn collect_dirty_character_states(&self) -> (Vec<PlayerId>, Vec<CharacterSaveData>) {
        let dirty_ids: Vec<PlayerId> = {
            let mut dirty = self.dirty_players.write().await;
            dirty.drain().collect()
        };

        if dirty_ids.is_empty() {
            return (Vec::new(), Vec::new());
        }

        let players = self.players.read().await;
        let player_chars = self.player_characters.read().await;
        let xp_recovery = self.xp_recovery.read().await;
        let gold_map = self.player_gold.read().await;
        let hunger = self.hunger.read().await;

        let inventories = self.inventories.read().await;
        let mana = self.mana.read().await;
        let mut result = Vec::with_capacity(dirty_ids.len());
        let dungeon_epoch = self.dungeon_save_epoch().await;
        for pid in &dirty_ids {
            if let (Some(player), Some((xp, _))) = (players.get(pid), player_chars.get(pid)) {
                let gold = gold_map.get(pid).copied().unwrap_or(0);
                let satiation = super::hunger::satiation_for_save(&hunger, pid);
                let ammo = inventories.get(pid).and_then(|inv| inv.active_ammo.clone());
                result.push(build_save_data(
                    player,
                    pid.character_id(),
                    *xp,
                    gold,
                    satiation,
                    super::hunger::bill_for_save(&hunger, pid),
                    super::hunger::lasting_buff_for_save(&hunger, pid),
                    ammo,
                    mana.get(pid).map(|data| data.mana),
                    dungeon_epoch,
                    Self::xp_recovery_for_save(&xp_recovery, pid),
                ));
            }
        }

        (dirty_ids, result)
    }

    pub async fn get_player_save_data(&self, player_id: &PlayerId) -> Option<CharacterSaveData> {
        let players = self.players.read().await;
        let player_chars = self.player_characters.read().await;
        let xp_recovery = Self::xp_recovery_for_save(&*self.xp_recovery.read().await, player_id);
        let gold_map = self.player_gold.read().await;
        let hunger = self.hunger.read().await;

        let player = players.get(player_id)?;
        let (xp, _) = player_chars.get(player_id)?;
        let gold = gold_map.get(player_id).copied().unwrap_or(0);
        let satiation = super::hunger::satiation_for_save(&hunger, player_id);
        let lasting_buff = super::hunger::lasting_buff_for_save(&hunger, player_id);
        let ammo = self
            .inventories
            .read()
            .await
            .get(player_id)
            .and_then(|inv| inv.active_ammo.clone());

        let mana = self.mana.read().await.get(player_id).map(|data| data.mana);
        let dungeon_epoch = self.dungeon_save_epoch().await;
        Some(build_save_data(
            player,
            player_id.character_id(),
            *xp,
            gold,
            satiation,
            super::hunger::bill_for_save(&hunger, player_id),
            lasting_buff,
            ammo,
            mana,
            dungeon_epoch,
            xp_recovery,
        ))
    }

    async fn insert_player_spatial_cell(&self, player_id: &PlayerId, position: &Position) {
        self.player_spatial_cells
            .write()
            .await
            .insert(*player_id, position);
    }

    async fn remove_player_spatial_cell(&self, player_id: &PlayerId, position: &Position) {
        self.player_spatial_cells
            .write()
            .await
            .remove(player_id, position);
    }

    async fn move_player_spatial_cell(
        &self,
        player_id: &PlayerId,
        old_position: &Position,
        new_position: &Position,
    ) {
        // Most moves stay inside one cell. Checking before taking the lock keeps
        // them off the write guard every mover on the server shares.
        if super::SpatialCell::from_position(old_position)
            == super::SpatialCell::from_position(new_position)
        {
            return;
        }
        self.player_spatial_cells
            .write()
            .await
            .moved(player_id, old_position, new_position);
    }

    async fn fanout_player_position_update(
        &self,
        player_id: &PlayerId,
        old_position: &Position,
        old_floor: i8,
        player: &Player,
        update_msg: ServerMessage,
    ) {
        self.interest_lock()
            .publish_player_movement(player, *old_position, old_floor, update_msg);
        self.reconcile_view(player_id).await;
        self.despawn_monsters_near(old_position).await;
        let stall_strayed = self
            .stalls
            .read()
            .await
            .get(player_id)
            .is_some_and(|entry| {
                entry
                    .stall
                    .strayed_from(&player.position, player.floor_level)
            });
        if stall_strayed {
            self.pack_up_strayed_stall(player_id).await;
        }
        let hat_strayed = self
            .tip_hats
            .read()
            .await
            .get(player_id)
            .is_some_and(|hat| hat.strayed_from(&player.position, player.floor_level));
        if hat_strayed {
            self.pack_up_strayed_tip_hat(player_id).await;
        }
    }

    pub async fn player_ids_within_position(
        &self,
        position: &Position,
        floor_level: i8,
        radius: f32,
    ) -> Vec<PlayerId> {
        self.players_within_position(position, floor_level, radius, None)
            .await
            .into_iter()
            .map(|(player_id, _)| player_id)
            .collect()
    }

    /// As `player_ids_within_position`, but keeping the squared distance and
    /// skipping one player — what an ownership handoff needs to pick the
    /// nearest candidate that is not the one leaving.
    pub(super) async fn players_within_position(
        &self,
        position: &Position,
        floor_level: i8,
        radius: f32,
        skip: Option<&PlayerId>,
    ) -> Vec<(PlayerId, f32)> {
        let radius_sq = radius * radius;
        let players = self.players.read().await;
        let cells = self.player_spatial_cells.read().await;
        let mut found: HashMap<PlayerId, f32> = HashMap::new();

        for player_id in cells.keys_near(position, radius) {
            if skip == Some(player_id) {
                continue;
            }
            let Some(player) = players.get(player_id) else {
                continue;
            };

            let dist_sq = position.dist_xz_sq(&player.position);
            if player.floor_level == floor_level && dist_sq <= radius_sq {
                found.insert(*player_id, dist_sq);
            }
        }

        found.into_iter().collect()
    }

    #[cfg(test)]
    pub async fn player_ids_within(&self, player_id: &PlayerId, radius: f32) -> Vec<PlayerId> {
        let (position, floor_level) = {
            let players = self.players.read().await;
            let Some(player) = players.get(player_id) else {
                return Vec::new();
            };
            (player.position, player.floor_level)
        };

        self.player_ids_within_position(&position, floor_level, radius)
            .await
    }

    #[allow(dead_code)]
    pub async fn get_player_count(&self) -> usize {
        self.players.read().await.len()
    }

    #[allow(dead_code)]
    pub async fn get_all_players(&self) -> HashMap<PlayerId, Player> {
        self.players.read().await.clone()
    }
}
