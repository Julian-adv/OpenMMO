//! Tip hats are temporary, one per performer.

use onlinerpg_shared::tip_hat::TipHat;
use onlinerpg_shared::{PlayerId, ServerMessage};

use super::localization::format_copper;
use super::GameState;

/// Keep the hat close to the performer, clear of nearby windows.
const TIP_HAT_PLACEMENT_M: f32 = 1.0;

/// Allow a step while the tipping dialog is open.
const MAX_TIP_DISTANCE_M: f32 = 5.0;

impl GameState {
    /// Place or retrieve the hat without consuming the item.
    pub(super) async fn toggle_tip_hat(&self, player_id: &PlayerId) {
        if self.remove_player_tip_hat(player_id).await {
            self.send_system_message(player_id, "You pick your tip hat back up.")
                .await;
            return;
        }
        if self
            .reject_if_defeated(player_id, "You can't set a tip hat down while defeated")
            .await
        {
            return;
        }
        let Some((placement, floor_level)) = self
            .outdoor_placement(
                player_id,
                TIP_HAT_PLACEMENT_M,
                "You can only set a tip hat down outdoors",
                "You can't set a tip hat down in water",
            )
            .await
        else {
            return;
        };
        let Some((owner_name, rotation, accepts_song_requests)) = ({
            let players = self.players.read().await;
            players.get(player_id).map(|p| {
                (
                    p.name.clone(),
                    p.rotation,
                    p.is_official_npc && p.class == onlinerpg_shared::CharacterClass::Bard,
                )
            })
        }) else {
            return;
        };
        let tip_hat = TipHat {
            id: self.next_instance_id().await,
            owner: *player_id,
            owner_name,
            position: placement,
            rotation,
            floor_level,
            accepts_song_requests,
        };
        self.tip_hats
            .write()
            .await
            .insert(*player_id, tip_hat.clone());
        self.publish_nearby(
            &placement,
            floor_level,
            ServerMessage::TipHatPlaced { tip_hat },
            None,
        )
        .await;
        self.send_system_message(player_id, "You set your tip hat down.")
            .await;
    }

    /// Remove `player_id`'s hat if any, announcing it to the area. Also the
    /// logout path, so it says nothing to the owner itself.
    pub(super) async fn remove_player_tip_hat(&self, player_id: &PlayerId) -> bool {
        let Some(tip_hat) = self.tip_hats.write().await.remove(player_id) else {
            return false;
        };
        self.publish_nearby(
            &tip_hat.position,
            tip_hat.floor_level,
            ServerMessage::TipHatRemoved {
                tip_hat_id: tip_hat.id,
            },
            None,
        )
        .await;
        true
    }

    pub(super) async fn pack_up_strayed_tip_hat(&self, player_id: &PlayerId) {
        if self.remove_player_tip_hat(player_id).await {
            self.send_system_message(player_id, "You leave your tip hat behind and pick it up.")
                .await;
        }
    }

    async fn transfer_tip(
        &self,
        tipper: &PlayerId,
        owner: &PlayerId,
        amount: i64,
    ) -> Result<(i64, i64), &'static str> {
        let mut gold = self.player_gold.write().await;
        let [Some(from), Some(to)] = gold.get_disjoint_mut([tipper, owner]) else {
            return Err("Could not transfer this tip.");
        };
        if *from < amount {
            return Err("Not enough gold");
        }
        *to = to
            .checked_add(amount)
            .ok_or("Could not transfer this tip.")?;
        *from -= amount;
        Ok((*from, *to))
    }

    /// Drop `amount` copper into someone else's hat.
    pub async fn tip_hat_tip(
        &self,
        player_id: &PlayerId,
        hat_id: u64,
        amount: i64,
        song: Option<&str>,
    ) {
        if amount <= 0 {
            return;
        }
        let Some(hat) = ({
            let tip_hats = self.tip_hats.read().await;
            tip_hats.values().find(|h| h.id == hat_id).cloned()
        }) else {
            self.send_system_message(player_id, "That tip hat is gone.")
                .await;
            return;
        };
        if hat.owner == *player_id {
            self.send_system_message(player_id, "Tipping yourself pays nothing.")
                .await;
            return;
        }
        let Some((position, _, floor_level, tipper_name)) = self.player_pose(player_id).await
        else {
            return;
        };
        if floor_level != hat.floor_level
            || hat.position.dist_xz_sq(&position) > MAX_TIP_DISTANCE_M * MAX_TIP_DISTANCE_M
        {
            self.send_system_message(player_id, "You're too far from that tip hat.")
                .await;
            return;
        }

        let track = if let Some(song) = song {
            if !hat.accepts_song_requests {
                self.send_system_message(player_id, "This performer isn't taking song requests.")
                    .await;
                return;
            }
            let Some(track) = crate::bgm_defs::bgm_defs()
                .resolve(song)
                .filter(|_| !song.trim().is_empty())
            else {
                self.send_system_message(player_id, "No such song.").await;
                return;
            };
            Some(track)
        } else {
            None
        };

        let (tipper_balance, owner_balance) =
            match self.transfer_tip(player_id, &hat.owner, amount).await {
                Ok(balances) => balances,
                Err(reason) => return self.send_system_message(player_id, reason).await,
            };
        tracing::info!(target: "gold_audit", action = "tip", tipper = tipper_name,
            owner = hat.owner_name, copper = amount, tipper_id = %player_id,
            owner_id = %hat.owner, hat_id, tipper_balance, owner_balance,
            song_request = track.is_some(), "tip hat transfer");
        self.dirty_players
            .write()
            .await
            .extend([*player_id, hat.owner]);
        self.send_gold_update(player_id).await;
        self.send_gold_update(&hat.owner).await;
        self.send_direct_message(&hat.owner, ServerMessage::GoldGained { amount })
            .await;

        if let Some(track) = track {
            self.send_direct_message(
                &hat.owner,
                ServerMessage::SongRequested {
                    requester_name: tipper_name.clone(),
                    track: track.to_string(),
                },
            )
            .await;
        }

        let owner_name = hat.owner_name;
        let amount = format_copper(amount);
        let request_note = track.map_or_else(String::new, |track| {
            format!(" Requested \"{track}\". Songs are played in request order.")
        });
        self.send_system_message(
            player_id,
            format!("You drop {amount} into {owner_name}'s tip hat.{request_note}"),
        )
        .await;
        self.send_system_message(
            &hat.owner,
            format!("{tipper_name} drops {amount} into your tip hat."),
        )
        .await;
    }
}
