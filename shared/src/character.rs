//! Character traits and saved-character records.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub enum Gender {
    #[default]
    #[serde(rename = "male")]
    Male,
    #[serde(rename = "female")]
    Female,
}

impl Gender {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Male => "male",
            Self::Female => "female",
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FaceStyle {
    #[default]
    Default,
    Rugged,
    Ranger,
    Custom,
    Elegant,
    Mature,
    Brigid,
}

impl FaceStyle {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Default => "default",
            Self::Rugged => "rugged",
            Self::Ranger => "ranger",
            Self::Custom => "custom",
            Self::Elegant => "elegant",
            Self::Mature => "mature",
            Self::Brigid => "brigid",
        }
    }

    fn is_female(self) -> bool {
        matches!(self, Self::Custom | Self::Elegant | Self::Mature)
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HairStyle {
    #[default]
    Crop,
    WavyBone,
    None,
    Ranger,
    Bob,
    Long,
    Ponytail,
    LongBangs,
    LongWavy,
    Twintail,
}

impl HairStyle {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Crop => "crop",
            Self::WavyBone => "wavy_bone",
            Self::None => "none",
            Self::Ranger => "ranger",
            Self::Bob => "bob",
            Self::Long => "long",
            Self::Ponytail => "ponytail",
            Self::LongBangs => "long_bangs",
            Self::LongWavy => "long_wavy",
            Self::Twintail => "twintail",
        }
    }

    fn is_female(self) -> bool {
        matches!(
            self,
            Self::Bob
                | Self::Long
                | Self::Ponytail
                | Self::LongBangs
                | Self::LongWavy
                | Self::Twintail
        )
    }

    fn female_default(class: &CharacterClass) -> Self {
        match class {
            CharacterClass::Ranger => Self::Ponytail,
            CharacterClass::Valkyrie => Self::Long,
            _ => Self::Bob,
        }
    }

    pub fn original_color(self) -> AppearanceColor {
        if self.is_female() {
            self.texture_color()
        } else {
            default_hair_color()
        }
    }

    /// Mean albedo of the female hair texture, so legacy rows keep their original look.
    fn texture_color(self) -> AppearanceColor {
        AppearanceColor(match self {
            Self::Long => 0xcbac91,
            Self::Ponytail => 0x432e26,
            Self::LongBangs => 0xdbb99d,
            Self::LongWavy => 0xb9aca3,
            Self::Twintail => 0x643625,
            _ => 0xceb294,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct AppearanceColor(u32);

impl AppearanceColor {
    pub const fn from_rgb(rgb: u32) -> Self {
        Self(rgb & 0xff_ffff)
    }
}

impl std::str::FromStr for AppearanceColor {
    type Err = &'static str;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        value
            .strip_prefix('#')
            .filter(|hex| hex.len() == 6 && hex.bytes().all(|b| b.is_ascii_hexdigit()))
            .and_then(|hex| u32::from_str_radix(hex, 16).ok())
            .map(Self)
            .ok_or("Appearance color must be #rrggbb")
    }
}

impl std::fmt::Display for AppearanceColor {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "#{:06x}", self.0)
    }
}

impl TryFrom<String> for AppearanceColor {
    type Error = &'static str;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        value.parse()
    }
}

impl From<AppearanceColor> for String {
    fn from(value: AppearanceColor) -> Self {
        value.to_string()
    }
}

const fn default_hair_color() -> AppearanceColor {
    AppearanceColor(0x604332)
}

