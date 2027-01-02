use super::*;
use onlinerpg_shared::ability::BATTLE_HYMN_SPEED_MULT;
use onlinerpg_shared::inventory::ItemInstance;

fn item_status(item: &ItemInstance) -> &'static str {
    match (item.locked, item.lent) {
        (true, true) => " [locked] [lent]",
        (true, false) => " [locked]",
        (false, true) => " [lent]",
        (false, false) => "",
    }
}

pub struct BuffAbility {
    pub tag: &'static str,
    pub name: &'static str,
    pub requires: &'static str,
    pub equipment: &'static str,
}

pub fn buff_ability(ability: AbilityId) -> Option<BuffAbility> {
    match ability {
        AbilityId::GuardianWard => Some(BuffAbility {
            tag: "GuardianWard",
            name: "Guardian Ward",
            requires: "a living, unmounted Knight with an MP pool",
            equipment: "a one-handed sword or mace and an off-hand shield",
        }),
        AbilityId::Rage => Some(BuffAbility {
            tag: "Rage",
            name: "Rage",
            requires: "a living, unmounted Barbarian",
            equipment: "a melee weapon in your main hand",
        }),
        AbilityId::PrimalRoar => Some(BuffAbility {
            tag: "PrimalRoar",
            name: "Primal Roar",
            requires: "a living, unmounted Caveman",
            equipment: "nothing",
        }),
        AbilityId::ValhallaCharge => Some(BuffAbility {
            tag: "ValhallaCharge",
            name: "Valhalla Charge",
            requires: "a living, unmounted Valkyrie and a living monster target on your floor",
            equipment: "a one-handed sword or spear in your main hand",
        }),
        AbilityId::HealingPrayer => Some(BuffAbility {
            tag: "HealingPrayer",
            name: "Healing Prayer",
            requires: "a living, unmounted Priest and a living player or undead monster target in sight on your floor",
            equipment: "nothing",
        }),
        AbilityId::BattleHymn => Some(BuffAbility {
            tag: "BattleHymn",
            name: "Battle Hymn",
            requires: "a living, unmounted Bard",
            equipment: "an instrument in your bag or hands",
        }),
        AbilityId::Auscultation => Some(BuffAbility {
            tag: "Inspect",
            name: "Auscultation",
            requires: "a living, unmounted character with a living target within 2m on your floor and no wall between you",
            equipment: "a stethoscope in your neck slot",
        }),
        _ => None,
    }
}

/// Exact only when the server disclosed `max_health`; otherwise alive or dead.
pub fn hp_text(health: u32, max_health: u32) -> String {
    if max_health > 0 {
        format!("HP {health}/{max_health}")
    } else if health > 0 {
        "alive (HP hidden)".to_string()
    } else {
        "dead".to_string()
    }
}

