use super::*;
use crate::game_state::{combat::wall_between, GameState};
use onlinerpg_shared::interest::Space;
use onlinerpg_shared::inventory::{BundleSlot, GROUND_BUNDLE_ID};
use onlinerpg_shared::{Player, Position, WORLD_WIDTH_X};
use std::collections::{BTreeSet, HashMap, HashSet};
use tokio::time::{Duration, Instant};

const BUNDLE_LIFETIME: Duration = Duration::from_secs(30 * 60);
const AREA: f32 = 8.0;
const PERSONAL_LIMIT: usize = 5;
const AREA_LIMIT: usize = 32;
type Cell = (i8, i32, i32);
const WIDTH: i32 = (WORLD_WIDTH_X / AREA) as i32;

fn cell(pos: Position, floor: i8) -> Cell {
    (
        floor,
        ((pos.x / AREA).floor() as i32).rem_euclid(WIDTH),
        (pos.z / AREA).floor() as i32,
    )
}

struct Bundle {
    marker: GroundItem,
    slots: Vec<GroundItem>,
    expires: Instant,
    version: u64,
    viewers: HashSet<PlayerId>,
}

fn slot(item: &GroundItem) -> BundleSlot {
    BundleSlot {
        instance_id: item.instance_id,
        item_def_id: item.item_def_id.clone(),
        enchant: item.enchant,
        quantity: item.quantity,
        cape_color: item.cape_color.clone(),
        cape_texture: item.cape_texture.clone(),
    }
}

impl Bundle {
    fn deadline(&self) -> (Instant, u64) {
        (self.expires, self.marker.instance_id)
    }

    fn selection(
        &self,
        version: u64,
        requested: Option<&HashMap<u64, u32>>,
    ) -> Option<Vec<(usize, u32)>> {
        if self.version != version {
            return None;
        }
        let count = requested.map_or(self.slots.len(), HashMap::len);
        let mut selected = Vec::with_capacity(count);
        for (index, item) in self.slots.iter().enumerate() {
            let qty = match requested {
                None => item.quantity,
                Some(lines) => {
                    let Some(&qty) = lines.get(&item.instance_id) else {
                        continue;
                    };
                    if qty > item.quantity {
                        return None;
                    }
                    qty
                }
            };
            selected.push((index, qty));
        }
        (selected.len() == count).then_some(selected)
    }

    fn snapshot(&self) -> ServerMessage {
        self.contents(self.slots.iter().map(slot).collect(), None)
    }

    fn contents(&self, items: Vec<BundleSlot>, removed: Option<Vec<u64>>) -> ServerMessage {
        ServerMessage::BundleContents {
            bundle_id: self.marker.instance_id,
            version: self.version,
            items,
            removed,
        }
    }
}

#[derive(Default)]
pub(in crate::game_state) struct GroundStore {
    loose: HashMap<u64, ServerGroundItem>,
    bundles: HashMap<u64, Bundle>,
    cells: HashMap<Cell, HashSet<u64>>,
    opened: HashMap<PlayerId, u64>,
    deadlines: BTreeSet<(Instant, u64)>,
}

impl std::ops::Deref for GroundStore {
    type Target = HashMap<u64, ServerGroundItem>;
    fn deref(&self) -> &Self::Target {
        &self.loose
    }
}

type Notice = (Vec<PlayerId>, ServerMessage);

pub(super) enum Placement {
    Loose,
    Append(u64),
    Wrap(Vec<u64>),
}

impl GroundStore {
    pub(in crate::game_state) fn get_mut(&mut self, id: &u64) -> Option<&mut ServerGroundItem> {
        self.loose.get_mut(id)
    }

    pub(in crate::game_state) fn insert(&mut self, id: u64, entry: ServerGroundItem) {
        self.loose.insert(id, entry);
    }

    fn index(&mut self, item: &GroundItem) {
        self.cells
            .entry(cell(item.position, item.floor_level))
            .or_default()
            .insert(item.instance_id);
    }

    fn unindex(&mut self, item: &GroundItem) {
        let key = cell(item.position, item.floor_level);
        if let Some(ids) = self.cells.get_mut(&key) {
            ids.remove(&item.instance_id);
            if ids.is_empty() {
                self.cells.remove(&key);
            }
        }
    }

    pub(in crate::game_state) fn remove(&mut self, id: &u64) -> Option<ServerGroundItem> {
        let entry = self.loose.remove(id)?;
        self.unindex(&entry.item);
        Some(entry)
    }

