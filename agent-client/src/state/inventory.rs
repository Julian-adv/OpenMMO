use super::*;

/// Where a carried item sits.
pub enum Carried {
    Worn(onlinerpg_shared::inventory::EquipSlot),
    InBag(u64),
}

#[derive(Default)]
pub struct SkippedBagUnits {
    pub locked: u32,
    pub lent: u32,
}

impl SkippedBagUnits {
    pub fn is_empty(&self) -> bool {
        self.locked == 0 && self.lent == 0
    }
}

impl std::fmt::Display for SkippedBagUnits {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match (self.locked, self.lent) {
            (0, lent) => write!(f, "{lent} lent"),
            (locked, 0) => write!(f, "{locked} locked"),
            (locked, lent) => write!(f, "{locked} locked, {lent} lent"),
        }
    }
}

pub enum CarriedBagCopies {
    /// Available (instance ID, quantity) pairs, empty if all units were skipped.
    InBag {
        def_id: String,
        copies: Vec<(u64, u32)>,
        skipped: SkippedBagUnits,
    },
    WornOnly {
        def_id: String,
    },
}

impl SharedState {
    /// Subtract pending transfers. Chests accept locked items but never lent ones.
    pub fn find_carried_bag_copies(
        &self,
        asked: &str,
        spent: &HashMap<u64, u32>,
        skip_locked: bool,
    ) -> Option<CarriedBagCopies> {
        let (id, placed) = self.find_carried(asked)?;
        let mut skipped = SkippedBagUnits::default();
        let copies: Vec<(u64, u32)> = self
            .self_bag
            .iter()
            .filter(|i| i.item_def_id == id)
            .filter_map(|i| {
                let already = spent.get(&i.instance_id).copied().unwrap_or(0);
                let remaining = i.quantity.saturating_sub(already);
                if i.lent {
                    skipped.lent += remaining;
                } else if skip_locked && i.locked {
                    skipped.locked += remaining;
                } else if remaining > 0 {
                    return Some((i.instance_id, remaining));
                }
                None
            })
            .collect();
        if !copies.is_empty() || !skipped.is_empty() {
            return Some(CarriedBagCopies::InBag {
                def_id: id,
                copies,
                skipped,
            });
        }
        match placed {
            Carried::Worn(_) => Some(CarriedBagCopies::WornOnly { def_id: id }),
            Carried::InBag(_) => None,
        }
    }

    /// Carried weight and carry limit, mirroring the server's
    /// `calc_total_weight` / `max_carry_weight` minus the wet-armour drag.
    pub fn carry_load(&self) -> Option<(f32, f32)> {
        let str = match self.self_str {
            Some(str) => str,
            None => self.characters.first()?.attributes.r#str,
        };
        let carried = self
            .self_bag
            .iter()
            .chain(self.self_equipped.values())
            .map(|i| {
                crate::item_defs::get(&i.item_def_id).map_or(0.0, |d| d.weight) * i.quantity as f32
            })
            .sum();
        let gear = self
            .self_equipped
            .values()
            .filter_map(|i| crate::item_defs::get(&i.item_def_id))
            .map(|d| d.carry_bonus_kg())
            .sum();
        let limit = onlinerpg_shared::inventory::carry_limit(str, self.self_carry_mult, gear);
        Some((carried, limit))
    }

    /// The ammo kind our main-hand weapon fires when the bag holds none of
    /// it, mirroring the server's `loaded_ammo` gate.
    pub fn missing_ammo(&self) -> Option<&'static str> {
        let kind = self
            .self_equipped
            .get(&onlinerpg_shared::inventory::EquipSlot::MainHand)
            .and_then(|i| crate::item_defs::get(&i.item_def_id))?
            .ammo_kind
            .as_deref()?;
        let loaded = self.self_bag.iter().any(|i| {
            crate::item_defs::get(&i.item_def_id)
                .is_some_and(|d| d.is_ammo() && d.ammo_kind.as_deref() == Some(kind))
        });
        (!loaded).then_some(kind)
    }

    /// Whether we carry `item_def_id`, bag or worn — the server's own test.
    pub fn holds_item(&self, item_def_id: &str) -> bool {
        self.self_bag
            .iter()
            .chain(self.self_equipped.values())
            .any(|i| i.item_def_id == item_def_id)
    }

    /// Worn gear, like the Ring of Teleport Control, that lets any teleport
    /// scroll go to a bookmark.
    pub fn worn_teleport_control(&self) -> Option<&'static crate::item_defs::ItemDef> {
        self.self_equipped
            .values()
            .filter_map(|item| crate::item_defs::get(&item.item_def_id))
            .find(|def| def.controls_teleport())
    }

    /// Unlocked plain teleport scrolls in the bag: what the blesser will take.
    pub fn plain_teleport_scrolls(&self) -> u32 {
        self.self_bag
            .iter()
            .filter(|item| item.item_def_id == onlinerpg_shared::bookmark::SCROLL && !item.locked)
            .map(|item| item.quantity)
            .sum()
    }

    /// Find the item the agent named among the ones we carry, and where it
    /// sits. Matching is forgiving about the exact id (see
    /// `item_defs::resolve_named`) but never reaches past what we hold.
    pub fn find_carried(&self, asked: &str) -> Option<(String, Carried)> {
        let ids: Vec<&str> = self
            .self_bag
            .iter()
            .chain(self.self_equipped.values())
            .map(|i| i.item_def_id.as_str())
            .collect();
        let id = crate::item_defs::resolve_named(&ids, asked)?;
        let placed = self
            .self_equipped
            .iter()
            .find(|(_, i)| i.item_def_id == id)
            .map(|(slot, _)| Carried::Worn(*slot))
            .or_else(|| {
                self.self_bag
                    .iter()
                    .find(|i| i.item_def_id == id)
                    .map(|i| Carried::InBag(i.instance_id))
            })?;
        Some((id.to_string(), placed))
    }
}
