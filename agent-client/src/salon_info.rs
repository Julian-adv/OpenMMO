use std::fmt::Write as _;
use std::sync::OnceLock;

use onlinerpg_shared::character::{
    AppearanceColor, CharacterAppearance, CharacterClass, FaceStyle, Gender, HairStyle,
};
use onlinerpg_shared::salon::{
    self, SalonError, EYE_COLOR_PRICE, FACE_PRICE, HAIRDRESSER, HAIR_COLOR_PRICE, HAIR_PRICE,
};
use onlinerpg_shared::Player;

use crate::shop_info::format_price;

struct StyleOption<T> {
    style: T,
    desc: &'static str,
}

struct ColorPreset {
    name: &'static str,
    color: AppearanceColor,
}

pub struct SalonRequest<'a> {
    pub face: Option<&'a str>,
    pub hair: Option<&'a str>,
    pub hair_color: Option<&'a str>,
    pub eye_color: Option<&'a str>,
}

impl SalonRequest<'_> {
    pub fn is_empty(&self) -> bool {
        self.face.is_none()
            && self.hair.is_none()
            && self.hair_color.is_none()
            && self.eye_color.is_none()
    }
}

const MALE_FACES: &[StyleOption<FaceStyle>] = &[
    StyleOption {
        style: FaceStyle::Default,
        desc: "balanced classic features, light stubble, calm expression",
    },
    StyleOption {
        style: FaceStyle::Rugged,
        desc: "broad square jaw, furrowed brows, stern weathered look",
    },
    StyleOption {
        style: FaceStyle::Ranger,
        desc: "lean angular face, narrow brows, light mustache, sharp gaze",
    },
];

const FEMALE_FACES: &[StyleOption<FaceStyle>] = &[
    StyleOption {
        style: FaceStyle::Default,
        desc: "soft youthful features, wide warm eyes, gentle expression",
    },
    StyleOption {
        style: FaceStyle::Custom,
        desc: "sharp arched brows, striking narrow eyes, chic bold look",
    },
    StyleOption {
        style: FaceStyle::Elegant,
        desc: "slender oval face, delicate arched brows, serene refined expression",
    },
    StyleOption {
        style: FaceStyle::Mature,
        desc: "poised composed features, defined cheekbones, confident mature look",
    },
];

const MALE_HAIRS: &[StyleOption<HairStyle>] = &[
    StyleOption {
        style: HairStyle::Crop,
        desc: "short cropped hair close to the scalp",
    },
    StyleOption {
        style: HairStyle::WavyBone,
        desc: "long center-parted waves with bone bead ornaments",
    },
    StyleOption {
        style: HairStyle::Ranger,
        desc: "shoulder-length layered hair with loose framing strands",
    },
    StyleOption {
        style: HairStyle::None,
        desc: "bald / shaved head",
    },
];

const FEMALE_HAIRS: &[StyleOption<HairStyle>] = &[
    StyleOption {
        style: HairStyle::Bob,
        desc: "chin-length center-parted bob framing the cheeks",
    },
    StyleOption {
        style: HairStyle::Long,
        desc: "long straight side-parted hair past the shoulders",
    },
    StyleOption {
        style: HairStyle::Ponytail,
        desc: "sleek hair pulled back into a low ponytail",
    },
    StyleOption {
        style: HairStyle::LongBangs,
        desc: "long straight hair with full blunt bangs",
    },
    StyleOption {
        style: HairStyle::LongWavy,
        desc: "long center-parted waves with small side braids",
    },
    StyleOption {
        style: HairStyle::Twintail,
        desc: "parted wispy bangs with high twin tails",
    },
];

const HAIR_COLORS: &[ColorPreset] = &[
    ColorPreset {
        name: "black",
        color: AppearanceColor::from_rgb(0x211e1b),
    },
    ColorPreset {
        name: "brown",
        color: AppearanceColor::from_rgb(0x604332),
    },
    ColorPreset {
        name: "chestnut",
        color: AppearanceColor::from_rgb(0xa66b41),
    },
    ColorPreset {
        name: "blond",
        color: AppearanceColor::from_rgb(0xd9b878),
    },
    ColorPreset {
        name: "auburn",
        color: AppearanceColor::from_rgb(0x9c4630),
    },
    ColorPreset {
        name: "gray",
        color: AppearanceColor::from_rgb(0xa9a8a3),
    },
    ColorPreset {
        name: "white",
        color: AppearanceColor::from_rgb(0xeee5d2),
    },
    ColorPreset {
        name: "purple",
        color: AppearanceColor::from_rgb(0x684575),
    },
];

