//! Kills counted toward a dungeon's title (doc/TITLES.md). Counts live in
//! memory and reach the database in batches; the title itself is written at
//! once.

use std::collections::HashMap;

use onlinerpg_shared::dungeon::DungeonEntranceDef;
use onlinerpg_shared::ServerMessage;
use tracing::warn;

use crate::auth::AuthService;
use crate::title_defs;
use crate::types::PlayerId;

use super::GameState;

/// `(character_id, entrance_id)` → total kills.
pub(crate) type DungeonKillSaves = HashMap<(i64, String), u32>;

impl GameState {
    /// Seed the saved counts at entry, with any still waiting to be saved.
    pub async fn set_dungeon_kills(
        &self,
        player_id: &PlayerId,
        character_id: i64,
        saved: Vec<(String, u32)>,
    ) {
        let mut kills: HashMap<String, u32> = saved.into_iter().collect();
        for ((id, entrance_id), pending) in self.pending_dungeon_kills.read().await.iter() {
            if *id == character_id {
                let count = kills.entry(entrance_id.clone()).or_default();
                *count = (*count).max(*pending);
            }
        }
        self.dungeon_kills.write().await.insert(*player_id, kills);
    }

    pub(super) async fn remove_dungeon_kills(&self, player_id: &PlayerId) {
        self.dungeon_kills.write().await.remove(player_id);
    }

    /// Credit `player_id` with a kill and grant the title it completes.
    pub(super) async fn count_dungeon_kill(
        &self,
        player_id: &PlayerId,
        dungeon: &DungeonEntranceDef,
        auth: Option<&AuthService>,
    ) {
        let Some((def, goal)) = title_defs::dungeon_kill_title(&dungeon.id) else {
            return;
        };
        let Some(character_id) = self.eligible_title_character_id(player_id).await else {
            return;
        };
        let kills = {
            let mut all = self.dungeon_kills.write().await;
            let count = all
                .entry(*player_id)
                .or_default()
                .entry(dungeon.id.clone())
                .or_insert(0);
            *count = count.saturating_add(1);
            *count
        };
        self.pending_dungeon_kills
            .write()
            .await
            .insert((character_id, dungeon.id.clone()), kills);
        self.send_direct_message(
            player_id,
            ServerMessage::DungeonKills {
                entrance_id: dungeon.id.clone(),
                kills,
            },
        )
        .await;
        if kills < goal {
            return;
        }
        let earned = self
            .player_titles
            .read()
            .await
            .get(player_id)
            .is_some_and(|titles| titles.contains(&def.id));
        if !earned {
            let game_state = self.clone();
            let auth = auth.cloned();
            tokio::spawn(async move {
                game_state
                    .grant_title(character_id, &def.id, auth.as_ref())
                    .await;
            });
        }
    }

    pub(super) async fn send_dungeon_kills(&self, player_id: &PlayerId, entrance_id: &str) {
        if title_defs::dungeon_kill_title(entrance_id).is_none() {
            return;
        }
        let kills = self
            .dungeon_kills
            .read()
            .await
            .get(player_id)
            .and_then(|counts| counts.get(entrance_id).copied())
            .unwrap_or(0);
        self.send_direct_message(
            player_id,
            ServerMessage::DungeonKills {
                entrance_id: entrance_id.to_string(),
                kills,
            },
        )
        .await;
    }

    /// Save the counts waiting for `character_id`, or everyone's.
    pub(super) async fn flush_dungeon_kills(&self, auth: &AuthService, character_id: Option<i64>) {
        let saves: DungeonKillSaves = {
            let mut pending = self.pending_dungeon_kills.write().await;
            match character_id {
                None => std::mem::take(&mut *pending),
                Some(id) => pending.extract_if(|key, _| key.0 == id).collect(),
            }
        };
        if saves.is_empty() {
            return;
        }
        let rows = saves.clone();
        let auth = auth.clone();
        if let Err(error) = super::auth_db(move || auth.save_dungeon_kills(&rows)).await {
            warn!("Dungeon kill save failed: {error}");
            let mut pending = self.pending_dungeon_kills.write().await;
            for (key, kills) in saves {
                let count = pending.entry(key).or_insert(0);
                *count = (*count).max(kills);
            }
        }
    }

    pub(super) async fn discard_pending_dungeon_kills(&self, character_id: i64) {
        self.pending_dungeon_kills
            .write()
            .await
            .retain(|(id, _), _| *id != character_id);
    }
}
