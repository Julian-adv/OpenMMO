//! Live in-game entity records: the per-frame state the server broadcasts
//! for every player and monster. `Player` and `Monster` are the snapshot
//! types embedded in `ServerMessage::GameState`; `MonsterState` is the
//! enum the client renders as an animation pose.

use std::fmt;

use serde::{Deserialize, Serialize};

use crate::character::{CharacterClass, Gender};
use crate::mount::MountKind;
use crate::world::Position;

/// A player in the world: the character's database id, so a reconnect keeps
/// it. The newtype keeps player identities distinct from other entity ids.
///
/// `#[serde(transparent)]` puts a bare integer on the wire. Two invariants
/// follow from that, and this is the one place they are stated:
///
/// 1. Character ids are SQLite rowids starting at 1, so they stay far below
///    2^53 and survive the JS number boundary exactly. `0` is therefore free
///    to mean "no player".
/// 2. Never use this as a map key in a type that crosses `wasm_api::to_js`.
///    `serialize_maps_as_objects` rejects non-string keys outright and the
///    client swallows the resulting error, so the whole frame silently
///    disappears. `ServerMessage::GameState` carries a `Vec<Player>` for this
///    reason.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct PlayerId(u64);

impl PlayerId {
    pub fn get(self) -> u64 {
        self.0
    }

    pub fn of_character(character_id: i64) -> Self {
        Self(character_id as u64)
    }

    pub fn character_id(self) -> i64 {
        self.0 as i64
    }
}

impl From<u64> for PlayerId {
    fn from(n: u64) -> Self {
        Self(n)
    }
}

impl fmt::Display for PlayerId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Player {
    pub id: PlayerId,
    pub name: String,
    pub position: Position,
    pub rotation: f32,
    pub level: u32,
    /// Exact only for the player themself and stethoscope wearers. Everyone
    /// else gets 1 while alive (0 when dead) and `max_health` 0, so
    /// `health > 0` still reads as alive (doc/abilities/CLASS_SKILLS.md §5).
    pub health: u32,
    pub max_health: u32,
    pub class: CharacterClass,
    #[serde(default)]
    pub gender: Gender,
    #[serde(default)]
    pub is_official_npc: bool,
    #[serde(default)]
    pub floor_level: i8,
    // NEVER add `skip_serializing_if` here: rmp_serde::to_vec encodes
    // structs as positional arrays, so skipping a mid-struct field shifts
    // every later field into the wrong slot on the wire.
    #[serde(default)]
    pub object_type: Option<String>,
    /// What others see worn: weapons, cape as shown (family emblem applied)
    /// and armor.
    #[serde(default)]
    pub gear: crate::character::VisibleEquipment,
    /// Carrying the `wet` soaking (doc/DEBUFF.md). Only the flag travels, not
    /// the remaining time: it exists so nearby clients can draw wet
    /// footprints, and the owner's own countdown rides `DebuffUpdate`.
    #[serde(default)]
    pub wet: bool,
    /// Turned to stone (doc/DEBUFF.md `petrifies`): can't act, takes no
    /// damage, and monsters pass over them.
    #[serde(default)]
    pub petrified: bool,
    /// Active title id (doc/TITLES.md); the clients look the text up.
    #[serde(default)]
    pub title: Option<String>,
    /// Id half of the `(object_type, object_id)` interaction pair: the
    /// furniture placement the player occupies. Consumers include the inn
    /// maid's bedside match on respawn.
    #[serde(default)]
    pub object_id: Option<u32>,
    #[serde(default)]
    pub mount: Option<MountKind>,
    /// Companion pet out at the owner's side (doc/PETS.md).
    #[serde(default)]
    pub pet: Option<crate::pet::Pet>,
    #[serde(default)]
    pub radiance_on: bool,
    #[serde(default)]
    pub raging: bool,
    #[serde(default)]
    pub appearance: crate::character::CharacterAppearance,
    /// Family name shown after `name` (doc/FAMILY_SYSTEM.md).
    #[serde(default)]
    pub family: Option<String>,
    /// An official NPC's rank id, shown where a family name would be.
    #[serde(default)]
    pub rank: Option<String>,
    #[serde(skip)]
    pub last_combat_at: u64,
    /// Unix ms of the last healing potion drunk; raid bosses notice it.
    #[serde(skip)]
    pub drank_at: u64,
    /// Which program drives this player, from the `ClientInfo` handshake.
    /// Deliberately never serialized: it feeds the `/who` totals only, and
    /// broadcasting it would let clients label individual players.
    #[serde(skip)]
    pub client_kind: ClientKind,
    /// Unix ms until which the player is still loading the world and cannot be
    /// damaged; `WorldReady` zeroes it early. 0 = ready.
    #[serde(skip)]
    pub ready_at: u64,
    /// Admin `/god`: blows still land but take no health. Session only.
    #[serde(skip)]
    pub invulnerable: bool,
    /// Hidden by the invisibility cloak; the server withholds the player from
    /// other viewers and monsters. Set on putting the cloak on, cleared by
    /// attacking or taking it off.
    #[serde(skip)]
    pub invisible: bool,
    /// Gear's share of `max_health`: `max_health_per_level` × level.
    /// Level rolls and saves use the base; set it via `set_base_max_health`
    /// after any level or gear change.
    #[serde(skip)]
    pub max_health_bonus: u32,
    #[serde(skip)]
    pub max_health_per_level: u32,
    /// Primal Roar's shield, spent before `health`. Owner-only via
    /// `TempHealthUpdate`.
    #[serde(skip)]
    pub temp_health: u32,
}

