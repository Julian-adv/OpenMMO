//! War-horn estate defenses (doc/ESTATE_DEFENSE.md): five waves march on a
//! banner planted in front of the summoner; holding it pays out a chest.

use super::inventory::consume_one;
use super::localization::{localized, PlayerMessage};
use super::{auth_db, GameState};
use crate::auth::{unix_now, AuthService, DefenseRun, DefenseSite, Disgraces, TrophySite};
use crate::estate_defense_defs::{grade_for_horn, DefenseGrade};
use crate::types::{MonsterLifecycle, PlayerId, Position};
use onlinerpg_shared::celestial::is_night;
use onlinerpg_shared::family::Emblem;
use onlinerpg_shared::messages::{EstateDefenseOutcome, EstateDefenseState, EstateTrophyRecord};
use onlinerpg_shared::pathfinding::{get_floor_y_base, is_circle_blocked_on_floor};
use onlinerpg_shared::{MonsterState, ServerMessage, Siege};
use onlinerpg_terrain::land::plot_addr;
use rand::seq::SliceRandom;
use rand::Rng;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Duration;
use tracing::{info, warn};

pub(crate) const ESTATE_DEFENSE_TICK: Duration = Duration::from_secs(1);
/// No player-placed obstacle may stand this close to the banner; raiders
/// rise on its edge.
const CLEAR_RADIUS_M: f32 = 10.0;
pub(super) const BANNER_LOCKED: &str =
    "Nothing can be placed by the banner while the estate is under attack.";
/// Defenders count while within this of the banner.
const ZONE_RADIUS_M: f32 = 30.0;
const WAVE_COUNT: usize = 5;
const FIRST_WAVE_AT: u32 = 30;
const WAVE_INTERVAL_SECS: u32 = 80;
/// Grace period before the next wave when the current wave is cleared early.
const EARLY_CLEAR_GRACE_SECS: u32 = 10;
const WAVE_SIZE: usize = 6;
const FINAL_WAVE_PER_SIDE: usize = 3;
const TIME_LIMIT: u32 = 600;
const _: () = {
    assert!(FIRST_WAVE_AT + WAVE_INTERVAL_SECS * (WAVE_COUNT as u32 - 1) < TIME_LIMIT);
    assert!(EARLY_CLEAR_GRACE_SECS < WAVE_INTERVAL_SECS);
    assert!(WAVE_SIZE * 4 + FINAL_WAVE_PER_SIDE * 4 + 1 == 37);
};
/// Blows the banner takes: one per raider swing, `LEADER_BLOW` per leader's.
const BANNER_DURABILITY: u8 = 30;
const LEADER_BLOW: u8 = 3;
/// Seconds with no living defender in the zone before the defense is lost.
const WIPE_SECS: u32 = 10;
/// Ten game days.
const DISGRACE_SECS: i64 = 10 * super::time::REAL_DAY_DURATION_SECONDS as i64;
/// How often disgraces are matched against who is online.
const DISGRACE_CHECK_SECS: i64 = 10;
const DISGRACE_TITLE: &str = "estate_disgrace";
/// Damage, in the grade's average raider HP, a defender must deal to earn credit.
const CREDIT_THRESHOLD_RAIDERS: u64 = 2;
/// Screen up, right, down, left under the fixed -45° yaw, clockwise.
const SIDE_ANGLES_DEG: [f32; 4] = [-45.0, 45.0, 135.0, 225.0];
const SIDE_NAMES: [&str; 4] = ["up", "right", "down", "left"];
/// How far a side's spawn may slide along the circle to find ground.
const SIDE_SLIDE_DEG: [f32; 7] = [0.0, 10.0, -10.0, 20.0, -20.0, 30.0, -30.0];
const RAIDER_SLIDE_DEG: [f32; 5] = [0.0, 5.0, -5.0, 10.0, -10.0];
/// Raiders of one side spread this far apart along the circle.
const RAIDER_SPACING_DEG: f32 = 9.0;
/// A wave's summoning shows this long before its raiders stand.
const RISE_SECS: u32 = 2;
/// A held banner's chest rises this long before its lid opens; its loot
/// spills as dungeon chests spill theirs, a lid swing later.
const CHEST_OPEN_LEAD: Duration = Duration::from_millis(1200);
const LEADER_SCALE: f32 = 1.3;
/// Raiders left at the end stand through the defeat sting, then vanish.
const VANISH_LEAD: Duration = Duration::from_millis(3400);

fn outcome_notice(outcome: EstateDefenseOutcome) -> PlayerMessage {
    let (code, message) = match outcome {
        EstateDefenseOutcome::Held => (
            "held",
            "The banner held. A treasure chest spills its spoils.",
        ),
        EstateDefenseOutcome::Wiped => ("wiped", "No defender is left standing. The banner fell."),
        EstateDefenseOutcome::TimedOut => ("timedOut", "Time ran out. The banner fell."),
        EstateDefenseOutcome::BannerFell => ("fell", "The banner fell."),
    };
    localized(&format!("server.estateDefense.{code}"), message)
}

struct Raider {
    leader: bool,
}

pub(crate) struct EstateDefense {
    grade: &'static DefenseGrade,
    banner: Position,
    family_id: Option<i64>,
    /// The admin's family, whose window lists a practice run.
    practice_family: Option<i64>,
    emblem: Option<Emblem>,
    summoner: i64,
    summoner_name: String,
    /// An admin's `/warhorn`: no title, no disgrace.
    practice: bool,
    /// Characters who may earn a share: the estate's family, the summoner's party.
    eligible: Arc<HashSet<i64>>,
    targets: Arc<HashSet<PlayerId>>,
    /// Each side's spawn angle in degrees, or `None` where no ground was found.
    sides: [Option<f32>; 4],
    first_side: usize,
    elapsed: u32,
    next_wave: usize,
    next_wave_at: Option<u32>,
    /// The announced wave still rising: when, and where its raiders stand.
    rising: Option<(u32, Vec<(Position, bool)>)>,
    raiders: HashMap<String, Raider>,
    banner_hp: u8,
    dealt: HashMap<i64, u64>,
    spawned: u64,
    spawned_health: u64,
    empty_secs: u32,
}

