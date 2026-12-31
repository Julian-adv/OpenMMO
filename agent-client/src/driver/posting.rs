//! A hired official maid's estate post (doc/MAID_HIRE.md): her schedule while
//! the contract runs, and where she stands to reach the pot and the cots.

use std::sync::Arc;

use onlinerpg_shared::estate_storage::INTERACTION_RANGE;
use onlinerpg_shared::maid::{MaidPosting, MaidSpot, MAID_SOUP};
use onlinerpg_shared::occupancy::BODY_RADIUS_M;
use onlinerpg_shared::pathfinding::is_circle_blocked_on_floor;
use onlinerpg_shared::schedule::ScheduleEntry;
use onlinerpg_shared::ClientMessage;
use tokio::sync::{oneshot, Mutex};
use tokio::time::{timeout, Duration};
use tracing::warn;

use super::{execute, movement, BedsideSoup, Visit};
use crate::geom::PlanarDelta;
use crate::state::{PendingSoup, SharedState};

fn beside(s: &SharedState, spot: &MaidSpot, gap: f32, label: &str) -> Option<ScheduleEntry> {
    let (sin, cos) = spot.rotation_deg.to_radians().sin_cos();
    let pos = spot.position;
    let preferred = (pos.x + cos * gap, pos.z - sin * gap);
    let floor = u8::try_from(spot.floor_level).unwrap_or(0);
    let world = s.world_cache.read().unwrap();
    let house = world.house_at(pos.x, pos.z, spot.floor_level);
    let usable = |(x, z): (f32, f32)| {
        (x - pos.x).powi(2) + (z - pos.z).powi(2) <= INTERACTION_RANGE.powi(2)
            && world.house_at(x, z, spot.floor_level) == house
            && world.is_walkable(x, z, floor)
            && !is_circle_blocked_on_floor(
                world.passability_cache(),
                x,
                z,
                BODY_RADIUS_M,
                floor,
                None,
            )
    };
    let (x, z) = if usable(preferred) {
        preferred
    } else {
        let distance_sq =
            |&(x, z): &(f32, f32)| (x - preferred.0).powi(2) + (z - preferred.1).powi(2);
        let r = INTERACTION_RANGE.ceil() as i32;
        let (cx, cz) = (pos.x.floor() + 0.5, pos.z.floor() + 0.5);
        let mut cells: Vec<_> = (-r..=r)
            .flat_map(|dz| (-r..=r).map(move |dx| (cx + dx as f32, cz + dz as f32)))
            .collect();
        cells.sort_unstable_by(|a, b| distance_sq(a).total_cmp(&distance_sq(b)));
        cells.into_iter().find(|&p| usable(p))?
    };
    Some(ScheduleEntry {
        pos: [x, pos.y, z],
        rotation: PlanarDelta::xz(x, z, pos.x, pos.z).rotation().to_degrees(),
        floor_level: floor,
        label: Some(label.to_string()),
        ..Default::default()
    })
}

fn soup_pot(s: &SharedState, post: &MaidPosting) -> Option<ScheduleEntry> {
    let pot = post.pot.as_ref()?;
    beside(
        s,
        pot,
        0.9,
        &format!("waiting by the soup pot at {}", post.estate_name),
    )
}

pub(super) fn schedule(s: &SharedState, post: &MaidPosting) -> Vec<ScheduleEntry> {
    let Some(entry) = soup_pot(s, post).or_else(|| {
        post.cots.iter().find_map(|cot| {
            beside(
                s,
                cot,
                1.0,
                &format!("waiting by the aid cots at {}", post.estate_name),
            )
        })
    }) else {
        return Vec::new();
    };
    let mut entries: Vec<ScheduleEntry> = ["day", "night"]
        .into_iter()
        .map(|at| ScheduleEntry {
            at: at.to_string(),
            ..entry.clone()
        })
        .collect();
    onlinerpg_shared::schedule::parse_conditions(&mut entries);
    entries
}

pub(super) fn keep_visit(s: &SharedState, old: Option<&MaidPosting>) -> bool {
    let Some((old, new)) = old.zip(s.maid_posting.as_ref()) else {
        return false;
    };
    old.contract_id == new.contract_id
        && (old.pot == new.pot
            || s.holds_item(MAID_SOUP)
            || s.awaiting_soup
                .as_ref()
                .is_some_and(|p| !p.confirmed.is_closed()))
}

