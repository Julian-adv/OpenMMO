use super::*;
use onlinerpg_shared::ability::{
    BATTLE_HYMN_CAST_MS, BATTLE_HYMN_DURATION_MS, BATTLE_HYMN_RADIUS, BATTLE_HYMN_SPEED_MULT,
    GUARDIAN_WARD_COOLDOWN_MS, GUARDIAN_WARD_DURATION_MS, GUARDIAN_WARD_RADIUS,
    HEALING_PRAYER_COOLDOWN_MS, HEALING_PRAYER_DICE, HEALING_PRAYER_RANGE, PRIMAL_ROAR_CAST_MS,
    PRIMAL_ROAR_COOLDOWN_MS, PRIMAL_ROAR_DURATION_MS, PRIMAL_ROAR_RADIUS, PRIMAL_ROAR_STAGGER_MS,
    PRIMAL_ROAR_STOMP_MS, RAGE_COOLDOWN_MS, RAGE_DURATION_MS, RAGE_GUARD_PENALTY,
    VALHALLA_CHARGE_COOLDOWN_MS, VALHALLA_CHARGE_DASH_MS, VALHALLA_CHARGE_MAX_RANGE,
    VALHALLA_CHARGE_MIN_RANGE, VALHALLA_CHARGE_SHORT_SLOW_MS, VALHALLA_CHARGE_SLOW_MS,
    VALHALLA_CHARGE_SLOW_MULT,
};
use onlinerpg_shared::CharacterClass;

