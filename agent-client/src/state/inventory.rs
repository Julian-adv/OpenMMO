use super::*;

/// Where a carried item sits.
pub enum Carried {
    Worn(onlinerpg_shared::inventory::EquipSlot),
    InBag(u64),
}

/// Result of looking up every bag copy of a named item, for actions that can
/// request more than one unit (sell/drop with a qty). See
/// `AgentState::find_carried_bag_copies`.
pub enum CarriedBagCopies {
    /// At least one bag copy has unspent quantity this turn. `copies` is
    /// (instance_id, remaining_qty) pairs — several entries when the same
    /// item_def_id is fragmented across separate stacks or individually
    /// picked-up non-stackable copies. Locked copies are left out of
    /// `copies` and counted in `locked`.
    InBag {
        def_id: String,
        copies: Vec<(u64, u32)>,
        locked: u32,
    },
    /// Every unspent bag copy is locked; `units` counts them.
    AllLocked { def_id: String, units: u32 },
    /// Known only as an equipped item — no bag copy to sell/drop.
    WornOnly { def_id: String },
}

impl SharedState {
    /// Every bag copy of the resolved item still available this turn.
    /// `spent` counts the units of each instance already given away earlier
    /// this turn, keyed by instance id: the bag snapshot only refreshes when
    /// InventoryUpdated arrives, and a stack survives a sale one unit at a
    /// time, so an instance stays sellable until its whole quantity is gone.
    /// With `skip_locked`, locked copies are counted instead of returned.
    pub fn find_carried_bag_copies(
        &self,
        asked: &str,
        spent: &HashMap<u64, u32>,
        skip_locked: bool,
    ) -> Option<CarriedBagCopies> {
        let (id, placed) = self.find_carried(asked)?;
        let mut locked = 0;
        let copies: Vec<(u64, u32)> = self
            .self_bag
            .iter()
            .filter(|i| i.item_def_id == id)
            .filter_map(|i| {
                let already = spent.get(&i.instance_id).copied().unwrap_or(0);
                let remaining = i.quantity.saturating_sub(already);
                if remaining > 0 && skip_locked && i.locked {
                    locked += remaining;
                    return None;
                }
                (remaining > 0).then_some((i.instance_id, remaining))
            })
            .collect();
        if !copies.is_empty() {
            return Some(CarriedBagCopies::InBag {
                def_id: id,
                copies,
                locked,
            });
        }
        if locked > 0 {
            return Some(CarriedBagCopies::AllLocked {
                def_id: id,
                units: locked,
            });
        }
        match placed {
            Carried::Worn(_) => Some(CarriedBagCopies::WornOnly { def_id: id }),
            // Every bag copy was already spent this turn — same outcome as
            // not finding it at all.
            Carried::InBag(_) => None,
        }
    }

    /// Carried weight and carry limit, mirroring the server's
    /// `calc_total_weight` / `max_carry_weight` minus the wet-armour drag.
    pub fn carry_load(&self) -> Option<(f32, f32)> {
        let str = self.characters.first()?.attributes.r#str;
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