impl EstateDefense {
    /// The side a wave meant for `side` lands on: the next one clockwise
    /// that has ground.
    fn landing_side(&self, side: usize) -> Option<usize> {
        (0..4)
            .map(|i| (side + i) % 4)
            .find(|s| self.sides[*s].is_some())
    }

    /// The side `wave` comes from; `None` for the last, from every side.
    fn wave_side(&self, wave: usize) -> Option<usize> {
        (wave + 1 < WAVE_COUNT)
            .then(|| self.landing_side((self.first_side + wave) % 4))
            .flatten()
    }

    fn state(&self, estate_id: i64) -> EstateDefenseState {
        EstateDefenseState {
            estate_id,
            banner: self.banner,
            wave: self.next_wave as u8,
            next_wave_in_ms: self
                .next_wave_at
                .map(|at| at.saturating_sub(self.elapsed) * 1000),
            next_from: self
                .wave_side(self.next_wave)
                .and_then(|side| self.sides[side])
                .map(|angle| {
                    let (x, z) = ring_point(&self.banner, angle);
                    Position {
                        x,
                        z,
                        ..self.banner
                    }
                }),
            wave_total: WAVE_COUNT as u8,
            banner_hp: self.banner_hp,
            banner_max: BANNER_DURABILITY,
            ends_in_ms: TIME_LIMIT.saturating_sub(self.elapsed) * 1000,
            monsters: self.grade.monsters.clone(),
            emblem: self.emblem.clone(),
        }
    }

    /// Spawn angles and leader flags of `wave`, and the side it comes from
    /// (`None` for the last, which comes from every side).
    fn wave_plan(&self, wave: usize) -> (Vec<(f32, bool)>, Option<usize>) {
        let mut plan = Vec::new();
        let mut place = |side: usize, count: usize, leader: bool| {
            let landing = self.landing_side(side);
            if let Some(angle) = landing.and_then(|s| self.sides[s]) {
                for i in 0..count {
                    let offset = (i as f32 - (count as f32 - 1.0) / 2.0) * RAIDER_SPACING_DEG;
                    plan.push((angle + offset, leader));
                }
            }
            landing
        };
        if let Some(side) = self.wave_side(wave) {
            place(side, WAVE_SIZE, false);
            (plan, Some(side))
        } else {
            for side in 0..4 {
                place(side, FINAL_WAVE_PER_SIDE, false);
            }
            place(rand::thread_rng().gen_range(0..4), 1, true);
            (plan, None)
        }
    }
}

/// Active disgraces and, for each online player under one, the title they
/// had chosen.
#[derive(Default)]
pub(crate) struct DisgraceState {
    active: Disgraces,
    shown: HashMap<PlayerId, Option<String>>,
    next_check: i64,
}

fn refusal(code: &'static str) -> PlayerMessage {
    let message = match code {
        "notNight" => "The war horn only carries at night.",
        "notOwnEstate" => "Blow the war horn on your own estate.",
        "arrears" => "An estate in arrears can't be defended.",
        "notHead" => "Only the family head may blow the war horn on a family estate.",
        "notOutdoors" => "Blow the war horn outdoors on dry ground.",
        "notClear" => "Clear the ground first: something placed stands within 10 m.",
        "busy" => "This estate is already under attack.",
        "alreadyTonight" => {
            "This estate has already answered the war horn tonight. Wait for the next night."
        }
        "noRoom" => "There is no open ground around you for the enemy to gather.",
        "inCombat" => "Catch your breath before blowing the war horn.",
        _ => "You can't blow the war horn here.",
    };
    localized(&format!("server.estateDefense.{code}"), message)
}

fn ring_point(banner: &Position, angle_deg: f32) -> (f32, f32) {
    let angle = angle_deg.to_radians();
    (
        onlinerpg_shared::wrap_world_x(banner.x + CLEAR_RADIUS_M * angle.cos()),
        banner.z + CLEAR_RADIUS_M * angle.sin(),
    )
}

/// One shared chest: each line rolled once, plus the matching dungeon tier pool.
fn roll_chest(
    grade: &DefenseGrade,
    tier_rolls: &[(String, f32)],
    rng: &mut impl Rng,
) -> Vec<String> {
    let mut items = Vec::new();
    for line in &grade.chest {
        if rng.gen::<f32>() >= line.chance {
            continue;
        }
        if let Some(item) = line.items.choose(rng) {
            items.extend(std::iter::repeat_n(item.clone(), line.quantity as usize));
        }
    }
    items.extend(crate::world_drop_defs::roll_independent(
        tier_rolls
            .iter()
            .filter(|(_, chance)| *chance > 0.0)
            .map(|(id, chance)| (id.as_str(), *chance)),
        rng,
    ));
    items
}

