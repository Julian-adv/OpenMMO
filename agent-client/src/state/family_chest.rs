use super::*;
use onlinerpg_shared::estate_storage::{is_personal_storage_item, EstateChest, EstateChestState};
use onlinerpg_shared::family::FAMILY_CHEST_ITEM;

const CHEST_SIGHT_M: f32 = 30.0;
/// An open chest stays in the prompt only while the agent stands at it.
const CHEST_PANEL_M: f32 = 6.0;
const LISTED_ITEMS: usize = 20;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum EstateChestKind {
    Family,
    Storage,
}

impl EstateChestKind {
    pub(crate) fn from_state(state: &EstateChestState) -> Option<Self> {
        if state.family {
            Some(Self::Family)
        } else if is_personal_storage_item(&state.item_def_id) {
            Some(Self::Storage)
        } else {
            None
        }
    }

    pub(crate) fn tag(self) -> &'static str {
        match self {
            Self::Family => "FamilyChest",
            Self::Storage => "StorageChest",
        }
    }

    pub(crate) fn fail_tag(self) -> &'static str {
        match self {
            Self::Family => "FamilyChestFailed",
            Self::Storage => "StorageChestFailed",
        }
    }

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Family => "Family chest",
            Self::Storage => "Storage chest",
        }
    }

    pub(crate) fn noun(self) -> &'static str {
        match self {
            Self::Family => "family chest",
            Self::Storage => "storage chest",
        }
    }

    pub(crate) fn open_action(self) -> &'static str {
        match self {
            Self::Family => "open_family_chest",
            Self::Storage => "open_storage_chest",
        }
    }

    pub(crate) fn matches_item(self, item_def_id: &str) -> bool {
        match self {
            Self::Family => item_def_id == FAMILY_CHEST_ITEM,
            Self::Storage => is_personal_storage_item(item_def_id),
        }
    }
}

pub struct FamilyChestPanel {
    pub state: EstateChestState,
}

fn access_text(state: &EstateChestState) -> &'static str {
    match (state.can_deposit, state.can_withdraw) {
        (true, true) => "you may store and take items",
        (true, false) => "you may store items but not take them",
        (false, true) => "you may take items but not store them",
        (false, false) if state.family => "your rank may neither store nor take items",
        (false, false) => "you may neither store nor take items",
    }
}

impl SharedState {
    fn is_own_storage_chest(&self, chest: &EstateChest) -> bool {
        self.self_player_id
            .is_some_and(|id| id.character_id() == chest.owner_id)
            || self.characters.iter().any(|c| c.id == chest.owner_id)
    }

    fn can_use_personal_storage(&self, chest: &EstateChest) -> bool {
        is_personal_storage_item(&chest.item_def_id)
            && (self.is_own_storage_chest(chest) || chest.overdue)
    }

    /// Family chests on our family's estates within `max_dist`, nearest first.
    pub fn family_chests_near(&self, max_dist: f32) -> Vec<(f32, EstateChest)> {
        if self.self_floor_level < 0 {
            return Vec::new();
        }
        let Some(player) = self.self_player.as_ref().filter(|_| self.family.is_some()) else {
            return Vec::new();
        };
        self.world_cache
            .read()
            .unwrap()
            .estate_furniture_near_matching(&player.position, max_dist, |c| {
                c.item_def_id == FAMILY_CHEST_ITEM && self.family_estate(c.estate_id)
            })
    }

    /// Personal storage chests we own (before foreign overdue ones) within `max_dist`, nearest first.
    pub fn storage_chests_near(&self, max_dist: f32) -> Vec<(f32, EstateChest)> {
        if self.self_floor_level < 0 {
            return Vec::new();
        }
        let Some(player) = self.self_player.as_ref() else {
            return Vec::new();
        };
        let mut near = self
            .world_cache
            .read()
            .unwrap()
            .estate_furniture_near_matching(&player.position, max_dist, |c| {
                self.can_use_personal_storage(c)
            });
        near.sort_by(|a, b| {
            let a_foreign = !self.is_own_storage_chest(&a.1);
            let b_foreign = !self.is_own_storage_chest(&b.1);
            a_foreign.cmp(&b_foreign).then(a.0.total_cmp(&b.0))
        });
        near
    }