impl SharedState {
    fn ability_readiness(
        &self,
        player: &Player,
        ability: AbilityId,
        missing_gear: Option<&'static str>,
    ) -> std::borrow::Cow<'static, str> {
        use std::borrow::Cow;
        if player.health == 0 {
            return Cow::Borrowed("respawn first");
        }
        if player.is_mounted() {
            return Cow::Borrowed("dismount first");
        }
        if let Some(reason) = missing_gear {
            return Cow::Borrowed(reason);
        }
        let wait = self.ability_wait(ability);
        if !wait.is_zero() {
            return Cow::Owned(format!("ready in {:.1}s", wait.as_secs_f32()));
        }
        let mana_cost = ability.mana_cost();
        if mana_cost == 0 {
            return Cow::Borrowed("ready");
        }
        match self.self_mana {
            Some((mana, _)) if mana >= mana_cost => Cow::Borrowed("ready"),
            Some(_) => Cow::Borrowed("not enough MP"),
            None => Cow::Borrowed("waiting for MP state"),
        }
    }

    fn buff_ability_status(
        &self,
        player: &Player,
        ability: AbilityId,
        missing_gear: Option<&'static str>,
    ) -> (
        std::borrow::Cow<'static, str>,
        std::borrow::Cow<'static, str>,
    ) {
        use std::borrow::Cow;
        let readiness = self.ability_readiness(player, ability, missing_gear);
        let remaining = self.buff_remaining(ability);
        let buff = if remaining.is_zero() {
            Cow::Borrowed("not active")
        } else {
            Cow::Owned(format!("active for {:.1}s", remaining.as_secs_f32()))
        };
        (readiness, buff)
    }

    /// Whether `health` values for this player arrive exact.
    pub fn knows_hp_of(&self, player_id: &PlayerId) -> bool {
        self.self_player_id.as_ref() == Some(player_id)
            || self
                .nearby_players
                .get(player_id)
                .is_some_and(|p| p.max_health > 0)
    }

    /// Party members' exact HP stands in for a hidden nearby value.
    fn player_hp_text(&self, player: &Player) -> String {
        match self.party_members.iter().find(|m| m.id == player.id) {
            Some(member) if player.max_health == 0 && member.max_hp > 0 => {
                hp_text(member.hp, member.max_hp)
            }
            _ => hp_text(player.health, player.max_health),
        }
    }

    pub fn main_hand_def(&self) -> Option<&'static crate::item_defs::ItemDef> {
        self.self_equipped
            .get(&onlinerpg_shared::inventory::EquipSlot::MainHand)
            .and_then(|item| crate::item_defs::get(&item.item_def_id))
    }

    pub(super) fn main_hand_weapon(&self) -> Option<&'static crate::item_defs::ItemDef> {
        self.main_hand_def()
            .filter(|def| def.category.as_deref() == Some("weapon"))
    }

    pub fn attack_interval(&self) -> std::time::Duration {
        self.main_hand_weapon()
            .and_then(|def| def.attack_interval_ms)
            .map_or(self.attack_cooldown, std::time::Duration::from_millis)
    }

    /// Closes to arm's reach under a blindfold; telepathy is not tracked
    /// here, and standing closer than a bow needs costs nothing.
    pub fn attack_approach_range(&self) -> f32 {
        let melee = onlinerpg_shared::reach::PLAYER_MELEE_REACH_METERS;
        let blind = self
            .self_equipped
            .get(&onlinerpg_shared::inventory::EquipSlot::Head)
            .and_then(|item| crate::item_defs::get(&item.item_def_id))
            .is_some_and(|def| def.covers_eyes());
        let range = self
            .main_hand_weapon()
            .and_then(|def| def.range)
            .unwrap_or(melee);
        if blind {
            range.min(melee)
        } else {
            range
        }
    }

    pub fn attack_reach(&self) -> f32 {
        self.attack_approach_range() + onlinerpg_shared::reach::REACH_SLACK_METERS
    }

    pub fn live_monster(&self, monster_id: &str) -> Option<&Monster> {
        self.nearby_monsters
            .get(monster_id)
            .filter(|m| !m.is_dead())
    }

    pub fn monster_alive(&self, monster_id: &str) -> bool {
        self.live_monster(monster_id).is_some()
    }

    pub fn within_attack_reach(&self, monster_id: &str) -> bool {
        let Some(me) = self.self_player.as_ref() else {
            return false;
        };
        let Some(monster) = self.live_monster(monster_id) else {
            return false;
        };
        let floor = self.passability_floor();
        if floor != onlinerpg_shared::dungeon::passability_floor_for_level(monster.floor_level) {
            return false;
        }
        let reach = self.attack_reach();
        let target = self.monster_reach_point(monster);
        me.position.dist_xz_sq(&target) <= reach * reach
            && !self.attack_line_blocked_on_floor(me.position, target, floor)
    }

    /// Where the server measures our reach: beside a solid body, else the centre.
    pub(super) fn monster_reach_point(&self, monster: &Monster) -> Position {
        let Some(me) = self.self_player.as_ref() else {
            return monster.position;
        };
        onlinerpg_shared::monster_body::reach_point(
            crate::monster_defs::body_footprint(&monster.monster_type),
            monster.position,
            monster.rotation,
            &me.position,
        )
    }

    /// Current game time snapshot for schedule resolution.
    pub fn time_context(
        &self,
    ) -> (
        Option<onlinerpg_shared::schedule::SchedulePeriod>,
        Option<u32>,
        Option<u32>,
        Option<bool>,
    ) {
        (
            self.schedule_period,
            self.game_hour,
            self.game_minute,
            // A played-out meeting stops matching; the NPC goes home.
            self.is_serin_dark_day.filter(|_| !self.meeting_done()),
        )
    }

    /// This agent's own laid-out stall, if one is out.
    pub fn own_stall(&self) -> Option<&onlinerpg_shared::stall::Stall> {
        self.self_player_id
            .and_then(|id| self.stalls.values().find(|s| s.owner == id))
    }

    /// The storey of the building standing at `(x, z)` on `floor_level`,
    /// named; `None` outdoors or underground.
    pub fn storey_at(&self, x: f32, z: f32, floor_level: i8) -> Option<&'static str> {
        let floor = u8::try_from(floor_level).ok()?;
        let world = self.world_cache.read().unwrap();
        world.is_indoors(x, z, floor).then(|| storey_name(floor))
    }

    fn indoor_floor(&self, position: &Position) -> Option<&'static str> {
        self.storey_at(position.x, position.z, self.self_floor_level)
    }

    /// Your own furniture pose and the free chairs around you.
    fn format_seating(&self, lines: &mut Vec<String>) {
        const LISTED_CHAIRS: usize = 6;
        match self.own_furniture() {
            Some((super::SIT_OBJECT_TYPE, id)) => {
                lines.push(format!("You are seated on chair {id}; stand to get up"));
            }
            Some((kind, _)) => lines.push(format!(
                "You are resting on the {}; stand to get up",
                kind.trim_start_matches("furniture_").replace('_', " ")
            )),
            None => {}
        }
        let listed: Vec<String> = self
            .free_chairs_in_sight()
            .iter()
            .take(LISTED_CHAIRS)
            .map(|c| format!("{} at ({:.1}, {:.1})", c.id, c.x, c.z))
            .collect();
        if !listed.is_empty() {
            lines.push(format!(
                "Free chairs (sit with chair_id): {}",
                listed.join(", ")
            ));
        }
    }

    pub fn wears_stethoscope(&self) -> bool {
        onlinerpg_shared::inventory::wears_stethoscope(&self.self_equipped)
    }

    pub fn format_world_state(&self) -> String {
        self.render_world_state(true, &mut Default::default())
    }

    pub fn take_world_state(&mut self, full: bool) -> String {
        let mut facilities = notice_board::Facilities::default();
        facilities.floor = self.self_floor_level;
        let view = self.render_world_state(full, &mut facilities);
        self.facilities = facilities;
        view
    }

    fn render_world_state(&self, full: bool, facilities: &mut notice_board::Facilities) -> String {
        let mut lines = Vec::new();

        if let Some(ref p) = self.self_player {
            let mount = p
                .mount
                .map_or("", onlinerpg_shared::mount::MountKind::status_tag);
            let pet = p
                .pet
                .as_ref()
                .map(|p| format!(" [pet: {} ({})]", p.name, p.kind.label()))
                .unwrap_or_default();
            lines.push(format!(
                "You: {} Lv.{} {:?} HP {}/{} at ({:.1}, {:.1}, {:.1}){mount}{pet}",
                p.name,
                p.level,
                p.class,
                p.health,
                p.max_health,
                p.position.x,
                p.position.y,
                p.position.z
            ));
            if !p.is_official_npc {
                lines.push(self.format_compass_line(p.rotation));
            }
            if let Some(floor) = self.indoor_floor(&p.position) {
                lines.push(format!("You are indoors ({floor})"));
            }
            if !p.is_official_npc {
                self.format_seating(&mut lines);
            }
            if p.health == 0 {
                let mut line = String::from(
                    "You are DEFEATED (HP 0). You do NOT recover on your own and most \
                     actions stay blocked. Respawn now with {\"type\": \"respawn\"} — \
                     the death penalty was already paid when you fell; respawning \
                     costs nothing more.",
                );
                if let Some(opts) = &self.respawn_options {
                    let maid = |on| if on { ", maid on shift" } else { "" };
                    let mut choices = Vec::new();
                    if opts.estate {
                        choices.push(format!(
                            "\"estate\" (your estate{})",
                            maid(opts.estate_maid)
                        ));
                    }
                    if opts.family_seat {
                        choices.push(format!(
                            "\"family\" (family seat{})",
                            maid(opts.family_seat_maid)
                        ));
                    }
                    if let Some(nearby) = &opts.nearby {
                        choices.push(format!(
                            "\"nearby\" ({}'s shelter, {:.0}m{})",
                            nearby.name,
                            nearby.distance_m,
                            maid(opts.nearby_maid)
                        ));
                    }
                    if !choices.is_empty() {
                        line.push_str(" Open aid cots (add \"at\"): ");
                        line.push_str(&choices.join("; "));
                        line.push('.');
                    }
                }
                lines.push(line);
            }
        }
        if let Some(line) = self.format_dungeon_state() {
            lines.push(line);
        }
        if self.self_floor_level >= 0
            && self
                .self_player
                .as_ref()
                .is_some_and(|p| !p.is_official_npc)
        {
            self.push_town_places(&mut lines);
        }
        if let Some(marker) = self.active_watch_marker() {
            lines.push(format!(
                "[Marker] {}",
                self.format_marker_location(marker.x, marker.z, marker.floor_level)
            ));
        }
        if let Some((mana, max_mana)) = self.self_mana {
            lines.push(format!("MP: {mana}/{max_mana}"));
        }
        if let Some(trade) = self.format_player_trade() {
            lines.push(trade);
        }
        if let Some(player) = self
            .self_player
            .as_ref()
            .filter(|player| player.class == onlinerpg_shared::CharacterClass::Rogue)
        {
            let dagger_equipped = self
                .main_hand_def()
                .is_some_and(|def| def.weapon_type.as_deref() == Some("dagger"));
            let wait = self.double_slash_wait().max(self.player_attack_wait());
            let readiness = if player.health == 0 {
                "respawn first".to_string()
            } else if !dagger_equipped {
                "missing dagger".to_string()
            } else if player.is_mounted() || player.object_type.is_some() {
                "dismount or leave your current pose first".to_string()
            } else if !wait.is_zero() {
                format!("ready in {:.1}s", wait.as_secs_f32())
            } else {
                "ready".to_string()
            };
            lines.push(format!("Double Slash: {readiness}."));
        }
        if let Some(player) = self
            .self_player
            .as_ref()
            .filter(|player| player.class == onlinerpg_shared::CharacterClass::Knight)
        {
            let main = self.main_hand_def();
            let off = self
                .self_equipped
                .get(&onlinerpg_shared::inventory::EquipSlot::OffHand)
                .and_then(|item| crate::item_defs::get(&item.item_def_id));
            let weapon = main.is_some_and(|def| {
                matches!(def.weapon_type.as_deref(), Some("sword" | "mace")) && !def.is_two_handed()
            });
            let shield = off.is_some_and(|def| def.armor_type.as_deref() == Some("shield"));
            let missing = match (weapon, shield) {
                (true, true) => None,
                (true, false) => Some("missing shield"),
                (false, true) => Some("missing sword or mace"),
                (false, false) => Some("missing weapon and shield"),
            };
            let (readiness, buff) =
                self.buff_ability_status(player, AbilityId::GuardianWard, missing);
            let mana_cost = AbilityId::GuardianWard.mana_cost();
            lines.push(format!(
                "Guardian Ward: {readiness}. Your ward: {buff}. Cost: {mana_cost} MP."
            ));
        }
        if let Some(player) = self
            .self_player
            .as_ref()
            .filter(|player| player.class == onlinerpg_shared::CharacterClass::Barbarian)
        {
            let equipped = self.main_hand_def().is_some_and(|def| {
                matches!(
                    def.weapon_type.as_deref(),
                    Some("sword" | "great_sword" | "axe" | "mace" | "club" | "spear" | "dagger")
                )
            });
            let (readiness, buff) = self.buff_ability_status(
                player,
                AbilityId::Rage,
                (!equipped).then_some("missing melee weapon"),
            );
            let mana_cost = AbilityId::Rage.mana_cost();
            lines.push(format!(
                "Rage: {readiness}. Your rage: {buff}. Cost: {mana_cost} MP."
            ));
        }
        if let Some(player) = self
            .self_player
            .as_ref()
            .filter(|player| player.class == onlinerpg_shared::CharacterClass::Caveman)
        {
            let readiness = self.ability_readiness(player, AbilityId::PrimalRoar, None);
            let mana_cost = AbilityId::PrimalRoar.mana_cost();
            let temp = self.self_temp_health;
            lines.push(format!(
                "Primal Roar: {readiness}. Your temporary HP: {temp}. Cost: {mana_cost} MP."
            ));
        }
        if let Some(player) = self
            .self_player
            .as_ref()
            .filter(|player| player.class == onlinerpg_shared::CharacterClass::Valkyrie)
        {
            let equipped = self.main_hand_def().is_some_and(|def| {
                matches!(def.weapon_type.as_deref(), Some("sword" | "spear"))
                    && !def.is_two_handed()
            });
            let readiness = self.ability_readiness(
                player,
                AbilityId::ValhallaCharge,
                (!equipped).then_some("missing one-handed sword or spear"),
            );
            let mana_cost = AbilityId::ValhallaCharge.mana_cost();
            lines.push(format!(
                "Valhalla Charge: {readiness}. Cost: {mana_cost} MP."
            ));
        }
        if let Some(player) = self
            .self_player
            .as_ref()
            .filter(|player| player.class == onlinerpg_shared::CharacterClass::Priest)
        {
            let readiness = self.ability_readiness(player, AbilityId::HealingPrayer, None);
            let mana_cost = AbilityId::HealingPrayer.mana_cost();
            lines.push(format!(
                "Healing Prayer: {readiness}. Cost: {mana_cost} MP."
            ));
        }
        let speed_percent = ((BATTLE_HYMN_SPEED_MULT - 1.0) * 100.0).round();
        if let Some(player) = self
            .self_player
            .as_ref()
            .filter(|player| player.class == onlinerpg_shared::CharacterClass::Bard)
        {
            let readiness = self.ability_readiness(
                player,
                AbilityId::BattleHymn,
                (!self.holds_instrument()).then_some("missing instrument"),
            );
            let wait = self.ability_wait(AbilityId::BattleHymn);
            let performing = player.object_type.as_deref() == Some(MUSIC_EMOTE);
            // The cast runs as the cooldown, so a wait while strumming is the hymn.
            let status = if performing && !wait.is_zero() {
                std::borrow::Cow::Owned(format!(
                    "playing; done in {:.1}s if you keep still",
                    wait.as_secs_f32()
                ))
            } else {
                readiness
            };
            let mana_cost = AbilityId::BattleHymn.mana_cost();
            lines.push(format!("Battle Hymn: {status}. Cost: {mana_cost} MP."));
        }
        let left = self.buff_remaining(AbilityId::BattleHymn);
        if !left.is_zero() {
            lines.push(format!(
                "Battle Hymn: you move and attack {speed_percent}% faster for {}s more.",
                left.as_secs()
            ));
        }
        if let Some(player) = self
            .self_player
            .as_ref()
            .filter(|_| !self.dialogue_only() && self.wears_stethoscope())
        {
            let readiness = self.ability_readiness(player, AbilityId::Auscultation, None);
            lines.push(format!("Auscultation (stethoscope): {readiness}."));
        }
        if let Some((satiation, state)) = self.self_hunger {
            let mut line = format!("Hunger: {state:?} ({satiation}/1000)");
            if !self.self_debuffs.is_empty() {
                line.push_str(&format!(", debuffs: {}", self.self_debuffs.join(", ")));
            }
            lines.push(line);
        }
        if let Some(p) = &self.self_player {
            let nearest_fire = self
                .campfires
                .values()
                .filter(|c| c.floor_level == p.floor_level)
                .map(|c| c.position.dist_xz_sq(&p.position))
                .min_by(f32::total_cmp);
            if let Some(d2) = nearest_fire {
                lines.push(format!(
                    "Campfire nearby: {:.1}m away (use a raw fish within 3m to grill it)",
                    d2.sqrt()
                ));
            }
            if let Some(own_stall) = self.own_stall() {
                lines.push(format!(
                    "Your stall is laid out {:.1}m away",
                    own_stall.position.dist_xz_sq(&p.position).sqrt()
                ));
            }
        }
        if let Some(gold) = self.self_gold {
            lines.push(format!(
                "Your gold: {}",
                crate::shop_info::format_price(gold)
            ));
        }
        self.format_stalls(&mut lines);
        self.format_notice_boards(&mut lines, full, facilities);
        self.format_mailboxes(&mut lines, full, facilities);
        self.format_family_chests(&mut lines);
        if !self.self_bag.is_empty() {
            use std::fmt::Write as _;
            let mut bag = String::from("Your bag: ");
            for (index, item) in self.self_bag.iter().enumerate() {
                if index > 0 {
                    bag.push_str(", ");
                }
                bag.push_str(&item.item_def_id);
                if item.quantity > 1 {
                    let _ = write!(bag, " x{}", item.quantity);
                }
                bag.push_str(item_status(item));
            }
            lines.push(bag);
        }
        if !self.self_equipped.is_empty() {
            let mut worn: Vec<String> = self
                .self_equipped
                .iter()
                .map(|(slot, i)| format!("{}: {}{}", slot.as_str(), i.item_def_id, item_status(i)))
                .collect();
            worn.sort();
            lines.push(format!("You are wearing: {}", worn.join(", ")));
        }
        if !self.self_titles.is_empty() {
            let shown = self.self_player.as_ref().and_then(|me| me.title.as_deref());
            let list: Vec<String> = self
                .self_titles
                .iter()
                .enumerate()
                .map(|(i, id)| {
                    let mark = if shown == Some(id.as_str()) {
                        " (shown)"
                    } else {
                        ""
                    };
                    let bonus = match crate::title_defs::title_str_bonus(id) {
                        0 => String::new(),
                        n => format!(" [STR +{n} while shown]"),
                    };
                    format!(
                        "{}. {}{bonus}{mark}",
                        i + 1,
                        crate::title_defs::title_name(id)
                    )
                })
                .collect();
            lines.push(format!(
                "Your titles: {} — say \"/title N\" to show one, \"/title off\" to hide",
                list.join("; ")
            ));
        }
        if !self.bookmarks.is_empty() {
            lines.push(format!(
                "Your teleport bookmarks: {}",
                self.format_bookmarks()
            ));
        }
        if let Some(def) = self.worn_teleport_control() {
            lines.push(format!(
                "Your worn {} lets a plain Scroll of Teleportation go to a bookmark",
                def.name
            ));
        }
        // Data only — what to do with the list is the role template's call
        // (bard.txt: prefer something fresh, unless a listener asks again).
        if self.plays_music && !self.recent_songs.is_empty() {
            let list: Vec<&str> = self.recent_songs.iter().map(String::as_str).collect();
            lines.push(format!(
                "Songs you played recently, oldest first: {}",
                list.join(", ")
            ));
        }
        if !self.song_requests.is_empty() {
            let requests: Vec<_> = self
                .song_requests
                .iter()
                .take(10)
                .map(|(requester, track)| format!("\"{track}\" for {requester}"))
                .collect();
            lines.push(format!(
                "Tip-hat song queue ({} pending, played automatically in order before any other song or tale): {}",
                self.song_requests.len(), requests.join("; ")
            ));
        }

        if !self.party_members.is_empty() {
            let names: Vec<String> = self
                .party_members
                .iter()
                .map(|m| {
                    let leader = if Some(m.id) == self.party_leader {
                        " (leader)"
                    } else {
                        ""
                    };
                    format!("{}{leader} {}", m.name, hp_text(m.hp, m.max_hp))
                })
                .collect();
            lines.push(format!("Your party: {}", names.join(", ")));
        }
        for invite in self.live_party_invites() {
            lines.push(format!(
                "Pending party invite from {} — answer with party_accept or party_decline",
                invite.inviter_name
            ));
        }
        for summon in self.live_party_summons() {
            lines.push(format!(
                "{} calls you to their side, or to their dungeon's entrance if underground (summoning scroll) — answer with summon_accept or summon_decline",
                summon.caster_name
            ));
        }
        for request in self.live_friend_requests() {
            lines.push(format!(
                "Pending friend request from {} — answer with friend_accept or friend_decline",
                request.requester_name
            ));
        }
        if !self.friends.is_empty() {
            let names: Vec<&str> = self.friends.iter().map(|f| f.name.as_str()).collect();
            lines.push(format!("Your friends: {}", names.join(", ")));
        }
        self.format_family(&mut lines);
        if let Some(offer) = self.pushed_trade.as_ref().filter(|t| t.is_live()) {
            let name = &offer.merchant_name;
            lines.push(format!(
                "{name}'s trade window is open on your screen — buy, sell, or decline_trade"
            ));
        }

        // Nearby players (exclude self and humans beyond the sight radius)
        let sp = self.self_player.as_ref();
        let index = self.pricing.as_ref().map_or(100, |p| p.index_percent);
        let townsperson = sp.is_some_and(|p| p.is_official_npc);
        for (_, p) in self.players_in_my_space() {
            if self.self_player_id.as_ref() == Some(&p.id) {
                continue;
            }
            let npc_tag = match (p.is_official_npc, townsperson, p.rank.as_deref()) {
                (false, ..) => String::new(),
                (true, false, _) => " (NPC)".to_string(),
                (true, true, Some(rank)) => format!(" (NPC) [townsperson, {rank}]"),
                (true, true, None) => " (NPC) [townsperson]".to_string(),
            };
            let favor_tag = match self.favor.get(&p.name) {
                Some(v) if !p.is_official_npc && *v != 0 => format!(" (favor {v:+})"),
                _ => String::new(),
            };
            lines.push(format!(
                "Player: {}{npc_tag}{favor_tag} Lv.{} {} at ({:.1}, {:.1}, {:.1})",
                p.name,
                p.level,
                self.player_hp_text(p),
                p.position.x,
                p.position.y,
                p.position.z
            ));
            if let Some(title) = p.title.as_deref() {
                lines.push(format!(
                    "  Title: \"{}\"",
                    crate::title_defs::title_name(title)
                ));
            }
            if let Some(family) = p.family.as_deref() {
                lines.push(format!("  Family: {family}"));
            }
            if p.is_official_npc {
                if let Some(shop) = crate::shop_info::shop_line_for(&p.name, index) {
                    lines.push(shop);
                }
                if let Some(salon) = crate::salon_info::salon_hint_line_for(&p.name) {
                    lines.push(salon.to_string());
                }
                if crate::shop_info::npc_by_id(onlinerpg_shared::pawnshop::PAWNBROKER)
                    .is_some_and(|npc| npc.npc_name == p.name)
                {
                    lines.push(super::pawnshop::HINT.to_string());
                }
            }
        }

        if !self.dialogue_only() {
            use std::fmt::Write as _;
            let priest = sp.is_some_and(|p| p.class == onlinerpg_shared::CharacterClass::Priest);
            for m in self.monsters_on_my_floor() {
                let mut line = String::with_capacity(96);
                let _ = write!(
                    line,
                    "Monster: {} [{}]",
                    crate::monster_defs::monster_name(&m.monster_type),
                    m.id,
                );
                if priest && crate::monster_defs::is_undead(&m.monster_type) {
                    line.push_str(" (undead)");
                }
                let _ = write!(
                    line,
                    " {} state={}",
                    hp_text(m.health, m.max_health),
                    m.state
                );
                if !m.is_dead() {
                    if m.dormant {
                        line.push_str(" (dormant)");
                    }
                    match self.monster_chasing.get(&m.id) {
                        Some(pid) if self.self_player_id == Some(*pid) => {
                            line.push_str(" chasing you");
                        }
                        Some(pid) => {
                            let _ = write!(line, " chasing {}", self.visible_name(pid));
                        }
                        None => {}
                    }
                }
                let _ = write!(
                    line,
                    " at ({:.1}, {:.1}, {:.1})",
                    m.position.x, m.position.y, m.position.z
                );
                if let Some(me) = sp {
                    let d = crate::geom::PlanarDelta::between(&me.position, &m.position).dist;
                    let _ = write!(line, ", {d:.0}m away");
                }
                lines.push(line);
            }
        }

        // Items on the ground. Drops linger for minutes, so a busy hunting
        // ground would otherwise stack dozens of lines into every prompt.
        if let Some(b) = &self.open_bundle {
            let slots = b
                .items
                .iter()
                .map(|i| {
                    format!(
                        "{} +{} x{} [id {}]",
                        i.item_def_id, i.enchant, i.quantity, i.instance_id
                    )
                })
                .collect::<Vec<_>>()
                .join(", ");
            lines.push(format!(
                "Open bundle {} version {}: {slots}",
                b.id, b.version
            ));
        }
        let ground = self.ground_items_in_sight();
        let hidden = ground.len().saturating_sub(MAX_LISTED_GROUND_ITEMS);
        for (d_sq, i) in ground.into_iter().take(MAX_LISTED_GROUND_ITEMS) {
            let dropped_by = match i.dropped_by.as_ref() {
                Some(id) if self.self_player_id.as_ref() == Some(id) => {
                    ", dropped by you".to_string()
                }
                Some(id) => format!(", dropped by {}", self.visible_name(id)),
                None => String::new(),
            };
            let amount = if i.quantity > 1 {
                format!(" x{}", i.quantity)
            } else {
                String::new()
            };
            let note = if let Some(owner) = self.loot_claimant(i) {
                format!(" — {owner}'s loot for now, leave it")
            } else if crate::item_defs::get(&i.item_def_id).is_some_and(|d| d.is_dungeon_key()) {
                " — DUNGEON KEY, pick it up first".to_string()
            } else {
                String::new()
            };
            lines.push(format!(
                "Item on ground: {}{amount} ({:.1}m away) [id {}]{dropped_by}{note}",
                i.item_def_id,
                d_sq.sqrt(),
                i.instance_id
            ));
        }
        if hidden > 0 {
            lines.push(format!("(and {hidden} more items further away)"));
        }

        // Tip hats within sight on our floor: where to drop coins after a
        // performance. Our own hat is listed too (it shows as yours).
        if let Some(sp) = sp {
            for hat in self.tip_hats.values() {
                if hat.floor_level != sp.floor_level {
                    continue;
                }
                let d_sq = hat.position.dist_xz_sq(&sp.position);
                let whose = if Some(hat.owner) == self.self_player_id {
                    "yours".to_string()
                } else {
                    format!("{}'s — drop coins in it with tip_hat", hat.owner_name)
                };
                lines.push(format!(
                    "Tip hat [id {}] {:.1}m away: {whose}",
                    hat.id,
                    d_sq.sqrt()
                ));
            }
            for meal in self.meals.values() {
                if meal.floor_level != sp.floor_level {
                    continue;
                }
                let d_sq = meal.position.dist_xz_sq(&sp.position);
                let whose = if Some(meal.for_player) == self.self_player_id {
                    if meal.eaten {
                        "served to you".to_string()
                    } else if sp.is_official_npc {
                        "served to you — you eat it on your own once settled in the chair"
                            .to_string()
                    } else {
                        "served to you — eat it with eat_meal".to_string()
                    }
                } else {
                    format!("served to {}", self.visible_name(&meal.for_player))
                };
                let state = if meal.eaten { "Empty plate" } else { "Plate" };
                lines.push(format!(
                    "{state} of {} [id {}] on the table {:.1}m away: {whose}",
                    meal.item_def_id,
                    meal.id,
                    d_sq.sqrt()
                ));
            }
        }

        if lines.is_empty() {
            "No state available yet.".to_string()
        } else {
            lines.join("\n")
        }
    }

    pub fn game_info(&self, topic: Option<&str>) -> String {
        const TOPICS: &str = "Topics: world (history and customs), people (public directory), a name such as Rica or 리카, dungeons (all entrances and depths), places (town shops, staff and hours), time (game clock), skills (your skills), or a skill ID for details.";
        match topic
            .unwrap_or_default()
            .trim()
            .to_ascii_lowercase()
            .as_str()
        {
            "dungeons" | "dungeon" => self
                .dungeon_entrances(None)
                .unwrap_or_else(|| "Dungeon locations unavailable.".into()),
            "places" | "shops" => {
                let mut lines = Vec::new();
                self.push_town_places(&mut lines);
                if lines.is_empty() {
                    "Town locations unavailable.".into()
                } else {
                    lines.join("\n")
                }
            }
            "time" => match (self.game_hour, self.game_minute) {
                (Some(h), Some(m)) => format!("Game time: {h:02}:{m:02}"),
                _ => "Game time unavailable.".into(),
            },
            "" | "help" => TOPICS.into(),
            key => crate::lore::info(key)
                .or_else(|| self.skill_info(key))
                .unwrap_or_else(|| format!("Unknown topic. {TOPICS}")),
        }
    }

    fn push_town_places(&self, lines: &mut Vec<String>) {
        let Some(p) = self.self_player.as_ref() else {
            return;
        };
        self.push_landmarks(lines, &p.position);
        let mut ordered: Vec<(f32, &crate::town_places::TownPlace)> = crate::town_places::all()
            .iter()
            .map(|place| {
                (
                    crate::geom::PlanarDelta::between(&p.position, &place.position()).dist,
                    place,
                )
            })
            .collect();
        ordered.sort_by(|a, b| a.0.total_cmp(&b.0));
        for (dist, place) in ordered {
            let goal = place.position();
            let at = if place.entrance.is_some() {
                "entrance at"
            } else {
                "at"
            };
            lines.push(format!(
                "Place: {} ({}, {}) {at} ({:.1}, {:.1}), {dist:.0}m away — open {}",
                place.name, place.npc, place.summary, goal.x, goal.z, place.hours
            ));
        }
    }
}

/// How a move leaves an upper storey, quoted wherever the LLM is told it is
/// upstairs.
pub const FLOOR_ZERO_HINT: &str =
    "add \"floor\": 0 to your move to reach the outdoors — you take the stairs on your own";

pub fn storey_name(floor: u8) -> &'static str {
    match floor {
        0 => "ground floor",
        1 => "2nd floor",
        2 => "3rd floor",
        _ => "an upper floor",
    }
}
