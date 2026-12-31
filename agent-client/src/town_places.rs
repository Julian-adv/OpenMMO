//! Named town shops and landmarks in Aldermark for `look full` and `move`.

use std::sync::OnceLock;

use onlinerpg_shared::Position;

#[derive(Debug, Clone, Copy)]
pub struct TownPlace {
    pub id: &'static str,
    pub name: &'static str,
    pub npc: &'static str,
    pub summary: &'static str,
    pub x: f32,
    pub z: f32,
    pub entrance: Option<(f32, f32)>,
    pub floor: u8,
    pub hours: &'static str,
    pub aliases: &'static [&'static str],
}

impl TownPlace {
    pub fn position(&self) -> Position {
        let (x, z) = self.entrance.unwrap_or((self.x, self.z));
        Position { x, y: 0.0, z }
    }
}

/// Fold a place name for matching: ignore case, spaces, and punctuation.
pub fn normalize_place(s: &str) -> String {
    s.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

static TOWN_PLACES: &[TownPlace] = &[
    TownPlace {
        id: "general_store",
        name: "Rica's General Store",
        npc: "Rica",
        summary: "general store",
        x: -1473.3,
        z: 4732.8,
        entrance: None,
        floor: 0,
        hours: "06:30-23:00 (dinner 19:00-19:30)",
        aliases: &["General Store", "Rica's Shop", "Rica", "리카", "잡화점"],
    },
    TownPlace {
        id: "night_stall",
        name: "Wick's Night Stall",
        npc: "Wick",
        summary: "night stall",
        x: -1472.0,
        z: 4746.0,
        entrance: None,
        floor: 0,
        hours: "night (shelters at Inn in rain)",
        aliases: &["Night Stall", "Wick", "위크", "윅", "야간 상점"],
    },
    TownPlace {
        id: "inn",
        name: "Aldermark Inn",
        npc: "Miriel, Cocoly",
        summary: "inn & food",
        x: -1443.9,
        z: 4748.9,
        entrance: Some((-1454.5, 4751.5)),
        floor: 0,
        hours: "24h",
        aliases: &[
            "Inn",
            "The Inn",
            "The Wanderer's Rest",
            "Wanderer's Rest",
            "Miriel",
            "Cocoly",
            "미리엘",
            "코콜리",
            "여관",
        ],
    },
    TownPlace {
        id: "inn_kitchen",
        name: "Brigid's Kitchen",
        npc: "Brigid",
        summary: "Inn specials grant one hour of bonus kill XP, weapon damage, guard, movement speed, attack speed, max mana or mana regeneration, order from a maid at a table, pay Brigid 0.5 gold after eating",
        x: -1452.3,
        z: 4748.7,
        entrance: Some((-1454.5, 4751.5)),
        floor: 0,
        hours: "05:00-23:00",
        aliases: &[
            "Kitchen",
            "Cook",
            "Chef",
            "Brigid",
            "브리지드",
            "요리사",
            "주방",
        ],
    },
    TownPlace {
        id: "pet_shelter",
        entrance: None,
        name: "Pippa's Animal Shelter",
        npc: "Pippa",
        summary: "Fenced yard south of Moonthread Tailor. Enter from the east. Free adoption. Use /pet near Pippa. Buy a puppy, kitten or crow treat and drop it in the yard. At 100% affinity Pippa offers adoption. Choose a name.",
        x: -1482.5,
        z: 4810.5,
        floor: 0,
        hours: "24h",
        aliases: &["Animal Shelter", "Pets", "Pippa", "피파", "동물 보호소", "애완동물"],
    },
    TownPlace {
        id: "pawnshop",
        entrance: Some((-1483.5, 4823.5)),
        name: "Pawnshop",
        npc: "Edda",
        summary: "Just south of Pippa's Animal Shelter. Enter from the east. List goods for sale while offline, buy items, reclaim unsold goods or collect proceeds.",
        x: -1486.5,
        z: 4823.5,
        floor: 0,
        hours: "06:30-22:00 (dinner 18:00-18:30)",
        aliases: &["Pawnbroker", "Edda", "에다", "전당포"],
    },
    TownPlace {
        id: "moonthread_tailor",
        name: "Moonthread Tailor",
        npc: "Linnea",
        summary: "clothing shop",
        x: -1484.5,
        z: 4791.6,
        entrance: None,
        floor: 0,
        hours: "06:30-22:00 (dinner 18:00-18:30)",
        aliases: &["Tailor", "Clothing Shop", "Linnea", "리네아", "옷가게"],
    },
    TownPlace {
        id: "silver_comb_salon",
        name: "Silver Comb Salon",
        npc: "Odette",
        summary: "hair & face salon",
        x: -1483.0,
        z: 4775.4,
        entrance: None,
        floor: 0,
        hours: "06:30-22:00 (dinner 19:00-19:30)",
        aliases: &[
            "Salon",
            "Hairdresser",
            "Barber",
            "Odette",
            "오데트",
            "미장원",
            "이발소",
        ],
    },
    TownPlace {
        id: "orkea",
        name: "ORKEA",
        npc: "Grida",
        summary: "furniture shop",
        x: -1452.0,
        z: 4777.0,
        entrance: None,
        floor: 0,
        hours: "06:30-00:00 (dinner 18:00-18:30)",
        aliases: &[
            "Furniture Shop",
            "ORKEA Furniture",
            "Grida",
            "그리다",
            "가구점",
        ],
    },
    TownPlace {
        id: "landscaping_shop",
        name: "Landscaping Shop",
        npc: "Rowan",
        summary: "fences, palettes & house scrolls",
        x: -1450.0,
        z: 4763.8,
        entrance: None,
        floor: 0,
        hours: "06:00-23:00",
        aliases: &[
            "Estate Architect",
            "Rowan's Shop",
            "Rowan",
            "로완",
            "조경 상점",
        ],
    },
    TownPlace {
        id: "land_registry",
        name: "Land Registry",
        npc: "Aldwin",
        summary: "land deeds & tax",
        x: -1450.55,
        z: 4743.6,
        entrance: None,
        floor: 0,
        hours: "day (06:30-19:00)",
        aliases: &[
            "Land Registrar",
            "Steward",
            "Aldwin",
            "알드윈",
            "토지 등기소",
        ],
    },
    TownPlace {
        id: "hiring_office",
        name: "Hiring Office",
        npc: "Hortensia",
        summary: "maid hiring roster",
        x: -1484.0,
        z: 4755.5,
        entrance: None,
        floor: 0,
        hours: "24h",
        aliases: &["Maid Office", "Hortensia", "호르텐시아", "인력 사무소"],
    },
    TownPlace {
        id: "two_moons_chapel",
        name: "Two Moons Chapel",
        npc: "Maelis",
        summary: "chapel & family mergers",
        x: -1434.33,
        z: 4798.47,
        entrance: Some((-1454.5, 4798.5)),
        floor: 0,
        hours: "day (rectory until 22:00)",
        aliases: &[
            "Chapel",
            "Church",
            "Maelis",
            "마엘리스",
            "두 달 교회",
            "두 달 예배당",
            "예배당",
            "교회",
        ],
    },
    TownPlace {
        id: "guard_station",
        name: "Guard Station",
        npc: "Karl",
        summary: "town watch & day work",
        x: -1460.1,
        z: 4740.1,
        entrance: None,
        floor: 0,
        hours: "05:40-22:10 (patrols hourly)",
        aliases: &[
            "Captain Karl",
            "Karl's Post",
            "Karl",
            "카를",
            "경비대",
            "경비초소",
        ],
    },
    TownPlace {
        id: "town_square",
        name: "Aldermark Town Square",
        npc: "Signe",
        summary: "town square & music",
        x: -1470.0,
        z: 4750.9,
        entrance: None,
        floor: 0,
        hours: "24h",
        aliases: &[
            "Square",
            "Town Square",
            "Aldermark Square",
            "Plaza",
            "Signe",
            "시그네",
            "광장",
            "마을 광장",
            "앨더마크 광장",
            "앨더마크 마을 광장",
        ],
    },
    TownPlace {
        id: "riverbank",
        name: "Tobin's Riverbank",
        npc: "Tobin",
        summary: "fishing rods & pickaxes",
        x: -1499.9,
        z: 4728.4,
        entrance: None,
        floor: 0,
        hours: "08:30-02:00 (dinner 19:00-19:30)",
        aliases: &["Riverbank", "Angler", "Tobin", "토빈", "낚시터"],
    },
];

pub fn all() -> &'static [TownPlace] {
    TOWN_PLACES
}