/// Backstop for a client that never sends `WorldReady`.
pub const WORLD_LOADING_GRACE_MS: u64 = 30_000;

impl Player {
    pub fn is_ready(&self, now_ms: u64) -> bool {
        now_ms >= self.ready_at
    }

    /// Take `amount` off the temporary shield first, then health. True when
    /// the shield took some of it.
    pub fn absorb_damage(&mut self, amount: u32) -> bool {
        let absorbed = amount.min(self.temp_health);
        self.temp_health -= absorbed;
        self.health = self.health.saturating_sub(amount - absorbed);
        absorbed > 0
    }

    pub fn base_max_health(&self) -> u32 {
        self.max_health.saturating_sub(self.max_health_bonus)
    }

    /// Re-derive after a level or gear change that kept the base.
    pub fn refresh_max_health(&mut self) {
        self.set_base_max_health(self.base_max_health());
    }

    pub fn set_base_max_health(&mut self, base: u32) {
        self.max_health_bonus = self.max_health_per_level.saturating_mul(self.level);
        self.max_health = base.saturating_add(self.max_health_bonus);
    }

    pub fn is_damageable(&self, now_ms: u64) -> bool {
        self.health > 0 && self.is_ready(now_ms) && !self.petrified
    }

    pub fn is_mounted(&self) -> bool {
        self.mount.is_some()
    }
}

/// Self-reported client kind for metrics, never permissions.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ClientKind {
    /// Never sent a handshake (only reachable for players created in tests).
    #[default]
    Unknown,
    /// Browser client.
    Web,
    /// agent-client.
    Cli,
    /// openmmo-mcp.
    Mcp,
    Other,
}

impl ClientKind {
    /// Map the handshake string onto the known set, so a hostile client
    /// cannot invent labels.
    pub fn from_reported(reported: &str) -> Self {
        match reported {
            "web" => ClientKind::Web,
            "cli" => ClientKind::Cli,
            "mcp" => ClientKind::Mcp,
            _ => ClientKind::Other,
        }
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            ClientKind::Unknown => "unknown",
            ClientKind::Web => "web",
            ClientKind::Cli => "cli",
            ClientKind::Mcp => "mcp",
            ClientKind::Other => "other",
        }
    }

    /// Dashboard bucket: `Other` and `Unknown` count together.
    pub fn metrics_bucket(&self) -> &'static str {
        match self {
            ClientKind::Other | ClientKind::Unknown => "other",
            kind => kind.as_str(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum MonsterState {
    #[serde(rename = "idle")]
    Idle,
    #[serde(rename = "walk")]
    Walk,
    #[serde(rename = "run")]
    Run,
    #[serde(rename = "attack")]
    Attack,
    #[serde(rename = "hit")]
    Hit,
    #[serde(rename = "dead")]
    Dead,
}

impl MonsterState {
    /// States in which a monster stands still — the ones that occupy a
    /// separation cell (doc/MONSTER_SEPARATION.md).
    pub fn is_stationary(self) -> bool {
        matches!(self, Self::Idle | Self::Attack | Self::Hit)
    }
}

impl fmt::Display for MonsterState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Idle => write!(f, "idle"),
            Self::Walk => write!(f, "walk"),
            Self::Run => write!(f, "run"),
            Self::Attack => write!(f, "attack"),
            Self::Hit => write!(f, "hit"),
            Self::Dead => write!(f, "dead"),
        }
    }
}

