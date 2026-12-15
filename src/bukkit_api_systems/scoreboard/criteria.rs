use super::RenderType;
use std::borrow::Cow;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Criteria(Cow<'static, str>);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum StatisticTarget<'a> {
    Block(&'a str),
    Item(&'a str),
    Entity(&'a str),
}

impl Criteria {
    pub fn create(name: impl Into<String>) -> Self {
        Self(Cow::Owned(name.into()))
    }
    pub fn name(&self) -> &str {
        &self.0
    }
    pub fn is_read_only(&self) -> bool {
        matches!(
            self.name(),
            "health" | "food" | "air" | "armor" | "xp" | "level"
        )
    }
    pub fn default_render_type(&self) -> RenderType {
        if self.name() == "health" {
            RenderType::Hearts
        } else {
            RenderType::Integer
        }
    }
    pub fn statistic(statistic: &str, target: Option<StatisticTarget<'_>>) -> Self {
        let statistic = statistic.to_ascii_lowercase();
        let statistic = statistic.strip_prefix("minecraft:").unwrap_or(&statistic);
        let typed = match (statistic, target) {
            ("mine_block" | "mined", Some(StatisticTarget::Block(key))) => Some(("mined", key)),
            ("break_item" | "broken", Some(StatisticTarget::Item(key))) => Some(("broken", key)),
            ("craft_item" | "crafted", Some(StatisticTarget::Item(key))) => Some(("crafted", key)),
            ("use_item" | "used", Some(StatisticTarget::Item(key))) => Some(("used", key)),
            ("pickup" | "picked_up", Some(StatisticTarget::Item(key))) => Some(("picked_up", key)),
            ("drop" | "dropped", Some(StatisticTarget::Item(key))) => Some(("dropped", key)),
            ("kill_entity" | "killed", Some(StatisticTarget::Entity(key))) => Some(("killed", key)),
            ("entity_killed_by" | "killed_by", Some(StatisticTarget::Entity(key))) => {
                Some(("killed_by", key))
            }
            _ => None,
        };
        if let Some((category, key)) = typed {
            let (_, path) = key.split_once(':').unwrap_or(("minecraft", key));
            return Self::create(format!("minecraft.{category}:minecraft.{path}"));
        }
        let path = match statistic {
            "armor_cleaned" => "clean_armor",
            "banner_cleaned" => "clean_banner",
            "drop_count" => "drop",
            "cake_slices_eaten" => "eat_cake_slice",
            "item_enchanted" => "enchant_item",
            "cauldron_filled" => "fill_cauldron",
            "dispenser_inspected" => "inspect_dispenser",
            "dropper_inspected" => "inspect_dropper",
            "hopper_inspected" => "inspect_hopper",
            "beacon_interaction" => "interact_with_beacon",
            "brewingstand_interaction" => "interact_with_brewingstand",
            "crafting_table_interaction" => "interact_with_crafting_table",
            "furnace_interaction" => "interact_with_furnace",
            "chest_opened" => "open_chest",
            "enderchest_opened" => "open_enderchest",
            "shulker_box_opened" => "open_shulker_box",
            "noteblock_played" => "play_noteblock",
            "record_played" => "play_record",
            "play_one_minute" => "play_time",
            "flower_potted" => "pot_flower",
            "sneak_time" => "crouch_time",
            "trapped_chest_triggered" => "trigger_trapped_chest",
            "noteblock_tuned" => "tune_noteblock",
            "cauldron_used" => "use_cauldron",
            "break_item" => "broken",
            "craft_item" => "crafted",
            "drop" => "dropped",
            "kill_entity" => "killed",
            "entity_killed_by" => "killed_by",
            "mine_block" => "mined",
            "pickup" => "picked_up",
            "use_item" => "used",
            _ => statistic,
        };
        Self::create(format!("minecraft.custom:minecraft.{path}"))
    }
}

/// Legacy names for common scoreboard criteria.
pub struct Criterias;

impl Criteria {
    pub const DUMMY: Self = Self(Cow::Borrowed("dummy"));
    pub const TRIGGER: Self = Self(Cow::Borrowed("trigger"));
    pub const DEATH_COUNT: Self = Self(Cow::Borrowed("deathCount"));
    pub const PLAYER_KILL_COUNT: Self = Self(Cow::Borrowed("playerKillCount"));
    pub const TOTAL_KILL_COUNT: Self = Self(Cow::Borrowed("totalKillCount"));
    pub const HEALTH: Self = Self(Cow::Borrowed("health"));
    pub const FOOD: Self = Self(Cow::Borrowed("food"));
    pub const AIR: Self = Self(Cow::Borrowed("air"));
    pub const ARMOR: Self = Self(Cow::Borrowed("armor"));
    pub const XP: Self = Self(Cow::Borrowed("xp"));
    pub const LEVEL: Self = Self(Cow::Borrowed("level"));
    pub const TEAM_KILL_BLACK: Self = Self(Cow::Borrowed("teamkill.black"));
    pub const TEAM_KILL_DARK_BLUE: Self = Self(Cow::Borrowed("teamkill.dark_blue"));
    pub const TEAM_KILL_DARK_GREEN: Self = Self(Cow::Borrowed("teamkill.dark_green"));
    pub const TEAM_KILL_DARK_AQUA: Self = Self(Cow::Borrowed("teamkill.dark_aqua"));
    pub const TEAM_KILL_DARK_RED: Self = Self(Cow::Borrowed("teamkill.dark_red"));
    pub const TEAM_KILL_DARK_PURPLE: Self = Self(Cow::Borrowed("teamkill.dark_purple"));
    pub const TEAM_KILL_GOLD: Self = Self(Cow::Borrowed("teamkill.gold"));
    pub const TEAM_KILL_GRAY: Self = Self(Cow::Borrowed("teamkill.gray"));
    pub const TEAM_KILL_DARK_GRAY: Self = Self(Cow::Borrowed("teamkill.dark_gray"));
    pub const TEAM_KILL_BLUE: Self = Self(Cow::Borrowed("teamkill.blue"));
    pub const TEAM_KILL_GREEN: Self = Self(Cow::Borrowed("teamkill.green"));
    pub const TEAM_KILL_AQUA: Self = Self(Cow::Borrowed("teamkill.aqua"));
    pub const TEAM_KILL_RED: Self = Self(Cow::Borrowed("teamkill.red"));
    pub const TEAM_KILL_LIGHT_PURPLE: Self = Self(Cow::Borrowed("teamkill.light_purple"));
    pub const TEAM_KILL_YELLOW: Self = Self(Cow::Borrowed("teamkill.yellow"));
    pub const TEAM_KILL_WHITE: Self = Self(Cow::Borrowed("teamkill.white"));
    pub const KILLED_BY_TEAM_BLACK: Self = Self(Cow::Borrowed("killedByTeam.black"));
    pub const KILLED_BY_TEAM_DARK_BLUE: Self = Self(Cow::Borrowed("killedByTeam.dark_blue"));
    pub const KILLED_BY_TEAM_DARK_GREEN: Self = Self(Cow::Borrowed("killedByTeam.dark_green"));
    pub const KILLED_BY_TEAM_DARK_AQUA: Self = Self(Cow::Borrowed("killedByTeam.dark_aqua"));
    pub const KILLED_BY_TEAM_DARK_RED: Self = Self(Cow::Borrowed("killedByTeam.dark_red"));
    pub const KILLED_BY_TEAM_DARK_PURPLE: Self = Self(Cow::Borrowed("killedByTeam.dark_purple"));
    pub const KILLED_BY_TEAM_GOLD: Self = Self(Cow::Borrowed("killedByTeam.gold"));
    pub const KILLED_BY_TEAM_GRAY: Self = Self(Cow::Borrowed("killedByTeam.gray"));
    pub const KILLED_BY_TEAM_DARK_GRAY: Self = Self(Cow::Borrowed("killedByTeam.dark_gray"));
    pub const KILLED_BY_TEAM_BLUE: Self = Self(Cow::Borrowed("killedByTeam.blue"));
    pub const KILLED_BY_TEAM_GREEN: Self = Self(Cow::Borrowed("killedByTeam.green"));
    pub const KILLED_BY_TEAM_AQUA: Self = Self(Cow::Borrowed("killedByTeam.aqua"));
    pub const KILLED_BY_TEAM_RED: Self = Self(Cow::Borrowed("killedByTeam.red"));
    pub const KILLED_BY_TEAM_LIGHT_PURPLE: Self = Self(Cow::Borrowed("killedByTeam.light_purple"));
    pub const KILLED_BY_TEAM_YELLOW: Self = Self(Cow::Borrowed("killedByTeam.yellow"));
    pub const KILLED_BY_TEAM_WHITE: Self = Self(Cow::Borrowed("killedByTeam.white"));
}

impl Criterias {
    pub const HEALTH: &'static str = "health";
    pub const PLAYER_KILLS: &'static str = "playerKillCount";
    pub const TOTAL_KILLS: &'static str = "totalKillCount";
    pub const DEATHS: &'static str = "deathCount";
}
