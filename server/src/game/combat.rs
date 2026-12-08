use onlinerpg_shared::mount_movement::angle_delta;
use rand::Rng;

pub struct AttackResult {
    pub hit: bool,
    pub roll: u8,
    pub damage: u32,
    pub critical: bool,
    pub effective: bool,
}

pub const BASE_CRITICAL_CHANCE_PERCENT: u8 = 5;

/// An opening blow to an unengaged monster's back.
pub const BACK_ATTACK_CRITICAL_CHANCE_PERCENT: u8 = 100;
pub const BACK_ATTACK_HALF_ANGLE: f32 = std::f32::consts::FRAC_PI_4;

/// Whether `bearing`, from a monster to its attacker, lies in the back cone
/// of a monster facing `rotation`.
pub fn is_behind(rotation: f32, bearing: f32) -> bool {
    angle_delta(rotation + std::f32::consts::PI, bearing).abs() <= BACK_ATTACK_HALF_ANGLE
}

impl AttackResult {
    pub fn apply_critical<R: Rng>(&mut self, chance_percent: u8, rng: &mut R) {
        if self.hit && !self.critical && rng.gen_range(0..100u8) < chance_percent.min(100) {
            self.critical = true;
            self.damage = self.damage.saturating_mul(2);
        }
    }

    pub fn apply_weakness(&mut self, weak: bool) {
        if self.hit && weak && !self.effective {
            self.effective = true;
            self.damage = self.damage.saturating_mul(3).div_ceil(2);
        }
    }
}

/// `(count, sides, flat bonus)` of "5d40+300"; the bonus is optional.
fn parse_damage_roll(damage_roll: &str) -> (u32, u32, u32) {
    let (dice, bonus) = damage_roll.split_once('+').unwrap_or((damage_roll, "0"));
    let parts: Vec<&str> = dice.split('d').collect();
    if parts.len() == 2 {
        let count = parts[0].parse().unwrap_or(1);
        let sides = parts[1].parse().unwrap_or(6);
        (count, sides, bonus.trim().parse().unwrap_or(0))
    } else {
        (1, 6, 0) // default 1d6
    }
}

/// Roll dice notation like "6d4" and return the summed total (minimum 1).
/// Used for consumable healing where there's no attack roll, just the dice.
pub fn roll_dice(notation: &str) -> u32 {
    let (count, sides, bonus) = parse_damage_roll(notation);
    let mut rng = rand::thread_rng();
    let mut total: u32 = bonus;
    for _ in 0..count {
        total += rng.gen_range(1..=sides);
    }
    total.max(1)
}

pub fn ability_modifier(score: u8) -> i32 {
    (i32::from(score) - 10).div_euclid(2)
}

pub fn level_attack_bonus(level: u32) -> i32 {
    (level / 2) as i32
}

/// Monsters scale on level, not the player's `level / 2`: guard climbs with
/// gear far faster than with levels (doc/COMBAT.md).
pub fn monster_attack_bonus(level: u8) -> i32 {
    i32::from(level)
}

/// Dungeon floors with no place bonus — the whole tier-1 dungeon, so a
/// beginner's first basement plays at the monsters' own numbers.
pub const DUNGEON_SAFE_DEPTH: i32 = 5;
/// To-hit per floor below the safe depth.
pub const DUNGEON_DEPTH_ATTACK_BONUS: i32 = 3;
/// Surface metres from town with no place bonus.
pub const SURFACE_SAFE_METERS: f32 = 300.0;
/// Metres beyond the safe ring per point of to-hit.
pub const SURFACE_METERS_PER_ATTACK_BONUS: f32 = 20.0;
/// Floors of the deepest dungeons on the shared depth rule (tier 5).
const TIER_FIVE_FLOORS: i32 = 25;
/// The surface stops climbing at a tier-5 bottom floor's to-hit.
const MAX_PLACE_ATTACK_BONUS: i32 = depth_attack_bonus(TIER_FIVE_FLOORS);

const fn depth_attack_bonus(depth: i32) -> i32 {
    if depth > DUNGEON_SAFE_DEPTH {
        (depth - DUNGEON_SAFE_DEPTH) * DUNGEON_DEPTH_ATTACK_BONUS
    } else {
        0
    }
}

/// The to-hit a *place* lends its monsters. Player guard climbs with gear and
/// armour enchants far past any monster level, so danger has to ride where you
/// hunt rather than what you meet: dungeon depth, or distance from town on the
/// surface (doc/COMBAT.md). Each has a free band — tier-1 floors, the town's
/// surroundings — so the bonus only ever erodes guard someone chose to test.
pub fn place_attack_bonus(floor_level: i8, town_distance: f32) -> i32 {
    if floor_level < 0 {
        return depth_attack_bonus(i32::from(floor_level.unsigned_abs()));
    }
    (((town_distance - SURFACE_SAFE_METERS).max(0.0) / SURFACE_METERS_PER_ATTACK_BONUS) as i32)
        .min(MAX_PLACE_ATTACK_BONUS)
}

