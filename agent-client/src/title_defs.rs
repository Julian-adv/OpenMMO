//! Title names from data/titles.json (doc/TITLES.md), for the prompt.

use serde::Deserialize;
use std::collections::HashMap;
use std::sync::LazyLock;

#[derive(Debug, Deserialize)]
struct TitleDef {
    name: String,
    #[serde(rename = "dungeonId", default)]
    dungeon_id: Option<String>,
    #[serde(default)]
    kills: Option<u32>,
    #[serde(rename = "strBonus", default)]
    str_bonus: u8,
}

static DEFS: LazyLock<HashMap<String, TitleDef>> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../../data/titles.json")).unwrap_or_default()
});

/// Display name, falling back to the id for one this build doesn't know.
pub fn title_name(id: &str) -> &str {
    DEFS.get(id).map_or(id, |d| d.name.as_str())
}

/// STR lent while the title is shown.
pub fn title_str_bonus(id: &str) -> u8 {
    DEFS.get(id).map_or(0, |d| d.str_bonus)
}

/// Kills in a dungeon that earn its title, if it has one.
pub fn dungeon_kill_goal(dungeon_id: &str) -> Option<u32> {
    DEFS.values()
        .find(|d| d.dungeon_id.as_deref() == Some(dungeon_id))
        .and_then(|d| d.kills)
}