const fn default_eye_color() -> AppearanceColor {
    AppearanceColor(0x786545)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct CharacterAppearance {
    #[serde(default)]
    pub face: FaceStyle,
    #[serde(default)]
    pub hair: HairStyle,
    #[serde(default = "default_hair_color")]
    pub hair_color: AppearanceColor,
    #[serde(default = "default_eye_color")]
    pub eye_color: AppearanceColor,
    #[serde(default)]
    pub hair_color_original: bool,
    #[serde(default)]
    pub eye_color_original: bool,
}

impl Default for CharacterAppearance {
    fn default() -> Self {
        Self {
            face: FaceStyle::default(),
            hair: HairStyle::default(),
            hair_color: default_hair_color(),
            eye_color: default_eye_color(),
            hair_color_original: false,
            eye_color_original: false,
        }
    }
}

impl CharacterAppearance {
    pub const fn default_eye_color() -> AppearanceColor {
        default_eye_color()
    }

    /// Whether this class and gender has a body that takes face and hair choices.
    pub fn is_styled(class: &CharacterClass, gender: Gender) -> bool {
        matches!(
            class,
            CharacterClass::Knight
                | CharacterClass::Barbarian
                | CharacterClass::Rogue
                | CharacterClass::Caveman
                | CharacterClass::Ranger
                | CharacterClass::Priest
                | CharacterClass::Bard
                | CharacterClass::Guard
        ) || (gender == Gender::Female && *class == CharacterClass::Valkyrie)
    }

    pub fn for_character(mut self, class: &CharacterClass, gender: Gender) -> Self {
        if self.face == FaceStyle::Brigid {
            self.face = FaceStyle::Default;
        }
        if gender == Gender::Male && Self::is_styled(class, gender) {
            let hair = if self.hair.is_female() {
                HairStyle::Crop
            } else {
                self.hair
            };
            let face = if self.face.is_female() {
                FaceStyle::Default
            } else {
                self.face
            };
            Self { face, hair, ..self }
        } else if gender == Gender::Female && Self::is_styled(class, gender) {
            let (hair, hair_color) = if self.hair.is_female() {
                (self.hair, self.hair_color)
            } else {
                let hair = HairStyle::female_default(class);
                (hair, hair.texture_color())
            };
            Self {
                face: if self.face.is_female() {
                    self.face
                } else {
                    FaceStyle::Default
                },
                hair,
                hair_color,
                ..self
            }
        } else {
            Self::default()
        }
    }
}

#[cfg(test)]
mod appearance_tests {
    use super::*;

    #[test]
    fn legacy_appearance_keeps_style_and_defaults_colors() {
        let appearance: CharacterAppearance =
            serde_json::from_str(r#"{"face":"rugged","hair":"none"}"#).unwrap();
        assert_eq!(appearance.face, FaceStyle::Rugged);
        assert_eq!(appearance.hair, HairStyle::None);
        assert_eq!(String::from(appearance.hair_color), "#604332");
        assert_eq!(String::from(appearance.eye_color), "#786545");
        assert!(!appearance.hair_color_original);
        assert!(!appearance.eye_color_original);
    }

    #[test]
    fn colors_normalize_and_roundtrip_over_the_protocol() {
        let appearance: CharacterAppearance = serde_json::from_str(
            r##"{"face":"rugged","hair":"wavy_bone","hair_color":"#AaBBcc","eye_color":"#1199FF"}"##,
        )
        .unwrap();
        assert_eq!(String::from(appearance.hair_color), "#aabbcc");
        assert_eq!(String::from(appearance.eye_color), "#1199ff");
        let bytes = rmp_serde::to_vec(&appearance).unwrap();
        assert_eq!(
            rmp_serde::from_slice::<CharacterAppearance>(&bytes).unwrap(),
            appearance
        );
        assert_eq!(
            appearance.for_character(&CharacterClass::Knight, Gender::Male),
            appearance
        );
        assert_eq!(
            appearance.for_character(&CharacterClass::Knight, Gender::Female),
            CharacterAppearance {
                face: FaceStyle::Default,
                hair: HairStyle::Bob,
                hair_color: AppearanceColor(0xceb294),
                ..appearance
            }
        );
        assert_eq!(
            appearance.for_character(&CharacterClass::Bard, Gender::Male),
            appearance
        );
        assert_eq!(
            appearance.for_character(&CharacterClass::Bard, Gender::Female),
            CharacterAppearance {
                face: FaceStyle::Default,
                hair: HairStyle::Bob,
                hair_color: AppearanceColor(0xceb294),
                ..appearance
            }
        );
    }

    #[test]
    fn rejects_invalid_color_strings() {
        for invalid in ["red", "#fff", "#12345678", "#zzzzzz", "1234567", "#１２３"] {
            assert!(AppearanceColor::try_from(invalid.to_owned()).is_err());
        }
    }

    #[test]
    fn original_hair_color_roundtrips_and_survives_style_fitting() {
        let appearance: CharacterAppearance = serde_json::from_str(
            r##"{"face":"custom","hair":"bob","hair_color":"#604332","hair_color_original":true,"eye_color_original":true}"##,
        )
        .unwrap();
        assert!(appearance.hair_color_original);
        assert!(appearance.eye_color_original);
        let bytes = rmp_serde::to_vec(&appearance).unwrap();
        assert_eq!(
            rmp_serde::from_slice::<CharacterAppearance>(&bytes).unwrap(),
            appearance
        );
        assert_eq!(
            serde_json::from_str::<CharacterAppearance>(
                &serde_json::to_string(&appearance).unwrap()
            )
            .unwrap(),
            appearance
        );
        for class in [
            CharacterClass::Knight,
            CharacterClass::Ranger,
            CharacterClass::Valkyrie,
        ] {
            assert!(
                appearance
                    .for_character(&class, Gender::Female)
                    .hair_color_original
            );
        }
        assert!(
            CharacterAppearance {
                hair: HairStyle::Crop,
                ..appearance
            }
            .for_character(&CharacterClass::Valkyrie, Gender::Female)
            .hair_color_original
        );
    }

    #[test]
    fn female_hair_is_kept_per_gender() {
        let chosen = CharacterAppearance {
            hair: HairStyle::Ponytail,
            ..Default::default()
        };
        assert_eq!(
            chosen
                .for_character(&CharacterClass::Knight, Gender::Female)
                .hair,
            HairStyle::Ponytail
        );
        assert_eq!(
            chosen
                .for_character(&CharacterClass::Knight, Gender::Male)
                .hair,
            HairStyle::Crop
        );
        let legacy = CharacterAppearance::default();
        for (class, hair) in [
            (CharacterClass::Knight, HairStyle::Bob),
            (CharacterClass::Ranger, HairStyle::Ponytail),
            (CharacterClass::Valkyrie, HairStyle::Long),
        ] {
            assert_eq!(legacy.for_character(&class, Gender::Female).hair, hair);
        }
        let hair: CharacterAppearance = serde_json::from_str(r#"{"hair":"long"}"#).unwrap();
        assert_eq!(hair.hair, HairStyle::Long);
    }

    #[test]
    fn ranger_styles_roundtrip() {
        let appearance: CharacterAppearance =
            serde_json::from_str(r#"{"face":"ranger","hair":"ranger"}"#).unwrap();
        assert_eq!(appearance.face, FaceStyle::Ranger);
        assert_eq!(appearance.hair, HairStyle::Ranger);
        let bytes = rmp_serde::to_vec(&appearance).unwrap();
        assert_eq!(
            rmp_serde::from_slice::<CharacterAppearance>(&bytes).unwrap(),
            appearance
        );
    }

    #[test]
    fn custom_face_survives_protocol_and_female_class_changes() {
        let appearance: CharacterAppearance = serde_json::from_str(
            r##"{"face":"custom","hair":"ponytail","hair_color":"#432e26","eye_color":"#527baa"}"##,
        )
        .unwrap();
        assert_eq!(appearance.face, FaceStyle::Custom);
        let bytes = rmp_serde::to_vec(&appearance).unwrap();
        assert_eq!(
            rmp_serde::from_slice::<CharacterAppearance>(&bytes).unwrap(),
            appearance
        );
        for class in [
            CharacterClass::Knight,
            CharacterClass::Barbarian,
            CharacterClass::Rogue,
            CharacterClass::Caveman,
            CharacterClass::Valkyrie,
            CharacterClass::Ranger,
            CharacterClass::Priest,
            CharacterClass::Bard,
        ] {
            assert_eq!(appearance.for_character(&class, Gender::Female), appearance);
            assert_eq!(
                appearance.for_character(&class, Gender::Male).face,
                FaceStyle::Default
            );
        }
        let legacy_hair = CharacterAppearance {
            hair: HairStyle::Crop,
            ..appearance
        };
        let fitted = legacy_hair.for_character(&CharacterClass::Valkyrie, Gender::Female);
        assert_eq!(fitted.face, FaceStyle::Custom);
        assert_eq!(fitted.hair, HairStyle::Long);
        assert_eq!(fitted.eye_color, appearance.eye_color);
        assert_eq!(
            appearance.for_character(&CharacterClass::Merchant, Gender::Female),
            CharacterAppearance::default()
        );
    }

    #[test]
    fn brigid_face_is_reserved_for_the_innkeeper() {
        let appearance: CharacterAppearance =
            serde_json::from_str(r#"{"face":"brigid","hair":"bob"}"#).unwrap();
        let bytes = rmp_serde::to_vec(&appearance).unwrap();
        assert_eq!(
            rmp_serde::from_slice::<CharacterAppearance>(&bytes)
                .unwrap()
                .face,
            FaceStyle::Brigid
        );
        for gender in [Gender::Female, Gender::Male] {
            assert_eq!(
                appearance
                    .for_character(&CharacterClass::Knight, gender)
                    .face,
                FaceStyle::Default
            );
        }
    }

    #[test]
    fn female_only_faces_are_kept_for_females_only() {
        for (face, hair, expected) in [
            ("elegant", "bob", FaceStyle::Elegant),
            ("mature", "long", FaceStyle::Mature),
        ] {
            let appearance: CharacterAppearance =
                serde_json::from_str(&format!(r#"{{"face":"{face}","hair":"{hair}"}}"#)).unwrap();
            assert_eq!(appearance.face, expected);
            let bytes = rmp_serde::to_vec(&appearance).unwrap();
            assert_eq!(
                rmp_serde::from_slice::<CharacterAppearance>(&bytes).unwrap(),
                appearance
            );
            assert_eq!(
                appearance
                    .for_character(&CharacterClass::Knight, Gender::Female)
                    .face,
                expected
            );
            assert_eq!(
                appearance
                    .for_character(&CharacterClass::Knight, Gender::Male)
                    .face,
                FaceStyle::Default
            );
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum CharacterClass {
    #[serde(rename = "knight")]
    Knight,
    #[serde(rename = "barbarian")]
    Barbarian,
    #[serde(rename = "caveman")]
    Caveman,
    #[serde(rename = "valkyrie")]
    Valkyrie,
    #[serde(rename = "ranger")]
    Ranger,
    #[serde(rename = "samurai")]
    Samurai,
    #[serde(rename = "monk")]
    Monk,
    #[serde(rename = "priest")]
    Priest,
    #[serde(rename = "archaeologist")]
    Archaeologist,
    #[serde(rename = "healer")]
    Healer,
    #[serde(rename = "rogue")]
    Rogue,
    #[serde(rename = "wizard")]
    Wizard,
    #[serde(rename = "tourist")]
    Tourist,
    #[serde(rename = "bard")]
    Bard,
    #[serde(rename = "merchant")]
    Merchant,
    #[serde(rename = "guard")]
    Guard,
    #[serde(rename = "maid")]
    Maid,
}

impl CharacterClass {
    pub const ALL: [Self; 17] = [
        Self::Knight,
        Self::Barbarian,
        Self::Caveman,
        Self::Valkyrie,
        Self::Ranger,
        Self::Samurai,
        Self::Monk,
        Self::Priest,
        Self::Archaeologist,
        Self::Healer,
        Self::Rogue,
        Self::Wizard,
        Self::Tourist,
        Self::Bard,
        Self::Merchant,
        Self::Guard,
        Self::Maid,
    ];

    pub fn as_str(&self) -> &'static str {
        match self {
            CharacterClass::Knight => "knight",
            CharacterClass::Barbarian => "barbarian",
            CharacterClass::Caveman => "caveman",
            CharacterClass::Valkyrie => "valkyrie",
            CharacterClass::Ranger => "ranger",
            CharacterClass::Samurai => "samurai",
            CharacterClass::Monk => "monk",
            CharacterClass::Priest => "priest",
            CharacterClass::Archaeologist => "archaeologist",
            CharacterClass::Healer => "healer",
            CharacterClass::Rogue => "rogue",
            CharacterClass::Wizard => "wizard",
            CharacterClass::Tourist => "tourist",
            CharacterClass::Bard => "bard",
            CharacterClass::Merchant => "merchant",
            CharacterClass::Guard => "guard",
            CharacterClass::Maid => "maid",
        }
    }

    pub fn is_player_selectable(&self) -> bool {
        matches!(
            self,
            CharacterClass::Knight
                | CharacterClass::Barbarian
                | CharacterClass::Caveman
                | CharacterClass::Valkyrie
                | CharacterClass::Ranger
                | CharacterClass::Priest
                | CharacterClass::Rogue
                | CharacterClass::Bard
        )
    }

    pub fn hit_die(&self) -> u8 {
        match self {
            CharacterClass::Knight
            | CharacterClass::Barbarian
            | CharacterClass::Caveman
            | CharacterClass::Valkyrie => 10,
            CharacterClass::Ranger
            | CharacterClass::Samurai
            | CharacterClass::Monk
            | CharacterClass::Priest => 8,
            CharacterClass::Archaeologist
            | CharacterClass::Healer
            | CharacterClass::Rogue
            | CharacterClass::Wizard
            | CharacterClass::Bard => 6,
            CharacterClass::Tourist | CharacterClass::Merchant | CharacterClass::Maid => 4,
            CharacterClass::Guard => 10,
        }
    }

    /// Class-specific stat adjustments [STR, DEX, CON, INT, WIS, CHA].
    /// Applied after 4d6 roll, before 72 rebalancing.
    pub fn stat_adjustments(&self, gender: Gender) -> [i8; 6] {
        match (self, gender) {
            //                                          STR  DEX  CON  INT  WIS  CHA
            (CharacterClass::Barbarian, Gender::Male) => [3, 0, 2, -2, -2, -1],
            (CharacterClass::Barbarian, Gender::Female) => [2, 1, 1, -2, -1, -1],
            (CharacterClass::Caveman, Gender::Male) => [2, 0, 2, -2, 0, -2],
            (CharacterClass::Caveman, Gender::Female) => [1, 1, 1, -2, 1, -2],
            (CharacterClass::Knight, Gender::Male) => [1, -1, 1, -1, 0, 0],
            (CharacterClass::Knight, Gender::Female) => [0, 0, 0, -1, 1, 0],
            (CharacterClass::Valkyrie, _) => [2, 1, 1, -1, -2, -1],
            (CharacterClass::Ranger, _) => [1, 2, 0, -1, 0, -2],
            (CharacterClass::Samurai, _) => [1, 0, 2, -1, 0, -2],
            (CharacterClass::Monk, _) => [-1, 2, 0, -1, 2, -2],
            (CharacterClass::Priest, _) => [-1, -1, 1, -1, 3, -1],
            (CharacterClass::Rogue, _) => [-1, 3, 0, 1, -1, -2],
            (CharacterClass::Archaeologist, _) => [-1, 1, 0, 2, 1, -3],
            (CharacterClass::Healer, _) => [-2, -1, 1, 1, 2, -1],
            (CharacterClass::Wizard, _) => [-2, 0, -1, 3, 2, -2],
            (CharacterClass::Tourist, _) => [-1, 0, -1, 1, -1, 2],
            (CharacterClass::Bard, _) => [-2, 2, -1, 0, -1, 2],
            (CharacterClass::Merchant, _) => [-2, 0, -1, 1, -1, 3],
            (CharacterClass::Guard, _) => [2, 0, 2, -2, -1, -1],
            (CharacterClass::Maid, _) => [-2, 1, -1, -1, 1, 2],
        }
    }
}

impl std::str::FromStr for CharacterClass {
    type Err = ();

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "knight" => Ok(CharacterClass::Knight),
            "barbarian" => Ok(CharacterClass::Barbarian),
            "caveman" => Ok(CharacterClass::Caveman),
            "valkyrie" => Ok(CharacterClass::Valkyrie),
            "ranger" => Ok(CharacterClass::Ranger),
            "samurai" => Ok(CharacterClass::Samurai),
            "monk" => Ok(CharacterClass::Monk),
            "priest" => Ok(CharacterClass::Priest),
            "archaeologist" => Ok(CharacterClass::Archaeologist),
            "healer" => Ok(CharacterClass::Healer),
            "rogue" => Ok(CharacterClass::Rogue),
            "wizard" => Ok(CharacterClass::Wizard),
            "tourist" => Ok(CharacterClass::Tourist),
            "bard" => Ok(CharacterClass::Bard),
            "merchant" => Ok(CharacterClass::Merchant),
            "guard" => Ok(CharacterClass::Guard),
            "maid" => Ok(CharacterClass::Maid),
            _ => Err(()),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CharacterAttributes {
    pub r#str: u8,
    pub dex: u8,
    pub con: u8,
    pub int: u8,
    pub wis: u8,
    pub cha: u8,
    pub guard: u8,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArmorEquipment {
    pub head: Option<String>,
    pub chest: Option<String>,
    pub pants: Option<String>,
    pub boots: Option<String>,
    pub hands: Option<String>,
}

/// Equipped item def ids others see: character previews and `Player.gear`.
/// `None` main hand renders the class default; `None` back renders no cape.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct VisibleEquipment {
    #[serde(default)]
    pub main_hand: Option<String>,
    #[serde(default)]
    pub off_hand: Option<String>,
    #[serde(default)]
    pub back: Option<String>,
    /// Dye on the worn cape, so a dyed cape looks dyed at character select.
    #[serde(default)]
    pub back_color: Option<String>,
    /// Texture hash on the worn cape, for the same reason.
    #[serde(default)]
    pub back_texture: Option<String>,
    #[serde(default)]
    pub armor: ArmorEquipment,
}

impl VisibleEquipment {
    /// A set family emblem covers whatever cape is worn: its colour if it
    /// has one, and its print (none clears the cape's own).
    pub fn cover_cape(&mut self, emblem: Option<crate::family::Emblem>) {
        if let (Some(_), Some(emblem)) = (&self.back, emblem.filter(|e| e.is_set())) {
            self.back_color = emblem.color.or(self.back_color.take());
            self.back_texture = emblem.texture;
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Character {
    pub id: i64,
    #[serde(default)]
    pub deletion_due_at: Option<i64>,
    pub name: String,
    pub created_at: i64,
    pub level: u32,
    pub xp: u64,
    pub max_hp: u32,
    pub attributes: CharacterAttributes,
    pub class: CharacterClass,
    #[serde(default)]
    pub gender: Gender,
    #[serde(default)]
    pub equipment: VisibleEquipment,
    /// Earned title ids, in definition order (doc/TITLES.md).
    #[serde(default)]
    pub titles: Vec<String>,
    #[serde(default)]
    pub active_title: Option<String>,
    #[serde(default)]
    pub appearance: CharacterAppearance,
    /// Family name (doc/FAMILY_SYSTEM.md).
    #[serde(default)]
    pub family: Option<String>,
    /// The family's label for the character's rank, such as 가주.
    #[serde(default)]
    pub family_rank: Option<String>,
}

#[cfg(test)]
mod cover_cape_tests {
    use super::*;
    use crate::family::Emblem;

    fn emblem(texture: Option<&str>, color: Option<&str>) -> Option<Emblem> {
        Some(Emblem {
            texture: texture.map(Into::into),
            color: color.map(Into::into),
        })
    }

    fn caped() -> VisibleEquipment {
        VisibleEquipment {
            back: Some("wool_cape".into()),
            back_color: Some("#112233".into()),
            back_texture: Some("own".into()),
            ..Default::default()
        }
    }

    #[test]
    fn an_emblem_covers_the_worn_cape() {
        let mut gear = caped();
        gear.cover_cape(emblem(None, Some("#aa0000")));
        assert_eq!(gear.back_color.as_deref(), Some("#aa0000"));
        assert_eq!(gear.back_texture, None);

        let mut gear = caped();
        gear.cover_cape(emblem(Some("crest"), None));
        assert_eq!(gear.back_color.as_deref(), Some("#112233"));
        assert_eq!(gear.back_texture.as_deref(), Some("crest"));
    }

    #[test]
    fn no_cape_or_an_unset_emblem_changes_nothing() {
        let mut gear = caped();
        gear.cover_cape(emblem(None, None));
        gear.cover_cape(None);
        assert_eq!(gear, caped());

        let mut bare = VisibleEquipment::default();
        bare.cover_cape(emblem(Some("crest"), Some("#aa0000")));
        assert_eq!(bare, VisibleEquipment::default());
    }
}