const EYE_COLORS: &[ColorPreset] = &[
    ColorPreset {
        name: "brown",
        color: CharacterAppearance::default_eye_color(),
    },
    ColorPreset {
        name: "amber",
        color: AppearanceColor::from_rgb(0xb58a3e),
    },
    ColorPreset {
        name: "green",
        color: AppearanceColor::from_rgb(0x65815b),
    },
    ColorPreset {
        name: "blue",
        color: AppearanceColor::from_rgb(0x527baa),
    },
    ColorPreset {
        name: "teal",
        color: AppearanceColor::from_rgb(0x76b8bf),
    },
    ColorPreset {
        name: "gray",
        color: AppearanceColor::from_rgb(0x8d969c),
    },
    ColorPreset {
        name: "purple",
        color: AppearanceColor::from_rgb(0x78518d),
    },
    ColorPreset {
        name: "dark_brown",
        color: AppearanceColor::from_rgb(0x302824),
    },
];

fn faces_for(gender: Gender) -> &'static [StyleOption<FaceStyle>] {
    match gender {
        Gender::Male => MALE_FACES,
        Gender::Female => FEMALE_FACES,
    }
}

fn hairs_for(gender: Gender) -> &'static [StyleOption<HairStyle>] {
    match gender {
        Gender::Male => MALE_HAIRS,
        Gender::Female => FEMALE_HAIRS,
    }
}

fn normalize_key(input: &str) -> String {
    input
        .trim()
        .chars()
        .map(|c| match c {
            ' ' | '-' => '_',
            _ => c.to_ascii_lowercase(),
        })
        .collect()
}

fn lookup_style<T: Copy>(
    options: &[StyleOption<T>],
    key: &str,
    raw: &str,
    kind: &str,
    gender: Gender,
    name_of: impl Fn(T) -> &'static str,
) -> Result<T, String> {
    options
        .iter()
        .find(|o| name_of(o.style) == key)
        .map(|o| o.style)
        .ok_or_else(|| {
            let names: Vec<&str> = options.iter().map(|o| name_of(o.style)).collect();
            format!(
                "Unknown {kind} '{}' for {} character; options: {}.",
                raw.trim(),
                gender.as_str(),
                names.join(", ")
            )
        })
}

pub fn resolve_face(input: &str, gender: Gender) -> Result<FaceStyle, String> {
    let key = normalize_key(input);
    let key = match (gender, key.as_str()) {
        (_, "face_1" | "1") => "default",
        (Gender::Male, "face_2" | "2") => "rugged",
        (Gender::Male, "face_3" | "3") => "ranger",
        (Gender::Female, "face_2" | "2" | "chic") => "custom",
        (Gender::Female, "face_3" | "3") => "elegant",
        (Gender::Female, "face_4" | "4") => "mature",
        _ => key.as_str(),
    };
    lookup_style(
        faces_for(gender),
        key,
        input,
        "face",
        gender,
        FaceStyle::as_str,
    )
}

pub fn resolve_hair(input: &str, gender: Gender) -> Result<HairStyle, String> {
    let key = normalize_key(input);
    let key = match key.as_str() {
        "short_crop" | "short" => "crop",
        "wavy" if gender == Gender::Male => "wavy_bone",
        "bald" | "no_hair" | "shaved" => "none",
        "ranger_long" | "ranger_long_hair" => "ranger",
        "long_straight" | "long_straight_hair" => "long",
        "long_with_bangs" | "bangs" => "long_bangs",
        "long_wavy_with_braids" | "wavy_braids" => "long_wavy",
        "twin_tails" | "twintails" | "twin_tail" => "twintail",
        other => other,
    };
    lookup_style(
        hairs_for(gender),
        key,
        input,
        "hairstyle",
        gender,
        HairStyle::as_str,
    )
}

fn resolve_color(
    input: &str,
    presets: &[ColorPreset],
    original: AppearanceColor,
    kind: &str,
) -> Result<(AppearanceColor, bool), String> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Err(format!("Specify a {kind} color preset or #rrggbb hex."));
    }
    let key = normalize_key(trimmed);
    if matches!(key.as_str(), "original" | "default" | "natural") {
        return Ok((original, true));
    }
    let key = match key.as_str() {
        "blonde" => "blond",
        "grey" => "gray",
        other => other,
    };
    if let Some(preset) = presets.iter().find(|p| p.name == key) {
        return Ok((preset.color, false));
    }
    let parsed = if trimmed.starts_with('#') {
        trimmed.parse::<AppearanceColor>()
    } else {
        format!("#{trimmed}").parse::<AppearanceColor>()
    };
    parsed.map(|color| (color, false)).map_err(|_| {
        let names: Vec<&str> = presets.iter().map(|p| p.name).collect();
        format!(
            "Unknown {kind} color '{trimmed}'; use original, {}, or #rrggbb.",
            names.join(", ")
        )
    })
}