/// The dungeon depth lending the same to-hit as this distance from town, so
/// surface monsters level on the dungeon's depth curve, never past its
/// deepest floor.
pub fn surface_equivalent_depth(town_distance: f32) -> u8 {
    (DUNGEON_SAFE_DEPTH + place_attack_bonus(0, town_distance) / DUNGEON_DEPTH_ATTACK_BONUS) as u8
}

pub fn monster_max_health_for_level(level: u8) -> u32 {
    // Average of level d8, rounded up: Lv3 -> 14, Lv4 -> 18.
    (u32::from(level).max(1) * 9).div_ceil(2)
}

pub fn monster_damage_roll_for_level(level: u8) -> &'static str {
    match level {
        0..=2 => "1d4",
        3..=4 => "1d6",
        5..=6 => "1d8",
        7..=8 => "2d6",
        9..=12 => "2d8",
        13..=25 => "3d6",
        // Past the shared level cap a hit grows with the level, so deeper
        // dungeons cost more potions as they pay more XP (doc/STONE_GARDEN.md).
        26..=30 => "4d6",
        31..=35 => "5d6",
        36..=40 => "6d6",
        _ => "7d6",
    }
}

/// Only bounds the loop — five extra rolls already reach a total of 120.
const MAX_EXPLOSIONS: u32 = 5;

/// Roll the attack die: an exploding d20 — a natural 20 rolls again and adds,
/// repeating while 20s come up. Returns the first die (what the client shows)
/// and the total. Keeps every guard reachable without flooring each attack at
/// the flat 5% a nat-20 auto-hit would impose (doc/COMBAT.md).
fn roll_exploding_d20<R: Rng>(rng: &mut R) -> (u8, i32) {
    let first = rng.gen_range(1..=20);
    let mut total = i32::from(first);
    let mut last = first;
    for _ in 0..MAX_EXPLOSIONS {
        if last != 20 {
            break;
        }
        last = rng.gen_range(1..=20);
        total += i32::from(last);
    }
    (first, total)
}

/// Whether an attack total lands.
fn resolves_as_hit(roll_total: i32, attack_bonus: i32, target_guard: i32) -> bool {
    roll_total + attack_bonus > target_guard
}

