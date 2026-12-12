use super::*;
use crate::town_places::normalize_place;

pub(super) struct Landmark {
    pub(super) region: (i32, i32),
    name: String,
    key: String,
    aliases: &'static [&'static str],
    at: Position,
    tree: bool,
    melting: bool,
}

impl Landmark {
    pub(super) fn new(region: (i32, i32), p: &FurniturePlacement) -> Option<Self> {
        if p.floor_level != 0 || !furniture::is_fixed_placement(p.id) {
            return None;
        }
        let at = Position {
            x: p.x,
            y: p.y,
            z: p.z,
        };
        let base = p.type_id.strip_suffix("_melting");
        let kind = base.unwrap_or(&p.type_id);
        let (name, aliases): (_, &'static [&str]) = match kind {
            "winter_tree" => (
                "Christmas Tree".to_string(),
                &[
                    "wintertree",
                    "xmastree",
                    "wintertreealdermark",
                    "aldermarkchristmastree",
                    "크리스마스트리",
                    "크리스마스나무",
                    "겨울나무",
                    "트리",
                ],
            ),
            "snowman_tophat" => (
                "Top Hat Snowman".to_string(),
                &["실크햇눈사람", "신사눈사람"],
            ),
            "snowman_bucket" => ("Bucket Snowman".to_string(), &["양동이눈사람"]),
            "snowman_small" => {
                let place = crate::town_places::all().iter().min_by(|a, b| {
                    at.dist_xz_sq(&a.position())
                        .total_cmp(&at.dist_xz_sq(&b.position()))
                })?;
                (
                    format!("Small Snowman by {}", place.name),
                    &["smallsnowman", "작은눈사람"],
                )
            }
            _ => return None,
        };
        Some(Self {
            region,
            key: normalize_place(&name),
            name,
            aliases,
            at,
            tree: kind == "winter_tree",
            melting: base.is_some(),
        })
    }

    fn matches(&self, key: &str) -> bool {
        self.key == key
            || self.aliases.contains(&key)
            || (!self.tree && matches!(key, "snowman" | "눈사람"))
    }

    fn approach(&self, from: &Position, world: &WorldCache) -> Option<Position> {
        let radius = if self.tree { 3.0 } else { 2.0 };
        let cells = |v: f32| ((v - radius).floor() as i32)..=((v + radius).floor() as i32);
        let mut best = None;
        let mut distance = f32::INFINITY;
        for x in cells(self.at.x) {
            for z in cells(self.at.z) {
                let pos = Position {
                    x: x as f32 + 0.5,
                    y: self.at.y,
                    z: z as f32 + 0.5,
                };
                let gap = self.at.dist_xz_sq(&pos);
                let d = from.dist_xz_sq(&pos);
                if (1.0..=radius * radius).contains(&gap)
                    && d < distance
                    && world.is_walkable(pos.x, pos.z, 0)
                {
                    best = Some(pos);
                    distance = d;
                }
            }
        }
        best
    }
}

impl SharedState {
    pub(super) fn push_landmarks(&self, lines: &mut Vec<String>, from: &Position) {
        let world = self.world_cache.read().unwrap();
        for l in &world.landmarks {
            let status = if l.melting { " (melting)" } else { "" };
            lines.push(format!(
                "Landmark: {}{status} at ({:.1}, {:.1}), {:.0}m away",
                l.name,
                l.at.x,
                l.at.z,
                from.dist_xz_sq(&l.at).sqrt()
            ));
        }
    }

    pub(super) fn landmark_target(&self, asked: &str) -> Option<MoveTarget> {
        let from = &self.self_player.as_ref()?.position;
        let key = normalize_place(asked);
        let world = self.world_cache.read().unwrap();
        let landmark = world
            .landmarks
            .iter()
            .filter(|l| l.matches(&key))
            .min_by(|a, b| from.dist_xz_sq(&a.at).total_cmp(&from.dist_xz_sq(&b.at)))?;
        let goal = landmark.approach(from, &world)?;
        Some(MoveTarget::Place {
            name: landmark.name.clone(),
            x: goal.x,
            z: goal.z,
            floor: 0,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::tests::{test_player, test_state};
    use onlinerpg_shared::seasonal::seasonal_prop_defs;

    #[test]
    fn square_is_permanent_and_tree_tracks_the_server_region() {
        let (mut s, _rx) = test_state();
        s.self_player = Some(test_player(-1476.5, 4752.5));
        let square = s.resolve_move_target("마을 광장").unwrap();
        assert_eq!(
            s.resolve_move_target("Aldermark Town Square"),
            Ok(square.clone())
        );
        assert!(s.resolve_move_target("Christmas Tree").is_err());
        let tree = seasonal_prop_defs()
            .iter()
            .find(|def| def.object == "winter_tree")
            .unwrap()
            .placement(1.);
        s.world_cache
            .write()
            .unwrap()
            .sync_furniture(-2, 4, vec![tree.clone()]);
        for view in [s.take_world_state(false), s.game_info(Some("places"))] {
            assert!(view.contains("Place: Aldermark Town Square"));
            assert!(view.contains("Landmark: Christmas Tree at (-1467.0, 4752.0)"));
        }
        for name in [
            "Christmas Tree",
            "winter_tree",
            "크리스마스 나무",
            "크리스마스 트리",
        ] {
            let MoveTarget::Place { x, z, floor, .. } = s.resolve_move_target(name).unwrap() else {
                panic!("{name}")
            };
            assert_eq!(floor, 0);
            assert!(x < tree.x - 1.7 && (x - tree.x).hypot(z - tree.z) <= 3.);
            assert!(s.cell_open(x, z, floor));
        }
        s.self_floor_level = -1;
        assert!(!s.format_world_state().contains("Landmark:"));
        s.self_floor_level = 0;
        s.world_cache
            .write()
            .unwrap()
            .forget_furniture_regions(&[(-2, 4)]);
        assert!(!s.format_world_state().contains("Landmark:"));
        assert!(s.resolve_move_target("트리").is_err());
        assert_eq!(s.resolve_move_target("광장"), Ok(square));
    }

    #[test]
    fn snowmen_can_be_targeted_by_name_or_nearest_and_do_not_duplicate() {
        let (mut s, _rx) = test_state();
        s.self_player = Some(test_player(-1475., 4740.));
        for winter in [true, false] {
            let props = seasonal_prop_defs()
                .iter()
                .filter(|p| p.fits_game_season(winter))
                .map(|p| p.placement(1.))
                .collect();
            s.world_cache.write().unwrap().sync_furniture(-2, 4, props);
            let view = s.format_world_state();
            assert_eq!(view.matches("Landmark:").count(), 5);
            assert_eq!(
                view.matches(" (melting)").count(),
                if winter { 0 } else { 4 }
            );
            assert_eq!(
                s.resolve_move_target("눈사람").unwrap(),
                s.resolve_move_target("Bucket Snowman").unwrap()
            );
            let inn = s
                .resolve_move_target("Small Snowman by Aldermark Inn")
                .unwrap();
            let salon = s
                .resolve_move_target("Small Snowman by Silver Comb Salon")
                .unwrap();
            assert_ne!(inn, salon);
        }
    }
}
