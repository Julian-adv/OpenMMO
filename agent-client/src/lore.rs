use serde::Deserialize;
use std::sync::LazyLock;

#[derive(Deserialize)]
struct PublicLore {
    summary: String,
    world: String,
    people: Vec<Person>,
}

#[derive(Deserialize)]
struct Person {
    name: String,
    ko: String,
    role: String,
    detail: String,
}

impl Person {
    fn introduction(&self) -> String {
        format!("{} ({}): {}", self.name, self.ko, self.role)
    }
}

static LORE: LazyLock<PublicLore> = LazyLock::new(|| {
    toml::from_str(include_str!("../data/public_lore.toml")).expect("invalid public lore")
});

pub fn summary() -> &'static str {
    &LORE.summary
}

pub(crate) fn people() -> &'static str {
    static DIRECTORY: LazyLock<String> = LazyLock::new(|| {
        LORE.people
            .iter()
            .map(|p| format!("- {}", p.introduction()))
            .collect::<Vec<_>>()
            .join("\n")
    });
    &DIRECTORY
}

pub(crate) fn info(topic: &str) -> Option<String> {
    match topic {
        "world" => Some(format!("{}\n\n{}", summary(), LORE.world)),
        "people" => Some(people().to_owned()),
        _ => LORE
            .people
            .iter()
            .find(|p| p.name.eq_ignore_ascii_case(topic) || p.ko == topic)
            .map(|p| format!("{}. {}", p.introduction(), p.detail)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn public_names_resolve_to_registered_residents() {
        let mut seen = std::collections::HashSet::new();
        for p in &LORE.people {
            assert!(crate::shop_info::is_townsperson(&p.name), "{}", p.name);
            assert!(seen.insert(p.name.to_lowercase()) && seen.insert(p.ko.clone()));
            assert_eq!(info(&p.name), info(&p.ko));
            assert!(people().contains(&p.introduction()));
        }
        assert!(info("world").unwrap().starts_with(summary()));
        assert!(!people().contains("Matters of the Heart"));
    }
}
