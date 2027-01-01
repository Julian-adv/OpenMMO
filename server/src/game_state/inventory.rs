use super::localization::{format_copper, localized};
use super::pets::treat_for;
use crate::auth::{AuthService, ItemRow};
use crate::item_defs::{AuthenticatedUseAction, ItemDefinition, UseEffect};
use crate::types::{PlayerId, ServerMessage};
use onlinerpg_shared::inventory::{
    EquipSlot, GroundItem, ItemInstance, PlayerInventory, BUNDLE_CAPACITY, BUNDLE_THRESHOLD,
    COIN_PILE_ITEM_ID, TORCH_ITEM_IDS,
};
use onlinerpg_shared::messages::BagLineItem;
use onlinerpg_shared::pet::PET_FETCH_RADIUS;
use rand::Rng;
use std::ops::RangeInclusive;
use tracing::{info, warn};

use super::party::SummonCast;
use super::ServerGroundItem;
mod bundles;
pub(super) use bundles::GroundStore;

const GROUND_ITEM_LIFETIME_MS: u64 = 30 * 60 * 1000;
const WORTHLESS_JUNK_GROUND_LIFETIME_MS: u64 = 2 * 60 * 1000;

const MAX_PICKUP_DISTANCE: f32 = 2.5;
const NEARBY_PICKUP_DISTANCE: f32 = 2.0;

pub(super) enum PickupSource {
    Player(f32),
    Pet,
}

/// How long kill, chest and prop loot stays its earner's alone.
pub(super) const LOOT_CLAIM: std::time::Duration = std::time::Duration::from_secs(30);
const COIN_PILE_COPPER: RangeInclusive<i64> = 1..=10;
/// A rare pile worth about 1g, so breaking props is worth a gamble.
const COIN_PILE_JACKPOT_COPPER: RangeInclusive<i64> = 5_000..=15_000;
const COIN_PILE_JACKPOT_CHANCE: f64 = 0.03;

pub(super) const PLACEMENT_DISTANCE_M: f32 = 1.0;
pub(super) const LOCKED_ITEM_MESSAGE: &str = "Unlock this item before dropping or trading it.";
pub(super) const LENT_ITEM_MESSAGE: &str =
    "Lent uniform clothes can only be worn or returned to the wardrobe.";

struct ItemAuditActor {
    character_id: Option<i64>,
    player_id: PlayerId,
    name: String,
}

impl ItemAuditActor {
    fn log_transfer(
        &self,
        action: &str,
        item: &GroundItem,
        quantity: u32,
        bag_instance_id: Option<u64>,
        bundle_id: Option<u64>,
    ) {
        let Self {
            character_id,
            player_id,
            name,
        } = self;
        info!(target: "item_audit", action, ?character_id, %player_id, name,
            ground_instance_id = item.instance_id, ?bag_instance_id, ?bundle_id,
            item_def_id = item.item_def_id, enchant = item.enchant, quantity,
            x = item.position.x, y = item.position.y, z = item.position.z,
            floor = item.floor_level, dropped_by = ?item.dropped_by, "ground item transfer");
    }
}

/// Enchant odds are expressed in basis points (1/100 of a percent) out of
/// this scale; the handler's roll must use the same bound.
const ENCHANT_BP_SCALE: u32 = 10_000;

/// What one enchant scroll does: how it finds its target, its odds ladder,
/// and the lines it prints. `read_enchant_scroll` owns everything else.
struct EnchantScroll {
    /// Picks the slot to enchant, given a pre-rolled `pick` to choose among
    /// equally valid targets. `None` refuses the read.
    select: fn(&PlayerInventory, &crate::item_defs::ItemDefs, u64) -> Option<EquipSlot>,
    ladder: fn(i32) -> u32,
    no_target: &'static str,
    destroyed: fn(&str) -> String,
    honed: fn(&str, i32) -> String,
}

/// Success chance, in basis points, of enchanting an item currently at
/// `enchant`. Guaranteed through +4, then the over-enchanting gamble:
/// 75/50/25% at +5/+6/+7, halving each level from +8 until the 1% floor at
/// +12 — the ladder never closes entirely, it just gets very expensive.
fn enchant_success_bp(enchant: i32) -> u32 {
    match enchant {
        ..=4 => ENCHANT_BP_SCALE,
        5 => 7_500,
        6 => 5_000,
        7 => 2_500,
        8 => 1_250,
        9 => 625,
        10 => 312,
        11 => 156,
        _ => 100, // the 1% floor
    }
}

/// The ladder shifted two levels down for armor — free only through +2, since
/// armor fills six slots to a weapon's one (doc/ENCHANT.md).
fn armor_enchant_success_bp(enchant: i32) -> u32 {
    enchant_success_bp(enchant.saturating_add(2))
}

pub(super) fn pickup_quantity(wanted: u32, room: f32, weight: f32) -> u32 {
    if weight <= 0.0 {
        return wanted;
    }
    // Allow for rounding when the last unit fits exactly.
    wanted.min(((room / weight) + 1e-3).floor() as u32)
}

fn roll_coin_pile_copper(rng: &mut impl Rng) -> i64 {
    if rng.gen_bool(COIN_PILE_JACKPOT_CHANCE) {
        rng.gen_range(COIN_PILE_JACKPOT_COPPER)
    } else {
        rng.gen_range(COIN_PILE_COPPER)
    }
}

#[cfg(test)]
pub(super) fn is_coin_pile_payout(copper: i64) -> bool {
    COIN_PILE_COPPER.contains(&copper) || COIN_PILE_JACKPOT_COPPER.contains(&copper)
}

/// A client-supplied cloth colour as `#rrggbb`, lowercased so the change
/// compare in `set_player_gear` and the clients' material cache both key on
/// one spelling. `None` if it is not a hex colour.
pub(super) fn normalize_hex_color(color: &str) -> Option<String> {
    let hex = color.strip_prefix('#')?;
    (hex.len() == 6 && hex.chars().all(|c| c.is_ascii_hexdigit()))
        .then(|| format!("#{}", hex.to_ascii_lowercase()))
}

/// One unit-insert request: `quantity` units of one def at one enchant level,
/// backed by ids starting at `first_instance_id`.
#[derive(Clone)]
pub(super) struct BagInsert<'a> {
    pub locked: bool,
    pub lent: bool,
    pub stackable: bool,
    pub item_def_id: &'a str,
    pub enchant: i32,
    /// Dye carried by the units being inserted, so a dyed cape stays dyed
    /// through a pickup, a trade or a buyback.
    pub cape_color: Option<String>,
    /// Texture hash carried the same way.
    pub cape_texture: Option<String>,
    pub first_instance_id: u64,
    pub quantity: u32,
    /// A single non-stackable unit moving rather than appearing keeps this
    /// lasting id (doc/ITEM_IDS.md) instead of taking `first_instance_id`.
    pub kept_id: Option<u64>,
}

impl<'a> BagInsert<'a> {
    /// Upper bound on the ids an insert consumes; callers reserve one per unit.
    pub(super) fn ids_reserved(&self) -> u64 {
        if self.stackable {
            1
        } else {
            u64::from(self.quantity)
        }
    }

    pub(super) fn overflows_stack(&self, bag: &[ItemInstance]) -> bool {
        self.stackable
            && bag.iter().any(|item| {
                self.matches_stack(item) && item.quantity.checked_add(self.quantity).is_none()
            })
    }

    fn matches_stack(&self, item: &ItemInstance) -> bool {
        item.item_def_id == self.item_def_id
            && item.locked == self.locked
            && item.lent == self.lent
            && item.enchant == self.enchant
            && item.cape_color == self.cape_color
            && item.cape_texture == self.cape_texture
    }

    pub(super) fn one(
        stackable: bool,
        item_def_id: &'a str,
        enchant: i32,
        first_instance_id: u64,
    ) -> Self {
        Self {
            stackable,
            locked: false,
            lent: false,
            item_def_id,
            enchant,
            first_instance_id,
            quantity: 1,
            cape_color: None,
            cape_texture: None,
            kept_id: None,
        }
    }

    fn from_ground(item: &'a GroundItem, stackable: bool, next_id: u64, quantity: u32) -> Self {
        Self {
            quantity,
            kept_id: Some(item.instance_id),
            cape_color: item.cape_color.clone(),
            cape_texture: item.cape_texture.clone(),
            ..Self::one(stackable, &item.item_def_id, item.enchant, next_id)
        }
    }

    pub(super) fn with_cape_skin(
        mut self,
        cape_color: Option<String>,
        cape_texture: Option<String>,
    ) -> Self {
        self.cape_color = cape_color;
        self.cape_texture = cape_texture;
        self
    }
}

#[derive(Default)]
pub(super) struct BagInsertResult {
    pub ids_used: u64,
    pub first_instance_id: Option<u64>,
}

/// Merge matching stacks and report the destination and allocated IDs.
pub(super) fn stack_into_bag(bag: &mut Vec<ItemInstance>, insert: BagInsert) -> BagInsertResult {
    if insert.quantity == 0 {
        return BagInsertResult::default();
    }
    if insert.stackable {
        if let Some(stack) = bag.iter_mut().find(|item| insert.matches_stack(item)) {
            stack.quantity = stack.quantity.saturating_add(insert.quantity);
            return BagInsertResult {
                ids_used: 0,
                first_instance_id: Some(stack.instance_id),
            };
        }
    }
    let BagInsert {
        locked,
        lent,
        stackable,
        item_def_id,
        enchant,
        cape_color,
        cape_texture,
        first_instance_id,
        quantity,
        kept_id,
    } = insert;
    if stackable {
        bag.push(ItemInstance {
            locked,
            lent,
            instance_id: first_instance_id,
            item_def_id: item_def_id.to_string(),
            quantity,
            enchant,
            cape_color,
            cape_texture,
        });
        return BagInsertResult {
            ids_used: 1,
            first_instance_id: Some(first_instance_id),
        };
    }

    if let (Some(id), 1) = (kept_id, quantity) {
        bag.push(ItemInstance {
            locked,
            lent,
            instance_id: id,
            item_def_id: item_def_id.to_string(),
            quantity: 1,
            enchant,
            cape_color,
            cape_texture,
        });
        return BagInsertResult {
            ids_used: 0,
            first_instance_id: Some(id),
        };
    }
    for offset in 0..quantity as u64 {
        bag.push(ItemInstance {
            locked,
            lent,
            instance_id: first_instance_id + offset,
            item_def_id: item_def_id.to_string(),
            quantity: 1,
            enchant,
            cape_color: cape_color.clone(),
            cape_texture: cape_texture.clone(),
        });
    }
    BagInsertResult {
        ids_used: quantity as u64,
        first_instance_id: Some(first_instance_id),
    }
}

/// One draw out of a bag: units that left together because they shared an
/// entry, and the per-instance state they carry with them.
#[derive(Default)]
pub(super) struct Draw {
    pub enchant: i32,
    pub cape_color: Option<String>,
    pub cape_texture: Option<String>,
    pub quantity: u32,
}

/// Draw lowest-enchant-first; consuming permits locks, trading does not.
pub(super) fn draw_from_bag(
    bag: &mut Vec<ItemInstance>,
    item_def_id: &str,
    mut quantity: u32,
    allow_locked: bool,
) -> Vec<Draw> {
    let mut draws = Vec::new();
    while quantity > 0 {
        let Some(idx) = bag
            .iter()
            .enumerate()
            .filter(|(_, item)| {
                item.item_def_id == item_def_id && !item.lent && (allow_locked || !item.locked)
            })
            .min_by_key(|(_, item)| item.enchant)
            .map(|(idx, _)| idx)
        else {
            break;
        };
        let take = quantity.min(bag[idx].quantity);
        draws.push(Draw {
            enchant: bag[idx].enchant,
            cape_color: bag[idx].cape_color.clone(),
            cape_texture: bag[idx].cape_texture.clone(),
            quantity: take,
        });
        if bag[idx].quantity > take {
            bag[idx].quantity -= take;
        } else {
            bag.remove(idx);
        }
        quantity -= take;
    }
    draws
}

/// One consumable that changes the worn cape: how to recognise it in a bag,
/// and the three lines it says. Dye and print are the two of these
/// (doc/CAPE_CUSTOMIZATION.md); everything else about them is shared.
struct CapeTool {
    recognize: fn(&UseEffect) -> bool,
    defeated: &'static str,
    no_cape: &'static str,
    done: &'static str,
}

const CAPE_DYE: CapeTool = CapeTool {
    recognize: |effect| matches!(effect, UseEffect::PromptCapeDye),
    defeated: "You can't dye while defeated",
    no_cape: "You are not wearing a cape to dye",
    done: "The dye soaks into the cloth.",
};

