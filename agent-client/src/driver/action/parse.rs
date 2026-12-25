use serde::Deserialize;

use super::specs::spec_for_tag;
use super::AgentAction;

pub(crate) fn wants_reroll(reply: &str) -> bool {
    if let Ok(turn) = parse_turn_tolerant(reply) {
        if turn
            .actions
            .iter()
            .any(|a| matches!(a, AgentAction::Reroll))
        {
            return true;
        }
        if !turn.actions.is_empty() || turn.errors.is_empty() {
            return false;
        }
    }
    let reply = reply.to_lowercase();
    match (reply.rfind("reroll"), reply.rfind("accept")) {
        (Some(reroll), Some(accept)) => reroll > accept,
        (Some(_), None) => true,
        (None, _) => false,
    }
}

pub(in crate::driver) struct ParsedTurn {
    pub actions: Vec<AgentAction>,
    pub memory_update: Option<String>,
    favor: Option<serde_json::Value>,
    pub errors: Vec<String>,
}

impl ParsedTurn {
    pub(in crate::driver) fn favor_deltas(&self) -> Vec<(String, i32)> {
        let Some(map) = self.favor.as_ref().and_then(|v| v.as_object()) else {
            return Vec::new();
        };
        map.iter()
            .filter_map(|(name, v)| {
                let n = v
                    .as_i64()
                    .or_else(|| v.as_f64().map(|f| f.round() as i64))
                    .or_else(|| {
                        v.as_str()
                            .and_then(|s| s.trim().trim_start_matches('+').parse().ok())
                    })?;
                let n = n.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32;
                Some((name.clone(), n))
            })
            .collect()
    }
}

#[derive(Deserialize)]
struct InfoArguments {
    topic: Option<String>,
}

fn is_info_call(value: &serde_json::Value) -> bool {
    value.get("type").is_none() && value.get("name").and_then(|n| n.as_str()) == Some("info")
}

fn parse_action(value: &serde_json::Value) -> serde_json::Result<AgentAction> {
    if is_info_call(value) {
        let topic = match value.get("arguments") {
            Some(args) => InfoArguments::deserialize(args)?.topic,
            None => None,
        };
        return Ok(AgentAction::Info { topic });
    }
    AgentAction::deserialize(value)
}

/// Parses each action independently so one malformed action does not discard the turn.
pub(in crate::driver) fn parse_turn_tolerant(text: &str) -> anyhow::Result<ParsedTurn> {
    let json_str = extract_json(text);
    let mut value: serde_json::Value =
        serde_json::from_str(json_str).map_err(|e| anyhow::anyhow!("{e}"))?;
    normalize_targets(&mut value);

    let memory_update = value.get_mut("memory_update").and_then(|v| match v.take() {
        serde_json::Value::String(text) => Some(text),
        _ => None,
    });
    let favor = value
        .get_mut("favor")
        .map(serde_json::Value::take)
        .filter(|v| !v.is_null());
    let raw_actions = match value.get("actions") {
        None if is_info_call(&value) => Some(std::slice::from_ref(&value)),
        Some(serde_json::Value::Array(items)) => Some(items.as_slice()),
        _ => None,
    };

    let mut actions = Vec::new();
    let mut errors = Vec::new();
    match raw_actions {
        Some(arr) => {
            actions.reserve(arr.len());
            for elem in arr {
                match parse_action(elem) {
                    Ok(action) => actions.push(action),
                    Err(e) => {
                        let kind = elem
                            .get("type")
                            .or_else(|| elem.get("name"))
                            .and_then(|t| t.as_str())
                            .unwrap_or("(no type)");
                        errors.push(format!("action \"{kind}\": {e} — that action was skipped"));
                    }
                }
            }
        }
        None if value.get("actions").is_some() => errors
            .push("\"actions\" must be a JSON array of action objects — nothing ran".to_string()),
        None => errors.push(
            "your reply has no \"actions\" array — nothing ran. Send \
             [{\"type\": \"wait\"}] to deliberately do nothing"
                .to_string(),
        ),
    }
    Ok(ParsedTurn {
        actions,
        memory_update,
        favor,
        errors,
    })
}

fn normalize_targets(value: &mut serde_json::Value) {
    let Some(actions) = value.get_mut("actions").and_then(|a| a.as_array_mut()) else {
        return;
    };
    for action in actions {
        let Some(tag) = action.get("type").and_then(|t| t.as_str()) else {
            continue;
        };
        let Some(spec) = spec_for_tag(tag) else {
            continue;
        };
        match spec.names[0] {
            "move" => normalize_move_target(action),
            "open_bundle" | "take_from_bundle" => {
                coerce_id_fields(action, &["target", "bundle_id", "id", "version"])
            }
            "pickup" => coerce_id_fields(
                action,
                &["target", "item", "id", "instance_id", "item_id", "name"],
            ),
            "sit" => coerce_id_fields(action, &["chair_id", "chair", "id", "target"]),
            "break_prop" => coerce_id_fields(action, &["target", "id", "prop", "prop_id"]),
            "open_board" => coerce_id_fields(action, &["board_id", "family_board_id", "post_id"]),
            "open_family_chest" | "open_storage_chest" => {
                let withdraw = tag.contains("withdraw");
                coerce_id_fields(action, &["chest_id", "id", "target"]);
                if withdraw {
                    coerce_id_fields(
                        action,
                        &["item", "item_def_id", "item_id", "instance_id", "name"],
                    );
                }
            }
            "open_mailbox" => coerce_id_fields(action, &["letter_id", "id"]),
            "tip_hat" => coerce_id_fields(
                action,
                &[
                    "target", "id", "hat_id", "hat", "amount", "gold", "copper", "coins",
                ],
            ),
            "land_account" => coerce_id_fields(action, &["amount", "copper", "gold"]),
            "sell" | "buy" | "buyback" => {
                let Some(obj) = action.as_object_mut() else {
                    continue;
                };
                let has_item = ["item", "item_def_id", "item_id", "name"]
                    .iter()
                    .any(|k| obj.contains_key(*k));
                if !has_item {
                    if let Some(v) = obj.remove("target") {
                        obj.insert("item".to_string(), v);
                    }
                }
            }
            _ => {}
        }
    }
}