    pub(in crate::game_state) fn all_items(&self) -> impl Iterator<Item = &GroundItem> {
        self.loose
            .values()
            .map(|entry| &entry.item)
            .chain(self.bundles.values().flat_map(|b| &b.slots))
    }

    pub(in crate::game_state) fn retain_objects(
        &mut self,
        mut keep: impl FnMut(&u64, &GroundItem) -> bool,
    ) {
        let ids: Vec<_> = self
            .loose
            .iter()
            .filter_map(|(id, e)| (!keep(id, &e.item)).then_some(*id))
            .collect();
        for id in ids {
            self.remove(&id);
        }
        let ids: Vec<_> = self
            .bundles
            .iter()
            .filter_map(|(id, b)| (!keep(id, &b.marker)).then_some(*id))
            .collect();
        for id in ids {
            self.remove_bundle(id);
        }
    }

    fn remove_bundle(&mut self, id: u64) {
        if let Some(b) = self.bundles.remove(&id) {
            self.deadlines.remove(&b.deadline());
            self.unindex(&b.marker);
            for p in b.viewers {
                self.opened.remove(&p);
            }
        }
    }

    fn nearby(
        &self,
        origin: Position,
        floor: i8,
        radius: f32,
    ) -> impl Iterator<Item = (&GroundItem, f32)> {
        let (_, x, z) = cell(origin, floor);
        let space = Space::at(&origin, floor);
        (-1..=1)
            .flat_map(move |dx| (-1..=1).map(move |dz| (floor, (x + dx).rem_euclid(WIDTH), z + dz)))
            .filter_map(|c| self.cells.get(&c))
            .flatten()
            .filter_map(move |id| {
                let item = self
                    .loose
                    .get(id)
                    .map(|s| &s.item)
                    .or_else(|| self.bundles.get(id).map(|b| &b.marker))?;
                let d = origin.dist_xz_sq(&item.position);
                (d <= radius * radius && space.includes(&Space::at(&item.position, floor)))
                    .then_some((item, d))
            })
    }

    pub(super) fn placement(
        &mut self,
        game: &GameState,
        pos: Position,
        floor: i8,
        count: usize,
        now: u64,
    ) -> Placement {
        self.expire_due(game, Instant::now());
        let mut loose = Vec::new();
        let mut nearest = None;
        let cache = game.passability_read();
        for (item, d) in self.nearby(pos, floor, MAX_PICKUP_DISTANCE) {
            let id = item.instance_id;
            let bundle = self.bundles.get(&id);
            if let Some(b) = bundle {
                if b.slots.len() + count > BUNDLE_CAPACITY
                    || nearest.is_some_and(|best| (d, id) >= best)
                {
                    continue;
                }
            } else if nearest.is_some()
                || self.loose[&id].despawn_at_ms <= now
                || treat_for(&item.item_def_id).is_some()
            {
                continue;
            }
            if wall_between(&cache, pos, item.position, floor, false) {
                continue;
            }
            if bundle.is_some() {
                nearest = Some((d, id));
            } else {
                loose.push((d, id));
            }
        }
        if let Some((_, id)) = nearest {
            return Placement::Append(id);
        }
        if loose.len() + count < BUNDLE_THRESHOLD {
            return Placement::Loose;
        }
        loose.sort_unstable_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        Placement::Wrap(
            loose
                .into_iter()
                .take(BUNDLE_CAPACITY - count)
                .map(|(_, id)| id)
                .collect(),
        )
    }

    pub(super) fn fits(
        &self,
        player: PlayerId,
        floor: i8,
        positions: &[Position],
        loose: bool,
    ) -> bool {
        positions.iter().all(|&pos| {
            let mut total = positions
                .iter()
                .filter(|p| p.dist_xz_sq(&pos) <= AREA * AREA)
                .count();
            let mut personal = if loose { total } else { 0 };
            if total > AREA_LIMIT || personal > PERSONAL_LIMIT {
                return false;
            }
            for (item, _) in self.nearby(pos, floor, AREA) {
                if item.dropped_by.is_some() || item.item_def_id == GROUND_BUNDLE_ID {
                    total += 1;
                }
                if item.dropped_by == Some(player) {
                    personal += 1;
                }
                if total > AREA_LIMIT || (loose && personal > PERSONAL_LIMIT) {
                    return false;
                }
            }
            true
        })
    }

    fn close(&mut self, player: &PlayerId, id: Option<u64>) {
        if let Some(old) = self
            .opened
            .get(player)
            .copied()
            .filter(|old| id.is_none_or(|i| i == *old))
        {
            self.opened.remove(player);
            if let Some(b) = self.bundles.get_mut(&old) {
                b.viewers.remove(player);
            }
        }
    }