impl SharedState {
    pub(super) fn skill_info(&self, topic: &str) -> Option<String> {
        let player = self.self_player.as_ref()?;
        let class_skill = match player.class {
            CharacterClass::Rogue => Some(("double_slash", "Strike twice with a dagger.")),
            CharacterClass::Knight => Some((
                "guardian_ward",
                "Raise Guard for nearby party members and yourself.",
            )),
            CharacterClass::Barbarian => Some(("rage", "Trade Guard for melee damage.")),
            CharacterClass::Caveman => Some((
                "primal_roar",
                "Gain temporary HP, stun and draw nearby monsters.",
            )),
            CharacterClass::Valkyrie => {
                Some(("valhalla_charge", "Dash at a monster, strike and slow it."))
            }
            CharacterClass::Priest => {
                Some(("healing_prayer", "Heal a player or harm an undead monster."))
            }
            CharacterClass::Bard => Some((
                "battle_hymn",
                "Boost movement and attack speed for your party.",
            )),
            _ => None,
        };
        let inspect = !self.dialogue_only() && self.wears_stethoscope();
        if topic == "skills" {
            let mut lines = Vec::new();
            if let Some((id, summary)) = class_skill {
                lines.push(format!("{id}: {summary}"));
            }
            if inspect {
                lines.push(
                    "auscultation: Examine a nearby player or monster with a stethoscope.".into(),
                );
            }
            if lines.is_empty() {
                return Some("No class or equipment skills available.".into());
            }
            return Some(lines.join("\n"));
        }
        let id = topic.replace([' ', '-'], "_");
        if matches!(id.as_str(), "auscultation" | "inspect") {
            return Some(format!(
                r#"Equip a stethoscope in the neck slot. Inspect a living player or monster on the same floor within {}m with no wall between you. Shows level, HP, Guard and equipment. Cooldown {}ms.
{{"type": "inspect", "target": "<player name or monster id>"}}"#,
                onlinerpg_shared::ability::AUSCULTATION_RANGE,
                onlinerpg_shared::ability::AUSCULTATION_COOLDOWN_MS
            ));
        }
        let (skill, _) = class_skill?;
        if id != skill {
            return None;
        }
        Some(match skill {
            "double_slash" => {
                let cooldown = super::commands::animation_delay_ms("dagger_skill_cooldown")
                    .map(|ms| format!(" Cooldown {}s.", ms as f64 / 1000.0))
                    .unwrap_or_default();
                format!(
                    r#"Open with two dagger strikes as a Rogue:
{{"type": "attack", "target": "m21", "skill": "double_slash"}}
Equip a dagger in your main hand and dismount. Normal attack recovery must be over.{cooldown}
Moving, changing weapons or mounting can interrupt the strikes. Ordinary attacks follow."#
                )
            }
            "guardian_ward" => {
                let mana_cost = AbilityId::GuardianWard.mana_cost();
                let ward_bonus = onlinerpg_shared::ability::guardian_ward_guard_bonus(player.level);
                format!(
                    r#"As a Knight, cast with {{"type": "use_ability", "ability": "guardian_ward"}}.
Requires a one-handed sword or mace, an off-hand shield and {mana_cost} MP.
Grants Guard +{ward_bonus} (2, +1 per 20 caster levels) to you and living party members within {GUARDIAN_WARD_RADIUS}m on the same floor
for {}s; cooldown {}s. No target is needed. Recasting refreshes the duration; it does not stack."#,
                    GUARDIAN_WARD_DURATION_MS / 1000,
                    GUARDIAN_WARD_COOLDOWN_MS / 1000,
                )
            }
            "rage" => {
                let mana_cost = AbilityId::Rage.mana_cost();
                let bonus = onlinerpg_shared::ability::rage_damage_bonus(player.level);
                format!(
                    r#"As a Barbarian, cast with {{"type": "use_ability", "ability": "rage"}}.
Requires a melee weapon in your main hand and {mana_cost} MP.
For {}s your melee hits deal +{bonus} damage and your Guard drops by {RAGE_GUARD_PENALTY};
cooldown {}s. No target is needed. Unequipping your melee weapon ends it."#,
                    RAGE_DURATION_MS / 1000,
                    RAGE_COOLDOWN_MS / 1000,
                )
            }
            "primal_roar" => {
                let mana_cost = AbilityId::PrimalRoar.mana_cost();
                let shield = onlinerpg_shared::ability::primal_roar_temp_health(player.max_health);
                format!(
                    r#"As a Caveman, cast with {{"type": "use_ability", "ability": "primal_roar"}}.
Needs {mana_cost} MP and no weapon. You roar for {:.1}s without swinging. At the stomp, {:.1}s in,
living monsters within {PRIMAL_ROAR_RADIUS}m on your floor, not behind walls, are stunned for {:.1}s
and turn on you. You gain {shield} temporary HP for {}s at once; it takes damage before your HP
and does not stack. Cooldown {}s. No target is needed."#,
                    PRIMAL_ROAR_CAST_MS as f32 / 1000.0,
                    PRIMAL_ROAR_STOMP_MS as f32 / 1000.0,
                    PRIMAL_ROAR_STAGGER_MS as f32 / 1000.0,
                    PRIMAL_ROAR_DURATION_MS / 1000,
                    PRIMAL_ROAR_COOLDOWN_MS / 1000,
                )
            }
            "valhalla_charge" => {
                let mana_cost = AbilityId::ValhallaCharge.mana_cost();
                format!(
                    r#"As a Valkyrie, cast with {{"type": "use_ability", "ability": "valhalla_charge", "target": "<monster id>"}}.
Requires a one-handed sword or spear and {mana_cost} MP, and your basic attack must be ready.
The monster must be {VALHALLA_CHARGE_MIN_RANGE}-{VALHALLA_CHARGE_MAX_RANGE}m away on your floor with a clear,
walkable straight line. You dash into melee reach in {:.1}s and swing once on arrival; a hit slows
its movement to {}% for {}s ({}s for bosses). Cooldown {}s. Keep fighting with "attack" afterwards."#,
                    VALHALLA_CHARGE_DASH_MS as f32 / 1000.0,
                    (VALHALLA_CHARGE_SLOW_MULT * 100.0).round(),
                    VALHALLA_CHARGE_SLOW_MS / 1000,
                    VALHALLA_CHARGE_SHORT_SLOW_MS as f32 / 1000.0,
                    VALHALLA_CHARGE_COOLDOWN_MS / 1000,
                )
            }
            "healing_prayer" => {
                let mana_cost = AbilityId::HealingPrayer.mana_cost();
                let roll = self
                    .characters
                    .iter()
                    .find(|c| c.name == player.name)
                    .map_or_else(
                        || format!("{HEALING_PRAYER_DICE} + Level/3 + WIS modifier"),
                        |c| {
                            let bonus = onlinerpg_shared::ability::healing_prayer_bonus(
                                player.level,
                                c.attributes.wis,
                            );
                            format!("{HEALING_PRAYER_DICE}{bonus:+}")
                        },
                    );
                let undead = crate::monster_defs::undead_names().join(", ");
                format!(
                    r#"As a Priest, heal yourself with {{"type": "use_ability", "ability": "healing_prayer"}}.
Add "target": "<player name>" to heal another living player, or "target": "<monster id>" to harm
an undead monster. Needs {mana_cost} MP and works with any gear. The target must be within {HEALING_PRAYER_RANGE}m
on your floor with no wall between you. It restores {roll} HP (at least 1), never above max HP;
a target already at full HP refuses it without cost. It harms only undead monsters ({undead}),
for the same roll; any other monster refuses it. Cooldown {}s. Other players show only alive or
dead unless they are in your party or you wear a stethoscope."#,
                    HEALING_PRAYER_COOLDOWN_MS / 1000,
                )
            }
            "battle_hymn" => {
                let mana_cost = AbilityId::BattleHymn.mana_cost();
                let speed_percent = ((BATTLE_HYMN_SPEED_MULT - 1.0) * 100.0).round();
                format!(
                    r#"As a Bard, play it with {{"type": "use_ability", "ability": "battle_hymn"}}.
Needs an instrument in your bag or hands and {mana_cost} MP, spent when it finishes. You play the hymn's
own melody for {}s, taking over any tune you are playing. Moving, attacking or being hit before
the end cancels it at no cost, and you may start again at once. Then you and living party members
within {BATTLE_HYMN_RADIUS}m on your floor move and attack {speed_percent}% faster for {} minutes, wherever they go.
Playing again renews it; it does not stack. Best played between fights."#,
                    BATTLE_HYMN_CAST_MS / 1000,
                    BATTLE_HYMN_DURATION_MS / 60_000,
                )
            }
            _ => return None,
        })
    }
}