pub(super) fn next_visit(s: &mut SharedState) -> Option<Visit> {
    s.active_maid_post()?;
    let post = s.maid_posting.as_ref()?;
    while let Some(guest) = s.estate_cot_guests.pop_front() {
        let Some(cot) = post.cots.iter().find(|c| c.id == i64::from(guest.bed_id)) else {
            continue;
        };
        let can_serve = post.pot.is_some() || s.holds_item(MAID_SOUP);
        let advice = if can_serve {
            "Soup delivery is automatic. Do not repeat a greeting or announce delivery until it is confirmed."
        } else {
            "There is no soup pot here. Suggest the inn's soup or ask the owner to place a pot. No move action needed."
        };
        let Some(entry) = beside(s, cot, 1.0, "the aid cot") else {
            warn!(guest = guest.name, "No standing room by the aid cot");
            continue;
        };
        return Some(Visit {
            event: format!(
                "[Estate] {} is waiting for soup on an aid cot at {}. {advice}",
                guest.name, post.estate_name
            ),
            entry,
            soup: can_serve.then_some(BedsideSoup {
                guest,
                estate_contract: Some(post.contract_id),
            }),
        });
    }
    None
}

fn active_post(s: &SharedState, contract_id: i64) -> Option<&MaidPosting> {
    s.active_maid_post()
        .filter(|p| p.contract_id == contract_id)
}

async fn take_soup(state: &Arc<Mutex<SharedState>>, contract_id: i64) -> bool {
    let kitchen = {
        let s = state.lock().await;
        let Some(post) = active_post(&s, contract_id) else {
            return false;
        };
        if s.holds_item(MAID_SOUP) {
            return true;
        }
        let Some(entry) = soup_pot(&s, post) else {
            return false;
        };
        entry
    };
    if !movement::execute_schedule_move(state, &kitchen).await {
        return false;
    }
    {
        let mut s = state.lock().await;
        let Some(pot) = active_post(&s, contract_id).and_then(|post| post.pot.as_ref()) else {
            return false;
        };
        if s.self_floor_level != pot.floor_level
            || !s.self_player.as_ref().is_some_and(|me| {
                me.position.dist_xz_sq(&pot.position) <= INTERACTION_RANGE.powi(2)
            })
        {
            return false;
        }
        if s.holds_item(MAID_SOUP) {
            return true;
        }
        let cmd = ClientMessage::TakeMaidSoup {
            furniture_id: pot.id,
        };
        if !execute::send_or_log(&mut s, cmd, "ladle soup").await {
            return false;
        }
    }
    execute::wait_until(state, |s| s.holds_item(MAID_SOUP)).await
}