pub fn apply_salon_request(
    current: &CharacterAppearance,
    class: &CharacterClass,
    gender: Gender,
    req: &SalonRequest<'_>,
) -> Result<CharacterAppearance, String> {
    if !CharacterAppearance::is_styled(class, gender) {
        return Err(salon_error_text(SalonError::Unsupported).to_string());
    }
    let mut wanted = current.for_character(class, gender);
    if let Some(face) = req.face {
        wanted.face = resolve_face(face, gender)?;
    }
    if let Some(hair) = req.hair {
        wanted.hair = resolve_hair(hair, gender)?;
    }
    if let Some(color) = req.hair_color {
        if wanted.hair == HairStyle::None {
            return Err("Cannot change hair color with no hair.".to_string());
        }
        let (parsed, original) =
            resolve_color(color, HAIR_COLORS, wanted.hair.original_color(), "hair")?;
        wanted.hair_color = parsed;
        wanted.hair_color_original = original;
    }
    if let Some(color) = req.eye_color {
        let (parsed, original) = resolve_color(
            color,
            EYE_COLORS,
            CharacterAppearance::default_eye_color(),
            "eye",
        )?;
        wanted.eye_color = parsed;
        wanted.eye_color_original = original;
    }
    if salon::price(current, &wanted) == 0 {
        return Err(salon_error_text(SalonError::Unchanged).to_string());
    }
    Ok(wanted)
}

fn write_color_value(
    out: &mut String,
    color: AppearanceColor,
    original: bool,
    presets: &[ColorPreset],
) {
    if original {
        let _ = write!(out, "original ({color})");
    } else if let Some(preset) = presets.iter().find(|p| p.color == color) {
        let _ = write!(out, "{} ({color})", preset.name);
    } else {
        let _ = write!(out, "{color}");
    }
}

pub fn write_appearance(out: &mut String, a: &CharacterAppearance) {
    let _ = write!(
        out,
        "face={}, hair={}, hair_color=",
        a.face.as_str(),
        a.hair.as_str()
    );
    let shown_hair_color = if a.hair_color_original {
        a.hair.original_color()
    } else {
        a.hair_color
    };
    write_color_value(out, shown_hair_color, a.hair_color_original, HAIR_COLORS);
    out.push_str(", eye_color=");
    write_color_value(out, a.eye_color, a.eye_color_original, EYE_COLORS);
}

fn write_style_options<T: Copy + Eq>(
    out: &mut String,
    options: &[StyleOption<T>],
    current: T,
    name_of: impl Fn(T) -> &'static str,
) {
    for (i, opt) in options.iter().enumerate() {
        if i > 0 {
            out.push_str("; ");
        }
        let mark = if current == opt.style {
            " [current]"
        } else {
            ""
        };
        let _ = write!(out, "{}{mark} — {}", name_of(opt.style), opt.desc);
    }
}

fn write_color_presets(out: &mut String, presets: &[ColorPreset]) {
    out.push_str("original");
    for p in presets {
        out.push_str(", ");
        out.push_str(p.name);
    }
    out.push_str(", or #rrggbb");
}

pub fn format_salon_menu(player: &Player) -> String {
    let fitted = player
        .appearance
        .for_character(&player.class, player.gender);
    let mut out = format!(
        "[Salon] Silver Comb Salon (Odette). Current look ({} {:?}): ",
        player.gender.as_str(),
        player.class,
    );
    write_appearance(&mut out, &fitted);
    out.push('.');
    if !CharacterAppearance::is_styled(&player.class, player.gender) {
        out.push_str(" Odette cannot restyle this class/gender.");
        return out;
    }
    let _ = write!(
        out,
        " Prices (changed parts only): face {}, hair {}, hair_color {}, eye_color {}. Faces: ",
        format_price(FACE_PRICE),
        format_price(HAIR_PRICE),
        format_price(HAIR_COLOR_PRICE),
        format_price(EYE_COLOR_PRICE),
    );
    write_style_options(
        &mut out,
        faces_for(player.gender),
        fitted.face,
        FaceStyle::as_str,
    );
    out.push_str(". Hairstyles: ");
    write_style_options(
        &mut out,
        hairs_for(player.gender),
        fitted.hair,
        HairStyle::as_str,
    );
    out.push_str(". Hair colors: ");
    write_color_presets(&mut out, HAIR_COLORS);
    out.push_str(". Eye colors: ");
    write_color_presets(&mut out, EYE_COLORS);
    out.push_str(
        ". Restyle with {\"type\": \"salon\", \"face\": ..., \"hair\": ..., \"hair_color\": ..., \"eye_color\": ...} (pass only fields to change).",
    );
    out
}