    pub(crate) fn estate_chest_target(
        &self,
        kind: EstateChestKind,
        chest_id: Option<i64>,
        max_dist: f32,
    ) -> Option<EstateChest> {
        if self.self_floor_level < 0 {
            return None;
        }
        let player = self.self_player.as_ref()?;
        let world = self.world_cache.read().unwrap();
        let max_sq = max_dist * max_dist;
        let named = chest_id.or(self.open_family_chest.as_ref().map(|p| p.state.chest_id));
        if let Some(id) = named {
            let chest = world
                .estate_furniture(id)
                .filter(|c| kind.matches_item(&c.item_def_id))
                .filter(|c| c.position.dist_xz_sq(&player.position) <= max_sq)
                .cloned();
            if chest.is_some() || chest_id.is_some() {
                return chest;
            }
        }
        match kind {
            EstateChestKind::Family => self.family.as_ref().and_then(|_| {
                world
                    .nearest_estate_furniture_matching(&player.position, max_dist, |c| {
                        c.item_def_id == FAMILY_CHEST_ITEM && self.family_estate(c.estate_id)
                    })
                    .cloned()
            }),
            EstateChestKind::Storage => world
                .nearest_estate_furniture_matching(&player.position, max_dist, |c| {
                    is_personal_storage_item(&c.item_def_id) && self.is_own_storage_chest(c)
                })
                .or_else(|| {
                    world.nearest_estate_furniture_matching(&player.position, max_dist, |c| {
                        is_personal_storage_item(&c.item_def_id) && c.overdue
                    })
                })
                .cloned(),
        }
    }

    /// The family chest an action means: the named one in sight, else the
    /// open one, else the nearest.
    pub fn family_chest_target(&self, chest_id: Option<i64>, max_dist: f32) -> Option<EstateChest> {
        self.estate_chest_target(EstateChestKind::Family, chest_id, max_dist)
    }

    pub fn storage_chest_target(
        &self,
        chest_id: Option<i64>,
        max_dist: f32,
    ) -> Option<EstateChest> {
        self.estate_chest_target(EstateChestKind::Storage, chest_id, max_dist)
    }

    pub(super) fn on_estate_chest_state(
        &mut self,
        state: &Option<EstateChestState>,
        error: &Option<String>,
    ) {
        self.family_chest_replies += 1;
        if let Some(error) = error {
            let kind = state
                .as_ref()
                .and_then(EstateChestKind::from_state)
                .or(self.last_estate_chest_kind)
                .unwrap_or(EstateChestKind::Family);
            self.push_agent_event(format!(
                "[{}] {}.",
                kind.fail_tag(),
                error.trim().trim_end_matches('.')
            ));
        }
        let Some(state) = state.as_ref() else {
            return;
        };
        let (tag, label) = if state.item_def_id == onlinerpg_shared::maid::UNIFORM_WARDROBE {
            ("Maid", "Uniform wardrobe")
        } else if let Some(kind) = EstateChestKind::from_state(state) {
            (kind.tag(), kind.label())
        } else {
            return;
        };
        self.family_chest_updates += 1;
        self.push_agent_event(format!(
            "[{tag}] {label} [chest_id {}] holds {} stacks; {}.",
            state.chest_id,
            state.items.len(),
            access_text(state)
        ));
        self.open_family_chest = Some(FamilyChestPanel {
            state: state.clone(),
        });
    }