pub(super) async fn serve_bedside(
    state: &Arc<Mutex<SharedState>>,
    entry: &ScheduleEntry,
    BedsideSoup {
        guest,
        estate_contract,
    }: BedsideSoup,
) -> bool {
    let dish = if let Some(contract_id) = estate_contract {
        if !take_soup(state, contract_id).await {
            warn!(guest = guest.name, "Could not fetch estate soup");
            return false;
        }
        MAID_SOUP
    } else {
        if !super::fetch_meal(state).await {
            return false;
        }
        onlinerpg_shared::xp::INN_SOUP
    };
    if !movement::execute_schedule_move(state, entry).await {
        return false;
    }
    let (confirmed, reply) = oneshot::channel();
    {
        let mut s = state.lock().await;
        if let Some(contract_id) = estate_contract {
            if active_post(&s, contract_id).is_none()
                || !s.holds_item(MAID_SOUP)
                || !s.nearby_players.get(&guest.player_id).is_some_and(|p| {
                    p.object_id == Some(guest.bed_id)
                        && p.floor_level == s.self_floor_level
                        && p.object_type.as_deref() == Some(onlinerpg_shared::respawn::AID_COT)
                })
            {
                return false;
            }
        }
        let cmd = ClientMessage::ServeMeal {
            seat_object_id: guest.bed_id,
            item_def_id: dish.to_string(),
        };
        if !execute::send_or_log(&mut s, cmd, "bedside soup").await {
            return false;
        }
        s.awaiting_soup = Some(PendingSoup {
            player_id: guest.player_id,
            bed_id: guest.bed_id,
            dish,
            confirmed,
        });
    }
    if !matches!(timeout(Duration::from_secs(3), reply).await, Ok(Ok(()))) {
        warn!(guest = guest.name, "Bedside soup was not confirmed");
        return false;
    }
    state.lock().await.push_ambient_event(format!(
        "[Served] You set a bowl of hearty soup down by {}'s bed. Say a warm word and let them rest.", guest.name
    ));
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use onlinerpg_shared::maid::MaidShift;
    use onlinerpg_shared::world::Position;

    use crate::state::tests::{bag_item, p, progress_at, test_player, test_state};
    use onlinerpg_shared::{
        inventory::PlayerInventory, meal::Meal, messages::MoveStatus, respawn::AID_COT,
        ServerMessage,
    };

    #[test]
    fn a_rotated_pot_can_seal_its_own_waiting_spot() {
        let (s, _rx) = test_state();
        let pot = MaidSpot {
            id: 5,
            position: p(3.45, 3.1, 2.95),
            rotation_deg: 90.0,
            floor_level: 1,
        };
        s.world_cache.write().unwrap().sync_furniture(
            0,
            0,
            vec![onlinerpg_shared::furniture::FurniturePlacement {
                id: 5,
                type_id: "soup_pot".into(),
                x: pot.position.x,
                y: pot.position.y,
                z: pot.position.z,
                rotation_deg: pot.rotation_deg,
                floor_level: 1,
                open_doors: 0,
            }],
        );
        assert!(!s.cell_open(3.45, 2.05, 1));
        let entry = beside(&s, &pot, 0.9, "pot").unwrap();
        assert_eq!(entry.pos, [3.5, 3.1, 1.5]);
        assert_eq!(entry.floor_level, 1);
    }

    fn call() -> ServerMessage {
        ServerMessage::SickBedGuest {
            player_id: 7.into(),
            name: "Guest".into(),
            bed_id: 6,
            estate_id: Some(1),
        }
    }

    fn posted() -> (SharedState, tokio::sync::mpsc::Receiver<ClientMessage>) {
        let (mut s, rx) = test_state();
        let me = test_player(0.9, 0.);
        s.self_player_id = Some(me.id);
        s.self_player = Some(me);
        s.maid_posting = Some(MaidPosting {
            contract_id: 1,
            estate_name: "Home".into(),
            shift: MaidShift::Day,
            pot: Some(spot(5, 0.)),
            cots: vec![spot(6, 5.)],
        });
        let mut guest = test_player(5., 0.);
        guest.id = 7.into();
        guest.object_id = Some(6);
        guest.object_type = Some(AID_COT.into());
        s.nearby_players.insert(guest.id, guest);
        s.push_event(call());
        (s, rx)
    }

    #[test]
    fn a_shift_handover_can_arrive_before_the_clock_update() {
        let (mut s, _rx) = posted();
        let time = |hour| ServerMessage::GameTimeSync {
            datetime: onlinerpg_shared::world::GameDateTime {
                year: 223,
                month: 4,
                day: 13,
                hour,
                minute: 0,
            },
            is_night: hour >= 18,
        };
        s.game_hour = Some(5);
        assert!(next_visit(&mut s).is_none());
        s.push_event(time(6));
        assert!(next_visit(&mut s).is_some());
        s.push_event(call());
        s.push_event(time(18));
        assert!(s.estate_cot_guests.is_empty());
    }

    fn run_visit(state: &Arc<Mutex<SharedState>>) -> tokio::task::JoinHandle<bool> {
        let state = state.clone();
        tokio::spawn(async move {
            let visit = next_visit(&mut *state.lock().await).unwrap();
            serve_bedside(&state, &visit.entry, visit.soup.unwrap()).await
        })
    }

    fn bowl() -> ServerMessage {
        ServerMessage::InventoryUpdated {
            inventory: PlayerInventory {
                bag: vec![bag_item(1, MAID_SOUP, 1)],
                ..Default::default()
            },
        }
    }

    #[tokio::test(start_paused = true)]
    async fn rejected_ladling_stops_before_the_cot_and_a_new_call_can_retry() {
        let (s, mut rx) = posted();
        let state = Arc::new(Mutex::new(s));
        let task = run_visit(&state);
        assert!(matches!(
            rx.recv().await,
            Some(ClientMessage::PlayerFace { .. })
        ));
        assert!(matches!(
            rx.recv().await,
            Some(ClientMessage::TakeMaidSoup { furniture_id: 5 })
        ));
        state
            .lock()
            .await
            .push_event(ServerMessage::InventoryUpdated {
                inventory: PlayerInventory::default(),
            });
        assert!(!task.await.unwrap());
        assert!(rx.try_recv().is_err());
        let mut s = state.lock().await;
        assert!(s.drain_agent_events().is_empty());
        assert!(next_visit(&mut s).is_none());
        s.push_event(call());
        s.push_event(call());
        assert!(next_visit(&mut s).is_some());
        assert!(next_visit(&mut s).is_none());
    }

    #[tokio::test(start_paused = true)]
    async fn only_a_new_matching_placement_confirms_bedside_service() {
        let (s, mut rx) = posted();
        let state = Arc::new(Mutex::new(s));
        let task = run_visit(&state);
        assert!(matches!(
            rx.recv().await,
            Some(ClientMessage::PlayerFace { .. })
        ));
        assert!(matches!(
            rx.recv().await,
            Some(ClientMessage::TakeMaidSoup { .. })
        ));
        state.lock().await.push_event(bowl());
        let Some(ClientMessage::PlayerMoveGoal {
            request_id, x, z, ..
        }) = rx.recv().await
        else {
            panic!()
        };
        state
            .lock()
            .await
            .push_event(progress_at(request_id, x, z, MoveStatus::Arrived));
        assert!(matches!(
            rx.recv().await,
            Some(ClientMessage::PlayerFace { .. })
        ));
        assert!(
            matches!(rx.recv().await, Some(ClientMessage::ServeMeal { seat_object_id: 6, item_def_id }) if item_def_id == MAID_SOUP)
        );
        let meal = Meal {
            id: 42,
            for_player: 7.into(),
            seat_object_id: 6,
            seat_kind: AID_COT.into(),
            item_def_id: MAID_SOUP.into(),
            position: p(5., 0., 0.),
            rotation: 0.,
            floor_level: 0,
            eaten: false,
        };
        {
            let mut s = state.lock().await;
            s.push_event(call());
            s.push_event(ServerMessage::MealAppeared { meal: meal.clone() });
            for other in [
                Meal {
                    for_player: 8.into(),
                    ..meal.clone()
                },
                Meal {
                    seat_object_id: 9,
                    ..meal.clone()
                },
                Meal {
                    item_def_id: "bread".into(),
                    ..meal.clone()
                },
            ] {
                s.push_event(ServerMessage::MealPlaced { meal: other });
            }
            assert!(s.awaiting_soup.is_some());
            assert!(s.drain_agent_events().is_empty());
            s.push_event(ServerMessage::MealPlaced { meal });
            s.push_event(ServerMessage::MealRemoved { meal_id: 42 });
        }
        assert!(task.await.unwrap());
        let mut s = state.lock().await;
        assert!(next_visit(&mut s).is_none());
        assert!(s
            .drain_agent_events()
            .iter()
            .any(|e| e.starts_with("[Served]")));
    }

    #[test]
    fn moving_the_pot_interrupts_fetching_but_not_delivery() {
        let (mut s, _rx) = posted();
        let old = s.maid_posting.clone();
        let mut moved = old.clone().unwrap();
        moved.pot = Some(spot(5, 4.));
        s.push_event(ServerMessage::MaidPosting {
            posting: Some(moved),
        });
        assert!(s.drain_agent_events().is_empty());
        assert_eq!(s.estate_cot_guests.len(), 1);
        assert!(!keep_visit(&s, old.as_ref()));
        s.push_event(bowl());
        assert!(keep_visit(&s, old.as_ref()));
        s.maid_posting.as_mut().unwrap().contract_id += 1;
        assert!(!keep_visit(&s, old.as_ref()));
    }

    #[tokio::test(start_paused = true)]
    async fn a_retry_targets_the_latest_cot_even_if_the_pot_was_removed_after_ladling() {
        let (mut s, mut rx) = posted();
        let first = next_visit(&mut s).unwrap();
        assert_eq!(first.entry.pos[0], 6.);
        s.push_event(bowl());
        let mut post = s.maid_posting.clone().unwrap();
        post.pot = None;
        post.cots[0].position.x = 10.;
        s.nearby_players.get_mut(&7.into()).unwrap().position.x = 10.;
        s.push_event(ServerMessage::MaidPosting {
            posting: Some(post),
        });
        s.push_event(call());
        let state = Arc::new(Mutex::new(s));
        let task = run_visit(&state);
        let Some(ClientMessage::PlayerMoveGoal {
            x, z, request_id, ..
        }) = rx.recv().await
        else {
            panic!("expected a direct walk to the new cot")
        };
        assert_eq!(x, 11.);
        state
            .lock()
            .await
            .push_event(progress_at(request_id, x, z, MoveStatus::Arrived));
        assert!(matches!(
            rx.recv().await,
            Some(ClientMessage::PlayerFace { .. })
        ));
        assert!(matches!(
            rx.recv().await,
            Some(ClientMessage::ServeMeal {
                seat_object_id: 6,
                ..
            })
        ));
        task.abort();
        assert!(task.await.unwrap_err().is_cancelled());
        let mut s = state.lock().await;
        s.push_event(ServerMessage::InventoryUpdated {
            inventory: PlayerInventory::default(),
        });
        let old = s.maid_posting.clone();
        s.maid_posting.as_mut().unwrap().pot = Some(spot(5, 4.));
        assert!(!keep_visit(&s, old.as_ref()));
    }

    #[tokio::test(start_paused = true)]
    async fn a_carried_bowl_does_not_confirm_service_or_allow_a_stale_visit() {
        for reason in ["unconfirmed", "left", "off shift", "blocked"] {
            let (mut s, mut rx) = posted();
            s.push_event(bowl());
            let state = Arc::new(Mutex::new(s));
            let task = run_visit(&state);
            let Some(ClientMessage::PlayerMoveGoal {
                request_id, x, z, ..
            }) = rx.recv().await
            else {
                panic!("must reuse the bowl")
            };
            {
                let mut s = state.lock().await;
                match reason {
                    "left" => s.nearby_players.clear(),
                    "off shift" => s.game_hour = Some(18),
                    _ => {}
                }
                s.push_event(if reason == "blocked" {
                    progress_at(request_id, 0.9, 0., MoveStatus::Blocked)
                } else {
                    progress_at(request_id, x, z, MoveStatus::Arrived)
                });
            }
            assert!(!task.await.unwrap());
            let mut sent = false;
            while let Ok(cmd) = rx.try_recv() {
                sent |= matches!(cmd, ClientMessage::ServeMeal { .. });
            }
            assert_eq!(sent, reason == "unconfirmed");
            assert!(state.lock().await.drain_agent_events().is_empty());
        }
    }

    fn spot(id: i64, x: f32) -> MaidSpot {
        MaidSpot {
            id,
            position: Position { x, y: 2.0, z: 0.0 },
            rotation_deg: 0.0,
            floor_level: 0,
        }
    }

    #[test]
    fn the_post_is_the_pot_all_day() {
        let post = MaidPosting {
            contract_id: 1,
            estate_name: "Hearth".into(),
            shift: MaidShift::Day,
            pot: Some(spot(5, 10.0)),
            cots: vec![spot(6, 20.0)],
        };
        let (s, _rx) = crate::state::tests::test_state();
        let schedule = schedule(&s, &post);
        assert_eq!(schedule.len(), 2);
        assert!((schedule[0].pos[0] - 10.9).abs() < 1e-4);
        assert_eq!(schedule[1].at, "night");
        assert!(schedule.iter().all(|entry| entry.condition.is_some()));
        let near = beside(&s, &post.cots[0], 1.0, "cot").unwrap();
        assert!((near.pos[0] - 21.0).abs() < 1e-4);
    }
}