pub fn salon_hint_line_for(npc_name: &str) -> Option<&'static str> {
    static HINT: OnceLock<Option<(&'static str, String)>> = OnceLock::new();
    let (hairdresser, line) = HINT
        .get_or_init(|| {
            let npc = crate::shop_info::npc_by_id(HAIRDRESSER)?;
            let line = format!(
                "  Salon: face ({}), hair ({}), hair/eye color ({}) — use {{\"type\": \"salon\"}} to list styles & descriptions, or pass face/hair/hair_color/eye_color to restyle",
                format_price(FACE_PRICE),
                format_price(HAIR_PRICE),
                format_price(HAIR_COLOR_PRICE),
            );
            Some((npc.npc_name.as_str(), line))
        })
        .as_ref()?;
    (*hairdresser == npc_name).then_some(line.as_str())
}

pub fn salon_error_text(error: SalonError) -> &'static str {
    match error {
        SalonError::TooFar => "Come closer to the hairdresser.",
        SalonError::Asleep => "The hairdresser is asleep. Come back during the day.",
        SalonError::Unsupported => "The hairdresser cannot restyle this character.",
        SalonError::Unchanged => "Nothing has changed.",
        SalonError::Trading => "Finish your trade first.",
        SalonError::NotEnoughGold => "You do not have enough gold.",
        SalonError::Failed => "The change could not be saved. Nothing was charged.",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_gender_specific_styles_and_colors() {
        let base = CharacterAppearance::default();
        let next = apply_salon_request(
            &base,
            &CharacterClass::Knight,
            Gender::Male,
            &SalonRequest {
                face: Some("rugged"),
                hair: Some("wavy_bone"),
                hair_color: Some("blonde"),
                eye_color: Some("#112233"),
            },
        )
        .unwrap();
        assert_eq!(next.face, FaceStyle::Rugged);
        assert_eq!(next.hair, HairStyle::WavyBone);
        assert_eq!(next.hair_color.to_string(), "#d9b878");
        assert!(!next.hair_color_original);
        assert_eq!(next.eye_color.to_string(), "#112233");
        assert!(!next.eye_color_original);
        assert_eq!(
            salon::price(&base, &next),
            FACE_PRICE + HAIR_PRICE + HAIR_COLOR_PRICE + EYE_COLOR_PRICE
        );

        let err = apply_salon_request(
            &base,
            &CharacterClass::Knight,
            Gender::Male,
            &SalonRequest {
                face: None,
                hair: Some("twintail"),
                hair_color: None,
                eye_color: None,
            },
        )
        .unwrap_err();
        assert!(err.contains("Unknown hairstyle"), "{err}");

        let bald_err = apply_salon_request(
            &base,
            &CharacterClass::Knight,
            Gender::Male,
            &SalonRequest {
                face: None,
                hair: Some("none"),
                hair_color: Some("blond"),
                eye_color: None,
            },
        )
        .unwrap_err();
        assert!(bald_err.contains("no hair"), "{bald_err}");

        let female_base =
            CharacterAppearance::default().for_character(&CharacterClass::Priest, Gender::Female);
        let female_orig = apply_salon_request(
            &female_base,
            &CharacterClass::Priest,
            Gender::Female,
            &SalonRequest {
                face: Some("elegant"),
                hair: Some("long_wavy"),
                hair_color: Some("original"),
                eye_color: None,
            },
        )
        .unwrap();
        assert_eq!(female_orig.face, FaceStyle::Elegant);
        assert_eq!(female_orig.hair, HairStyle::LongWavy);
        assert!(female_orig.hair_color_original);
        assert_eq!(female_orig.hair_color.to_string(), "#b9aca3");
        assert_eq!(
            salon::price(&female_base, &female_orig),
            FACE_PRICE + HAIR_PRICE + HAIR_COLOR_PRICE
        );

        let hair_only = apply_salon_request(
            &female_orig,
            &CharacterClass::Priest,
            Gender::Female,
            &SalonRequest {
                face: None,
                hair: Some("ponytail"),
                hair_color: None,
                eye_color: None,
            },
        )
        .unwrap();
        assert_eq!(salon::price(&female_orig, &hair_only), HAIR_PRICE);
    }

    #[test]
    fn salon_hint_matches_odette_only() {
        let hint = salon_hint_line_for("Odette").unwrap();
        assert!(hint.contains("Salon:"), "{hint}");
        assert!(hint.contains("hair_color"), "{hint}");
        assert!(salon_hint_line_for("Rica").is_none());
    }
}