fn normalize_move_target(action: &mut serde_json::Value) {
    let coords: Option<(f64, Option<f64>, f64)> = match action.get("target") {
        Some(serde_json::Value::Array(arr)) => {
            let nums: Vec<f64> = arr.iter().filter_map(|n| n.as_f64()).collect();
            match nums.len() {
                2 => Some((nums[0], None, nums[1])),
                3 => Some((nums[0], Some(nums[1]), nums[2])),
                _ => None,
            }
        }
        Some(serde_json::Value::Object(obj)) => {
            match (
                obj.get("x").and_then(|n| n.as_f64()),
                obj.get("z").and_then(|n| n.as_f64()),
            ) {
                (Some(x), Some(z)) => Some((x, obj.get("y").and_then(|n| n.as_f64()), z)),
                _ => None,
            }
        }
        _ => None,
    };
    if let Some((x, y, z)) = coords {
        let obj = action.as_object_mut().unwrap();
        obj.remove("target");
        obj.entry("x").or_insert_with(|| x.into());
        if let Some(y) = y {
            obj.entry("y").or_insert_with(|| y.into());
        }
        obj.entry("z").or_insert_with(|| z.into());
        return;
    }
    if let Some(n) = action.get("target").and_then(as_integer) {
        action.as_object_mut().unwrap()["target"] = n.to_string().into();
    }
}

fn coerce_id_fields(action: &mut serde_json::Value, fields: &[&str]) {
    let Some(obj) = action.as_object_mut() else {
        return;
    };
    for field in fields {
        let Some(v) = obj.get_mut(*field) else {
            continue;
        };
        if v.is_u64() {
            continue;
        }
        let n = as_integer(v).or_else(|| v.as_str().and_then(|s| s.trim().parse().ok()));
        if let Some(n) = n {
            *v = n.into();
        }
    }
}

fn as_integer(value: &serde_json::Value) -> Option<u64> {
    if let Some(n) = value.as_u64() {
        return Some(n);
    }
    let f = value.as_f64()?;
    (f.fract() == 0.0 && f >= 0.0 && f <= u64::MAX as f64).then_some(f as u64)
}

fn extract_json(text: &str) -> &str {
    let trimmed = text.trim();

    for marker in ["```json", "```"] {
        if let Some(start) = trimmed.find(marker) {
            let after_marker = &trimmed[start + marker.len()..];
            if let Some(end) = after_marker.find("```") {
                return after_marker[..end].trim();
            }
        }
    }

    if let Some(start) = trimmed.find('{') {
        if let Some(end) = trimmed.rfind('}') {
            return &trimmed[start..=end];
        }
    }

    trimmed
}

pub struct ParsedMoveThenAttack {
    pub auto_potion: Option<crate::driver::skill_dodge::AutoPotion>,
}

pub fn parse_move_then_attack(value: &serde_json::Value) -> Option<ParsedMoveThenAttack> {
    if value.get("type").and_then(serde_json::Value::as_str) != Some("move")
        || !value
            .get("then_attack_nearest")
            .and_then(serde_json::Value::as_bool)
            .unwrap_or(false)
    {
        return None;
    }
    let hp_percent = [
        "potion_hp_percent",
        "heal_hp_percent",
        "auto_potion_hp_percent",
    ]
    .into_iter()
    .find_map(|k| value.get(k)?.as_u64())
    .map(|n| n.min(u64::from(u32::MAX)) as u32);
    let item = ["potion", "potion_item"]
        .into_iter()
        .find_map(|k| value.get(k)?.as_str());
    Some(ParsedMoveThenAttack {
        auto_potion: crate::driver::skill_dodge::AutoPotion::new(hp_percent, item),
    })
}

pub struct ParsedAttackAction {
    pub target: String,
    pub reactions: crate::driver::skill_dodge::SkillReactions,
    pub retreat_hp_percent: Option<u32>,
    pub auto_potion: Option<crate::driver::skill_dodge::AutoPotion>,
    pub hits: Option<std::num::NonZeroU32>,
}

pub fn parse_attack_action(
    value: &serde_json::Value,
) -> Result<Option<ParsedAttackAction>, String> {
    if value.get("type").and_then(serde_json::Value::as_str) != Some("attack") {
        return Ok(None);
    }
    match AgentAction::deserialize(value) {
        Ok(AgentAction::Attack {
            monster_id,
            on_skill,
            retreat_hp_percent,
            potion_hp_percent,
            potion,
            hits,
            ..
        }) => Ok(Some(ParsedAttackAction {
            target: monster_id,
            reactions: crate::driver::skill_dodge::parse_skill_reactions(&on_skill)?,
            retreat_hp_percent,
            auto_potion: crate::driver::skill_dodge::AutoPotion::new(
                potion_hp_percent,
                potion.as_deref(),
            ),
            hits,
        })),
        Ok(_) => Ok(None),
        Err(err) => Err(format!("invalid attack action: {err}")),
    }
}