const CAPE_PRINT: CapeTool = CapeTool {
    recognize: |effect| matches!(effect, UseEffect::PromptCapeTexture),
    defeated: "You can't do that while defeated",
    no_cape: "You are not wearing a cape to print on",
    done: "The print takes to the cloth.",
};

/// The reagent every enchant reading burns, on top of the scroll
/// (doc/ENCHANT.md). Bought from Rica; it is the enchant ladder's gold sink.
const WHETSTONE_OIL_ITEM_ID: &str = "whetstone_oil";

/// Remove one unit of `instance_id` from the bag, dropping the instance when
/// the stack empties.
/// Returns the removed unit's def id, so callers can log without rescanning.
pub(super) fn consume_one(inv: &mut PlayerInventory, instance_id: u64) -> Option<String> {
    let idx = inv.bag.iter().position(|i| i.instance_id == instance_id)?;
    let def_id = inv.bag[idx].item_def_id.clone();
    if inv.bag[idx].quantity > 1 {
        inv.bag[idx].quantity -= 1;
    } else {
        inv.bag.remove(idx);
    }
    Some(def_id)
}

pub(super) fn apply_inserts(bag: &mut Vec<ItemInstance>, inserts: &[BagInsert<'_>]) {
    for insert in inserts {
        stack_into_bag(bag, insert.clone());
    }
}

pub(super) fn rows_with_inserts(
    inventory: &PlayerInventory,
    inserts: &[BagInsert<'_>],
) -> Vec<ItemRow> {
    if inserts.is_empty() {
        return serialize_inventory(inventory);
    }
    let mut updated = inventory.clone();
    apply_inserts(&mut updated.bag, inserts);
    serialize_inventory(&updated)
}

/// Restore held units if their database write fails.
#[derive(Default)]
pub(super) struct BagHold {
    taken: Vec<(usize, ItemInstance)>,
}

impl BagHold {
    /// Drop a validated batch in one pass, keeping positions for rollback.
    fn take_drops(
        bag: &mut Vec<ItemInstance>,
        quantities: &std::collections::HashMap<u64, u32>,
        keep_for_rollback: bool,
    ) -> Self {
        let mut hold = Self::default();
        let mut index = 0;
        bag.retain_mut(|item| {
            if let Some(&quantity) = quantities.get(&item.instance_id) {
                if keep_for_rollback {
                    hold.taken.push((
                        index,
                        ItemInstance {
                            quantity,
                            ..item.clone()
                        },
                    ));
                }
                item.quantity -= quantity;
            }
            index += usize::from(item.quantity > 0);
            item.quantity > 0
        });
        hold
    }

    pub(super) fn restore(self, bag: &mut Vec<ItemInstance>) {
        for (index, unit) in self.taken.into_iter().rev() {
            match bag
                .iter_mut()
                .find(|item| item.instance_id == unit.instance_id)
            {
                Some(item) => item.quantity = item.quantity.saturating_add(unit.quantity),
                None => bag.insert(index.min(bag.len()), unit),
            }
        }
    }
}

/// Take `quantity` units of each instance; `None` (bag untouched) when a line
/// is missing or short.
pub(super) fn hold_from_bag(
    bag: &mut Vec<ItemInstance>,
    lines: impl IntoIterator<Item = (u64, u32)>,
) -> Option<BagHold> {
    let mut hold = BagHold::default();
    for (instance_id, quantity) in lines {
        let Some(index) = bag
            .iter()
            .position(|item| item.instance_id == instance_id && item.quantity >= quantity)
        else {
            hold.restore(bag);
            return None;
        };
        let mut unit = bag[index].clone();
        unit.quantity = quantity;
        if bag[index].quantity == quantity {
            bag.remove(index);
        } else {
            bag[index].quantity -= quantity;
        }
        hold.taken.push((index, unit));
    }
    Some(hold)
}

/// Take `count` units of `item_def_id` from however many stacks hold them.
pub(super) fn hold_by_def(
    bag: &mut Vec<ItemInstance>,
    item_def_id: &str,
    count: u32,
    allow_locked: bool,
) -> Option<BagHold> {
    let mut remaining = count;
    let mut lines = Vec::new();
    for item in bag.iter().filter(|item| {
        item.item_def_id == item_def_id && !item.lent && (allow_locked || !item.locked)
    }) {
        let take = item.quantity.min(remaining);
        if take > 0 {
            lines.push((item.instance_id, take));
            remaining -= take;
        }
    }
    if remaining > 0 {
        return None;
    }
    hold_from_bag(bag, lines)
}

pub(super) fn hold_one(
    bag: &mut Vec<ItemInstance>,
    matches: impl Fn(&ItemInstance) -> bool,
) -> Option<BagHold> {
    let instance_id = bag.iter().find(|item| matches(item))?.instance_id;
    hold_from_bag(bag, [(instance_id, 1)])
}

/// Serialize a PlayerInventory into the flat row format used by AuthService
/// persistence.
/// Where a hand-dropped item lands: a step in front of the player plus a
/// small scatter, so a run of drops doesn't pile onto one pixel.
fn drop_landing_position(origin: crate::types::Position, rotation: f32) -> crate::types::Position {
    let (landing_angle, landing_distance) = {
        let mut rng = rand::thread_rng();
        (
            rng.gen::<f32>() * std::f32::consts::TAU,
            rng.gen::<f32>().sqrt() * 0.7,
        )
    };
    crate::types::Position {
        x: origin.x + rotation.sin() + landing_angle.cos() * landing_distance,
        y: origin.y,
        z: origin.z + rotation.cos() + landing_angle.sin() * landing_distance,
    }
}

pub(super) fn serialize_inventory(inv: &PlayerInventory) -> Vec<ItemRow> {
    let mut rows: Vec<ItemRow> = inv
        .bag
        .iter()
        .map(|item| ItemRow {
            locked: item.locked,
            lent: item.lent,
            item_def_id: item.item_def_id.clone(),
            quantity: item.quantity,
            equip_slot: None,
            enchant: item.enchant,
            cape_color: item.cape_color.clone(),
            cape_texture: item.cape_texture.clone(),
            item_id: Some(item.instance_id),
        })
        .collect();
    for (slot, item) in &inv.equipped {
        rows.push(ItemRow {
            locked: item.locked,
            lent: item.lent,
            item_def_id: item.item_def_id.clone(),
            quantity: 1,
            equip_slot: Some(slot.as_str().to_string()),
            enchant: item.enchant,
            cape_color: item.cape_color.clone(),
            cape_texture: item.cape_texture.clone(),
            item_id: Some(item.instance_id),
        });
    }
    rows
}

impl super::GameState {
    /// Reserve a range of instance IDs (single lock acquisition).
    pub(super) async fn reserve_instance_ids(&self, count: u64) -> u64 {
        let mut id = self.next_item_instance_id.write().await;
        let start = *id;
        *id += count;
        start
    }

    pub(super) async fn next_instance_id(&self) -> u64 {
        self.reserve_instance_ids(1).await
    }

    pub async fn init_item_store(&self, auth: &AuthService) -> Result<(), crate::auth::AuthError> {
        let db = auth.clone();
        let last = super::auth_db(move || db.last_item_id()).await?;
        self.item_store
            .set(auth.clone())
            .map_err(|_| crate::auth::AuthError::InvalidInput("Item store already initialized"))?;
        *self.next_item_instance_id.write().await = last + 1;
        Ok(())
    }

    /// Write the last issued id with the periodic save.
    pub(super) async fn save_item_ids(&self, auth: &AuthService) {
        let last = *self.next_item_instance_id.read().await - 1;
        let store = auth.clone();
        if let Err(error) = super::auth_db(move || store.write_last_item_id(last)).await {
            warn!(%error, "Failed to write the last item id");
        }
    }

    /// Carry limit from STR, the hunger band (doc/HUNGER.md) and worn
    /// `carry+N%` gear. Dropping below a cap only refuses new pickups and
    /// purchases — it never blocks movement. Reads `player_characters`,
    /// `hunger` and `inventories` one at a time: call it before taking
    /// `player_gold`/`inventories`, never under them.
    pub(super) async fn max_carry_weight(&self, player_id: &PlayerId) -> f32 {
        let str = self
            .player_characters
            .read()
            .await
            .get(player_id)
            .map_or(10, |(_, attrs)| attrs.r#str);
        let hunger = self.hunger_carry_mult(player_id).await;
        let gear = self
            .inventories
            .read()
            .await
            .get(player_id)
            .map_or(0, |inv| {
                self.equipped_defs(inv)
                    .map(|def| def.carry_bonus_kg())
                    .sum()
            });
        onlinerpg_shared::inventory::carry_limit(str, hunger, gear)
    }

    /// `armor_mult` soaks the armour, worn and packed alike (doc/DEBUFF.md);
    /// the caller reads it before taking `inventories`.
    pub(super) fn calc_total_weight(&self, inventory: &PlayerInventory, armor_mult: f32) -> f32 {
        let weigh = |item: &ItemInstance| self.item_defs.weight_with(&item.item_def_id, armor_mult);
        let bag_weight: f32 = inventory
            .bag
            .iter()
            .map(|item| weigh(item) * item.quantity as f32)
            .sum();
        let equip_weight: f32 = inventory.equipped.values().map(weigh).sum();
        bag_weight + equip_weight
    }

    /// Send the current inventory state directly to a player, then their
    /// refreshed effective stats. Every equipped-gear mutation routes through
    /// here so no mutation site has to remember to send them.
    pub(super) async fn send_inventory_snapshot(
        &self,
        player_id: &PlayerId,
        inventory: PlayerInventory,
    ) {
        self.set_player_gear(player_id, &inventory).await;
        self.end_rage_if_weapon_lost(player_id, &inventory).await;
        self.refresh_hunger_gear_drain(player_id, &inventory).await;
        self.send_direct_message(player_id, ServerMessage::InventoryUpdated { inventory })
            .await;
        let stats = self.effective_stats(player_id).await;
        self.send_direct_message(player_id, stats.into()).await;
    }

    /// Load a player's inventory from the database into memory.
    pub async fn load_player_inventory(
        &self,
        player_id: &PlayerId,
        character_id: i64,
        auth: &AuthService,
    ) {
        let auth = auth.clone();
        let loaded = tokio::task::spawn_blocking(move || {
            auth.load_inventory(character_id)
                .map(|rows| (rows, auth.active_ammo(character_id).ok().flatten()))
        })
        .await
        .unwrap_or_else(|e| {
            warn!("spawn_blocking panicked loading inventory: {}", e);
            Err(crate::auth::AuthError::Database(e.to_string()))
        });

        let (rows, active_ammo) = match loaded {
            Ok(data) => data,
            Err(e) => {
                warn!(
                    "Failed to load inventory for character {}: {}",
                    character_id, e
                );
                return;
            }
        };

        let mut inventory = PlayerInventory {
            active_ammo,
            ..Default::default()
        };

        if !rows.is_empty() {
            // A unit keeps its saved id; the rest, and a non-stackable row
            // saved with quantity N unfolding into N slots, take new ones.
            let mut seen = std::collections::HashSet::new();
            let rows: Vec<_> = rows
                .into_iter()
                .map(|row| {
                    let kept = row
                        .item_id
                        .filter(|_| {
                            row.quantity <= 1 && !self.item_defs.stackable(&row.item_def_id)
                        })
                        .filter(|id| seen.insert(*id));
                    (row, kept)
                })
                .collect();
            let units: u64 = rows
                .iter()
                .filter(|(_, kept)| kept.is_none())
                .map(|(row, _)| {
                    if self.item_defs.stackable(&row.item_def_id) {
                        1
                    } else {
                        row.quantity.max(1) as u64
                    }
                })
                .sum();
            let mut next_id = self.reserve_instance_ids(units).await;

            for (row, kept) in rows {
                let stackable = self.item_defs.stackable(&row.item_def_id);
                match row.equip_slot {
                    Some(slot_str) => {
                        if let Ok(slot) = slot_str.parse::<EquipSlot>() {
                            inventory.equipped.insert(
                                slot,
                                ItemInstance {
                                    locked: row.locked,
                                    lent: row.lent,
                                    instance_id: kept.unwrap_or(next_id),
                                    item_def_id: row.item_def_id,
                                    quantity: 1,
                                    enchant: row.enchant,
                                    cape_color: row.cape_color,
                                    cape_texture: row.cape_texture,
                                },
                            );
                            next_id += u64::from(kept.is_none());
                        } else {
                            warn!(
                                "Unknown equip slot '{}' in DB for character {}",
                                slot_str, character_id
                            );
                        }
                    }
                    None => {
                        // Merging here also heals bags saved before trading
                        // and pickup learned to stack.
                        next_id += stack_into_bag(
                            &mut inventory.bag,
                            BagInsert {
                                locked: row.locked,
                                lent: row.lent,
                                stackable,
                                item_def_id: &row.item_def_id,
                                enchant: row.enchant,
                                cape_color: row.cape_color,
                                cape_texture: row.cape_texture,
                                first_instance_id: next_id,
                                quantity: row.quantity,
                                kept_id: kept,
                            },
                        )
                        .ids_used;
                    }
                }
            }
        }

        self.refresh_hunger_gear_drain(player_id, &inventory).await;
        self.inventories.write().await.insert(*player_id, inventory);
    }

    /// Detach a player's inventory from memory and hand back the snapshot to
    /// persist. The character id is resolved *before* the removal, so a missing
    /// mapping bails without dropping the inventory; the `remove` then captures
    /// the items in one step, stopping a departing session from mutating them
    /// between the read and the detach (F-015).
    pub async fn take_player_inventory(&self, player_id: &PlayerId) -> Option<(i64, Vec<ItemRow>)> {
        let char_id = self.character_id_of(player_id).await?;
        let removed = {
            let mut inventories = self.inventories.write().await;
            inventories.remove(player_id)
        };
        {
            let mut dirty = self.dirty_inventories.write().await;
            dirty.remove(player_id);
        }

        Some((char_id, serialize_inventory(&removed?)))
    }

    pub async fn get_player_inventory(&self, player_id: &PlayerId) -> Option<PlayerInventory> {
        let inventories = self.inventories.read().await;
        inventories.get(player_id).cloned()
    }

    /// Settle a bag change after its DB round trip. A failed write pushes
    /// the bag too: a concurrent writer may have shown the client a bag
    /// without the held units.
    pub(super) async fn finish_bag_write<T, E>(
        &self,
        player_id: &PlayerId,
        hold: BagHold,
        inserts: &[BagInsert<'_>],
        outcome: Result<T, E>,
    ) -> Result<T, E> {
        let snapshot = {
            let mut inventories = self.inventories.write().await;
            let Some(inv) = inventories.get_mut(player_id) else {
                warn!(?player_id, "inventory vanished during a DB write");
                return outcome;
            };
            if outcome.is_ok() {
                apply_inserts(&mut inv.bag, inserts);
            } else {
                hold.restore(&mut inv.bag);
            }
            inv.clone()
        };
        if outcome.is_ok() {
            self.mark_inventory_dirty(player_id).await;
        }
        self.send_inventory_snapshot(player_id, snapshot).await;
        outcome
    }

    /// Push the player's current inventory, for mutations that happen behind
    /// their own locks and have no snapshot in hand.
    pub(super) async fn push_inventory_update(&self, player_id: &PlayerId) {
        let snapshot = self.inventories.read().await.get(player_id).cloned();
        if let Some(snapshot) = snapshot {
            self.send_inventory_snapshot(player_id, snapshot).await;
        }
    }

    pub(super) async fn mark_inventory_dirty(&self, player_id: &PlayerId) {
        let mut dirty = self.dirty_inventories.write().await;
        dirty.insert(*player_id);
    }

    pub(super) async fn restore_dirty_inventories(&self, ids: Vec<PlayerId>) {
        if !ids.is_empty() {
            self.dirty_inventories.write().await.extend(ids);
        }
    }

    pub async fn give_item(&self, player_id: &PlayerId, item_def_id: &str) -> bool {
        self.give_items(player_id, item_def_id, 1).await.is_ok()
    }

    pub(super) async fn give_items(
        &self,
        player_id: &PlayerId,
        item_def_id: &str,
        quantity: u32,
    ) -> Result<(), String> {
        if quantity == 0 {
            return Err("Give: count must be positive.".to_string());
        }
        let Some(stackable) = self.item_defs.get(item_def_id).map(|d| d.stackable) else {
            warn!("give_item: unknown item_def_id {:?}", item_def_id);
            return Err(format!("Unknown item: {item_def_id}"));
        };

        let instance_id = self
            .reserve_instance_ids(if stackable { 1 } else { quantity as u64 })
            .await;
        let insert = BagInsert {
            quantity,
            ..BagInsert::one(stackable, item_def_id, 0, instance_id)
        };
        let snapshot = {
            let mut inventories = self.inventories.write().await;
            let inv = inventories
                .get_mut(player_id)
                .ok_or("Give: inventory unavailable.")?;
            if insert.overflows_stack(&inv.bag) {
                return Err("Give: item stack is full.".to_string());
            }
            stack_into_bag(&mut inv.bag, insert);
            inv.clone()
        };

        self.mark_inventory_dirty(player_id).await;
        self.send_inventory_snapshot(player_id, snapshot).await;
        Ok(())
    }

    /// Award one unit to the bag, or the ground when it exceeds carry weight.
    /// Returns a non-stackable unit's lasting id.
    pub async fn award_item(&self, player_id: &PlayerId, item_def_id: &str) -> Option<u64> {
        self.award_items(player_id, item_def_id, 1).await
    }

    /// Award `quantity` units of a stackable def, or one of any def, to the
    /// bag, or all to the ground when they exceed carry weight. Returns a
    /// non-stackable unit's lasting id.
    pub async fn award_items(
        &self,
        player_id: &PlayerId,
        item_def_id: &str,
        quantity: u32,
    ) -> Option<u64> {
        let Some(stackable) = self.item_defs.get(item_def_id).map(|d| d.stackable) else {
            warn!("award_items: unknown item_def_id {:?}", item_def_id);
            return None;
        };
        if quantity == 0 || (!stackable && quantity > 1) {
            warn!("award_items: cannot award {quantity} of {item_def_id:?}");
            return None;
        }
        let max_weight = self.max_carry_weight(player_id).await;
        let armor_mult = self.armor_weight_mult(player_id).await;
        let def_weight = self.item_defs.weight_with(item_def_id, armor_mult) * quantity as f32;
        // Reserve before locking inventory to avoid nested locks.
        let reserved_instance_id = self.next_instance_id().await;

        enum Placement {
            Bagged(PlayerInventory),
            Overweight,
        }
        let placement = {
            let mut inventories = self.inventories.write().await;
            let inv = inventories.get_mut(player_id)?;
            if self.calc_total_weight(inv, armor_mult) + def_weight > max_weight {
                Placement::Overweight
            } else {
                stack_into_bag(
                    &mut inv.bag,
                    BagInsert {
                        quantity,
                        ..BagInsert::one(stackable, item_def_id, 0, reserved_instance_id)
                    },
                );
                Placement::Bagged(inv.clone())
            }
        };

        match placement {
            Placement::Bagged(snapshot) => {
                self.mark_inventory_dirty(player_id).await;
                self.send_inventory_snapshot(player_id, snapshot).await;
            }
            Placement::Overweight => {
                let (player_position, floor_level) = {
                    let players = self.players.read().await;
                    match players.get(player_id) {
                        Some(p) => (p.position, p.floor_level),
                        None => return None,
                    }
                };
                let position = self
                    .loot_drop_position(player_position, floor_level, player_position)
                    .await;
                self.send_system_message(player_id, "Too heavy to carry — it slips to the ground.")
                    .await;
                let ground_item = GroundItem {
                    instance_id: reserved_instance_id,
                    item_def_id: item_def_id.to_string(),
                    position,
                    floor_level,
                    quantity,
                    enchant: 0,
                    dropped_by: Some(*player_id),
                    claimed_by: None,
                    cape_color: None,
                    cape_texture: None,
                };
                self.item_audit_actor(player_id).await.log_transfer(
                    "drop",
                    &ground_item,
                    ground_item.quantity,
                    None,
                    None,
                );
                self.spawn_ground_item(ground_item).await;
            }
        }
        (!stackable).then_some(reserved_instance_id)
    }

    /// Prefer highest average damage, then the lowest item definition ID.
    pub(super) fn best_ammo_in_bag<'a>(
        &self,
        inv: &'a PlayerInventory,
        kind: &str,
    ) -> Option<&'a ItemInstance> {
        inv.bag
            .iter()
            .filter_map(|item| {
                let def = self.item_defs.get(&item.item_def_id)?;
                (def.is_ammo() && def.ammo_kind.as_deref() == Some(kind))
                    .then(|| (item, def.average_damage()))
            })
            .max_by(|(a, a_damage), (b, b_damage)| {
                a_damage
                    .total_cmp(b_damage)
                    .then_with(|| b.item_def_id.cmp(&a.item_def_id))
            })
            .map(|(item, _)| item)
    }

    /// Whether the main-hand weapon requires both hands.
    fn main_hand_is_two_handed(&self, inv: &PlayerInventory) -> bool {
        inv.equipped
            .get(&EquipSlot::MainHand)
            .and_then(|item| self.item_defs.get(&item.item_def_id))
            .is_some_and(|def| def.is_two_handed())
    }

    pub async fn set_item_locked(&self, player_id: &PlayerId, instance_id: u64, locked: bool) {
        if self
            .reject_if_trade_reserved(player_id, instance_id, "lock or unlock")
            .await
        {
            return;
        }
        let snapshot = {
            let mut inventories = self.inventories.write().await;
            let Some(inv) = inventories.get_mut(player_id) else {
                return;
            };
            let Some(item) = inv
                .bag
                .iter_mut()
                .chain(inv.equipped.values_mut())
                .find(|item| item.instance_id == instance_id)
            else {
                drop(inventories);
                self.send_system_message(
                    player_id,
                    localized("server.itemMissing", "Item not found"),
                )
                .await;
                return;
            };
            if item.lent {
                drop(inventories);
                self.send_system_message(player_id, LENT_ITEM_MESSAGE).await;
                return;
            }
            if item.locked == locked {
                return;
            }
            item.locked = locked;
            inv.clone()
        };
        self.mark_inventory_dirty(player_id).await;
        self.send_inventory_snapshot(player_id, snapshot).await;
    }

    async fn item_audit_actor(&self, player_id: &PlayerId) -> ItemAuditActor {
        let character_id = self.character_id_of(player_id).await;
        let name = self.player_name_of(player_id).await;
        ItemAuditActor {
            character_id,
            player_id: *player_id,
            name,
        }
    }

    pub async fn equip_item(&self, player_id: &PlayerId, instance_id: u64) {
        if self
            .reject_if_trade_reserved(player_id, instance_id, "equip")
            .await
        {
            return;
        }
        let in_combat = self
            .players
            .read()
            .await
            .get(player_id)
            .is_some_and(Self::in_combat);
        let snapshot = {
            let mut inventories = self.inventories.write().await;
            let inv = match inventories.get_mut(player_id) {
                Some(inv) => inv,
                None => return,
            };

            let bag_idx = match inv.bag.iter().position(|i| i.instance_id == instance_id) {
                Some(idx) => idx,
                None => {
                    drop(inventories);
                    self.send_system_message(
                        player_id,
                        localized("server.itemNotInBag", "Item not found in bag"),
                    )
                    .await;
                    return;
                }
            };

            let item_def_id = inv.bag[bag_idx].item_def_id.clone();
            let def = self.item_defs.get(&item_def_id);
            let equip_slot = match def.and_then(|d| d.equip_slot) {
                Some(slot) => slot,
                None => {
                    drop(inventories);
                    self.send_system_message(
                        player_id,
                        localized("server.cannotEquip", "This item cannot be equipped"),
                    )
                    .await;
                    return;
                }
            };
            // Hiding mid-fight would shake off monsters already on the wearer.
            if in_combat && def.is_some_and(|d| d.has_invisibility()) {
                drop(inventories);
                self.send_system_message(
                    player_id,
                    localized(
                        "server.cloakInCombat",
                        "You cannot put on the cloak during combat",
                    ),
                )
                .await;
                return;
            }

            if equip_slot == EquipSlot::OffHand && self.main_hand_is_two_handed(inv) {
                if TORCH_ITEM_IDS.contains(&item_def_id.as_str()) {
                    if let Some(weapon) = inv.equipped.remove(&EquipSlot::MainHand) {
                        inv.bag.push(weapon);
                    }
                } else {
                    drop(inventories);
                    self.send_system_message(
                        player_id,
                        localized("server.bothHands", "Both hands are on your weapon"),
                    )
                    .await;
                    return;
                }
            }

            let target_slot = if inv.equipped.contains_key(&equip_slot) {
                equip_slot
                    .alternate()
                    .filter(|alt| !inv.equipped.contains_key(alt))
                    .unwrap_or(equip_slot)
            } else {
                equip_slot
            };

            let item = inv.bag.remove(bag_idx);
            let two_handed = self
                .item_defs
                .get(&item.item_def_id)
                .is_some_and(|def| def.is_two_handed());
            if let Some(old_item) = inv.equipped.insert(target_slot, item) {
                inv.bag.push(old_item);
            }
            if two_handed && target_slot == EquipSlot::MainHand {
                if let Some(displaced) = inv.equipped.remove(&EquipSlot::OffHand) {
                    inv.bag.push(displaced);
                }
            }
            // Keep the player's choice while its stack remains in the bag.
            if inv.active_ammo_stack().is_none() {
                inv.active_ammo = inv
                    .equipped
                    .get(&target_slot)
                    .and_then(|item| self.item_defs.get(&item.item_def_id))
                    .and_then(|def| def.ammo_kind.as_deref())
                    .and_then(|kind| self.best_ammo_in_bag(inv, kind))
                    .map(|item| item.item_def_id.clone());
            }
            inv.clone()
        };

        self.mark_inventory_dirty(player_id).await;
        self.send_inventory_snapshot(player_id, snapshot).await;
        self.abort_fishing_if_rod_lost(player_id).await;
    }

    /// Draw from `item_def_id` from now on. Refuses anything that is not
    /// ammunition the player is carrying, so a stale or hostile id cannot
    /// leave the quiver pointing at nothing.
    pub async fn select_ammo(&self, player_id: &PlayerId, item_def_id: Option<String>) {
        let snapshot = {
            let mut inventories = self.inventories.write().await;
            let Some(inv) = inventories.get_mut(player_id) else {
                return;
            };
            if let Some(chosen) = &item_def_id {
                let carried = inv.bag.iter().any(|item| {
                    item.item_def_id == *chosen
                        && self.item_defs.get(chosen).is_some_and(|def| def.is_ammo())
                });
                if !carried {
                    return;
                }
            }
            if inv.active_ammo == item_def_id {
                return;
            }
            inv.active_ammo = item_def_id;
            inv.clone()
        };
        self.mark_dirty(player_id).await;
        self.send_inventory_snapshot(player_id, snapshot).await;
    }

    pub async fn unequip_item(&self, player_id: &PlayerId, slot: EquipSlot) {
        let snapshot = {
            let mut inventories = self.inventories.write().await;
            let inv = match inventories.get_mut(player_id) {
                Some(inv) => inv,
                None => return,
            };

            match inv.equipped.remove(&slot) {
                Some(item) => {
                    inv.bag.push(item);
                    inv.clone()
                }
                None => {
                    drop(inventories);
                    self.send_system_message(
                        player_id,
                        localized("server.emptySlot", "No item in that slot"),
                    )
                    .await;
                    return;
                }
            }
        };

        self.mark_inventory_dirty(player_id).await;
        self.send_inventory_snapshot(player_id, snapshot).await;
        self.abort_fishing_if_rod_lost(player_id).await;
    }

    pub async fn authenticated_use_action(
        &self,
        player_id: &PlayerId,
        instance_id: u64,
    ) -> Option<AuthenticatedUseAction> {
        self.stop_bed_rest(player_id).await;
        let inventories = self.inventories.read().await;
        let item = inventories
            .get(player_id)?
            .bag
            .iter()
            .find(|item| item.instance_id == instance_id && item.quantity > 0)?;
        self.item_defs
            .get(&item.item_def_id)?
            .authenticated_use_action
    }

    /// Bed rest ends and the item's use effect, or `None` once the refusal
    /// (reserved, missing or unusable) is sent.
    async fn usable_effect(&self, player_id: &PlayerId, instance_id: u64) -> Option<UseEffect> {
        self.stop_bed_rest(player_id).await;
        if self
            .reject_if_trade_reserved(player_id, instance_id, "use")
            .await
        {
            self.cancel_teleport_effect(player_id).await;
            return None;
        }
        let effect = {
            let inventories = self.inventories.read().await;
            let inv = match inventories.get(player_id) {
                Some(inv) => inv,
                None => {
                    drop(inventories);
                    self.cancel_teleport_effect(player_id).await;
                    return None;
                }
            };
            let item = match inv.bag.iter().find(|i| i.instance_id == instance_id) {
                Some(item) => item,
                None => {
                    drop(inventories);
                    self.send_system_message(
                        player_id,
                        localized("server.itemNotInBag", "Item not found in bag"),
                    )
                    .await;
                    self.cancel_teleport_effect(player_id).await;
                    return None;
                }
            };
            let effect = self
                .item_defs
                .get(&item.item_def_id)
                .and_then(|def| def.use_effect());
            match effect {
                Some(effect) => effect,
                None => {
                    drop(inventories);
                    self.send_system_message(
                        player_id,
                        localized("server.cannotUse", "This item cannot be used"),
                    )
                    .await;
                    self.cancel_teleport_effect(player_id).await;
                    return None;
                }
            }
        };
        Some(effect)
    }

    /// Read a summoning scroll at one party member.
    pub async fn summon_party_member(
        &self,
        player_id: &PlayerId,
        instance_id: u64,
        member_id: PlayerId,
    ) {
        match self.usable_effect(player_id, instance_id).await {
            Some(UseEffect::SummonParty) => {
                self.use_party_summon_scroll(player_id, instance_id, Some(member_id))
                    .await
            }
            Some(_) => {
                self.send_system_message(
                    player_id,
                    localized("server.cannotUse", "This item cannot be used"),
                )
                .await
            }
            None => {}
        }
    }

    /// Use a consumable from the bag.
    pub async fn use_item(&self, player_id: &PlayerId, instance_id: u64) {
        let Some(effect) = self.usable_effect(player_id, instance_id).await else {
            return;
        };
        match effect {
            UseEffect::ToggleMount(kind) => self.toggle_mount(player_id, kind).await,
            UseEffect::Heal(dice) => self.use_healing_item(player_id, instance_id, &dice).await,
            UseEffect::Eat(eat) => self.use_eat_item(player_id, instance_id, &eat, None).await,
            UseEffect::PlaceCampfire => self.use_campfire_kit(player_id, instance_id).await,
            UseEffect::TeleportTown | UseEffect::TeleportRandom => {
                self.use_teleport_scroll(player_id, instance_id).await
            }
            UseEffect::EnchantWeapon => {
                self.use_enchant_weapon_scroll(player_id, instance_id).await
            }
            UseEffect::EnchantArmor => self.use_enchant_armor_scroll(player_id, instance_id).await,
            UseEffect::SummonParty => {
                self.use_party_summon_scroll(player_id, instance_id, None)
                    .await
            }
            UseEffect::OpenCoinPouch(dice) => {
                self.use_coin_pouch(player_id, instance_id, &dice).await
            }
            UseEffect::ToggleTipHat => self.toggle_tip_hat(player_id).await,
            UseEffect::ToggleStall => self.toggle_stall(player_id, instance_id).await,
            UseEffect::PromptCapeDye => {
                self.prompt_cape_tool(
                    player_id,
                    &CAPE_DYE,
                    ServerMessage::CapeDyePrompt { instance_id },
                )
                .await
            }
            UseEffect::PromptCapeTexture => {
                self.prompt_cape_tool(
                    player_id,
                    &CAPE_PRINT,
                    ServerMessage::CapeTexturePrompt { instance_id },
                )
                .await
            }
            UseEffect::ReviveInPlace(hp_percent) => {
                self.use_phoenix_talisman(player_id, instance_id, hp_percent)
                    .await
            }
            UseEffect::PlaceHouse => {
                self.send_system_message(player_id, "Use this scroll again to place its house.")
                    .await
            }
        }
    }

    /// Use a phoenix talisman: revive a defeated user where they fell. The
    /// revive runs first and only a successful one spends the talisman, so
    /// using it alive — or twice — keeps it.
    async fn use_phoenix_talisman(&self, player_id: &PlayerId, instance_id: u64, hp_percent: u32) {
        if !self.revive_in_place(player_id, hp_percent).await {
            self.send_system_message(
                player_id,
                localized(
                    "server.talismanAlive",
                    "The talisman only stirs for the fallen",
                ),
            )
            .await;
            return;
        }
        self.consume_one_and_sync(player_id, instance_id).await;
    }

    /// Open the client's picker, spending nothing. Refuses here rather than
    /// after the pick so nobody chooses a colour or a picture only to be told
    /// they have no cape on.
    async fn prompt_cape_tool(&self, player_id: &PlayerId, tool: &CapeTool, prompt: ServerMessage) {
        if self.reject_if_defeated(player_id, tool.defeated).await {
            return;
        }
        let wearing = {
            let inventories = self.inventories.read().await;
            inventories
                .get(player_id)
                .is_some_and(|inv| self.wears_cape(inv))
        };
        if !wearing {
            self.send_system_message(player_id, tool.no_cape).await;
            return;
        }
        self.send_direct_message(player_id, prompt).await;
    }

    /// Whether the back slot holds something dyeable. One spelling for both
    /// the prompt (read lock) and the dye itself (write lock), so the two
    /// cannot drift into disagreeing about what a cape is.
    fn wears_cape(&self, inv: &PlayerInventory) -> bool {
        inv.equipped
            .get(&EquipSlot::Back)
            .filter(|item| !item.lent)
            .and_then(|item| self.item_defs.get(&item.item_def_id))
            .is_some_and(|def| def.is_cape())
    }

    /// Spend `instance_id` and let `apply` change the worn cape. Everything
    /// the prompt checked is checked again: the round trip through the picker
    /// is unbounded, and the cape can come off or the tool be traded away in
    /// between. One body for every cape tool, because these are the security
    /// checks — a copy per tool is a copy that drifts.
    async fn change_worn_cape(
        &self,
        player_id: &PlayerId,
        instance_id: u64,
        tool: &CapeTool,
        apply: impl FnOnce(&mut ItemInstance),
    ) {
        if self
            .reject_if_trade_reserved(player_id, instance_id, "use")
            .await
        {
            return;
        }
        if self.reject_if_defeated(player_id, tool.defeated).await {
            return;
        }

        let snapshot = {
            let mut inventories = self.inventories.write().await;
            let Some(inv) = inventories.get_mut(player_id) else {
                return;
            };
            let holds_tool = inv
                .bag
                .iter()
                .find(|item| item.instance_id == instance_id)
                .and_then(|item| self.item_defs.get(&item.item_def_id))
                .and_then(|def| def.use_effect())
                .is_some_and(|effect| (tool.recognize)(&effect));
            if !holds_tool {
                drop(inventories);
                self.send_system_message(
                    player_id,
                    localized("server.itemNotInBag", "Item not found in bag"),
                )
                .await;
                return;
            }
            if !self.wears_cape(inv) {
                drop(inventories);
                self.send_system_message(player_id, tool.no_cape).await;
                return;
            }
            apply(
                inv.equipped
                    .get_mut(&EquipSlot::Back)
                    .expect("checked above"),
            );
            consume_one(inv, instance_id);
            inv.clone()
        };

        self.mark_inventory_dirty(player_id).await;
        self.send_inventory_snapshot(player_id, snapshot).await;
        self.send_system_message(player_id, tool.done).await;
    }

    /// Dye the worn cape and spend the dye. The colour is checked first: it is
    /// the one check that reads no state.
    pub async fn dye_cape(&self, player_id: &PlayerId, instance_id: u64, color: &str) {
        let Some(color) = normalize_hex_color(color) else {
            self.send_system_message(player_id, "That is not a colour")
                .await;
            return;
        };
        self.change_worn_cape(player_id, instance_id, &CAPE_DYE, |cape| {
            cape.cape_color = Some(color)
        })
        .await;
    }

    /// Put an already-uploaded texture on the worn cape and spend the kit.
    /// `texture` is a content hash the upload endpoint handed back; it is
    /// checked against the store rather than trusted, or a client could name
    /// any string and every nearby client would turn it into a URL.
    pub async fn apply_cape_texture(&self, player_id: &PlayerId, instance_id: u64, texture: &str) {
        if !self.cape_textures.is_wearable(texture).await {
            self.send_system_message(player_id, "That picture is no longer available")
                .await;
            return;
        }
        self.change_worn_cape(player_id, instance_id, &CAPE_PRINT, |cape| {
            cape.cape_texture = Some(texture.to_string())
        })
        .await;
    }

    /// File a complaint about the texture another player is wearing. Nothing
    /// is hidden on report — an admin blocks the hash, which unwears it
    /// everywhere at once.
    pub async fn report_cape_texture(&self, reporter_id: &PlayerId, target_id: &PlayerId) {
        let (hash, target_name) = {
            let players = self.players.read().await;
            match players.get(target_id) {
                Some(target) => (target.gear.back_texture.clone(), target.name.clone()),
                None => (None, String::new()),
            }
        };
        let Some(hash) = hash else {
            self.send_system_message(reporter_id, "They are not wearing a printed cape")
                .await;
            return;
        };
        let reporter_name = self.player_name_of(reporter_id).await;
        self.cape_textures
            .record_report(&hash, &reporter_name, &target_name)
            .await;
        self.send_system_message(reporter_id, "Reported. Thank you.")
            .await;
    }

    /// Spend a coin pouch and credit its rolled copper reward.
    async fn use_coin_pouch(&self, player_id: &PlayerId, instance_id: u64, dice: &str) {
        let name = {
            let inventories = self.inventories.read().await;
            let def_id = inventories
                .get(player_id)
                .and_then(|inv| inv.bag.iter().find(|i| i.instance_id == instance_id))
                .map(|item| item.item_def_id.clone());
            match def_id {
                Some(def_id) => self.item_name(&def_id),
                // The pouch raced away since `use_item` resolved the effect.
                None => return,
            }
        };
        let copper = i64::from(crate::game::combat::roll_dice(dice));
        self.consume_one_and_sync(player_id, instance_id).await;
        self.award_copper(player_id, copper).await;
        self.record_gold_source(crate::metrics::GoldSource::CoinPouch, 1, copper)
            .await;
        info!(
            "Player {} opened a coin pouch: +{} copper",
            self.player_name_of(player_id).await,
            copper
        );
        self.send_system_message(
            player_id,
            localized(
                "server.coinPouchOpened",
                format!("You open the {name} and find {}.", format_copper(copper)),
            )
            .with_param("amount", copper.to_string()),
        )
        .await;
    }

    /// Drink a healing potion: roll its dice and restore HP up to the cap.
    /// Refuses (keeping the potion) if the player is defeated, already full,
    /// or drank within the shared cooldown.
    async fn use_healing_item(&self, player_id: &PlayerId, instance_id: u64, heal_dice: &str) {
        let Some((health, max_health, drank_at)) = self
            .players
            .read()
            .await
            .get(player_id)
            .map(|p| (p.health, p.max_health, p.drank_at))
        else {
            return;
        };
        let refusal = if health == 0 {
            Some(localized(
                "server.drinkDefeated",
                "You can't drink while defeated",
            ))
        } else if health >= max_health {
            Some(localized(
                "server.fullHealth",
                "You are already at full health",
            ))
        } else {
            let elapsed = Self::now_ms().saturating_sub(drank_at);
            let cooldown = *super::combat::HEALING_POTION_COOLDOWN_MS;
            if elapsed < cooldown {
                let remaining_tenths = (cooldown - elapsed).div_ceil(100);
                let seconds = format!("{}.{}", remaining_tenths / 10, remaining_tenths % 10);
                Some(
                    localized(
                        "server.drinkCooldown",
                        format!("You can't drink another potion yet (ready in {seconds}s)"),
                    )
                    .with_param("seconds", seconds),
                )
            } else {
                None
            }
        };
        if let Some(message) = refusal {
            self.send_system_message(player_id, message).await;
            return;
        }

        let Some(def_id) = self.consume_one_and_sync(player_id, instance_id).await else {
            return;
        };
        if let Some((_, player)) = self
            .heal_player(
                player_id,
                crate::game::combat::roll_dice(heal_dice),
                "potion",
                |p| p.drank_at = Self::now_ms(),
            )
            .await
        {
            let name = self
                .item_defs
                .get(&def_id)
                .map_or(def_id.as_str(), |d| d.name.as_str());
            self.send_system_message(
                player_id,
                localized(
                    "server.drankPotion",
                    format!(
                        "You drank {name} (HP {}/{}).",
                        player.health, player.max_health
                    ),
                )
                .with_param("item", def_id)
                .with_param("health", player.health.to_string())
                .with_param("max_health", player.max_health.to_string()),
            )
            .await;
        }
    }

    /// Eat food or fish; raw fish near a campfire grills instead.
    /// `force_debuff` pins the `debuff` roll for tests.
    pub(super) async fn use_eat_item(
        &self,
        player_id: &PlayerId,
        instance_id: u64,
        eat: &crate::item_defs::EatEffect,
        force_debuff: Option<bool>,
    ) {
        let crate::item_defs::EatEffect {
            nutrition,
            raw_fish,
            debuff,
            alcohol,
            teaches,
        } = eat;
        let (nutrition, raw_fish, alcohol) = (*nutrition, *raw_fish, *alcohol);
        if self
            .reject_if_defeated(player_id, "You can't eat while defeated")
            .await
        {
            return;
        }

        let (def_id, position, floor_level) = {
            let inventories = self.inventories.read().await;
            let def_id = match inventories
                .get(player_id)
                .and_then(|inv| inv.bag.iter().find(|i| i.instance_id == instance_id))
            {
                Some(item) => item.item_def_id.clone(),
                None => return,
            };
            drop(inventories);
            let players = self.players.read().await;
            let Some(p) = players.get(player_id) else {
                return;
            };
            (def_id, p.position, p.floor_level)
        };

        if onlinerpg_shared::meal::is_inn_special(&def_id) {
            return;
        }
        if raw_fish
            && self
                .try_start_grill(player_id, instance_id, &def_id, &position, floor_level)
                .await
        {
            return;
        }

        let (outcome, gained) = self.apply_eat(player_id, nutrition).await;
        // A meal that adds no satiation (already full) is refused outright —
        // nothing has been consumed yet.
        if gained == 0 {
            self.send_system_message(
                player_id,
                localized("server.tooFull", "You are too full to eat another bite"),
            )
            .await;
            return;
        }
        self.consume_one_and_sync(player_id, instance_id).await;
        self.settle_meal(player_id, &def_id, outcome, gained).await;
        if let Some(debuff) = debuff {
            self.inflict_debuff(player_id, debuff, force_debuff).await;
        }
        if let Some(units) = alcohol {
            self.apply_alcohol(player_id, units).await;
        }
        if let Some(skill) = teaches {
            if self.learn_skill(player_id, *skill).await {
                self.send_system_message(
                    player_id,
                    localized(
                        "server.learnedTelepathy",
                        "Your mind opens. With your eyes covered you still sense the living around you.",
                    ),
                )
                .await;
            }
        }
    }

    /// Use a campfire kit outdoors and out of standing water.
    async fn use_campfire_kit(&self, player_id: &PlayerId, instance_id: u64) {
        if self
            .reject_if_defeated(player_id, "You can't build a fire while defeated")
            .await
        {
            return;
        }
        let Some((placement, floor_level)) = self.campfire_placement(player_id).await else {
            return;
        };
        self.consume_one_and_sync(player_id, instance_id).await;
        self.spawn_campfire(
            placement,
            floor_level,
            onlinerpg_shared::hunger::CAMPFIRE_DURATION_MS,
        )
        .await;
        self.send_system_message(
            player_id,
            localized("server.campfire", "You light a campfire."),
        )
        .await;
    }

    pub(super) async fn campfire_placement(
        &self,
        player_id: &PlayerId,
    ) -> Option<(crate::types::Position, i8)> {
        self.outdoor_placement(
            player_id,
            PLACEMENT_DISTANCE_M,
            "You can only build a campfire outdoors",
            "You can't light a fire in water",
        )
        .await
    }

    /// Where something placed by `player_id` would land: `distance_m` in front
    /// of them, or their own feet when something blocks the way. `None` once
    /// the refusal (indoors, in water) has been sent to them.
    pub(super) async fn outdoor_placement(
        &self,
        player_id: &PlayerId,
        distance_m: f32,
        indoors_refusal: &str,
        water_refusal: &str,
    ) -> Option<(crate::types::Position, i8)> {
        let (position, rotation, floor_level) = {
            let players = self.players.read().await;
            let p = players.get(player_id)?;
            (p.position, p.rotation, p.floor_level)
        };
        if floor_level != super::fishing::OVERWORLD_FLOOR {
            self.send_system_message(player_id, indoors_refusal).await;
            return None;
        }
        let forward = crate::types::Position {
            x: position.x + rotation.sin() * distance_m,
            y: position.y,
            z: position.z + rotation.cos() * distance_m,
        };
        let placement = {
            let cache = self.passability_read();
            let floor = super::passability::authoritative_floor(&cache, &position);
            if super::passability::wrapped_block_info(
                &cache, position.x, position.z, forward.x, forward.z, floor, position.y,
            )
            .is_some()
            {
                position
            } else {
                forward.wrapped_x()
            }
        };
        let wx = onlinerpg_shared::wrap_world_x(placement.x);
        let in_water = self
            .water_depth_at(wx, placement.z)
            .await
            .is_some_and(|depth| depth > onlinerpg_shared::fishing::MIN_FISHABLE_DEPTH_M);
        if in_water {
            self.send_system_message(player_id, water_refusal).await;
            return None;
        }
        Some((placement, floor_level))
    }

    /// Heal an alive, wounded player by up to `amount` and broadcast the new HP.
    /// Returns the HP restored and the player as healed.
    pub(super) async fn heal_player(
        &self,
        player_id: &PlayerId,
        amount: u32,
        source: &str,
        on_heal: impl FnOnce(&mut crate::types::Player),
    ) -> Option<(u32, crate::types::Player)> {
        let (restored, player) = {
            let mut players = self.players.write().await;
            let player = players
                .get_mut(player_id)
                .filter(|p| p.health > 0 && p.health < p.max_health)?;
            let old_health = player.health;
            player.health = player.health.saturating_add(amount).min(player.max_health);
            on_heal(player);
            self.combat_audit.health(old_health, player, source);
            (player.health - old_health, player.clone())
        };
        self.mark_dirty(player_id).await;
        self.mark_party_vitals_dirty(player_id).await;
        self.publish_nearby(
            &player.position,
            player.floor_level,
            ServerMessage::PlayerHealthUpdate {
                player_id: *player_id,
                health: player.health,
                max_health: player.max_health,
            },
            None,
        )
        .await;
        Some((restored, player))
    }

    /// If the player is defeated (or gone), message them and return true so
    /// the caller can bail. Shared guard for read-a-scroll style consumables.
    pub(super) async fn reject_if_defeated(&self, player_id: &PlayerId, message: &str) -> bool {
        let defeated = match self.players.read().await.get(player_id) {
            Some(player) => player.health == 0,
            None => return true,
        };
        if defeated {
            self.send_system_message(player_id, message).await;
        }
        defeated
    }

    pub(super) async fn use_return_scroll(&self, player_id: &PlayerId, instance_id: u64) -> bool {
        if self
            .reject_if_defeated(player_id, "You can't read while defeated")
            .await
        {
            return false;
        }

        self.consume_one_and_sync(player_id, instance_id).await;
        self.teleport_to_town_with_effects(player_id).await;
        true
    }

    /// Read a scroll of party summon: ask one online party member to
    /// teleport to the reader's side. Refuses — keeping the scroll — while
    /// defeated, in combat, or with no one to call, like the enchant
    /// scroll's guard.
    async fn use_party_summon_scroll(
        &self,
        player_id: &PlayerId,
        instance_id: u64,
        target: Option<PlayerId>,
    ) {
        if self
            .reject_if_defeated(player_id, "You can't read while defeated")
            .await
        {
            return;
        }

        // A summons gathers a party in peace; escape under fire is the
        // return scroll's job. Reading waits out the same clock that gates
        // accepting, so a fight (or a future PvP blob) can't open with one.
        let in_combat = {
            let players = self.players.read().await;
            players.get(player_id).is_some_and(Self::in_combat)
        };
        if in_combat {
            self.send_system_message(
                player_id,
                localized("server.readCombat", "You can't read this while in combat"),
            )
            .await;
            return;
        }

        match self.try_cast_party_summon(player_id, target).await {
            SummonCast::Called => {
                self.consume_one_and_sync(player_id, instance_id).await;
            }
            SummonCast::NoMembers => {
                self.send_system_message(player_id, "Summon: no party members to call.")
                    .await
            }
            SummonCast::AllInside => {
                self.send_system_message(
                    player_id,
                    "Summon: everyone you could call is already in this dungeon.",
                )
                .await
            }
            SummonCast::ChooseMember => {
                self.send_system_message(player_id, "Summon: choose who to call.")
                    .await
            }
            SummonCast::NotCallable => {
                self.send_system_message(player_id, "Summon: that member can't be called.")
                    .await
            }
            SummonCast::CallStillOut => {
                self.send_system_message(player_id, "Summon: your call is still out.")
                    .await
            }
        }
    }

    /// Read a scroll of enchant weapon: +1 to the wielded weapon, added to
    /// attack and damage rolls.
    async fn use_enchant_weapon_scroll(&self, player_id: &PlayerId, instance_id: u64) {
        self.read_enchant_scroll(
            player_id,
            instance_id,
            EnchantScroll {
                select: |inv, defs, _| {
                    inv.equipped
                        .get(&EquipSlot::MainHand)
                        .filter(|item| {
                            !item.locked
                                && !item.lent
                                && defs.get(&item.item_def_id).is_some_and(|d| d.is_weapon())
                        })
                        .map(|_| EquipSlot::MainHand)
                },
                ladder: enchant_success_bp,
                no_target: "You have no weapon wielded that is unlocked for enchanting",
                destroyed: |name| {
                    format!(
                        "The runes flare out of control — your {name} bursts into glittering dust!"
                    )
                },
                honed: |name, enchant| {
                    format!("The runes sink into your {name}, honing its edge. (+{enchant})")
                },
            },
        )
        .await;
    }

    /// Read a scroll of enchant armor: +1 to one random worn armor piece,
    /// added to the wearer's guard.
    async fn use_enchant_armor_scroll(&self, player_id: &PlayerId, instance_id: u64) {
        self.read_enchant_scroll(
            player_id,
            instance_id,
            EnchantScroll {
                select: |inv, defs, pick| {
                    let worn: Vec<EquipSlot> = inv
                        .equipped
                        .iter()
                        .filter(|(_, item)| {
                            !item.locked
                                && !item.lent
                                && defs.get(&item.item_def_id).is_some_and(|d| d.is_armor())
                        })
                        .map(|(slot, _)| *slot)
                        .collect();
                    (!worn.is_empty()).then(|| worn[pick as usize % worn.len()])
                },
                ladder: armor_enchant_success_bp,
                no_target: "You have no armor worn that is unlocked for enchanting",
                destroyed: |name| {
                    format!("The runes flare out of control — your {name} crumbles to dust!")
                },
                honed: |name, enchant| {
                    format!("The runes sink into your {name}, hardening it. (+{enchant})")
                },
            },
        )
        .await;
    }

    /// Validate the target before spending materials and rolling its enchant.
    async fn read_enchant_scroll(
        &self,
        player_id: &PlayerId,
        instance_id: u64,
        scroll: EnchantScroll,
    ) {
        if self
            .reject_if_defeated(player_id, "You can't read while defeated")
            .await
        {
            return;
        }
        // Oil consumption cannot reconcile trade reservations.
        if self
            .reject_if_trading(player_id, "read an enchant scroll")
            .await
        {
            return;
        }

        let actor = self.item_audit_actor(player_id).await;
        let record_failure = self
            .players
            .read()
            .await
            .get(player_id)
            .is_some_and(|player| !player.is_official_npc);
        let (roll_bp, pick) = {
            let mut rng = rand::thread_rng();
            (rng.gen_range(0..ENCHANT_BP_SCALE), rng.gen::<u64>())
        };

        let (snapshot, message, enchant_log, scroll_def, success) = {
            let mut inventories = self.inventories.write().await;
            let inv = match inventories.get_mut(player_id) {
                Some(inv) => inv,
                None => return,
            };

            let Some(slot) = (scroll.select)(inv, &self.item_defs, pick) else {
                drop(inventories);
                self.send_system_message(player_id, scroll.no_target).await;
                return;
            };

            // No oil, no reading: the scroll stays in the bag.
            if draw_from_bag(&mut inv.bag, WHETSTONE_OIL_ITEM_ID, 1, true).is_empty() {
                drop(inventories);
                self.send_system_message(
                    player_id,
                    "You need Whetstone Oil to prepare the gear before the runes bite.",
                )
                .await;
                return;
            }

            // Spent whether the enchant takes or the piece breaks.
            let scroll_def = consume_one(inv, instance_id);

            let item = inv.equipped.get_mut(&slot).expect("the selector found it");
            let name = self.item_name(&item.item_def_id);
            let success = roll_bp < (scroll.ladder)(item.enchant);
            let (message, enchant_log) = if !success {
                let log = format!(
                    "destroyed {} enchanting at +{}",
                    item.item_def_id, item.enchant
                );
                if record_failure
                    && self
                        .item_defs
                        .get(&item.item_def_id)
                        .is_some_and(|def| def.is_weapon())
                {
                    if let Some(character_id) = actor.character_id {
                        self.pending_weapon_enchant_failures.write().await.push(
                            crate::metrics::WeaponEnchantFailure {
                                id: uuid::Uuid::new_v4().to_string(),
                                timestamp: crate::auth::unix_now(),
                                character_id,
                                name: actor.name.clone(),
                                item_def_id: item.item_def_id.clone(),
                                item_name: name.clone(),
                                enchant: item.enchant,
                            },
                        );
                    }
                }
                inv.equipped.remove(&slot);
                ((scroll.destroyed)(&name), log)
            } else {
                item.enchant += 1;
                (
                    (scroll.honed)(&name, item.enchant),
                    format!("enchanted {} to +{}", item.item_def_id, item.enchant),
                )
            };
            (
                inv.clone(),
                message,
                enchant_log,
                scroll_def,
                success.then_some(slot == EquipSlot::MainHand),
            )
        };

        let name = actor.name;
        info!("{name} {enchant_log}");
        let reagents = std::iter::once(WHETSTONE_OIL_ITEM_ID).chain(scroll_def.as_deref());
        self.log_consumed(player_id, reagents).await;
        self.mark_inventory_dirty(player_id).await;
        self.send_inventory_snapshot(player_id, snapshot).await;
        self.send_system_message(player_id, message).await;
        if let Some(weapon) = success {
            if let Some((position, _, floor_level, _)) = self.player_pose(player_id).await {
                self.publish_nearby(
                    &position,
                    floor_level,
                    ServerMessage::EquipmentEnchantSucceeded {
                        player_id: *player_id,
                        weapon,
                    },
                    None,
                )
                .await;
            }
        }
    }

    /// Display name for an item def, falling back to the raw id.
    pub(super) fn item_name(&self, item_def_id: &str) -> String {
        self.item_defs
            .get(item_def_id)
            .map(|def| def.name.clone())
            .unwrap_or_else(|| item_def_id.to_string())
    }

    /// Remove one unit of `instance_id` from the player's bag (dropping the
    /// instance when the stack empties), persist, and push the fresh snapshot
    /// to the client.
    /// Whether the player carries at least one `item_def_id`, bag or worn.
    pub(super) async fn holds_item(&self, player_id: &PlayerId, item_def_id: &str) -> bool {
        self.inventories
            .read()
            .await
            .get(player_id)
            .is_some_and(|inv| inv.has_item(item_def_id))
    }

    /// The `consumed` line log audits count; callers that spend items under
    /// their own inventory lock call this after `consume_one`.
    pub(super) async fn log_consumed<'a>(
        &self,
        player_id: &PlayerId,
        def_ids: impl IntoIterator<Item = &'a str>,
    ) {
        if let Some((position, _, floor_level, name)) = self.player_pose(player_id).await {
            let place = crate::dungeon_defs::place_label(&position, floor_level);
            for def_id in def_ids {
                info!("{name} consumed {def_id} at {place}");
            }
        }
    }

    pub(super) async fn consume_one_and_sync(
        &self,
        player_id: &PlayerId,
        instance_id: u64,
    ) -> Option<String> {
        let (snapshot, item_def_id) = {
            let mut inventories = self.inventories.write().await;
            let inv = inventories.get_mut(player_id)?;
            let def_id = consume_one(inv, instance_id)?;
            (inv.clone(), def_id)
        };

        self.log_consumed(player_id, [item_def_id.as_str()]).await;
        self.mark_dirty(player_id).await;
        self.mark_inventory_dirty(player_id).await;
        self.send_inventory_snapshot(player_id, snapshot).await;
        Some(item_def_id)
    }

    pub(super) async fn spawn_ground_item(&self, ground_item: GroundItem) {
        self.spawn_ground_drop(ground_item, true).await;
    }

    async fn spawn_ground_drop(&self, ground_item: GroundItem, eligible: bool) {
        let position = ground_item.position;
        let floor_level = ground_item.floor_level;
        let instance_id = ground_item.instance_id;
        let claimed = ground_item.claimed_by.is_some();
        let spawned_at_ms = Self::now_ms();
        let despawn_at_ms =
            spawned_at_ms.saturating_add(self.ground_item_lifetime_ms(&ground_item.item_def_id));
        {
            let mut ground_items = self.ground_items.write().await;
            ground_items.insert(
                instance_id,
                ServerGroundItem {
                    item: ground_item.clone(),
                    spawned_at_ms,
                    despawn_at_ms,
                },
            );
        }
        self.publish_nearby(
            &position,
            floor_level,
            ServerMessage::GroundItemSpawned { item: ground_item },
            None,
        )
        .await;
        if claimed {
            let game_state = self.clone();
            tokio::spawn(async move {
                tokio::time::sleep(LOOT_CLAIM).await;
                game_state
                    .release_loot(instance_id, Some(spawned_at_ms), eligible)
                    .await;
            });
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) async fn spawn_world_drops(
        &self,
        origin: crate::types::Position,
        floor_level: i8,
        source_level: Option<u8>,
        bonus_item_ids: Vec<String>,
        owner: PlayerId,
        drops_horns: bool,
        eligible: bool,
    ) {
        /// How far from the loot origin a world drop scatters.
        const WORLD_DROP_OFFSET_METERS: f32 = 1.5;

        let mut item_def_ids = bonus_item_ids;
        {
            let mut rng = rand::thread_rng();
            item_def_ids.extend(
                self.world_drop_defs
                    .roll(&mut rng, source_level)
                    .into_iter()
                    .filter(|id| {
                        drops_horns || crate::estate_defense_defs::grade_for_horn(id).is_none()
                    }),
            );
        }
        self.record_item_drops(&item_def_ids, source_level.is_some());
        if !item_def_ids.is_empty() {
            info!(
                "Bonus drops {:?} at ({:.1},{:.1}) {}",
                item_def_ids,
                origin.x,
                origin.z,
                crate::dungeon_defs::place_label(&origin, floor_level)
            );
        }
        self.spawn_scattered_items(
            item_def_ids,
            origin,
            floor_level,
            WORLD_DROP_OFFSET_METERS,
            WORLD_DROP_OFFSET_METERS,
            owner,
            eligible,
        )
        .await;
    }

    /// Scatter drops onto walkable floor, claimed by `owner`.
    #[allow(clippy::too_many_arguments)]
    pub(super) async fn spawn_scattered_items(
        &self,
        item_def_ids: Vec<String>,
        origin: crate::types::Position,
        floor_level: i8,
        min_r: f32,
        max_r: f32,
        owner: PlayerId,
        eligible: bool,
    ) {
        use std::f32::consts::TAU;

        if item_def_ids.is_empty() {
            return;
        }
        let mut positions: Vec<_> = {
            let mut rng = rand::thread_rng();
            (0..item_def_ids.len())
                .map(|_| {
                    let angle = rng.gen_range(0.0..TAU);
                    let radius = rng.gen_range(min_r..=max_r);
                    super::combat::offset_position_at_angle(origin, angle, radius)
                })
                .collect()
        };
        self.loot_drop_positions(origin, floor_level, &mut positions)
            .await;

        for (item_def_id, position) in item_def_ids.into_iter().zip(positions) {
            let instance_id = self.next_instance_id().await;
            self.spawn_ground_drop(
                GroundItem {
                    instance_id,
                    item_def_id,
                    position,
                    floor_level,
                    quantity: 1,
                    enchant: 0,
                    dropped_by: None,
                    claimed_by: Some(owner),
                    cape_color: None,
                    cape_texture: None,
                },
                eligible,
            )
            .await;
        }
    }

    /// Validate every quantity before dropping bag items or equipped gear.
    pub async fn drop_items(&self, player_id: &PlayerId, mut items: Vec<BagLineItem>) {
        if items.len() > BUNDLE_CAPACITY {
            self.send_system_message(
                player_id,
                localized("server.dropLimit", "Drop at most 100 piles at once."),
            )
            .await;
            return;
        }
        items.retain(|i| i.qty > 0);
        if items.is_empty() {
            return;
        }
        if self.reject_if_trading(player_id, "drop").await {
            return;
        }
        let Some(quantities) =
            super::checked_batch_quantities(items.iter().map(|item| (item.instance_id, item.qty)))
        else {
            self.send_system_message(
                player_id,
                localized("server.invalidQuantity", "Invalid batch quantity"),
            )
            .await;
            return;
        };
        if self
            .reject_if_holding_up_stall(player_id, quantities.keys().copied(), "drop")
            .await
        {
            return;
        }
        let (player_position, rotation, floor_level) = {
            let players = self.players.read().await;
            match players.get(player_id) {
                Some(p) => (p.position, p.rotation, p.floor_level),
                None => return,
            }
        };

        let npc_def = self.official_npc_def(player_id).await;
        let mut seen = std::collections::HashSet::new();
        items.retain(|r| seen.insert(r.instance_id));
        let landings = if items.len() >= BUNDLE_THRESHOLD {
            1
        } else {
            items.len()
        };
        let mut positions = (0..landings)
            .map(|_| drop_landing_position(player_position, rotation))
            .collect::<Vec<_>>();
        self.loot_drop_positions(player_position, floor_level, &mut positions)
            .await;
        // A split or merged stack cannot be traced by its original item id.
        let drops_stack = self
            .inventories
            .read()
            .await
            .get(player_id)
            .is_some_and(|inv| {
                inv.bag.iter().any(|item| {
                    quantities.contains_key(&item.instance_id)
                        && self.item_defs.stackable(&item.item_def_id)
                })
            });
        let save = if let Some(db) = self.item_store.get().filter(|_| drops_stack) {
            let guard = self.persistence_lock.lock().await;
            let Some(character) = self.get_player_save_data(player_id).await else {
                return;
            };
            Some((guard, db.clone(), character))
        } else {
            None
        };
        let mut audit = Vec::new();
        let (notice, bundle_id) = {
            let mut ground = self.ground_items.write().await;
            let mut inventories = self.inventories.write().await;
            let Some(inv) = inventories.get_mut(player_id) else {
                return;
            };
            let now = Self::now_ms();
            let result = (|| {
                let mut entries = Vec::with_capacity(items.len());
                let mut equipped = Vec::new();
                let mut treat_count = 0;
                let by_id: std::collections::HashMap<_, _> = inv
                    .bag
                    .iter()
                    .filter(|i| quantities.contains_key(&i.instance_id))
                    .map(|i| (i.instance_id, i))
                    .collect();
                for req in &items {
                    let id = req.instance_id;
                    let qty = quantities[&id];
                    let (item, available) = if let Some(&i) = by_id.get(&id) {
                        (i, i.quantity)
                    } else if let Some((slot, i)) =
                        inv.equipped.iter().find(|(_, i)| i.instance_id == id)
                    {
                        equipped.push(*slot);
                        (i, 1)
                    } else {
                        return Err(localized("server.itemMissing", "Item not found"));
                    };
                    if item.lent {
                        return Err(LENT_ITEM_MESSAGE.into());
                    }
                    if item.locked {
                        return Err(LOCKED_ITEM_MESSAGE.into());
                    }
                    if qty > available {
                        return Err(localized(
                            "server.insufficientItems",
                            "Not enough of that item",
                        ));
                    }
                    if npc_def.is_some_and(|d| d.in_loadout(&item.item_def_id)) {
                        return Err(localized(
                            "server.dropIssued",
                            "You never drop your issued gear",
                        ));
                    }
                    treat_count += usize::from(treat_for(&item.item_def_id).is_some());
                    let stackable = self.item_defs.stackable(&item.item_def_id);
                    let piles = if stackable { 1 } else { qty as usize };
                    if entries.len() + piles > BUNDLE_CAPACITY {
                        return Err(localized(
                            "server.dropLimit",
                            "Drop at most 100 piles at once.",
                        ));
                    }
                    for _ in 0..piles {
                        entries.push((
                            id,
                            stackable || available > 1,
                            GroundItem {
                                instance_id: id,
                                item_def_id: item.item_def_id.clone(),
                                position: player_position,
                                floor_level,
                                quantity: if stackable { qty } else { 1 },
                                enchant: item.enchant,
                                cape_color: item.cape_color.clone(),
                                cape_texture: item.cape_texture.clone(),
                                dropped_by: Some(*player_id),
                                claimed_by: None,
                            },
                        ));
                    }
                }
                let target = if treat_count == 0 {
                    ground.placement(self, player_position, floor_level, entries.len(), now)
                } else if treat_count == items.len() {
                    bundles::Placement::Loose
                } else {
                    return Err(localized("server.dropTreat", "Drop pet food separately."));
                };
                let fits = match &target {
                    bundles::Placement::Append(_) => true,
                    bundles::Placement::Wrap(ids) => {
                        !ids.is_empty()
                            || ground.fits(*player_id, floor_level, &positions[..1], false)
                    }
                    bundles::Placement::Loose => {
                        entries.len() <= positions.len()
                            && ground.fits(*player_id, floor_level, &positions, true)
                    }
                };
                if !fits {
                    return Err(localized(
                        "server.dropCrowded",
                        "Too many items here. Move a little farther away.",
                    ));
                }
                Ok((target, entries, equipped, treat_count > 0))
            })();
            let (mut target, entries, equipped, treats) = match result {
                Ok(ok) => ok,
                Err(msg) => {
                    drop(inventories);
                    drop(ground);
                    self.send_system_message(player_id, msg).await;
                    return;
                }
            };
            let gear: Vec<_> = equipped
                .into_iter()
                .filter_map(|slot| inv.equipped.remove(&slot).map(|item| (slot, item)))
                .collect();
            let hold = BagHold::take_drops(&mut inv.bag, &quantities, save.is_some());
            if let Some((_guard, db, character)) = save {
                let rows = serialize_inventory(inv);
                drop(inventories);
                drop(ground);
                let saved = super::auth_db(move || {
                    let inventory = (character.character_id, rows);
                    db.save_batch(&[character], &[inventory], &[], &[], None)
                })
                .await;
                if let Err(error) = saved {
                    warn!(%error, "Failed to save dropped items");
                    {
                        let mut inventories = self.inventories.write().await;
                        if let Some(inv) = inventories.get_mut(player_id) {
                            hold.restore(&mut inv.bag);
                            inv.equipped.extend(gear);
                        }
                    }
                    self.push_inventory_update(player_id).await;
                    self.send_system_message(
                        player_id,
                        "Could not save the drop. Your items were returned.",
                    )
                    .await;
                    return;
                }
                ground = self.ground_items.write().await;
                if !treats {
                    target = ground.placement(
                        self,
                        player_position,
                        floor_level,
                        entries.len(),
                        Self::now_ms(),
                    );
                }
            }
            let wrapping = u64::from(matches!(target, bundles::Placement::Wrap(_)));
            let needed = entries.iter().filter(|(_, fresh, _)| *fresh).count() as u64 + wrapping;
            let first = if needed == 0 {
                0
            } else {
                self.reserve_instance_ids(needed).await
            };
            let mut next = first + wrapping;
            let mut drops = Vec::with_capacity(entries.len());
            for (i, (id, fresh, mut item)) in entries.into_iter().enumerate() {
                if fresh {
                    item.instance_id = next;
                    next += 1;
                }
                item.position = positions[i % positions.len()];
                audit.push((id, item.clone()));
                drops.push(ServerGroundItem {
                    spawned_at_ms: now,
                    despawn_at_ms: now + self.ground_item_lifetime_ms(&item.item_def_id),
                    item,
                });
            }
            let bundle_id = match &target {
                bundles::Placement::Append(id) => Some(*id),
                bundles::Placement::Wrap(_) => Some(first),
                bundles::Placement::Loose => None,
            };
            let notice = ground.place(self, target, drops, first);
            (notice, bundle_id)
        };
        self.mark_inventory_dirty(player_id).await;
        self.push_inventory_update(player_id).await;
        self.notify_bundle(notice).await;
        self.abort_fishing_if_rod_lost(player_id).await;
        self.abort_instrument_if_lost(player_id).await;
        let actor = self.item_audit_actor(player_id).await;
        for (id, item) in audit {
            actor.log_transfer("drop", &item, item.quantity, Some(id), bundle_id);
            if let (Some(character), Some(kind)) =
                (actor.character_id, treat_for(&item.item_def_id))
            {
                self.offer_shelter_treat(
                    player_id,
                    character,
                    kind,
                    item.instance_id,
                    item.position,
                    floor_level,
                )
                .await;
            }
        }
    }

    pub async fn debug_drop_item(&self, player_id: &PlayerId, item_def_id: &str) {
        if self.item_defs.get(item_def_id).is_none() {
            self.send_system_message(player_id, "Unknown item").await;
            return;
        }

        let (player_position, rotation, floor_level) = {
            let players = self.players.read().await;
            match players.get(player_id) {
                Some(p) => (p.position, p.rotation, p.floor_level),
                None => return,
            }
        };

        let preferred = drop_landing_position(player_position, rotation);
        let position = self
            .loot_drop_position(player_position, floor_level, preferred)
            .await;

        let instance_id = self.next_instance_id().await;
        self.spawn_ground_item(GroundItem {
            instance_id,
            item_def_id: item_def_id.to_string(),
            position,
            floor_level,
            quantity: 1,
            enchant: 0,
            dropped_by: Some(*player_id),
            claimed_by: None,
            cape_color: None,
            cape_texture: None,
        })
        .await;
    }

    pub async fn pickup_item(&self, player_id: &PlayerId, instance_id: u64) {
        self.bump_action_version(player_id).await;
        let party = self.loot_sharing_mate_ids(player_id).await;
        self.collect_ground_item(
            player_id,
            instance_id,
            PickupSource::Player(MAX_PICKUP_DISTANCE),
            &party,
        )
        .await;
    }

    pub async fn pickup_nearby_items(&self, player_id: &PlayerId) {
        self.bump_action_version(player_id).await;
        let Some((position, _, floor_level, _)) = self.player_pose(player_id).await else {
            return;
        };
        let party = self.loot_sharing_mate_ids(player_id).await;
        let mut candidates = {
            let ground_items = self.ground_items.read().await;
            ground_items
                .values()
                .filter_map(|entry| {
                    if entry.item.floor_level != floor_level
                        || entry.claim_against(player_id, &party).is_some()
                    {
                        return None;
                    }
                    let distance_sq = entry.item.position.dist_xz_sq(&position);
                    (distance_sq <= NEARBY_PICKUP_DISTANCE * NEARBY_PICKUP_DISTANCE)
                        .then_some((distance_sq, entry.item.instance_id))
                })
                .collect::<Vec<_>>()
        };
        candidates.sort_unstable_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        for (_, instance_id) in candidates {
            self.collect_ground_item(
                player_id,
                instance_id,
                PickupSource::Player(NEARBY_PICKUP_DISTANCE),
                &party,
            )
            .await;
        }
    }

    pub(super) async fn collect_ground_item(
        &self,
        player_id: &PlayerId,
        instance_id: u64,
        source: PickupSource,
        party: &[PlayerId],
    ) -> bool {
        let (player_pos, player_floor, max_distance, pet_name) = {
            let players = self.players.read().await;
            let Some(player) = players.get(player_id).filter(|p| p.health > 0) else {
                return false;
            };
            let (range, name) = match source {
                PickupSource::Player(range) => (range, None),
                PickupSource::Pet => {
                    let Some(pet) = player.pet.as_ref().filter(|pet| pet.satiety > 0) else {
                        return false;
                    };
                    (PET_FETCH_RADIUS, Some(pet.name.clone()))
                }
            };
            (player.position, player.floor_level, range, name)
        };

        let ground_item = {
            let ground_items = self.ground_items.read().await;
            match ground_items.get(&instance_id) {
                Some(sgi) => {
                    if let Some(claim) = sgi.claim_against(player_id, party) {
                        drop(ground_items);
                        self.send_loot_claimed_message(player_id, claim).await;
                        return false;
                    }
                    sgi.item.clone()
                }
                None => {
                    self.send_system_message(
                        player_id,
                        localized("server.itemGone", "Item no longer exists"),
                    )
                    .await;
                    return false;
                }
            }
        };

        if ground_item.position.dist_xz_sq(&player_pos) > max_distance * max_distance {
            self.send_system_message(player_id, localized("server.tooFar", "Too far away"))
                .await;
            return false;
        }

        if player_floor != ground_item.floor_level {
            self.send_system_message(
                player_id,
                localized("server.otherFloor", "Item is on a different floor"),
            )
            .await;
            return false;
        }

        if ground_item.item_def_id == COIN_PILE_ITEM_ID {
            return self
                .pickup_coin_pile(player_id, &ground_item, party, pet_name)
                .await;
        }

        let stackable = self.item_defs.stackable(&ground_item.item_def_id);
        let max_weight = self.max_carry_weight(player_id).await;
        let armor_mult = self.armor_weight_mult(player_id).await;
        let item_weight = self
            .item_defs
            .weight_with(&ground_item.item_def_id, armor_mult);
        // Reserve a bag ID before locking; unused when the pickup merges.
        let bag_instance_id = self.next_instance_id().await;

        // Acquire write lock for both weight check and mutation atomically
        let item_position = ground_item.position;
        let (take, remaining, snapshot, received_id) = {
            let mut ground_items = self.ground_items.write().await;
            let Some(entry) = ground_items.get_mut(&instance_id) else {
                self.send_system_message(
                    player_id,
                    localized("server.itemGone", "Item no longer exists"),
                )
                .await;
                return false;
            };
            if let Some(claim) = entry.claim_against(player_id, party) {
                drop(ground_items);
                self.send_loot_claimed_message(player_id, claim).await;
                return false;
            }
            // Another picker may have reduced the pile.
            let available = if stackable { entry.item.quantity } else { 1 };

            let mut inventories = self.inventories.write().await;
            let Some(inv) = inventories.get_mut(player_id) else {
                return false;
            };
            let headroom = max_weight - self.calc_total_weight(inv, armor_mult);
            let take = pickup_quantity(available, headroom, item_weight);
            if take == 0 {
                drop(inventories);
                drop(ground_items);
                self.send_system_message(
                    player_id,
                    localized("server.tooHeavy", "Too heavy to carry"),
                )
                .await;
                return false;
            }

            if take < available {
                entry.item.quantity = available - take;
            } else {
                ground_items.remove(&instance_id);
            }
            let inserted = stack_into_bag(
                &mut inv.bag,
                BagInsert::from_ground(&ground_item, stackable, bag_instance_id, take),
            );
            (
                take,
                available - take,
                inv.clone(),
                inserted.first_instance_id,
            )
        };

        self.mark_inventory_dirty(player_id).await;
        self.send_inventory_snapshot(player_id, snapshot).await;
        self.item_audit_actor(player_id).await.log_transfer(
            "pickup",
            &ground_item,
            take,
            received_id,
            None,
        );
        let update = if remaining == 0 {
            ServerMessage::GroundItemRemoved {
                instance_id,
                picked_up_by: Some(*player_id),
                pet_name,
            }
        } else {
            let message = match &pet_name {
                Some(name) => localized(
                    "pet.partialPickup",
                    format!(
                        "{name} picked up {} x{take}. Carry limit reached. {remaining} left.",
                        self.item_name(&ground_item.item_def_id)
                    ),
                )
                .with_param("name", name.clone())
                .with_param("item", ground_item.item_def_id)
                .with_param("taken", take.to_string())
                .with_param("remaining", remaining.to_string()),
                None => {
                    format!("Too heavy to carry it all — took {take}, left {remaining}.").into()
                }
            };
            self.send_system_message(player_id, message).await;
            ServerMessage::GroundItemQuantityChanged {
                instance_id,
                quantity: remaining,
                picked_up_by: Some(*player_id),
                pet_name,
            }
        };
        self.publish_nearby(&item_position, player_floor, update, None)
            .await;
        true
    }

    /// Names whose loot it is; an owner who has left goes unnamed.
    async fn send_loot_claimed_message(&self, player_id: &PlayerId, owner: PlayerId) {
        let owner_name = self
            .players
            .read()
            .await
            .get(&owner)
            .map(|p| p.name.clone());
        let message = match owner_name {
            Some(name) => localized(
                "server.lootReserved",
                format!("{name} has first claim on this item."),
            )
            .with_param("name", name),
            None => localized(
                "server.lootReservedAway",
                "Another player has first claim on this item.",
            ),
        };
        self.send_system_message(player_id, message).await;
    }

    /// Broadcast the transient pickup pose, even if collection later fails.
    pub async fn broadcast_pickup_animation(&self, player_id: &PlayerId) {
        self.bump_action_version(player_id).await;
        let (position, rotation, floor_level) = {
            let players = self.players.read().await;
            match players.get(player_id) {
                Some(p) => (p.position, p.rotation, p.floor_level),
                None => return,
            }
        };
        self.publish_nearby(
            &position,
            floor_level,
            ServerMessage::PlayerInteractionChanged {
                player_id: *player_id,
                object_type: Some("pickup".to_string()),
                object_id: None,
                position,
                rotation,
                floor_level,
            },
            Some(player_id),
        )
        .await;
    }

    pub(super) async fn award_copper(&self, player_id: &PlayerId, copper: i64) -> bool {
        let new_gold = {
            let mut gold_map = self.player_gold.write().await;
            let wallet = gold_map.entry(*player_id).or_insert(0);
            let Some(balance) = wallet.checked_add(copper) else {
                return false;
            };
            *wallet = balance;
            balance
        };
        self.notify_copper_gain(player_id, new_gold, copper).await;
        true
    }

    async fn notify_copper_gain(&self, player_id: &PlayerId, gold: i64, amount: i64) {
        self.mark_dirty(player_id).await;
        self.send_direct_message(player_id, ServerMessage::GoldUpdate { gold })
            .await;
        self.send_direct_message(player_id, ServerMessage::GoldGained { amount })
            .await;
    }

    #[cfg(test)]
    pub(super) async fn spend_copper(&self, player_id: &PlayerId, copper: i64) -> bool {
        let remaining = {
            let mut gold_map = self.player_gold.write().await;
            let wallet = gold_map.entry(*player_id).or_insert(0);
            if *wallet < copper {
                return false;
            }
            *wallet -= copper;
            *wallet
        };
        self.mark_dirty(player_id).await;
        self.send_direct_message(player_id, ServerMessage::GoldUpdate { gold: remaining })
            .await;
        true
    }

    async fn report_coin_pickup(
        &self,
        player_id: &PlayerId,
        count: u32,
        copper: i64,
        pet_name: Option<&str>,
    ) {
        self.record_gold_source(crate::metrics::GoldSource::CoinPile, count, copper)
            .await;
        let message = match pet_name {
            Some(name) => localized(
                "pet.goldPickedUp",
                format!("{name} picked up {}.", format_copper(copper)),
            )
            .with_param("name", name.to_owned()),
            None => localized(
                "server.goldPickedUp",
                format!("You picked up {}.", format_copper(copper)),
            ),
        };
        self.send_system_message(player_id, message.with_param("amount", copper.to_string()))
            .await;
    }

    async fn pickup_coin_pile(
        &self,
        player_id: &PlayerId,
        ground_item: &GroundItem,
        party: &[PlayerId],
        pet_name: Option<String>,
    ) -> bool {
        let instance_id = ground_item.instance_id;
        // Remove the pile before paying to prevent duplicate payouts.
        {
            let mut ground_items = self.ground_items.write().await;
            if let Some(claim) = ground_items
                .get(&instance_id)
                .and_then(|entry| entry.claim_against(player_id, party))
            {
                drop(ground_items);
                self.send_loot_claimed_message(player_id, claim).await;
                return false;
            }
            if ground_items.remove(&instance_id).is_none() {
                self.send_system_message(
                    player_id,
                    localized("server.itemGone", "Item no longer exists"),
                )
                .await;
                return false;
            }
        }

        let copper = roll_coin_pile_copper(&mut rand::thread_rng());
        self.award_copper(player_id, copper).await;
        self.report_coin_pickup(player_id, 1, copper, pet_name.as_deref())
            .await;
        info!(
            "Player {} picked up a coin pile: +{} copper",
            self.player_name_of(player_id).await,
            copper
        );

        self.publish_nearby(
            &ground_item.position,
            ground_item.floor_level,
            ServerMessage::GroundItemRemoved {
                instance_id,
                picked_up_by: Some(*player_id),
                pet_name,
            },
            None,
        )
        .await;
        true
    }

    fn ground_item_lifetime_ms(&self, item_def_id: &str) -> u64 {
        if self
            .item_defs
            .get(item_def_id)
            .is_some_and(ItemDefinition::is_worthless_junk)
        {
            WORTHLESS_JUNK_GROUND_LIFETIME_MS
        } else {
            GROUND_ITEM_LIFETIME_MS
        }
    }

    pub async fn tick_ground_item_despawn(&self) {
        let now = Self::now_ms();
        let mut to_remove = Vec::new();

        {
            let ground_items = self.ground_items.read().await;
            for (id, sgi) in ground_items.iter() {
                if now > sgi.despawn_at_ms {
                    to_remove.push(*id);
                }
            }
        }

        if to_remove.is_empty() {
            return;
        }

        let removed_items = {
            let mut ground_items = self.ground_items.write().await;
            to_remove
                .iter()
                .filter_map(|id| {
                    ground_items
                        .remove(id)
                        .map(|sgi| (*id, sgi.item.position, sgi.item.floor_level))
                })
                .collect::<Vec<_>>()
        };

        info!("Despawned {} ground item(s)", removed_items.len());
        for (id, position, floor_level) in removed_items {
            self.publish_nearby(
                &position,
                floor_level,
                ServerMessage::GroundItemRemoved {
                    instance_id: id,
                    picked_up_by: None,
                    pet_name: None,
                },
                None,
            )
            .await;
        }
    }

    pub async fn collect_dirty_inventory_states(
        &self,
    ) -> (Vec<PlayerId>, Vec<(i64, Vec<ItemRow>)>) {
        let dirty_ids: Vec<PlayerId> = {
            let mut dirty = self.dirty_inventories.write().await;
            dirty.drain().collect()
        };

        if dirty_ids.is_empty() {
            return (Vec::new(), Vec::new());
        }

        let player_chars = self.player_characters.read().await;
        let inventories = self.inventories.read().await;

        let mut result = Vec::with_capacity(dirty_ids.len());
        for pid in &dirty_ids {
            if let (Some(inv), Some(_)) = (inventories.get(pid), player_chars.get(pid)) {
                result.push((pid.character_id(), serialize_inventory(inv)));
            }
        }

        (dirty_ids, result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rand::{rngs::StdRng, SeedableRng};

    #[test]
    fn coin_piles_rarely_pay_about_a_gold() {
        let mut rng = StdRng::seed_from_u64(7);
        let mut jackpots = 0;
        for _ in 0..20_000 {
            let copper = roll_coin_pile_copper(&mut rng);
            assert!(is_coin_pile_payout(copper), "{copper}");
            jackpots += usize::from(COIN_PILE_JACKPOT_COPPER.contains(&copper));
        }
        assert!((480..=720).contains(&jackpots), "{jackpots} jackpots");
    }

    #[test]
    fn enchant_success_ladder_halves_past_seven_with_one_percent_floor() {
        // Guaranteed range.
        assert_eq!(enchant_success_bp(0), 10_000);
        assert_eq!(enchant_success_bp(4), 10_000);
        // Classic gamble steps.
        assert_eq!(enchant_success_bp(5), 7_500);
        assert_eq!(enchant_success_bp(6), 5_000);
        assert_eq!(enchant_success_bp(7), 2_500);
        // Halving ladder from +8.
        assert_eq!(enchant_success_bp(8), 1_250);
        assert_eq!(enchant_success_bp(9), 625);
        assert_eq!(enchant_success_bp(10), 312);
        assert_eq!(enchant_success_bp(11), 156);
        // 1% floor: 78bp would be below it, and it never drops further.
        assert_eq!(enchant_success_bp(12), 100);
        assert_eq!(enchant_success_bp(50), 100);
        assert_eq!(enchant_success_bp(i32::MAX), 100);
    }

    fn unit(instance_id: u64, def: &str, quantity: u32) -> ItemInstance {
        ItemInstance {
            locked: false,
            lent: false,
            instance_id,
            item_def_id: def.to_string(),
            quantity,
            enchant: 0,
            cape_color: None,
            cape_texture: None,
        }
    }

    #[test]
    fn bag_hold_restores_exact_positions_and_keeps_concurrent_changes() {
        let original = vec![unit(1, "a", 1), unit(2, "b", 5), unit(3, "c", 1)];
        let mut bag = original.clone();
        let hold = hold_from_bag(&mut bag, [(1, 1), (2, 2)]).unwrap();
        assert_eq!(bag, vec![unit(2, "b", 3), unit(3, "c", 1)]);
        bag.push(unit(9, "fish", 1));
        hold.restore(&mut bag);
        assert_eq!(
            bag,
            vec![
                unit(1, "a", 1),
                unit(2, "b", 5),
                unit(3, "c", 1),
                unit(9, "fish", 1)
            ]
        );

        let mut bag = original.clone();
        let hold = hold_from_bag(&mut bag, [(2, 2), (3, 1)]).unwrap();
        bag.retain(|item| item.instance_id != 2);
        hold.restore(&mut bag);
        assert_eq!(bag, vec![unit(1, "a", 1), unit(2, "b", 2), unit(3, "c", 1)]);

        let mut bag = original.clone();
        assert!(hold_from_bag(&mut bag, [(1, 1), (2, 6)]).is_none());
        assert_eq!(bag, original);
    }

    #[test]
    fn armor_enchant_ladder_is_the_weapon_one_shifted_two_levels_down() {
        assert_eq!(armor_enchant_success_bp(2), 10_000);
        assert_eq!(armor_enchant_success_bp(3), 7_500);
        assert_eq!(armor_enchant_success_bp(5), 2_500);
        assert_eq!(armor_enchant_success_bp(10), 100);
        assert_eq!(armor_enchant_success_bp(i32::MAX), 100);
    }
}