impl GameState {
    fn defenses(&self) -> std::sync::MutexGuard<'_, HashMap<i64, EstateDefense>> {
        self.estate_defenses
            .lock()
            .unwrap_or_else(|e| e.into_inner())
    }

    fn disgrace_state(&self) -> std::sync::MutexGuard<'_, DisgraceState> {
        self.disgraces.lock().unwrap_or_else(|e| e.into_inner())
    }

    async fn notify(&self, ids: &[PlayerId], notice: &PlayerMessage) {
        for id in ids {
            self.send_system_message(id, notice.clone()).await;
        }
    }

    /// Show the defense's state to its family and everyone in the zone.
    async fn publish_defense_state(&self, estate_id: i64) {
        let Some((state, family_id)) = self
            .defenses()
            .get(&estate_id)
            .map(|d| (d.state(estate_id), d.family_id))
        else {
            return;
        };
        let audience = self.defense_audience(family_id, &state.banner).await;
        self.send_direct_message_to_players(
            &audience,
            ServerMessage::EstateDefenseStatus { state },
        )
        .await;
    }

    pub async fn blow_war_horn(&self, player_id: &PlayerId, instance_id: u64, auth: &AuthService) {
        if let Err(code) = self.try_blow_war_horn(player_id, instance_id, auth).await {
            self.send_system_message(player_id, refusal(code)).await;
        }
    }

    async fn try_blow_war_horn(
        &self,
        player_id: &PlayerId,
        instance_id: u64,
        auth: &AuthService,
    ) -> Result<(), &'static str> {
        if self
            .reject_if_trade_reserved(player_id, instance_id, "use")
            .await
            || self
                .reject_if_defeated(player_id, "You can't do that while defeated")
                .await
        {
            return Ok(());
        }
        let Some(grade) = self
            .inventories
            .read()
            .await
            .get(player_id)
            .and_then(|inv| inv.bag.iter().find(|i| i.instance_id == instance_id))
            .and_then(|item| grade_for_horn(&item.item_def_id))
        else {
            return Ok(());
        };
        if !is_night(&self.current_game_datetime()) {
            return Err("notNight");
        }
        let (origin, banner) = self.banner_ground(player_id).await?;
        let character_id = self
            .character_id_of(player_id)
            .await
            .ok_or("notOwnEstate")?;
        let origin_plot = super::land::plot_key(plot_addr(origin.x, origin.z));
        let banner_plot = super::land::plot_key(plot_addr(banner.x, banner.z));
        let lookup = auth.clone();
        let site: DefenseSite = match auth_db(move || {
            lookup.estate_defense_site(character_id, origin_plot, banner_plot)
        })
        .await
        {
            Ok(Ok(site)) => site,
            Ok(Err(code)) => return Err(code),
            Err(error) => {
                warn!(%error, "Failed to read estate defense site");
                return Err("notOwnEstate");
            }
        };
        if self.defenses().contains_key(&site.estate_id) {
            return Err("busy");
        }
        let now_game_seconds = self.current_total_game_seconds();
        if site
            .last_defense_game_seconds
            .is_some_and(|last| Self::night_epoch(last) >= Self::night_epoch(now_game_seconds))
        {
            return Err("alreadyTonight");
        }
        let defense = self
            .prepare_defense(player_id, character_id, grade, banner, &site, false)
            .await?;
        // The horn and the defense go together: a refused one keeps its horn.
        let snapshot = {
            let mut inventories = self.inventories.write().await;
            let Some(inv) = inventories.get_mut(player_id) else {
                return Ok(());
            };
            if !inv
                .bag
                .iter()
                .any(|i| i.instance_id == instance_id && i.item_def_id == grade.horn)
            {
                return Ok(());
            }
            let mut defenses = self.defenses();
            if defenses.contains_key(&site.estate_id) {
                return Err("busy");
            }
            consume_one(inv, instance_id);
            defenses.insert(site.estate_id, defense);
            inv.clone()
        };
        let store = auth.clone();
        let estate_id = site.estate_id;
        if let Err(error) =
            auth_db(move || store.record_estate_defense_started(estate_id, now_game_seconds)).await
        {
            warn!(%error, estate_id, "Failed to record nightly estate defense start");
        }
        self.mark_inventory_dirty(player_id).await;
        self.send_inventory_snapshot(player_id, snapshot).await;
        self.log_consumed(player_id, [grade.horn.as_str()]).await;
        self.announce_defense(site.estate_id, player_id, origin)
            .await;
        Ok(())
    }

    /// `/warhorn N`: an admin's practice defense of grade N where they stand,
    /// on any ground and at any hour. It pays its chest but no title, and a
    /// loss leaves no disgrace.
    pub(super) async fn practice_defense_command(
        &self,
        admin_id: &PlayerId,
        grade: &str,
    ) -> Result<String, String> {
        let grades = crate::estate_defense_defs::estate_defense_grades();
        let index: usize = if grade.is_empty() { "1" } else { grade }
            .parse()
            .unwrap_or(0);
        let grade = index
            .checked_sub(1)
            .and_then(|i| grades.get(i))
            .ok_or_else(|| format!("Usage: /warhorn 1-{}", grades.len()))?;
        let character_id = self
            .character_id_of(admin_id)
            .await
            .ok_or("Character not found.")?;
        let failed = |code| refusal(code).message;
        let (origin, banner) = self.banner_ground(admin_id).await.map_err(failed)?;
        let site = DefenseSite {
            estate_id: -character_id,
            family_id: None,
            members: vec![character_id],
            last_defense_game_seconds: None,
        };
        let defense = self
            .prepare_defense(admin_id, character_id, grade, banner, &site, true)
            .await
            .map_err(failed)?;
        {
            let mut defenses = self.defenses();
            if defenses.contains_key(&site.estate_id) {
                return Err(failed("busy"));
            }
            defenses.insert(site.estate_id, defense);
        }
        self.announce_defense(site.estate_id, admin_id, origin)
            .await;
        Ok(format!("Practice defense {} opened.", grade.id))
    }

    async fn banner_ground(
        &self,
        player_id: &PlayerId,
    ) -> Result<(Position, Position), &'static str> {
        let (origin, rotation) = {
            let players = self.players.read().await;
            let player = players.get(player_id).ok_or("notOutdoors")?;
            if Self::in_combat(player) {
                return Err("inCombat");
            }
            if player.floor_level != 0 {
                return Err("notOutdoors");
            }
            (player.position, player.rotation)
        };
        self.outdoor_dry_ground(origin.x, origin.z)
            .await
            .ok_or("notOutdoors")?;
        let (dx, dz) = rotation.sin_cos();
        let banner = Position {
            x: origin.x + dx,
            z: origin.z + dz,
            ..origin
        }
        .wrapped_x();
        let y = self
            .outdoor_dry_ground(banner.x, banner.z)
            .await
            .ok_or("notOutdoors")?;
        Ok((origin, Position { y, ..banner }))
    }

    /// Ground height outside any house floor and out of water.
    async fn outdoor_dry_ground(&self, x: f32, z: f32) -> Option<f32> {
        if get_floor_y_base(&self.passability_read(), x, z, 0).is_some() {
            return None;
        }
        let (y, depth) = self.ground_and_depth_at(x, z).await?;
        (y.is_finite() && depth <= 0.1).then_some(y)
    }

    /// Everything about a defense but opening it: clear ground, the sides
    /// raiders can rise on, and who defends.
    async fn prepare_defense(
        &self,
        player_id: &PlayerId,
        character_id: i64,
        grade: &'static DefenseGrade,
        banner: Position,
        site: &DefenseSite,
        practice: bool,
    ) -> Result<EstateDefense, &'static str> {
        if self.defenses().contains_key(&site.estate_id) {
            return Err("busy");
        }
        if !self.ground_clear_around(&banner).await {
            return Err("notClear");
        }
        let mut sides = [None; 4];
        for (side, base) in SIDE_ANGLES_DEG.into_iter().enumerate() {
            sides[side] = self
                .first_ground(&banner, base, &SIDE_SLIDE_DEG)
                .await
                .map(|(angle, _)| angle);
        }
        if sides.iter().filter(|s| s.is_some()).count() < 3 {
            return Err("noRoom");
        }
        let summoner_name = self.player_name_of(player_id).await;
        // A family estate's head blows the horn; practice flies the admin's family.
        let own_family = if site.family_id.is_some() || practice {
            self.own_family(player_id).await
        } else {
            None
        };
        let emblem = own_family.as_ref().and_then(|(_, emblem)| emblem.clone());
        let party: Vec<PlayerId> = self
            .parties
            .read()
            .await
            .party_of(player_id)
            .map(|p| p.members.clone())
            .unwrap_or_default();
        let mut eligible: HashSet<i64> = site.members.iter().copied().collect();
        eligible.insert(character_id);
        let online = self.player_characters.read().await;
        eligible.extend(
            party
                .iter()
                .filter(|pid| online.contains_key(pid))
                .map(|pid| pid.character_id()),
        );
        let targets: HashSet<PlayerId> = eligible
            .iter()
            .copied()
            .map(PlayerId::of_character)
            .filter(|pid| online.contains_key(pid))
            .collect();
        drop(online);
        Ok(EstateDefense {
            grade,
            banner,
            family_id: site.family_id,
            practice_family: own_family.filter(|_| practice).map(|(id, _)| id),
            emblem,
            summoner: character_id,
            summoner_name,
            practice,
            eligible: Arc::new(eligible),
            targets: Arc::new(targets),
            sides,
            first_side: rand::thread_rng().gen_range(0..4),
            elapsed: 0,
            next_wave: 0,
            next_wave_at: Some(FIRST_WAVE_AT),
            rising: None,
            raiders: HashMap::new(),
            banner_hp: BANNER_DURABILITY,
            dealt: HashMap::new(),
            spawned: 0,
            spawned_health: 0,
            empty_secs: 0,
        })
    }

    async fn announce_defense(&self, estate_id: i64, summoner: &PlayerId, origin: Position) {
        let Some((grade, banner, family_id, summoner_name, practice)) =
            self.defenses().get(&estate_id).map(|d| {
                (
                    d.grade,
                    d.banner,
                    d.family_id,
                    d.summoner_name.clone(),
                    d.practice,
                )
            })
        else {
            return;
        };
        info!(
            "Estate defense {} on estate {estate_id}: {summoner_name} blew {} at ({:.1},{:.1}); family {family_id:?}{}",
            grade.id,
            grade.horn,
            origin.x,
            origin.z,
            if practice { " (practice)" } else { "" }
        );
        let notice = localized(
            "server.estateDefense.started",
            format!("{summoner_name} blew the war horn. The enemy arrives in 30 seconds."),
        )
        .with_param("name", summoner_name);
        self.publish_nearby(
            &origin,
            0,
            ServerMessage::WarHornBlown {
                player_id: *summoner,
                position: origin,
            },
            None,
        )
        .await;
        let audience = self.defense_audience(family_id, &banner).await;
        self.notify(&audience, &notice).await;
        self.publish_defense_state(estate_id).await;
    }

    /// Family members online and anyone within the zone.
    async fn defense_audience(&self, family_id: Option<i64>, banner: &Position) -> Vec<PlayerId> {
        let mut audience = self
            .player_ids_within_position(banner, 0, ZONE_RADIUS_M)
            .await;
        if let Some(family_id) = family_id {
            for member in self.online_family_player_ids(family_id).await {
                if !audience.contains(&member) {
                    audience.push(member);
                }
            }
        }
        audience
    }

    /// No fence, house or furnishing stands within `CLEAR_RADIUS_M`.
    async fn ground_clear_around(&self, banner: &Position) -> bool {
        if !self
            .fences
            .read()
            .await
            .within(banner, CLEAR_RADIUS_M)
            .is_empty()
            || !self
                .estate_chests
                .read()
                .await
                .around(banner, CLEAR_RADIUS_M)
                .is_empty()
        {
            return false;
        }
        let (cx, cz) = crate::housing::world_to_chunk(banner.x, banner.z);
        let chunks = (-2..=2).flat_map(|dx| (-2..=2).map(move |dz| (cx + dx, cz + dz)));
        let reads =
            futures_util::future::join_all(chunks.map(|(x, z)| self.housing_io.read_chunk(x, z)))
                .await;
        reads.into_iter().all(|houses| {
            houses.is_ok_and(|houses| {
                houses
                    .iter()
                    .all(|h| super::house_building::distance_to_house(h, banner) >= CLEAR_RADIUS_M)
            })
        })
    }

    /// Ground a raider can rise on at `angle_deg` on the clear circle.
    async fn raider_ground(&self, banner: &Position, angle_deg: f32) -> Option<Position> {
        let (x, z) = ring_point(banner, angle_deg);
        if is_circle_blocked_on_floor(&self.passability_read(), x, z, 0.4, 0, None) {
            return None;
        }
        let y = self.outdoor_dry_ground(x, z).await?;
        Some(Position { x, y, z })
    }

    /// The first `angle + slide` with raider ground, and that ground.
    async fn first_ground(
        &self,
        banner: &Position,
        angle: f32,
        slides: &[f32],
    ) -> Option<(f32, Position)> {
        for slide in slides {
            if let Some(ground) = self.raider_ground(banner, angle + slide).await {
                return Some((angle + slide, ground));
            }
        }
        None
    }

    /// A hit on a raider counts toward its defense's shares.
    pub(super) async fn record_estate_defense_hit(
        &self,
        monster_id: &str,
        player_id: &PlayerId,
        dealt: u32,
    ) {
        if dealt == 0 {
            return;
        }
        let Some(character_id) = self.character_id_of(player_id).await else {
            return;
        };
        if let Some(defense) = self
            .defenses()
            .values_mut()
            .find(|d| d.raiders.contains_key(monster_id))
        {
            *defense.dealt.entry(character_id).or_default() += u64::from(dealt);
        }
    }

    /// Whether `(x, z)` lies in an open defense's clear circle, where nothing
    /// may be placed until it ends.
    pub(super) fn in_estate_defense_circle(&self, x: f32, z: f32) -> bool {
        let point = Position { x, y: 0.0, z };
        self.defenses()
            .values()
            .any(|d| d.banner.dist_xz_sq(&point) <= CLEAR_RADIUS_M * CLEAR_RADIUS_M)
    }

    /// Ambient spawns hold off defenders while a defense runs.
    pub(super) fn is_defending(&self, player_id: &PlayerId) -> bool {
        self.estate_defenders
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .contains(player_id)
    }

    pub async fn tick_estate_defenses(&self, auth: &AuthService) {
        let ids: Vec<i64> = self.defenses().keys().copied().collect();
        if !ids.is_empty() || self.is_defending_any() {
            let mut defenders = HashSet::new();
            for estate_id in ids {
                if let Some(outcome) = self.tick_estate_defense(estate_id, &mut defenders).await {
                    self.end_estate_defense(estate_id, outcome, auth).await;
                }
            }
            *self
                .estate_defenders
                .write()
                .unwrap_or_else(|e| e.into_inner()) = defenders;
        }
        self.tick_disgraces(false).await;
    }

    fn is_defending_any(&self) -> bool {
        !self
            .estate_defenders
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .is_empty()
    }

    async fn tick_estate_defense(
        &self,
        estate_id: i64,
        defenders: &mut HashSet<PlayerId>,
    ) -> Option<EstateDefenseOutcome> {
        let (banner, eligible, elapsed, wave, rise) = {
            let mut defenses = self.defenses();
            let defense = defenses.get_mut(&estate_id)?;
            defense.elapsed += ESTATE_DEFENSE_TICK.as_secs() as u32;
            let wave = defense
                .next_wave_at
                .is_some_and(|at| defense.elapsed >= at)
                .then(|| {
                    let current = defense.next_wave;
                    defense.next_wave += 1;
                    defense.next_wave_at = (defense.next_wave < WAVE_COUNT)
                        .then_some(defense.elapsed + WAVE_INTERVAL_SECS);
                    current
                });
            let rise = defense
                .rising
                .take_if(|(at, _)| defense.elapsed >= *at)
                .map(|(_, spawns)| spawns);
            (
                defense.banner,
                defense.eligible.clone(),
                defense.elapsed,
                wave,
                rise,
            )
        };
        if let Some(spawns) = rise {
            self.raise_wave(estate_id, spawns).await;
        }
        if let Some(wave) = wave {
            self.announce_wave(estate_id, wave).await;
        }

        let living = self.living_defenders(&banner, &eligible).await;
        defenders.extend(living.iter().copied());

        let raider_ids: Vec<String> = self
            .defenses()
            .get(&estate_id)?
            .raiders
            .keys()
            .cloned()
            .collect();
        let fallen: Vec<String> = if raider_ids.is_empty() {
            Vec::new()
        } else {
            let monsters = self.monsters.read().await;
            raider_ids
                .into_iter()
                .filter(|id| {
                    monsters
                        .get(id)
                        .is_none_or(|m| m.state == MonsterState::Dead)
                })
                .collect()
        };
        let (outcome, rescheduled) = {
            let mut defenses = self.defenses();
            let defense = defenses.get_mut(&estate_id)?;
            for id in &fallen {
                defense.raiders.remove(id);
            }
            if elapsed >= FIRST_WAVE_AT && living.is_empty() {
                defense.empty_secs += 1;
            } else {
                defense.empty_secs = 0;
            }
            let outcome = if defense.banner_hp == 0 {
                Some(EstateDefenseOutcome::BannerFell)
            } else if defense.empty_secs >= WIPE_SECS {
                Some(EstateDefenseOutcome::Wiped)
            } else if defense.next_wave >= WAVE_COUNT
                && defense.rising.is_none()
                && defense.raiders.is_empty()
            {
                Some(EstateDefenseOutcome::Held)
            } else if elapsed >= TIME_LIMIT {
                Some(EstateDefenseOutcome::TimedOut)
            } else {
                None
            };
            let mut rescheduled = false;
            if outcome.is_none()
                && defense.next_wave > 0
                && defense.rising.is_none()
                && defense.raiders.is_empty()
            {
                let early_at = defense.elapsed + EARLY_CLEAR_GRACE_SECS;
                if let Some(next_at) = defense.next_wave_at.as_mut() {
                    if *next_at > early_at {
                        *next_at = early_at;
                        rescheduled = true;
                    }
                }
            }
            (outcome, rescheduled)
        };
        if rescheduled {
            self.publish_defense_state(estate_id).await;
        }
        outcome
    }

    /// Stop the raiders left at the end where they stand; their positions.
    async fn withdraw_raiders(&self, ids: &[String]) -> Vec<Position> {
        let mut monsters = self.monsters.write().await;
        let mut positions = Vec::with_capacity(ids.len());
        for id in ids {
            let Some(m) = monsters
                .get_mut(id)
                .filter(|m| m.state != MonsterState::Dead)
            else {
                continue;
            };
            if let Some(siege) = m.siege.as_mut() {
                siege.withdrawn = true;
            }
            m.state = MonsterState::Idle;
            positions.push(m.position);
            self.interest_lock().publish_monster_movement(
                m,
                ServerMessage::MonsterMoved {
                    monster_id: id.clone(),
                    position: m.position,
                    rotation: m.rotation,
                    state: MonsterState::Idle,
                    target_position: m.position,
                    chasing: None,
                },
            );
        }
        positions
    }

    /// A raider with nobody to fight swings at its banner; the blow lands at
    /// its attack's impact frame, as a swing at a player shows.
    pub(super) async fn raider_strikes_banner(&self, monster_id: &str) {
        let Some((estate_id, banner, position, floor_level, impact)) =
            self.monsters.read().await.get(monster_id).and_then(|m| {
                let siege = m.siege.as_ref()?;
                let impact = self
                    .monster_defs
                    .get(&m.monster_type)
                    .map_or(0, |d| d.attack_impact_delay);
                Some((
                    siege.estate_id,
                    siege.banner,
                    m.position,
                    m.floor_level,
                    impact,
                ))
            })
        else {
            return;
        };
        self.publish_nearby(
            &position,
            floor_level,
            ServerMessage::MonsterSwung {
                monster_id: monster_id.to_string(),
                at: banner,
            },
            None,
        )
        .await;
        let game = self.clone();
        let monster_id = monster_id.to_string();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(u64::from(impact))).await;
            game.land_banner_blow(estate_id, &monster_id).await;
        });
    }

    /// Land a living raider's blow on its banner.
    async fn land_banner_blow(&self, estate_id: i64, monster_id: &str) {
        let alive = self
            .monsters
            .read()
            .await
            .get(monster_id)
            .is_some_and(|m| m.state != MonsterState::Dead);
        let (banner, banner_hp) = {
            let mut defenses = self.defenses();
            let Some(defense) = defenses.get_mut(&estate_id) else {
                return;
            };
            if !alive || defense.banner_hp == 0 {
                return;
            }
            let Some(raider) = defense.raiders.get(monster_id) else {
                return;
            };
            let blow = if raider.leader { LEADER_BLOW } else { 1 };
            defense.banner_hp = defense.banner_hp.saturating_sub(blow);
            (defense.banner, defense.banner_hp)
        };
        if banner_hp % 5 == 0 || banner_hp < 5 {
            let notice = localized(
                "server.estateDefense.bannerAttacked",
                format!("The banner is under attack. Banner {banner_hp}/{BANNER_DURABILITY}."),
            )
            .with_param("hp", banner_hp.to_string())
            .with_param("max", BANNER_DURABILITY.to_string());
            let zone = self
                .player_ids_within_position(&banner, 0, ZONE_RADIUS_M)
                .await;
            self.notify(&zone, &notice).await;
        }
        self.publish_defense_state(estate_id).await;
    }

    /// Eligible characters standing alive in the zone.
    async fn living_defenders(&self, banner: &Position, eligible: &HashSet<i64>) -> Vec<PlayerId> {
        let mut living = self.living_near(banner, ZONE_RADIUS_M).await;
        let characters = self.player_characters.read().await;
        living.retain(|id| characters.contains_key(id) && eligible.contains(&id.character_id()));
        living
    }

    /// Pick where `wave` rises, show its summoning, and hold its raiders
    /// back `RISE_SECS`.
    async fn announce_wave(&self, estate_id: i64, wave: usize) {
        let Some((banner, (plan, side))) = self
            .defenses()
            .get(&estate_id)
            .map(|d| (d.banner, d.wave_plan(wave)))
        else {
            return;
        };
        let mut spawns = Vec::new();
        for (angle, leader) in plan {
            if let Some((_, position)) = self.first_ground(&banner, angle, &RAIDER_SLIDE_DEG).await
            {
                spawns.push((position, leader));
            }
        }
        let positions = spawns.iter().map(|(p, _)| *p).collect();
        let leader = spawns
            .iter()
            .position(|(_, leader)| *leader)
            .map(|i| i as u8);
        if let Some(defense) = self.defenses().get_mut(&estate_id) {
            defense.rising = Some((defense.elapsed + RISE_SECS, spawns));
        }
        let (code, side) = match side {
            Some(side) => (
                format!("server.estateDefense.wave.{}", SIDE_NAMES[side]),
                SIDE_NAMES[side],
            ),
            None => ("server.estateDefense.waveAll".to_string(), "all"),
        };
        info!(
            "Estate defense on estate {estate_id}: wave {} ({side})",
            wave + 1
        );
        let zone = self
            .player_ids_within_position(&banner, 0, ZONE_RADIUS_M)
            .await;
        self.send_direct_message_to_players(
            &zone,
            ServerMessage::EstateDefenseWave {
                estate_id,
                spawns: positions,
                rise_in_ms: RISE_SECS * 1000,
                leader,
            },
        )
        .await;
        let notice = localized(
            &code,
            format!("Wave {} of 5 comes from the {side}.", wave + 1),
        )
        .with_param("wave", (wave + 1).to_string());
        self.notify(&zone, &notice).await;
        self.publish_defense_state(estate_id).await;
    }

    async fn raise_wave(&self, estate_id: i64, spawns: Vec<(Position, bool)>) {
        let Some((grade, banner, targets)) = self
            .defenses()
            .get(&estate_id)
            .map(|d| (d.grade, d.banner, d.targets.clone()))
        else {
            return;
        };
        let mut spawned = Vec::new();
        for (position, leader) in spawns {
            let (monster_type, level) = if leader {
                (grade.leader.clone(), grade.leader_level)
            } else {
                let mut rng = rand::thread_rng();
                (
                    grade
                        .monsters
                        .choose(&mut rng)
                        .cloned()
                        .unwrap_or_else(|| grade.leader.clone()),
                    rng.gen_range(grade.min_level..=grade.max_level),
                )
            };
            let rotation = position.bearing_xz_to(&banner).unwrap_or(0.0);
            if let Some(monster) = self
                .spawn_monster_with(
                    monster_type,
                    position,
                    rotation,
                    0,
                    MonsterLifecycle::EstateDefense,
                    Some(level),
                    false,
                    Some(Siege {
                        estate_id,
                        banner,
                        place_bonus: grade.place_bonus,
                        targets: targets.clone(),
                        withdrawn: false,
                    }),
                    leader.then_some(LEADER_SCALE),
                )
                .await
            {
                spawned.push((monster.id, monster.max_health, leader));
            }
        }
        if let Some(defense) = self.defenses().get_mut(&estate_id) {
            for (id, max_health, leader) in spawned {
                defense.spawned += 1;
                defense.spawned_health += u64::from(max_health);
                defense.raiders.insert(id, Raider { leader });
            }
        }
    }

    async fn end_estate_defense(
        &self,
        estate_id: i64,
        outcome: EstateDefenseOutcome,
        auth: &AuthService,
    ) {
        let Some(defense) = self.defenses().remove(&estate_id) else {
            return;
        };
        let leftover: Vec<String> = defense.raiders.keys().cloned().collect();
        let vanished = self.withdraw_raiders(&leftover).await;
        if !leftover.is_empty() {
            let game = self.clone();
            tokio::spawn(async move {
                tokio::time::sleep(VANISH_LEAD).await;
                game.despawn_monsters(leftover).await;
            });
        }
        info!(
            "Estate defense {} on estate {estate_id} ended: {outcome:?} after {}s, banner {}/{BANNER_DURABILITY}, {} raiders",
            defense.grade.id, defense.elapsed, defense.banner_hp, defense.spawned
        );
        if outcome == EstateDefenseOutcome::Held {
            let defenders = self.reward_defenders(&defense, auth).await;
            self.award_trophy(estate_id, &defense, defenders, auth)
                .await;
        }
        let audience = self
            .defense_audience(defense.family_id, &defense.banner)
            .await;
        self.send_direct_message_to_players(
            &audience,
            ServerMessage::EstateDefenseEnded {
                estate_id,
                banner: defense.banner,
                outcome,
                open_in_ms: CHEST_OPEN_LEAD.as_millis() as u32,
                vanished,
                vanish_in_ms: VANISH_LEAD.as_millis() as u32,
            },
        )
        .await;
        self.notify(&audience, &outcome_notice(outcome)).await;
        let family_id = defense.family_id.or(defense.practice_family);
        let now = unix_now();
        let run = DefenseRun {
            estate_id,
            family_id,
            summoner_id: defense.summoner,
            summoner_name: defense.summoner_name.clone(),
            horn: defense.grade.horn.clone(),
            outcome,
            started_at: now - i64::from(defense.elapsed),
            ended_at: now,
            on: self.current_game_datetime(),
            practice: defense.practice,
        };
        let store = auth.clone();
        if let Err(error) = auth_db(move || store.record_estate_defense_run(&run)).await {
            warn!(%error, "Failed to record estate defense on estate {estate_id}");
        }
        if let Some(family_id) = family_id {
            self.refresh_family(family_id, auth).await;
        }
        if defense.practice {
            return;
        }
        if outcome != EstateDefenseOutcome::Held {
            self.set_disgrace(
                defense.family_id,
                defense.summoner,
                Some(now + DISGRACE_SECS),
                auth,
            )
            .await;
        } else if self.is_disgraced(defense.family_id, defense.summoner) {
            self.set_disgrace(defense.family_id, defense.summoner, None, auth)
                .await;
            self.notify(
                &audience,
                &localized(
                    "server.estateDefense.disgraceLifted",
                    "The banner held: the disgrace is washed away.",
                ),
            )
            .await;
        }
    }

    /// Credits each qualifying defender, spills one shared chest, and returns defender names.
    async fn reward_defenders(&self, defense: &EstateDefense, auth: &AuthService) -> Vec<String> {
        let threshold = defense.spawned_health / defense.spawned.max(1) * CREDIT_THRESHOLD_RAIDERS;
        let living = self
            .living_defenders(&defense.banner, &defense.eligible)
            .await;
        let credited: Vec<(PlayerId, i64, u64)> = {
            let characters = self.player_characters.read().await;
            living
                .into_iter()
                .filter_map(|id| {
                    characters.get(&id)?;
                    let character = id.character_id();
                    let dealt = defense.dealt.get(&character).copied().unwrap_or(0);
                    (dealt >= threshold).then_some((id, character, dealt))
                })
                .collect()
        };
        let mut names = Vec::with_capacity(credited.len());
        for &(player_id, character_id, dealt) in &credited {
            let name = self.player_name_of(&player_id).await;
            info!(
                "Estate defense {}: {name} dealt {dealt} (threshold {threshold})",
                defense.grade.id,
            );
            names.push(name);
            if !defense.practice {
                self.grant_title(character_id, &defense.grade.title, Some(auth))
                    .await;
            }
        }
        let chest_owner = credited
            .iter()
            .enumerate()
            .find(|(_, (_, character_id, _))| *character_id == defense.summoner)
            .or_else(|| {
                credited
                    .iter()
                    .enumerate()
                    .max_by_key(|(_, (_, _, dealt))| *dealt)
            })
            .map(|(idx, (player_id, _, _))| (*player_id, names[idx].as_str()));
        if let Some((owner, owner_name)) = chest_owner {
            let tier_rolls = self.item_defs.chest_roll_table(defense.grade.chest_tier);
            let items = roll_chest(defense.grade, &tier_rolls, &mut rand::thread_rng());
            info!(
                "Estate defense {}: shared chest ({} items) claimed by {owner_name}: {items:?}",
                defense.grade.id,
                items.len(),
            );
            self.record_item_drops(&items, false);
            let game = self.clone();
            let banner = defense.banner;
            tokio::spawn(async move {
                tokio::time::sleep(CHEST_OPEN_LEAD + *super::combat::CHEST_LOOT_EJECT_DELAY).await;
                game.spawn_scattered_items(items, banner, 0, 1.0, 3.0, owner, false)
                    .await;
            });
        }
        info!(
            "Estate defense {}: {} of {} eligible earned credit; summoner {}",
            defense.grade.id,
            credited.len(),
            defense.eligible.len(),
            defense.summoner_name
        );
        names
    }

    /// A summoner who logged out before the end gets none. The defense is
    /// kept under the trophy's item id for `ViewEstateTrophy`.
    async fn award_trophy(
        &self,
        estate_id: i64,
        defense: &EstateDefense,
        defenders: Vec<String>,
        auth: &AuthService,
    ) {
        if defense.practice {
            return;
        }
        let trophy = &defense.grade.trophy;
        let Some(player_id) = self.player_id_of_character(defense.summoner).await else {
            info!(
                "Estate defense {}: summoner {} is offline, no {trophy}",
                defense.grade.id, defense.summoner_name
            );
            return;
        };
        let Some(item_id) = self.award_item(&player_id, trophy).await else {
            return;
        };
        info!(
            "Estate defense {}: {} received {trophy} {item_id}",
            defense.grade.id, defense.summoner_name
        );
        let record = EstateTrophyRecord {
            summoner: defense.summoner_name.clone(),
            defended_on: self.current_game_datetime(),
            defenders,
        };
        let site = TrophySite {
            estate_id,
            summoner_id: defense.summoner,
            horn: defense.grade.horn.clone(),
        };
        let store = auth.clone();
        if let Err(error) =
            auth_db(move || store.record_estate_trophy(item_id, &site, &record)).await
        {
            warn!(%error, "Failed to record estate trophy {item_id}");
        }
    }

    pub async fn view_estate_trophy(&self, player_id: &PlayerId, item_id: u64, auth: &AuthService) {
        let store = auth.clone();
        let record = match auth_db(move || store.estate_trophy(item_id)).await {
            Ok(record) => record,
            Err(error) => {
                warn!(%error, "Failed to read estate trophy {item_id}");
                return;
            }
        };
        self.send_direct_message(
            player_id,
            ServerMessage::EstateTrophyRecord { item_id, record },
        )
        .await;
    }

    fn is_disgraced(&self, family_id: Option<i64>, summoner: i64) -> bool {
        let state = self.disgrace_state();
        match family_id {
            Some(id) => state.active.families.contains_key(&id),
            None => state.active.characters.contains_key(&summoner),
        }
    }

    /// Disgrace a family, or a lone summoner, until `until`; `None` lifts it.
    async fn set_disgrace(
        &self,
        family_id: Option<i64>,
        summoner: i64,
        until: Option<i64>,
        auth: &AuthService,
    ) {
        let store = auth.clone();
        if let Err(error) = auth_db(move || store.set_disgrace(family_id, summoner, until)).await {
            warn!(%error, "Failed to store estate defense disgrace");
        }
        {
            let mut state = self.disgrace_state();
            let (active, id) = match family_id {
                Some(id) => (&mut state.active.families, id),
                None => (&mut state.active.characters, summoner),
            };
            match until {
                Some(until) => active.insert(id, until),
                None => active.remove(&id),
            };
        }
        info!(
            "Estate defense disgrace for family {family_id:?} / character {summoner} until {until:?}"
        );
        self.tick_disgraces(true).await;
    }

    pub async fn load_disgraces(&self, auth: &AuthService) {
        let store = auth.clone();
        match auth_db(move || store.active_disgraces(unix_now())).await {
            Ok(active) => self.disgrace_state().active = active,
            Err(error) => warn!(%error, "Failed to load disgraces"),
        }
    }

    /// Every `DISGRACE_CHECK_SECS`, or at once when `now` is set, put the
    /// disgrace over each disgraced online player's title and lift the ones
    /// that ran out. The work scales with the disgraced, not with who is
    /// online.
    async fn tick_disgraces(&self, now: bool) {
        let time = unix_now();
        let (families, characters, any_shown) = {
            let mut state = self.disgrace_state();
            if !now && time < state.next_check {
                return;
            }
            state.next_check = time + DISGRACE_CHECK_SECS;
            state.active.families.retain(|_, until| *until > time);
            state.active.characters.retain(|_, until| *until > time);
            (
                state.active.families.keys().copied().collect::<Vec<_>>(),
                state.active.characters.keys().copied().collect::<Vec<_>>(),
                !state.shown.is_empty(),
            )
        };
        if families.is_empty() && characters.is_empty() && !any_shown {
            return;
        }
        let mut wanted = HashSet::new();
        for family_id in families {
            wanted.extend(self.online_family_player_ids(family_id).await);
        }
        if !characters.is_empty() {
            let online = self.player_characters.read().await;
            wanted.extend(
                characters
                    .into_iter()
                    .map(PlayerId::of_character)
                    .filter(|pid| online.contains_key(pid)),
            );
        }
        let (apply, lift) = {
            let mut state = self.disgrace_state();
            let apply: Vec<PlayerId> = wanted
                .iter()
                .filter(|id| !state.shown.contains_key(id))
                .copied()
                .collect();
            let lift: Vec<(PlayerId, Option<String>)> = state
                .shown
                .extract_if(|id, _| !wanted.contains(id))
                .collect();
            (apply, lift)
        };
        let notice = localized(
            "server.estateDefense.disgraced",
            "The banner was lost: for 10 days you are known as Who Lost the Banner.",
        );
        for player_id in apply {
            let chosen = self.shown_title(&player_id).await;
            self.disgrace_state().shown.insert(player_id, chosen);
            self.show_title(&player_id, Some(DISGRACE_TITLE.to_string()))
                .await;
            self.send_system_message(&player_id, notice.clone()).await;
        }
        for (player_id, chosen) in lift {
            self.show_title(&player_id, chosen).await;
        }
    }

    /// The title a disgrace hides, if one is shown.
    pub(super) fn title_behind_disgrace(&self, player_id: &PlayerId) -> Option<Option<String>> {
        self.disgrace_state().shown.get(player_id).cloned()
    }

    /// The disgrace hides the chosen title; a pick made meanwhile waits
    /// behind it. False when no disgrace is shown.
    pub(super) fn hold_title_behind_disgrace(
        &self,
        player_id: &PlayerId,
        title: &Option<String>,
    ) -> bool {
        match self.disgrace_state().shown.get_mut(player_id) {
            Some(chosen) => {
                *chosen = title.clone();
                true
            }
            None => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_chest_rolls_every_sure_line_and_tier_gear() {
        let grade = &crate::estate_defense_defs::estate_defense_grades()[1];
        let mut rng = rand::rngs::mock::StepRng::new(0, 0);
        let chest = roll_chest(grade, &[("iron_sword".into(), 1.0)], &mut rng);
        assert_eq!(
            chest
                .iter()
                .filter(|i| *i == "greater_healing_potion")
                .count(),
            5
        );
        assert_eq!(chest.iter().filter(|i| *i == "defense_purse_2").count(), 5);
        assert!(chest.contains(&"chain_mail".to_string()));
        assert!(chest.contains(&"steel_longsword".to_string()));
        assert!(chest.iter().any(|i| i.starts_with("scroll_of_")));
        assert!(chest.contains(&"iron_sword".to_string()));
    }
}