    fn changed(
        &mut self,
        game: &GameState,
        id: u64,
        changed: Vec<BundleSlot>,
        removed: Vec<u64>,
    ) -> Option<Notice> {
        let b = self.bundles.get_mut(&id)?;
        if b.slots.is_empty() {
            self.despawn_bundle(game, id);
            return None;
        }
        b.version += 1;
        (!b.viewers.is_empty()).then(|| {
            (
                b.viewers.iter().copied().collect(),
                b.contents(changed, Some(removed)),
            )
        })
    }

    fn despawn_bundle(&mut self, game: &GameState, id: u64) {
        self.remove_bundle(id);
        game.publish_subject_change(ServerMessage::GroundItemRemoved {
            instance_id: id,
            picked_up_by: None,
            pet_name: None,
        });
    }

    fn expire_due(&mut self, game: &GameState, now: Instant) {
        while let Some(&(deadline, id)) = self.deadlines.first() {
            if deadline > now {
                break;
            }
            self.despawn_bundle(game, id);
        }
    }

    pub(super) fn place(
        &mut self,
        game: &GameState,
        target: Placement,
        entries: Vec<ServerGroundItem>,
        new_id: u64,
    ) -> Option<Notice> {
        match target {
            Placement::Loose => {
                for entry in entries {
                    let item = entry.item.clone();
                    self.index(&item);
                    self.insert(item.instance_id, entry);
                    game.publish_subject_change(ServerMessage::GroundItemSpawned { item });
                }
                None
            }
            Placement::Append(id) => {
                let b = self.bundles.get_mut(&id)?;
                self.deadlines.remove(&b.deadline());
                let changed = if b.viewers.is_empty() {
                    Vec::new()
                } else {
                    entries.iter().map(|e| slot(&e.item)).collect()
                };
                b.slots.extend(entries.into_iter().map(|entry| entry.item));
                b.expires = Instant::now() + BUNDLE_LIFETIME;
                self.deadlines.insert(b.deadline());
                self.changed(game, id, changed, Vec::new())
            }
            Placement::Wrap(ids) => {
                let mut slots = Vec::with_capacity(ids.len() + entries.len());
                for id in ids {
                    if let Some(entry) = self.remove(&id) {
                        slots.push(entry);
                        game.publish_subject_change(ServerMessage::GroundItemRemoved {
                            instance_id: id,
                            picked_up_by: None,
                            pet_name: None,
                        });
                    }
                }
                let first = &entries[0].item;
                let direct = first.dropped_by.is_some();
                let marker = GroundItem {
                    instance_id: new_id,
                    item_def_id: GROUND_BUNDLE_ID.into(),
                    position: if direct {
                        slots.first().map_or(first.position, |s| s.item.position)
                    } else {
                        first.position
                    },
                    floor_level: first.floor_level,
                    quantity: 1,
                    enchant: 0,
                    cape_color: None,
                    cape_texture: None,
                    dropped_by: None,
                    claimed_by: None,
                };
                slots.extend(entries);
                slots.sort_by_key(|e| e.spawned_at_ms);
                self.index(&marker);
                let bundle = Bundle {
                    marker: marker.clone(),
                    slots: slots.into_iter().map(|entry| entry.item).collect(),
                    expires: Instant::now() + BUNDLE_LIFETIME,
                    version: 1,
                    viewers: HashSet::new(),
                };
                self.deadlines.insert(bundle.deadline());
                self.bundles.insert(new_id, bundle);
                game.publish_subject_change(if direct {
                    ServerMessage::GroundItemSpawned { item: marker }
                } else {
                    ServerMessage::GroundItemAppeared { item: marker }
                });
                None
            }
        }
    }
}

impl GameState {
    fn reachable_bundle(&self, p: &Player, b: &Bundle) -> bool {
        let m = &b.marker;
        p.health > 0
            && !p.petrified
            && p.floor_level == m.floor_level
            && p.position.dist_xz_sq(&m.position) <= MAX_PICKUP_DISTANCE.powi(2)
            && Space::at(&p.position, p.floor_level)
                .includes(&Space::at(&m.position, m.floor_level))
            && !wall_between(
                &self.passability_read(),
                p.position,
                m.position,
                m.floor_level,
                false,
            )
    }

