//! Game rules in the default 26.3 feature set. The registry controls both
//! Brigadier argument types and saved value validation. A local game need
//! only copy the current snapshot to observe a consistent set of rules.
mod saved;
pub use saved::SavedRules;

use std::fmt;

/// The two types supported by GameRuleMap.CODEC.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Value {
    Bool(bool),
    Int(i32),
}

impl fmt::Display for Value {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Bool(value) => value.fmt(formatter),
            Self::Int(value) => value.fmt(formatter),
        }
    }
}

impl Value {
    pub fn command_result(self) -> i32 {
        match self {
            Self::Bool(value) => i32::from(value),
            Self::Int(value) => value,
        }
    }
}

macro_rules! game_rules {
    (flags { $($flag:ident $boolean:ident = $default:literal;)* }
     numbers { $($number:ident $int:ident = $initial:literal, $minimum:expr, $maximum:expr;)* }) => {
        /// Stable registry keys, independent of a JVM's map iteration order.
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        pub enum Rule { $($flag,)* $($number,)* }

        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub struct GameRules { $(pub $boolean: bool,)* $(pub $int: i32,)* }

        impl Default for GameRules {
            fn default() -> Self {
                Self { $($boolean: $default,)* $($int: $initial,)* }
            }
        }

        impl Rule {
            pub const ALL: &'static [Self] = &[$(Self::$flag,)* $(Self::$number,)*];

            pub const fn id(self) -> &'static str {
                match self {
                    $(Self::$flag => stringify!($boolean),)*
                    $(Self::$number => stringify!($int),)*
                }
            }

            pub const fn identifier(self) -> &'static str {
                match self {
                    $(Self::$flag => concat!("minecraft:", stringify!($boolean)),)*
                    $(Self::$number => concat!("minecraft:", stringify!($int)),)*
                }
            }

            pub fn by_id(id: &str) -> Option<Self> {
                match id.strip_prefix("minecraft:").unwrap_or(id) {
                    $(stringify!($boolean) => Some(Self::$flag),)*
                    $(stringify!($int) => Some(Self::$number),)*
                    _ => None,
                }
            }

            /// Inclusive integer bounds. Boolean rules have no numeric range.
            pub const fn bounds(self) -> Option<(i32, i32)> {
                match self {
                    $(Self::$flag => None,)*
                    $(Self::$number => Some(($minimum, $maximum)),)*
                }
            }
        }

        impl GameRules {
            pub fn get(&self, rule: Rule) -> Value {
                match rule {
                    $(Rule::$flag => Value::Bool(self.$boolean),)*
                    $(Rule::$number => Value::Int(self.$int),)*
                }
            }

            /// Validate before replacing a field. A repeated value succeeds
            /// here, while the gamerule command reports it as unchanged.
            pub fn set(&mut self, rule: Rule, value: Value) -> Result<(), InvalidValue> {
                if !rule.accepts(value) {
                    return Err(InvalidValue(rule));
                }
                match (rule, value) {
                    $((Rule::$flag, Value::Bool(value)) => self.$boolean = value,)*
                    $((Rule::$number, Value::Int(value)) => self.$int = value,)*
                    _ => unreachable!("validated game rule type"),
                }
                Ok(())
            }
        }
    };
}

