//! A hired official maid's estate post (doc/MAID_HIRE.md): her schedule while
//! the contract runs, and where she stands to reach the pot and the cots.

use onlinerpg_shared::maid::{MaidPosting, MaidSpot};
use onlinerpg_shared::schedule::ScheduleEntry;

/// A spot `gap` metres to the side of a piece of furniture, facing it.
pub(super) fn beside(spot: &MaidSpot, gap: f32, label: &str) -> ScheduleEntry {
    let yaw = spot.rotation_deg.to_radians();
    let (s, c) = yaw.sin_cos();
    // The furniture's local +X, turned by its rotation.
    let (dx, dz) = (c * gap, -s * gap);
    ScheduleEntry {
        pos: [spot.position.x + dx, spot.position.y, spot.position.z + dz],
        rotation: (-dx).atan2(-dz).to_degrees(),
        floor_level: u8::try_from(spot.floor_level).unwrap_or(0),
        label: Some(label.to_string()),
        ..Default::default()
    }
}

/// Stand by the soup pot day and night; without one, by the first aid cot.
pub(super) fn schedule(post: &MaidPosting) -> Vec<ScheduleEntry> {
    let Some(entry) = post
        .pot
        .as_ref()
        .map(|pot| {
            beside(
                pot,
                0.9,
                &format!("waiting by the soup pot at {}", post.estate_name),
            )
        })
        .or_else(|| {
            post.cots.first().map(|cot| {
                beside(
                    cot,
                    1.0,
                    &format!("waiting by the aid cots at {}", post.estate_name),
                )
            })
        })
    else {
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

#[cfg(test)]
mod tests {
    use super::*;
    use onlinerpg_shared::maid::MaidShift;
    use onlinerpg_shared::world::Position;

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
            estate_id: 2,
            estate_name: "Hearth".into(),
            shift: MaidShift::Day,
            on_shift: true,
            pot: Some(spot(5, 10.0)),
            cots: vec![spot(6, 20.0)],
        };
        let schedule = schedule(&post);
        assert_eq!(schedule.len(), 2);
        assert!((schedule[0].pos[0] - 10.9).abs() < 1e-4);
        assert_eq!(schedule[1].at, "night");
        assert!(schedule.iter().all(|entry| entry.condition.is_some()));
        let near = beside(&post.cots[0], 1.0, "cot");
        assert!((near.pos[0] - 21.0).abs() < 1e-4);
    }
}
