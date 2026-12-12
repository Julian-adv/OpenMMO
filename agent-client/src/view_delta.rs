use std::collections::HashSet;
use std::fmt::Write as _;

pub const SNAPSHOT_TURNS: u32 = 20;

/// One-shot location hints are emitted on entry and on new mail or posts.
fn hint(line: &str) -> bool {
    line.starts_with("Mailbox at ")
        || line.starts_with("Notice board [")
        || line.starts_with("Family notice board [")
}

fn player_row(line: &str) -> Option<(&str, &str, &str)> {
    let (description, position) = line.strip_prefix("Player: ")?.rsplit_once(" at (")?;
    let (label, _) = description.rsplit_once(" Lv.")?;
    let name = label.split_once(" (").map_or(label, |(name, _)| name);
    Some((name, description, position.strip_suffix(')')?))
}

pub struct VisiblePlayers<'a>(HashSet<&'a str>);

impl<'a> VisiblePlayers<'a> {
    pub fn new(view: &'a str) -> Self {
        Self(
            view.lines()
                .filter_map(player_row)
                .map(|(name, _, _)| name)
                .collect(),
        )
    }

    pub fn covers(&self, event: &str) -> bool {
        let subject = event
            .strip_prefix("[Move] ")
            .and_then(|s| s.split_once(" -> "))
            .or_else(|| {
                event
                    .strip_prefix("[PlayerNearby] ")
                    .and_then(|s| s.split_once(" Lv."))
            });
        subject.is_some_and(|(name, _)| self.0.contains(name))
    }
}

pub fn world_changes(previous: &str, current: &str) -> String {
    line_changes(previous, current, true)
}

pub(crate) fn memory_changes(previous: &str, current: &str) -> String {
    line_changes(previous, current, false)
}

fn line_changes(previous: &str, current: &str, world: bool) -> String {
    if !world && previous == current {
        return String::new();
    }
    let old: HashSet<_> = previous.lines().collect();
    let new: HashSet<_> = current.lines().collect();
    let mut arrivals = HashSet::new();
    let mut moved = HashSet::new();
    if world {
        for line in new.difference(&old) {
            if let Some((_, description, _)) = player_row(line) {
                arrivals.insert(description);
            }
        }
    }

    let mut out = String::new();
    for line in previous.lines() {
        if line.is_empty() || new.contains(line) || (world && hint(line)) {
            continue;
        }
        if let Some((_, description, _)) = player_row(line) {
            if arrivals.contains(description) {
                moved.insert(description);
                continue;
            }
        }
        let _ = writeln!(out, "- {line}");
    }
    for line in current.lines() {
        if line.is_empty() || (old.contains(line) && !(world && hint(line))) {
            continue;
        }
        if let Some((name, description, position)) = player_row(line) {
            if moved.contains(description) {
                let _ = writeln!(out, "[Move] {name} -> ({position})");
                continue;
            }
        }
        let _ = writeln!(out, "+ {line}");
    }
    out
}

#[cfg(test)]
mod tests {
    #[test]
    fn only_world_updates_interpret_location_hints_and_moves() {
        let old = "Mailbox at home\nPlayer: Rose Lv.1 alive at (1, 2, 3)";
        let new = "Mailbox at home\nPlayer: Rose Lv.1 alive at (4, 5, 6)";
        assert_eq!(
            super::world_changes(old, new),
            "+ Mailbox at home\n[Move] Rose -> (4, 5, 6)\n"
        );
        assert_eq!(
            super::memory_changes(old, new),
            "- Player: Rose Lv.1 alive at (1, 2, 3)\n+ Player: Rose Lv.1 alive at (4, 5, 6)\n"
        );
    }

    #[test]
    fn changed_and_departed_lines_are_explicit() {
        let old = "HP 12\nGold 1\nPlayer: Rose\nMailbox at (1,2)";
        assert_eq!(
            super::world_changes(old, "Gold 1\nHP 10"),
            "- HP 12\n- Player: Rose\n+ HP 10\n"
        );
    }
}