/// Who owns a monster's removal, decided at spawn time. New spawn kinds
/// (events, bosses, quests) add variants here.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MonsterLifecycle {
    /// Ambient spawn: visibility events and a periodic sweep despawn it
    /// once no player is near.
    #[default]
    Ambient,
    Wildlife {
        cell: (i32, i32),
    },
    /// A dungeon floor slot owns its removal (floor exit, slot respawn).
    DungeonSlot,
    /// An altar-summoned field boss; the raid removes it when it ends.
    FieldRaid,
    /// A war-horn wave raider; the estate defense removes it when it ends.
    EstateDefense,
}

/// What an estate-defense raider marches on and whom it picks fights with.
#[derive(Debug, Clone, PartialEq)]
pub struct Siege {
    pub estate_id: i64,
    pub banner: Position,
    pub place_bonus: i32,
    pub targets: std::sync::Arc<std::collections::HashSet<PlayerId>>,
    /// The defense is over: it stands still until it vanishes.
    pub withdrawn: bool,
}

impl MonsterLifecycle {
    /// Whether abandonment despawns this monster when nobody is inside its
    /// AOI, or leaves it for its own lifecycle to remove.
    pub fn despawns_when_unattended(self) -> bool {
        matches!(self, Self::Ambient | Self::Wildlife { .. })
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Monster {
    pub id: String,
    pub monster_type: String,
    pub position: Position,
    pub rotation: f32,
    pub state: MonsterState,
    pub health: u32,
    pub max_health: u32,
    /// 0 = overworld, 1..3 housing floors, negative = dungeon depth.
    #[serde(default)]
    pub floor_level: i8,
    /// Depth-scaled combat level for dungeon monsters; `None` uses the
    /// monster definition's level.
    // `skip_serializing_if` here dropped the field from rmp_serde's
    // positional array for every overworld monster, shifting `aggressive`
    // into this slot on the wire — the client then read the bool where it
    // expected this u8 and rejected the whole message.
    #[serde(default)]
    pub level_override: Option<u8>,
    /// Proactive (선공형) monster: attacks players on sight rather than only
    /// retaliating when hit. Selects the server behavior tree.
    #[serde(default)]
    pub aggressive: bool,
    /// Stands as stone until a player comes close or strikes it.
    #[serde(default)]
    pub dormant: bool,
    /// Model scale on top of its type's.
    #[serde(default)]
    pub scale: Option<f32>,
    /// Server-only; never on the wire.
    #[serde(skip)]
    pub lifecycle: MonsterLifecycle,
    #[serde(skip)]
    pub last_attack_at: u64,
    #[serde(skip)]
    pub siege: Option<Siege>,
}

impl Monster {
    pub fn is_dead(&self) -> bool {
        self.health == 0 || self.state == MonsterState::Dead
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gear_max_health_rederives_from_the_base() {
        let mut player = Player {
            id: 1.into(),
            name: "wearer".into(),
            position: Position {
                x: 0.0,
                y: 0.0,
                z: 0.0,
            },
            rotation: 0.0,
            level: 13,
            health: 94,
            max_health: 94,
            class: CharacterClass::Knight,
            gender: Gender::default(),
            appearance: Default::default(),
            is_official_npc: false,
            radiance_on: false,
            raging: false,
            floor_level: 0,
            object_type: None,
            gear: Default::default(),
            object_id: None,
            last_combat_at: 0,
            drank_at: 0,
            client_kind: ClientKind::default(),
            mount: None,
            pet: None,
            ready_at: 0,
            invulnerable: false,
            invisible: false,
            max_health_bonus: 0,
            max_health_per_level: 1,
            temp_health: 0,
            wet: false,
            petrified: false,
            title: None,
            family: None,
            rank: None,
        };
        player.set_base_max_health(94);
        assert_eq!((player.max_health, player.base_max_health()), (107, 94));
        player.level = 14;
        player.set_base_max_health(player.base_max_health() + 8);
        assert_eq!((player.max_health, player.base_max_health()), (116, 102));
        player.max_health_per_level = 0;
        player.refresh_max_health();
        assert_eq!(player.max_health, 102);
    }

    /// `PlayerId` must reach the client as a bare integer, not as a nested
    /// one-element array (what a newtype encodes to without
    /// `#[serde(transparent)]`) and not as a string. The client decodes this
    /// through wasm and reports neither mistake as an error — a wrong shape
    /// just makes players silently fail to match.
    #[test]
    fn player_id_is_a_bare_integer_on_the_wire() {
        let player = Player {
            id: 42.into(),
            name: "jake".into(),
            position: Position {
                x: 0.0,
                y: 0.0,
                z: 0.0,
            },
            rotation: 0.0,
            level: 1,
            health: 5,
            max_health: 5,
            class: CharacterClass::Knight,
            gender: Gender::default(),
            appearance: Default::default(),
            is_official_npc: false,
            radiance_on: false,
            raging: false,
            floor_level: 0,
            object_type: None,
            gear: Default::default(),
            object_id: None,
            last_combat_at: 0,
            drank_at: 0,
            client_kind: ClientKind::default(),
            mount: None,
            pet: None,
            ready_at: 0,
            invulnerable: false,
            invisible: false,
            max_health_bonus: 0,
            max_health_per_level: 0,
            temp_health: 0,
            wet: false,
            petrified: false,
            title: None,
            family: None,
            rank: None,
        };
        // rmp_serde writes the struct as a positional array, so `id` is the
        // first element — and 42 fits msgpack's single-byte positive fixint.
        // The array header is one byte up to 15 fields and three beyond it.
        let bytes = rmp_serde::to_vec(&player).unwrap();
        let id_at = if bytes[0] & 0xf0 == 0x90 { 1 } else { 3 };
        assert_eq!(bytes[id_at], 42, "id must encode as a bare msgpack integer");

        // Standalone too, so bare id fields are covered.
        let id_bytes = rmp_serde::to_vec(&PlayerId::from(7)).unwrap();
        assert_eq!(id_bytes, vec![7]);
        assert_eq!(rmp_serde::from_slice::<u64>(&id_bytes).unwrap(), 7);
    }

    /// rmp_serde encodes structs positionally, so a `skip_serializing_if`
    /// that fires shifts later fields into the wrong slots.
    #[test]
    fn player_roundtrips_with_none_object_type() {
        let player = Player {
            id: 1.into(),
            name: "jake".into(),
            position: Position {
                x: 0.0,
                y: 0.0,
                z: 0.0,
            },
            rotation: 0.0,
            level: 3,
            health: 17,
            max_health: 17,
            class: CharacterClass::Knight,
            gender: Gender::default(),
            appearance: crate::CharacterAppearance {
                face: crate::FaceStyle::Rugged,
                hair: crate::HairStyle::WavyBone,
                hair_color: "#aabbcc".to_string().try_into().unwrap(),
                eye_color: "#1188ff".to_string().try_into().unwrap(),
                hair_color_original: false,
                eye_color_original: false,
            },
            is_official_npc: false,
            radiance_on: true,
            raging: false,
            floor_level: 0,
            object_type: None,
            gear: Default::default(),
            object_id: Some(52),
            last_combat_at: 0,
            drank_at: 0,
            client_kind: ClientKind::default(),
            mount: None,
            pet: None,
            ready_at: 0,
            invulnerable: false,
            invisible: false,
            max_health_bonus: 0,
            max_health_per_level: 0,
            temp_health: 0,
            wet: false,
            petrified: false,
            title: None,
            family: None,
            rank: None,
        };
        let bytes = rmp_serde::to_vec(&player).unwrap();
        let decoded: Player = rmp_serde::from_slice(&bytes).unwrap();
        assert_eq!(decoded.object_type, None);
        assert!(decoded.radiance_on);
        assert_eq!(decoded.appearance, player.appearance);
        // The occupied bed must survive the wire: a `#[serde(skip)]` here
        // once silently broke the maid's bedside visits.
        assert_eq!(decoded.object_id, Some(52));
    }
}