    pub(super) async fn notify_bundle(&self, notice: Option<Notice>) {
        let Some((mut ids, msg @ ServerMessage::BundleContents { bundle_id, .. })) = notice else {
            return;
        };
        {
            let ground = self.ground_items.read().await;
            let Some(b) = ground.bundles.get(&bundle_id) else {
                return;
            };
            let players = self.players.read().await;
            ids.retain(|id| {
                b.viewers.contains(id)
                    && players.get(id).is_some_and(|p| self.reachable_bundle(p, b))
            });
        }
        self.send_direct_message_to_players(&ids, msg).await;
    }

    pub async fn close_bundle(&self, id: &PlayerId, bundle_id: Option<u64>) {
        self.ground_items.write().await.close(id, bundle_id);
    }

    pub async fn open_bundle(&self, id: &PlayerId, bundle_id: u64) {
        let reply = {
            let mut g = self.ground_items.write().await;
            let players = self.players.read().await;
            let Some(p) = players.get(id) else { return };
            g.close(id, None);
            g.expire_due(self, Instant::now());
            if let Some(b) = g
                .bundles
                .get_mut(&bundle_id)
                .filter(|b| self.reachable_bundle(p, b))
            {
                b.viewers.insert(*id);
                let msg = b.snapshot();
                g.opened.insert(*id, bundle_id);
                msg
            } else {
                ServerMessage::BundleClosed { bundle_id }
            }
        };
        self.send_direct_message(id, reply).await;
    }

    pub async fn tick_bundles(&self) {
        self.tick_bundles_at(Instant::now()).await;
    }

    pub(in crate::game_state) async fn tick_bundles_at(&self, now: Instant) {
        let mut closed = Vec::new();
        {
            let mut g = self.ground_items.write().await;
            g.expire_due(self, now);
            if g.opened.is_empty() {
                return;
            }
            let players = self.players.read().await;
            for (&id, &bundle_id) in &g.opened {
                if !players
                    .get(&id)
                    .zip(g.bundles.get(&bundle_id))
                    .is_some_and(|(p, b)| self.reachable_bundle(p, b))
                {
                    closed.push((id, bundle_id));
                }
            }
            for (id, _) in &closed {
                g.close(id, None);
            }
        }
        for (id, bundle_id) in closed {
            self.send_direct_message(&id, ServerMessage::BundleClosed { bundle_id })
                .await;
        }
    }