// max_minecart_speed requires the minecart improvements experiment.
game_rules! {
    flags {
        AdvanceTime advance_time = true;
        AdvanceWeather advance_weather = true;
        AllowEnteringNetherUsingPortals allow_entering_nether_using_portals = true;
        BlockDrops block_drops = true;
        BlockExplosionDropDecay block_explosion_drop_decay = true;
        CommandBlocksWork command_blocks_work = true;
        CommandBlockOutput command_block_output = true;
        DrowningDamage drowning_damage = true;
        ElytraMovementCheck elytra_movement_check = true;
        EnderPearlsVanishOnDeath ender_pearls_vanish_on_death = true;
        EntityDrops entity_drops = true;
        FallDamage fall_damage = true;
        FireDamage fire_damage = true;
        ForgiveDeadPlayers forgive_dead_players = true;
        FreezeDamage freeze_damage = true;
        GlobalSoundEvents global_sound_events = true;
        ImmediateRespawn immediate_respawn = false;
        KeepInventory keep_inventory = false;
        LavaSourceConversion lava_source_conversion = false;
        LimitedCrafting limited_crafting = false;
        LocatorBar locator_bar = true;
        LogAdminCommands log_admin_commands = true;
        MobDrops mob_drops = true;
        MobExplosionDropDecay mob_explosion_drop_decay = true;
        MobGriefing mob_griefing = true;
        NaturalHealthRegeneration natural_health_regeneration = true;
        PlayerMovementCheck player_movement_check = true;
        ProjectilesCanBreakBlocks projectiles_can_break_blocks = true;
        Pvp pvp = true;
        Raids raids = true;
        ReducedDebugInfo reduced_debug_info = false;
        SendCommandFeedback send_command_feedback = true;
        ShowAdvancementMessages show_advancement_messages = true;
        ShowDeathMessages show_death_messages = true;
        SpawnerBlocksWork spawner_blocks_work = true;
        SpawnMobs spawn_mobs = true;
        SpawnMonsters spawn_monsters = true;
        SpawnPatrols spawn_patrols = true;
        SpawnPhantoms spawn_phantoms = true;
        SpawnWanderingTraders spawn_wandering_traders = true;
        SpawnWardens spawn_wardens = true;
        SpectatorsGenerateChunks spectators_generate_chunks = true;
        SpreadVines spread_vines = true;
        TntExplodes tnt_explodes = true;
        TntExplosionDropDecay tnt_explosion_drop_decay = false;
        UniversalAnger universal_anger = false;
        WaterSourceConversion water_source_conversion = true;
    }
    numbers {
        FireSpreadRadiusAroundPlayer fire_spread_radius_around_player = 128, -1, i32::MAX;
        MaxBlockModifications max_block_modifications = 32768, 1, i32::MAX;
        MaxCommandForks max_command_forks = 65536, 0, i32::MAX;
        MaxCommandSequenceLength max_command_sequence_length = 65536, 0, i32::MAX;
        MaxEntityCramming max_entity_cramming = 24, 0, i32::MAX;
        MaxSnowAccumulationHeight max_snow_accumulation_height = 1, 0, 8;
        PlayersNetherPortalCreativeDelay players_nether_portal_creative_delay = 0, 0, i32::MAX;
        PlayersNetherPortalDefaultDelay players_nether_portal_default_delay = 80, 0, i32::MAX;
        PlayersSleepingPercentage players_sleeping_percentage = 100, 0, i32::MAX;
        RandomTickSpeed random_tick_speed = 3, 0, i32::MAX;
        RespawnRadius respawn_radius = 10, 0, i32::MAX;
    }
}

impl GameRules {
    /// The first flag controls player delivery and the second controls console logging.
    pub(crate) fn admin_feedback(self, command_block: bool) -> (bool, bool) {
        let enabled = !command_block || self.command_block_output;
        (enabled && self.send_command_feedback, enabled && self.log_admin_commands)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InvalidValue(pub Rule);

impl fmt::Display for InvalidValue {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "Invalid value for game rule {}", self.0.id())
    }
}

impl std::error::Error for InvalidValue {}

impl Rule {
    pub fn accepts(self, value: Value) -> bool {
        match (self.bounds(), value) {
            (None, Value::Bool(_)) => true,
            (Some((min, max)), Value::Int(v)) => (min..=max).contains(&v),
            _ => false,
        }
    }

    pub fn parse(self, value: &str) -> Result<Value, InvalidValue> {
        let parsed = if self.bounds().is_some() {
            if value.starts_with('+') {
                return Err(InvalidValue(self));
            }
            value.parse().ok().map(Value::Int)
        } else {
            // Brigadier's StringReader.readBoolean calls readString.
            match value {
                "true" | "\"true\"" | "'true'" => Some(Value::Bool(true)),
                "false" | "\"false\"" | "'false'" => Some(Value::Bool(false)),
                _ => None,
            }
        };
        parsed
            .filter(|&v| self.accepts(v))
            .ok_or(InvalidValue(self))
    }
}