struct IndexedPlace {
    place: &'static TownPlace,
    exact_keys: Vec<String>,
    words: Vec<String>,
}

fn indexed() -> &'static [IndexedPlace] {
    static INDEX: OnceLock<Vec<IndexedPlace>> = OnceLock::new();
    INDEX.get_or_init(|| {
        TOWN_PLACES
            .iter()
            .map(|place| {
                let exact_keys = std::iter::once(place.id)
                    .chain(std::iter::once(place.name))
                    .chain(place.aliases.iter().copied())
                    .map(normalize_place)
                    .collect();
                let words = std::iter::once(place.name)
                    .chain(place.aliases.iter().copied())
                    .flat_map(|s| s.split(|c: char| !c.is_alphanumeric()))
                    .map(normalize_place)
                    .filter(|w| !w.is_empty())
                    .collect();
                IndexedPlace {
                    place,
                    exact_keys,
                    words,
                }
            })
            .collect()
    })
}

pub fn find(asked: &str) -> Option<&'static TownPlace> {
    let key = normalize_place(asked);
    if key.is_empty() {
        return None;
    }
    let idx = indexed();
    if let Some(entry) = idx.iter().find(|e| e.exact_keys.iter().any(|k| k == &key)) {
        return Some(entry.place);
    }
    if key.chars().count() < 2 {
        return None;
    }
    // Match only a unique prefix of a full key or a whole word (avoids mid-word
    // collisions like "ring" -> "hiringoffice" or "ore" -> "generalstore").
    let mut matches = idx.iter().filter(|e| {
        e.exact_keys.iter().any(|k| k.starts_with(&key)) || e.words.iter().any(|w| w == &key)
    });
    let first = matches.next()?;
    matches.next().is_none().then_some(first.place)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_by_name_alias_npc_and_unique_partial() {
        assert_eq!(find("Moonthread Tailor").unwrap().id, "moonthread_tailor");
        assert_eq!(find("moonthread").unwrap().id, "moonthread_tailor");
        assert_eq!(find("옷가게").unwrap().id, "moonthread_tailor");
        assert_eq!(find("Linnea").unwrap().id, "moonthread_tailor");
        assert_eq!(find("리네아").unwrap().id, "moonthread_tailor");

        assert_eq!(find("Silver Comb Salon").unwrap().id, "silver_comb_salon");
        assert_eq!(find("silver comb").unwrap().id, "silver_comb_salon");
        assert_eq!(find("이발소").unwrap().id, "silver_comb_salon");
        assert_eq!(find("Odette").unwrap().id, "silver_comb_salon");

        assert_eq!(find("ORKEA").unwrap().id, "orkea");
        assert_eq!(find("여관").unwrap().id, "inn");
        assert_eq!(find("인력 사무소").unwrap().id, "hiring_office");
        assert_eq!(find("chapel").unwrap().id, "two_moons_chapel");

        assert!(find("the tavern").is_none());
        assert!(find("ring").is_none());
        assert!(find("ore").is_none());
        assert!(find("").is_none());
    }

    #[test]
    fn no_duplicate_normalized_keys() {
        let mut seen: std::collections::HashMap<String, &str> = std::collections::HashMap::new();
        for p in all() {
            for raw in std::iter::once(p.id)
                .chain(std::iter::once(p.name))
                .chain(p.aliases.iter().copied())
            {
                let key = normalize_place(raw);
                if let Some(&prev) = seen.get(&key) {
                    assert_eq!(
                        prev, p.id,
                        "place key '{key}' collides between '{prev}' and '{}'",
                        p.id
                    );
                } else {
                    seen.insert(key, p.id);
                }
            }
        }
    }

    #[test]
    fn place_coords_stay_near_npc_schedules() {
        let checks: &[(&str, &str)] = &[
            (
                "general_store",
                include_str!("../data/npcs/rica/schedule.json"),
            ),
            (
                "night_stall",
                include_str!("../data/npcs/wick/schedule.json"),
            ),
            ("inn", include_str!("../data/npcs/miriel/schedule.json")),
            (
                "inn_kitchen",
                include_str!("../data/npcs/chef/schedule.json"),
            ),
            (
                "pet_shelter",
                include_str!("../data/npcs/pet_keeper/schedule.json"),
            ),
            (
                "pawnshop",
                include_str!("../data/npcs/pawnbroker/schedule.json"),
            ),
            (
                "moonthread_tailor",
                include_str!("../data/npcs/clothier/schedule.json"),
            ),
            (
                "silver_comb_salon",
                include_str!("../data/npcs/hairdresser/schedule.json"),
            ),
            ("orkea", include_str!("../data/npcs/grida/schedule.json")),
            (
                "landscaping_shop",
                include_str!("../data/npcs/estate_architect/schedule.json"),
            ),
            (
                "land_registry",
                include_str!("../data/npcs/steward/schedule.json"),
            ),
            (
                "hiring_office",
                include_str!("../data/npcs/maid_manager/schedule.json"),
            ),
            (
                "two_moons_chapel",
                include_str!("../data/npcs/maelis/schedule.json"),
            ),
            (
                "guard_station",
                include_str!("../data/npcs/karl/schedule.json"),
            ),
            (
                "town_square",
                include_str!("../data/npcs/signe/schedule.json"),
            ),
            (
                "riverbank",
                include_str!("../data/npcs/tobin/schedule.json"),
            ),
        ];
        #[derive(serde::Deserialize)]
        struct Sched {
            schedule: Vec<Entry>,
        }
        #[derive(serde::Deserialize)]
        struct Entry {
            pos: [f32; 3],
            floor_level: u8,
        }
        for &(id, json) in checks {
            let place = all().iter().find(|p| p.id == id).expect(id);
            let sched: Sched = serde_json::from_str(json).expect(id);
            let matched = sched.schedule.iter().any(|e| {
                e.floor_level == place.floor && (e.pos[0] - place.x).hypot(e.pos[2] - place.z) < 0.5
            });
            assert!(
                matched,
                "town place '{id}' ({}, {}) does not match any schedule entry",
                place.x, place.z
            );
        }
    }
}