pub fn roll_attack_with_accuracy(
    attack_bonus: i32,
    target_guard: i32,
    damage_roll: &str,
    extra_damage_roll: Option<&str>,
    damage_bonus: i32,
    guaranteed: bool,
) -> AttackResult {
    let mut rng = rand::thread_rng();

    let (roll, roll_total) = roll_exploding_d20(&mut rng);
    let hit = guaranteed || resolves_as_hit(roll_total, attack_bonus, target_guard);
    let mut damage = 0;

    if hit {
        let mut total: i64 = i64::from(damage_bonus);
        for roll in std::iter::once(damage_roll).chain(extra_damage_roll) {
            let (count, sides, bonus) = parse_damage_roll(roll);
            total += i64::from(bonus);
            for _ in 0..count {
                total += i64::from(rng.gen_range(1..=sides));
            }
        }
        // Hit always deals at least 1, even if bonus drives the roll non-positive.
        damage = total.max(1) as u32;
    }

    AttackResult {
        hit,
        roll,
        damage,
        critical: false,
        effective: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_damage_roll_may_carry_a_flat_bonus() {
        assert_eq!(parse_damage_roll("3d6"), (3, 6, 0));
        assert_eq!(parse_damage_roll("5d40+300"), (5, 40, 300));
        for _ in 0..200 {
            assert!((305..=500).contains(&roll_dice("5d40+300")));
        }
    }

    #[test]
    fn hits_grow_with_level_only_past_the_shared_cap() {
        assert_eq!(
            [13, 25, 26, 33, 40, 45].map(monster_damage_roll_for_level),
            ["3d6", "3d6", "4d6", "5d6", "6d6", "7d6"]
        );
    }

    #[test]
    fn critical_doubles_weapon_ammo_and_bonus_damage_once() {
        let mut result = roll_attack_with_accuracy(0, 1000, "1d1", Some("2d1"), 9, true);
        assert_eq!(result.damage, 12);
        result.apply_critical(100, &mut rand::thread_rng());
        assert!(result.critical);
        assert_eq!(result.damage, 24);
        result.apply_critical(100, &mut rand::thread_rng());
        assert_eq!(result.damage, 24);
    }

    #[test]
    fn back_cone_spans_45_degrees_either_side() {
        let deg = f32::to_radians;
        assert!(is_behind(0.0, deg(180.0)));
        assert!(is_behind(0.0, deg(-140.0)));
        assert!(!is_behind(0.0, deg(130.0)));
        assert!(!is_behind(0.0, deg(90.0)));
        assert!(!is_behind(0.0, 0.0));
        assert!(is_behind(deg(90.0), deg(-90.0)));
    }

    #[test]
    fn critical_never_turns_a_miss_into_a_hit() {
        let mut result = AttackResult {
            hit: false,
            roll: 20,
            damage: 0,
            critical: false,
            effective: false,
        };
        result.apply_critical(100, &mut rand::thread_rng());
        assert!(!result.hit);
        assert!(!result.critical);
        assert_eq!(result.damage, 0);
    }

    #[test]
    fn weakness_adds_fifty_percent_damage_and_stacks_with_critical() {
        let mut odd = AttackResult {
            hit: true,
            roll: 12,
            damage: 11,
            critical: false,
            effective: false,
        };
        odd.apply_weakness(true);
        assert!(odd.effective);
        assert_eq!(odd.damage, 17);
        odd.apply_weakness(true);
        assert_eq!(odd.damage, 17);

        let mut min = AttackResult {
            hit: true,
            roll: 12,
            damage: 1,
            critical: false,
            effective: false,
        };
        min.apply_weakness(true);
        assert_eq!(min.damage, 2);

        let mut crit = AttackResult {
            hit: true,
            roll: 12,
            damage: 11,
            critical: false,
            effective: false,
        };
        crit.apply_critical(100, &mut rand::thread_rng());
        crit.apply_weakness(true);
        assert!(crit.critical);
        assert!(crit.effective);
        assert_eq!(crit.damage, 33);

        let mut miss = AttackResult {
            hit: false,
            roll: 1,
            damage: 0,
            critical: false,
            effective: false,
        };
        miss.apply_weakness(true);
        assert!(!miss.effective);
        assert_eq!(miss.damage, 0);
    }

    #[test]
    fn critical_chance_is_independent_of_attack_roll() {
        use rand::SeedableRng;
        let mut rng = rand::rngs::StdRng::seed_from_u64(102525);
        for chance in [0, BASE_CRITICAL_CHANCE_PERCENT, 10, 100] {
            let mut criticals = 0;
            for _ in 0..100_000 {
                let mut result = AttackResult {
                    hit: true,
                    roll: 1,
                    damage: 7,
                    critical: false,
                    effective: false,
                };
                result.apply_critical(chance, &mut rng);
                assert_eq!(result.damage, if result.critical { 14 } else { 7 });
                criticals += u32::from(result.critical);
            }
            assert!((f64::from(criticals) / 1000.0 - f64::from(chance)).abs() < 0.3);
        }
    }

    #[test]
    fn guaranteed_hit_keeps_weapon_ammo_and_bonus_damage() {
        let ordinary = roll_attack_with_accuracy(-1000, 1000, "1d1", Some("2d1"), 9, false);
        assert!(!ordinary.hit);
        assert_eq!(ordinary.damage, 0);
        let marked = roll_attack_with_accuracy(-1000, 1000, "1d1", Some("2d1"), 9, true);
        assert!(marked.hit);
        assert_eq!(marked.damage, 12);
        assert!((1..=20).contains(&marked.roll));
    }

    #[test]
    fn extra_damage_roll_is_added_on_hit() {
        let result = roll_attack_with_accuracy(20, 0, "1d1", Some("2d1"), 0, false);

        assert!(result.hit);
        assert_eq!(result.damage, 3);
    }

    #[test]
    fn extra_damage_roll_is_ignored_on_miss() {
        // Explosions can still land, so scan for a miss.
        let miss = (0..200)
            .map(|_| roll_attack_with_accuracy(-20, 20, "1d1", Some("2d1"), 0, false))
            .find(|result| !result.hit)
            .expect("a miss within 200 rolls");

        assert_eq!(miss.damage, 0);
    }

    /// Exact hit probability under the exploding die, by enumeration.
    fn hit_probability(attack_bonus: i32, target_guard: i32) -> f64 {
        // P(total ≥ t) for an exploding d20, walking the 20-point bands.
        fn at_least(t: i32) -> f64 {
            if t <= 1 {
                return 1.0;
            }
            if t <= 20 {
                return f64::from(21 - t) / 20.0;
            }
            at_least(t - 20) / 20.0
        }
        at_least(target_guard - attack_bonus + 1)
    }

    #[test]
    fn a_short_attacker_keeps_a_chance_that_shrinks_with_the_gap() {
        // Below a natural 20 the die never explodes, so the plain comparison
        // still decides.
        assert!(resolves_as_hit(19, 2, 20));
        assert!(!resolves_as_hit(18, 2, 20));

        // The design anchors (doc/COMBAT.md): a kobold (+1) lands on guard 40
        // once in 400 swings, and no gap ever closes the door entirely.
        assert!((hit_probability(1, 40) - 0.0025).abs() < 1e-9);
        assert!(hit_probability(1, 50) < 0.0015);
        assert!(hit_probability(0, 200) > 0.0);

        // The implementation matches those odds. Guard 24 vs +2 is 4.5%: 20
        // falls two short, so the explosion has to roll a 3 or better.
        let mut rng = rand::thread_rng();
        let mut hits = 0;
        const TRIALS: u32 = 200_000;
        for _ in 0..TRIALS {
            let (first, total) = roll_exploding_d20(&mut rng);
            assert!((1..=20).contains(&first), "the reported die stays a d20");
            assert!(total >= i32::from(first));
            if resolves_as_hit(total, 2, 24) {
                hits += 1;
            }
        }
        // A 1%-wide window around 4.5% is ~20 sigma at this sample size.
        let rate = f64::from(hits) / f64::from(TRIALS);
        assert!(
            (rate - hit_probability(2, 24)).abs() < 0.01,
            "hit rate {rate} off the exact odds"
        );
    }

    #[test]
    fn monsters_attack_a_level_ahead_of_players() {
        // Players stay on level/2; monsters track the level itself so gear
        // growth doesn't outrun them.
        assert_eq!(level_attack_bonus(10), 5);
        assert_eq!(monster_attack_bonus(10), 10);
        // The Warrens boss vs a leather-set graduate (guard 21): 45%.
        let landed = (1..=20)
            .filter(|roll| resolves_as_hit(*roll, monster_attack_bonus(10), 21))
            .count();
        assert_eq!(landed, 9);
    }

    /// Surface distance reads as the dungeon depth lending the same to-hit.
    #[test]
    fn surface_distance_reads_as_the_matching_dungeon_depth() {
        assert_eq!(surface_equivalent_depth(0.0), 5);
        assert_eq!(surface_equivalent_depth(359.0), 5);
        assert_eq!(surface_equivalent_depth(360.0), 6);
        assert_eq!(surface_equivalent_depth(980.0), 16);
        assert_eq!(surface_equivalent_depth(1_499.0), 24);
        assert_eq!(surface_equivalent_depth(1_500.0), 25);
        assert_eq!(surface_equivalent_depth(1_000_000.0), 25);
    }

    /// Where you hunt is the difficulty dial: free in the tier-1 basement and
    /// around town, climbing past any guard on the deepest floors.
    #[test]
    fn place_lends_monsters_their_to_hit() {
        // The whole tier-1 dungeon and the town's surroundings lend nothing.
        assert_eq!(place_attack_bonus(-5, 0.0), 0);
        assert_eq!(place_attack_bonus(0, 300.0), 0);
        // Depth counts floors, not metres — the surface distance under a
        // dungeon never reaches its monsters.
        assert_eq!(place_attack_bonus(-6, 9_999.0), 3);
        assert_eq!(place_attack_bonus(-10, 0.0), 15);
        assert_eq!(place_attack_bonus(-15, 0.0), 30);
        assert_eq!(place_attack_bonus(0, 560.0), 13);
        // Far field stops at the deepest floor's to-hit.
        assert_eq!(place_attack_bonus(-25, 0.0), 60);
        assert_eq!(place_attack_bonus(0, 1_500.0), 60);
        assert_eq!(place_attack_bonus(0, 1_000_000.0), 60);
        let landed = |level, bonus, guard| {
            (1..=20)
                .filter(|roll| resolves_as_hit(*roll, monster_attack_bonus(level) + bonus, guard))
                .count()
        };
        // A fully enchanted guard-61 player and a depth-scaled level-14
        // troll: untouchable in town, hit 15% of the time fifteen floors
        // down. Nothing about the monster changed — only where it stands.
        assert_eq!(landed(14, place_attack_bonus(0, 0.0), 61), 0);
        assert_eq!(landed(14, place_attack_bonus(-15, 0.0), 61), 3);
        // The design anchor: a shop-geared guard-15 beginner on the tier-1
        // bottom floor takes an orc's swing at coin-flip odds.
        assert_eq!(landed(4, place_attack_bonus(-5, 0.0), 15), 9);
    }

    #[test]
    fn level_defaults_scale_monsters() {
        assert_eq!(level_attack_bonus(1), 0);
        assert_eq!(level_attack_bonus(4), 2);
        assert_eq!(monster_max_health_for_level(0), 5);
        assert_eq!(monster_max_health_for_level(3), 14);
        assert_eq!(monster_max_health_for_level(4), 18);
        assert_eq!(monster_damage_roll_for_level(3), "1d6");
        assert_eq!(monster_damage_roll_for_level(7), "2d6");
    }
}