    pub(super) fn format_family_chests(&self, lines: &mut Vec<String>) {
        if self.self_floor_level < 0 {
            return;
        }
        let Some(player) = self.self_player.as_ref() else {
            return;
        };
        let sight_sq = CHEST_SIGHT_M * CHEST_SIGHT_M;
        let panel_sq = CHEST_PANEL_M * CHEST_PANEL_M;
        let has_family = self.family.is_some();
        let world = self.world_cache.read().unwrap();

        let mut wardrobes: Vec<(f32, i64, f32, f32)> = Vec::new();
        let mut soup_pots: Vec<(f32, i64, f32, f32)> = Vec::new();
        let mut family_chests: Vec<(f32, i64, f32, f32)> = Vec::new();
        let mut storage_chests: Vec<(bool, f32, i64, f32, f32)> = Vec::new();

        for c in world.estate_chests_iter() {
            let dist_sq = player.position.dist_xz_sq(&c.position);
            if dist_sq > sight_sq {
                continue;
            }
            if c.item_def_id == onlinerpg_shared::maid::UNIFORM_WARDROBE {
                wardrobes.push((dist_sq.sqrt(), c.id, c.position.x, c.position.z));
            } else if c.item_def_id == onlinerpg_shared::maid::SOUP_POT {
                soup_pots.push((dist_sq.sqrt(), c.id, c.position.x, c.position.z));
            } else if has_family
                && c.item_def_id == FAMILY_CHEST_ITEM
                && self.family_estate(c.estate_id)
            {
                family_chests.push((dist_sq.sqrt(), c.id, c.position.x, c.position.z));
            } else if self.can_use_personal_storage(c) {
                storage_chests.push((
                    !self.is_own_storage_chest(c),
                    dist_sq.sqrt(),
                    c.id,
                    c.position.x,
                    c.position.z,
                ));
            }
        }

        for (mut list, label) in [(wardrobes, "Uniform wardrobe"), (soup_pots, "Soup pot")] {
            list.sort_by(|a, b| a.0.total_cmp(&b.0));
            for (dist, id, x, z) in list {
                lines.push(format!(
                    "{label} [furniture_id {id}] at ({x:.1}, {z:.1}), {dist:.1}m away"
                ));
            }
        }
        family_chests.sort_by(|a, b| a.0.total_cmp(&b.0));
        for (dist, id, x, z) in &family_chests {
            lines.push(format!(
                "{} [chest_id {id}] at ({x:.1}, {z:.1}), {dist:.1}m away — {} to see inside",
                EstateChestKind::Family.label(),
                EstateChestKind::Family.open_action(),
            ));
        }
        storage_chests.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)));
        for (foreign_overdue, dist, id, x, z) in &storage_chests {
            let note = if *foreign_overdue { " (overdue)" } else { "" };
            lines.push(format!(
                "{} [chest_id {id}]{note} at ({x:.1}, {z:.1}), {dist:.1}m away — {} to see inside",
                EstateChestKind::Storage.label(),
                EstateChestKind::Storage.open_action(),
            ));
        }

        let Some(panel) = &self.open_family_chest else {
            return;
        };
        let state = &panel.state;
        let Some(kind) = EstateChestKind::from_state(state) else {
            return;
        };
        let in_reach = world.estate_furniture(state.chest_id).is_some_and(|c| {
            c.floor_level == self.self_floor_level
                && player.position.dist_xz_sq(&c.position) <= panel_sq
                && (kind != EstateChestKind::Family
                    || (has_family && self.family_estate(c.estate_id)))
        });
        if !in_reach {
            return;
        }
        lines.push(format!(
            "Open {} [chest_id {}] — {}:",
            kind.noun(),
            state.chest_id,
            access_text(state)
        ));
        if state.items.is_empty() {
            lines.push("  (empty)".to_string());
        }
        for item in state.items.iter().take(LISTED_ITEMS) {
            lines.push(format!(
                "  {}{}{} [id {}]",
                item.item_def_id,
                if item.enchant > 0 {
                    format!(" +{}", item.enchant)
                } else {
                    String::new()
                },
                if item.quantity > 1 {
                    format!(" x{}", item.quantity)
                } else {
                    String::new()
                },
                item.instance_id
            ));
        }
        if state.items.len() > LISTED_ITEMS {
            lines.push(format!(
                "  ({} more stacks not shown)",
                state.items.len() - LISTED_ITEMS
            ));
        }
    }
}