    pub async fn take_from_bundle(
        &self,
        id: &PlayerId,
        bundle_id: u64,
        version: u64,
        items: Option<Vec<BagLineItem>>,
    ) {
        if self.reject_if_trading(id, "take items").await {
            return;
        }
        let requested = if let Some(lines) = items {
            if lines.is_empty() || lines.len() > BUNDLE_CAPACITY {
                return;
            }
            let mut map = HashMap::with_capacity(lines.len());
            for l in lines {
                if l.qty == 0 || map.insert(l.instance_id, l.qty).is_some() {
                    return;
                }
            }
            Some(map)
        } else {
            None
        };
        let max_weight = self.max_carry_weight(id).await;
        let armor = self.armor_weight_mult(id).await;
        let mut taken = Vec::new();
        let mut transfers = Vec::new();
        let mut partial = false;
        let mut coin_count = 0;
        let mut coin_total = 0;
        let (snapshot, notice, balance) = {
            let mut g = self.ground_items.write().await;
            let players = self.players.read().await;
            g.expire_due(self, Instant::now());
            let Some(b) = g.bundles.get_mut(&bundle_id).filter(|b| {
                b.viewers.contains(id)
                    && players.get(id).is_some_and(|p| self.reachable_bundle(p, b))
            }) else {
                g.close(id, Some(bundle_id));
                drop(g);
                drop(players);
                self.send_direct_message(id, ServerMessage::BundleClosed { bundle_id })
                    .await;
                return;
            };
            drop(players);
            let Some(selection) = b.selection(version, requested.as_ref()) else {
                let latest = b.snapshot();
                drop(g);
                self.send_direct_message(id, latest).await;
                return;
            };
            let mut wallets = if selection
                .iter()
                .any(|&(i, _)| b.slots[i].item_def_id == COIN_PILE_ITEM_ID)
            {
                Some(self.player_gold.write().await)
            } else {
                None
            };
            let mut inventories = self.inventories.write().await;
            let Some(inv) = inventories.get_mut(id) else {
                return;
            };
            let needed = selection
                .iter()
                .filter(|&&(i, _)| self.item_defs.stackable(&b.slots[i].item_def_id))
                .count();
            let mut next = if needed == 0 {
                0
            } else {
                self.reserve_instance_ids(needed as u64).await
            };
            let mut room = max_weight - self.calc_total_weight(inv, armor);
            let mut changed = Vec::new();
            let mut removed = Vec::new();
            let mut balance = None;
            for (index, wanted) in selection {
                let item = &mut b.slots[index];
                let instance_id = item.instance_id;
                let qty = if item.item_def_id == COIN_PILE_ITEM_ID {
                    let wallet = wallets.as_mut().expect("coin pile").entry(*id).or_default();
                    let copper = roll_coin_pile_copper(&mut rand::thread_rng());
                    let Some(new) = wallet.checked_add(copper) else {
                        partial = true;
                        continue;
                    };
                    *wallet = new;
                    balance = Some(new);
                    coin_count += 1;
                    coin_total += copper;
                    1
                } else {
                    let weight = self.item_defs.weight_with(&item.item_def_id, armor);
                    let mut qty = pickup_quantity(wanted, room, weight);
                    let stackable = self.item_defs.stackable(&item.item_def_id);
                    let mut insert = BagInsert::from_ground(item, stackable, next, qty);
                    if insert.stackable {
                        if let Some(stack) = inv.bag.iter().find(|s| insert.matches_stack(s)) {
                            qty = qty.min(u32::MAX - stack.quantity);
                        }
                    }
                    if qty == 0 {
                        partial = true;
                        continue;
                    }
                    insert.quantity = qty;
                    let placed = stack_into_bag(&mut inv.bag, insert);
                    next += placed.ids_used;
                    transfers.push((item.clone(), qty, placed.first_instance_id));
                    room -= weight * qty as f32;
                    qty
                };
                partial |= qty < wanted;
                taken.push(BagLineItem { instance_id, qty });
                item.quantity -= qty;
                if item.quantity == 0 {
                    removed.push(instance_id);
                } else {
                    changed.push(slot(item));
                }
            }
            if !removed.is_empty() {
                b.slots.retain(|s| s.quantity > 0);
            }
            let notice = if taken.is_empty() {
                None
            } else {
                g.changed(self, bundle_id, changed, removed)
            };
            (
                (!transfers.is_empty()).then(|| inv.clone()),
                notice,
                balance,
            )
        };
        if let Some(snapshot) = snapshot {
            self.mark_inventory_dirty(id).await;
            self.send_inventory_snapshot(id, snapshot).await;
            let actor = self.item_audit_actor(id).await;
            for (item, qty, dest) in transfers {
                actor.log_transfer("pickup", &item, qty, dest, Some(bundle_id));
            }
        }
        if let Some(gold) = balance {
            self.notify_copper_gain(id, gold, coin_total).await;
            self.report_coin_pickup(id, coin_count, coin_total, None)
                .await;
        }
        self.notify_bundle(notice).await;
        self.send_direct_message(
            id,
            ServerMessage::BundleTaken {
                bundle_id,
                items: taken,
                partial,
            },
        )
        .await;
    }

    #[cfg(test)]
    pub(in crate::game_state) async fn end_loot_claim(&self, id: u64) {
        self.release_loot(id, None, true).await;
    }

    pub(super) async fn release_loot(&self, id: u64, spawned: Option<u64>, eligible: bool) {
        let notice = {
            let mut g = self.ground_items.write().await;
            let Some(entry) = g.get_mut(&id) else { return };
            if spawned.is_some_and(|ts| ts != entry.spawned_at_ms)
                || entry.item.claimed_by.take().is_none()
            {
                return;
            }
            let now = Self::now_ms();
            let item = entry.item.clone();
            let can_merge =
                eligible && treat_for(&item.item_def_id).is_none() && entry.despawn_at_ms > now;
            let plan = if can_merge {
                g.placement(self, item.position, item.floor_level, 1, now)
            } else {
                Placement::Loose
            };
            if matches!(plan, Placement::Loose) {
                if can_merge {
                    g.index(&item);
                }
                self.publish_subject_change(ServerMessage::GroundItemClaimEnded {
                    instance_id: id,
                });
                return;
            }
            let new_id = if matches!(plan, Placement::Wrap(_)) {
                self.next_instance_id().await
            } else {
                0
            };
            let entry = g.remove(&id).expect("checked above");
            self.publish_subject_change(ServerMessage::GroundItemRemoved {
                instance_id: id,
                picked_up_by: None,
                pet_name: None,
            });
            g.place(self, plan, vec![entry], new_id)
        };
        self.notify_bundle(notice).await;
    }
}
