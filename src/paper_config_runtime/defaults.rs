//! Field names and initializers of the assembled global and world configuration classes.

use super::Node;
use super::schema::{Complex::*, Field, Kind, *};

macro_rules! field {
    (bool, $path:literal, $value:expr) => { Field::new($path, Kind::Bool, || Node::Bool($value)) };
    (int, $path:literal, $value:expr $(, min $min:literal)?) => { Field::new($path, Kind::Int, || Node::Integer($value))$(.min($min))? };
    (float, $path:literal, $value:expr) => { Field::new($path, Kind::Float, || Node::Float($value)) };
    (string, $path:literal, $value:expr) => { Field::new($path, Kind::String, || $value.into()) };
    (component, $path:literal, $value:expr) => { Field::new($path, Kind::Component, || $value.into()) };
    (int_default, $path:literal, $value:expr $(, $modifier:ident $($min:literal)?)?) => { Field::new($path, Kind::IntOr(false), || $value.into())$(.$modifier($($min)?))? };
    (int_disabled, $path:literal, $value:expr $(, min $min:literal)?) => { Field::new($path, Kind::IntOr(true), || $value.into())$(.min($min))? };
    (double_default, $path:literal, $value:expr $(, $modifier:ident)?) => { Field::new($path, Kind::DoubleOr(false), || $value.into())$(.$modifier())? };
    (double_disabled, $path:literal, $value:expr) => { Field::new($path, Kind::DoubleOr(true), || Node::Float($value)) };
    (bool_default, $path:literal, $value:expr) => { Field::new($path, Kind::BoolOr, || $value.into()) };
    (duration, $path:literal, $value:expr) => { Field::new($path, Kind::Duration, || $value.into()) };
    (duration_disabled, $path:literal, $value:expr) => { Field::new($path, Kind::DurationOrDisabled, || $value.into()) };
    (date_pattern, $path:literal, $value:expr) => { Field::new($path, Kind::DatePattern, || $value.into()) };
    (arrow, $path:literal, $value:expr) => { Field::new($path, Kind::Arrow, || $value.into()) };
    (autosave, $path:literal, $value:expr) => { Field::new($path, Kind::Autosave, || $value.into()) };
    (engine, $path:literal, $value:expr) => { Field::new($path, Kind::Engine, || $value.into()) };
    (choice, $path:literal, $value:expr, $choices:expr) => { Field::new($path, Kind::Choice($choices), || $value.into()) };
    (complex, $path:literal, $kind:ident, $value:expr) => { Field::new($path, Kind::Complex($kind), || $value) };
}

pub(super) const GLOBAL: &[Field] = &[
    field!(
        float,
        "chunk-loading-basic.player-max-chunk-send-rate",
        75.0
    ),
    field!(
        float,
        "chunk-loading-basic.player-max-chunk-load-rate",
        100.0
    ),
    field!(
        float,
        "chunk-loading-basic.player-max-chunk-generate-rate",
        -1.0
    ),
    field!(
        bool,
        "chunk-loading-advanced.auto-config-send-distance",
        true
    ),
    field!(
        int,
        "chunk-loading-advanced.player-max-concurrent-chunk-loads",
        0
    ),
    field!(
        int,
        "chunk-loading-advanced.player-max-concurrent-chunk-generates",
        0
    ),
    field!(int, "_version", 31),
    field!(
        component,
        "messages.kick.authentication-servers-down",
        "<lang:multiplayer.disconnect.authservers_down>"
    ),
    field!(
        component,
        "messages.kick.connection-throttle",
        "Connection throttled! Please wait before reconnecting."
    ),
    field!(
        component,
        "messages.kick.flying-player",
        "<lang:multiplayer.disconnect.flying>"
    ),
    field!(
        component,
        "messages.kick.flying-vehicle",
        "<lang:multiplayer.disconnect.flying>"
    ),
    field!(
        component,
        "messages.no-permission",
        "<red>I'm sorry, but you do not have permission to perform this command. Please contact the server administrators if you believe that this is in error."
    ),
    field!(bool, "messages.use-display-name-in-quit-message", false),
    field!(bool, "spark.enabled", true),
    field!(bool, "spark.enable-immediately", false),
    field!(bool, "proxies.bungee-cord.online-mode", true),
    field!(bool, "proxies.velocity.enabled", false),
    field!(bool, "proxies.velocity.online-mode", true),
    field!(string, "proxies.velocity.secret", ""),
    field!(bool, "proxies.proxy-protocol", false),
    field!(bool, "console.enable-brigadier-highlighting", true),
    field!(bool, "console.enable-brigadier-completions", true),
    field!(bool, "console.has-all-permissions", false),
    field!(int, "watchdog.early-warning-every", 5000),
    field!(int, "watchdog.early-warning-delay", 10000),
    field!(int, "spam-limiter.tab-spam-increment", 1),
    field!(int, "spam-limiter.tab-spam-limit", 500),
    field!(int, "spam-limiter.recipe-spam-increment", 1),
    field!(int, "spam-limiter.recipe-spam-limit", 20),
    field!(int_disabled, "spam-limiter.incoming-packet-threshold", 300),
    field!(
        bool,
        "unsupported-settings.allow-unsafe-end-portal-teleportation",
        false
    ),
    field!(
        bool,
        "unsupported-settings.skip-tripwire-hook-placement-validation",
        false
    ),
    field!(
        bool,
        "unsupported-settings.allow-permanent-block-break-exploits",
        false
    ),
    field!(bool, "unsupported-settings.allow-piston-duplication", false),
    field!(
        bool,
        "unsupported-settings.perform-username-validation",
        true
    ),
    field!(bool, "unsupported-settings.allow-headless-pistons", false),
    field!(
        bool,
        "unsupported-settings.skip-vanilla-damage-tick-when-shield-blocked",
        false
    ),
    field!(
        bool,
        "unsupported-settings.update-equipment-on-player-actions",
        true
    ),
    field!(
        complex,
        "unsupported-settings.oversized-item-component-sanitizer",
        Oversized,
        map([("dont-sanitize", strings(&[]))])
    ),
    field!(
        bool,
        "commands.suggest-player-names-when-null-tab-completions",
        true
    ),
    field!(bool, "commands.server-side-dimension-suggestions", true),
    field!(bool, "commands.ride-command-allow-player-as-vehicle", false),
    field!(bool, "time.affects-all-worlds", false),
    field!(bool, "scoreboards.track-plugin-scoreboards", false),
    field!(bool, "scoreboards.save-empty-scoreboard-teams", true),
    field!(int, "chunk-system.io-threads", -1),
    field!(int, "chunk-system.worker-threads", -1),
    field!(int, "item-validation.display-name", 8192),
    field!(int, "item-validation.lore-line", 8192),
    field!(int, "item-validation.book.title", 8192),
    field!(int, "item-validation.book.author", 8192),
    field!(int, "item-validation.book.page", 16384),
    field!(int_disabled, "item-validation.book-size.page-max", 2560),
    field!(float, "item-validation.book-size.total-multiplier", 0.98),
    field!(bool, "item-validation.resolve-selectors-in-books", false),
    field!(
        component,
        "packet-limiter.kick-message",
        "<red><lang:disconnect.exceeded_packet_rate>"
    ),
    field!(
        complex,
        "packet-limiter.all-packets",
        PacketLimit,
        packet(7.0, 500.0, "KICK")
    ),
    field!(
        complex,
        "packet-limiter.overrides",
        PacketOverrides,
        map([("minecraft:place_recipe", packet(4.0, 5.0, "DROP"))])
    ),
    field!(bool, "collisions.enable-player-collisions", true),
    field!(
        bool,
        "collisions.send-full-pos-for-hard-colliding-entities",
        true
    ),
    field!(int, "player-auto-save.rate", -1),
    field!(int, "player-auto-save.max-per-tick", -1),
    field!(int, "misc.chat-threads.chat-executor-core-size", -1),
    field!(int, "misc.chat-threads.chat-executor-max-size", -1),
    field!(int, "misc.max-joins-per-tick", 5),
    field!(int_default, "misc.catchup-ticks", "default", min 0.0),
    field!(bool, "misc.load-permissions-yml-before-plugins", true),
    field!(int, "misc.region-file-cache-size", 256, min 4.0),
    field!(bool, "misc.use-alternative-luck-formula", false),
    field!(bool, "misc.use-dimension-type-for-custom-spawners", false),
    field!(bool, "misc.strict-advancement-dimension-check", false),
    field!(int_default, "misc.compression-level", "default"),
    field!(
        double_default,
        "misc.client-interaction-leniency-distance",
        "default"
    ),
    field!(int_default, "misc.xp-orb-groups-per-area", "default", min 1.0),
    field!(bool, "misc.prevent-negative-villager-demand", false),
    field!(bool, "misc.enable-nether", true),
    field!(int_disabled, "misc.max-tracking-combat-entries", 10240),
    field!(bool, "block-updates.disable-noteblock-updates", false),
    field!(bool, "block-updates.disable-tripwire-updates", false),
    field!(bool, "block-updates.disable-chorus-plant-updates", false),
    field!(bool, "block-updates.disable-mushroom-block-updates", false),
    field!(
        bool,
        "anticheat.obfuscation.items.enable-item-obfuscation",
        false
    ),
    field!(
        complex,
        "anticheat.obfuscation.items.all-models",
        Obfuscation,
        obfuscation("minecraft:lodestone_tracker")
    ),
    field!(
        complex,
        "anticheat.obfuscation.items.model-overrides",
        ModelOverrides,
        map([("minecraft:elytra", obfuscation("minecraft:damage"))])
    ),
    field!(bool, "update-checker.enabled", true),
    field!(int, "threaded-regions.threads", -1),
    field!(int, "threaded-regions.grid-exponent", 4),
    field!(
        choice,
        "threaded-regions.scheduler",
        "AFFINITY",
        &["AFFINITY", "EDF", "WORK_STEALING"]
    ),
];

pub(super) const WORLD: &[Field] = &[
    field!(int, "_version", 31),
    field!(bool, "anticheat.anti-xray.enabled", false),
    field!(engine, "anticheat.anti-xray.engine-mode", 1),
    field!(int, "anticheat.anti-xray.max-block-height", 64),
    field!(int, "anticheat.anti-xray.update-radius", 2),
    field!(bool, "anticheat.anti-xray.lava-obscures", false),
    field!(bool, "anticheat.anti-xray.use-permission", false),
    field!(
        complex,
        "anticheat.anti-xray.hidden-blocks",
        BlockList,
        strings(&[
            "copper_ore",
            "deepslate_copper_ore",
            "raw_copper_block",
            "gold_ore",
            "deepslate_gold_ore",
            "iron_ore",
            "deepslate_iron_ore",
            "raw_iron_block",
            "coal_ore",
            "deepslate_coal_ore",
            "lapis_ore",
            "deepslate_lapis_ore",
            "mossy_cobblestone",
            "obsidian",
            "chest",
            "diamond_ore",
            "deepslate_diamond_ore",
            "redstone_ore",
            "deepslate_redstone_ore",
            "clay",
            "emerald_ore",
            "deepslate_emerald_ore",
            "ender_chest"
        ])
    ),
    field!(
        complex,
        "anticheat.anti-xray.replacement-blocks",
        BlockList,
        strings(&["stone", "oak_planks", "deepslate"])
    ),
    field!(
        bool,
        "entities.mob-effects.spiders-immune-to-poison-effect",
        true
    ),
    field!(
        bool,
        "entities.mob-effects.immune-to-wither-effect.wither",
        true
    ),
    field!(
        bool,
        "entities.mob-effects.immune-to-wither-effect.wither-skeleton",
        true
    ),
    field!(
        bool,
        "entities.armor-stands.do-collision-entity-lookups",
        true
    ),
    field!(bool, "entities.armor-stands.tick", true),
    field!(bool, "entities.markers.tick", true),
    field!(int_default, "entities.sniffer.hatch-time", "default"),
    field!(
        int_default,
        "entities.sniffer.boosted-hatch-time",
        "default"
    ),
    field!(
        arrow,
        "entities.spawning.non-player-arrow-despawn-rate",
        "default"
    ),
    field!(
        arrow,
        "entities.spawning.creative-arrow-despawn-rate",
        "default"
    ),
    field!(
        int_disabled,
        "entities.spawning.max-arrow-despawn-invulnerability",
        200
    ),
    field!(
        bool,
        "entities.spawning.filter-bad-tile-entity-nbt-from-falling-blocks",
        true
    ),
    field!(
        complex,
        "entities.spawning.filtered-entity-tag-nbt-paths",
        NbtPaths,
        strings(&["Pos", "Motion", "sleeping_pos"])
    ),
    field!(
        bool,
        "entities.spawning.disable-mob-spawner-spawn-egg-transformation",
        false
    ),
    field!(bool, "entities.spawning.per-player-mob-spawns", true),
    field!(bool, "entities.spawning.scan-for-legacy-ender-dragon", true),
    field!(
        complex,
        "entities.spawning.spawn-limits",
        SpawnCounts,
        spawn_counts()
    ),
    field!(
        complex,
        "entities.spawning.despawn-ranges",
        DespawnRanges,
        despawn_ranges()
    ),
    field!(
        choice,
        "entities.spawning.despawn-range-shape",
        "ELLIPSOID",
        &["CYLINDER", "ELLIPSOID"]
    ),
    field!(
        complex,
        "entities.spawning.ticks-per-spawn",
        SpawnCounts,
        spawn_counts()
    ),
    field!(
        complex,
        "entities.spawning.despawn-time",
        DespawnTimes,
        map([
            ("snowball", "disabled".into()),
            ("llama_spit", "disabled".into())
        ])
    ),
    field!(
        int_default,
        "entities.spawning.wateranimal-spawn-height.maximum",
        "default"
    ),
    field!(
        int_default,
        "entities.spawning.wateranimal-spawn-height.minimum",
        "default"
    ),
    field!(
        float,
        "entities.spawning.slime-spawn-height.surface-biome.maximum",
        70.0
    ),
    field!(
        float,
        "entities.spawning.slime-spawn-height.surface-biome.minimum",
        50.0
    ),
    field!(
        float,
        "entities.spawning.slime-spawn-height.slime-chunk.maximum",
        40.0
    ),
    field!(
        int,
        "entities.spawning.wandering-trader.spawn-minute-length",
        1200
    ),
    field!(
        int,
        "entities.spawning.wandering-trader.spawn-day-length",
        24000
    ),
    field!(
        int,
        "entities.spawning.wandering-trader.spawn-chance-failure-increment",
        25
    ),
    field!(
        int,
        "entities.spawning.wandering-trader.spawn-chance-min",
        25
    ),
    field!(
        int,
        "entities.spawning.wandering-trader.spawn-chance-max",
        75
    ),
    field!(bool, "entities.spawning.all-chunks-are-slime-chunks", false),
    field!(
        double_default,
        "entities.spawning.skeleton-horse-thunder-spawn-chance",
        "default",
        negative_to_empty
    ),
    field!(
        bool,
        "entities.spawning.iron-golems-can-spawn-in-air",
        false
    ),
    field!(bool, "entities.spawning.count-all-mobs-for-spawning", false),
    field!(
        int_default,
        "entities.spawning.monster-spawn-max-light-level",
        "default",
        negative_to_empty
    ),
    field!(
        choice,
        "entities.spawning.duplicate-uuid.mode",
        "SAFE_REGEN",
        &["SAFE_REGEN", "DELETE", "NOTHING", "WARN"]
    ),
    field!(
        int,
        "entities.spawning.duplicate-uuid.safe-regen-delete-range",
        32
    ),
    field!(
        bool,
        "entities.spawning.alt-item-despawn-rate.enabled",
        false
    ),
    field!(
        complex,
        "entities.spawning.alt-item-despawn-rate.items",
        ItemRates,
        map([("cobblestone", 300.into())])
    ),
    field!(bool, "entities.behavior.disable-chest-cat-detection", false),
    field!(
        bool,
        "entities.behavior.spawner-nerfed-mobs-should-jump",
        false
    ),
    field!(int, "entities.behavior.experience-merge-max-value", -1),
    field!(bool, "entities.behavior.should-remove-dragon", false),
    field!(bool, "entities.behavior.zombies-target-turtle-eggs", true),
    field!(bool, "entities.behavior.piglins-guard-chests", true),
    field!(
        float,
        "entities.behavior.baby-zombie-movement-modifier",
        0.5
    ),
    field!(
        bool,
        "entities.behavior.allow-spider-world-border-climbing",
        true
    ),
    field!(
        complex,
        "entities.behavior.door-breaking-difficulty",
        DoorDifficulty,
        door_difficulty()
    ),
    field!(
        bool,
        "entities.behavior.disable-creeper-lingering-effect",
        false
    ),
    field!(
        bool,
        "entities.behavior.ender-dragons-death-always-places-dragon-egg",
        false
    ),
    field!(
        bool,
        "entities.behavior.phantoms-do-not-spawn-on-creative-players",
        true
    ),
    field!(
        bool,
        "entities.behavior.phantoms-only-attack-insomniacs",
        true
    ),
    field!(int, "entities.behavior.player-insomnia-start-ticks", 72000),
    field!(
        int,
        "entities.behavior.phantoms-spawn-attempt-min-seconds",
        60
    ),
    field!(
        int,
        "entities.behavior.phantoms-spawn-attempt-max-seconds",
        119
    ),
    field!(
        bool,
        "entities.behavior.parrots-are-unaffected-by-player-movement",
        false
    ),
    field!(
        double_default,
        "entities.behavior.zombie-villager-infection-chance",
        "default",
        negative_to_empty
    ),
    field!(
        bool,
        "entities.behavior.mobs-can-always-pick-up-loot.zombies",
        false
    ),
    field!(
        bool,
        "entities.behavior.mobs-can-always-pick-up-loot.skeletons",
        false
    ),
    field!(bool, "entities.behavior.disable-player-crits", false),
    field!(
        bool,
        "entities.behavior.nerf-pigmen-from-nether-portals",
        false
    ),
    field!(
        bool,
        "entities.behavior.only-merge-items-horizontally",
        false
    ),
    field!(bool, "entities.behavior.pillager-patrols.disable", false),
    field!(
        float,
        "entities.behavior.pillager-patrols.spawn-chance",
        0.2
    ),
    field!(
        bool,
        "entities.behavior.pillager-patrols.spawn-delay.per-player",
        false
    ),
    field!(
        int,
        "entities.behavior.pillager-patrols.spawn-delay.ticks",
        12000
    ),
    field!(
        bool,
        "entities.behavior.pillager-patrols.start.per-player",
        false
    ),
    field!(int, "entities.behavior.pillager-patrols.start.day", 5),
    field!(
        bool,
        "entities.behavior.cooldown-failed-beehive-releases",
        true
    ),
    field!(
        int_disabled,
        "entities.behavior.stuck-entity-poi-retry-delay",
        200
    ),
    field!(
        int_disabled,
        "entities.behavior.inactive-mob-goal-selector-throttle-rate",
        "disabled"
    ),
    field!(bool, "entities.tracking-range-y.enabled", false),
    field!(int_default, "entities.tracking-range-y.player", "default"),
    field!(int_default, "entities.tracking-range-y.animal", "default"),
    field!(int_default, "entities.tracking-range-y.monster", "default"),
    field!(int_default, "entities.tracking-range-y.misc", "default"),
    field!(int_default, "entities.tracking-range-y.display", "default"),
    field!(int_default, "entities.tracking-range-y.other", "default"),
    field!(bool, "lootables.auto-replenish", false),
    field!(bool, "lootables.restrict-player-reloot", true),
    field!(
        duration_disabled,
        "lootables.restrict-player-reloot-time",
        "disabled"
    ),
    field!(bool, "lootables.reset-seed-on-fill", true),
    field!(int, "lootables.max-refills", -1),
    field!(duration, "lootables.refresh-min", "12h"),
    field!(duration, "lootables.refresh-max", "2d"),
    field!(
        bool,
        "lootables.retain-unlooted-shulker-box-loot-table-on-non-player-break",
        true
    ),
    field!(int, "max-growth-height.cactus", 3),
    field!(int, "max-growth-height.reeds", 3),
    field!(int, "max-growth-height.bamboo.max", 16),
    field!(int, "max-growth-height.bamboo.min", 11),
    field!(
        bool,
        "scoreboards.allow-non-player-entities-on-scoreboards",
        true
    ),
    field!(
        bool,
        "scoreboards.use-vanilla-world-scoreboard-name-coloring",
        false
    ),
    field!(bool, "environment.disable-thunder", false),
    field!(bool, "environment.disable-ice-and-snow", false),
    field!(bool, "environment.optimize-explosions", false),
    field!(bool, "environment.disable-explosion-knockback", false),
    field!(bool, "environment.generate-flat-bedrock", false),
    field!(bool, "environment.fix-missing-tree-snow", false),
    field!(double_disabled, "environment.void-damage-amount", 4.0),
    field!(
        float,
        "environment.void-damage-min-build-height-offset",
        -64.0
    ),
    field!(bool, "environment.frosted-ice.enabled", true),
    field!(int, "environment.frosted-ice.delay.min", 20),
    field!(int, "environment.frosted-ice.delay.max", 40),
    field!(bool, "environment.treasure-maps.enabled", true),
    field!(
        bool,
        "environment.treasure-maps.find-already-discovered.villager-trade",
        false
    ),
    field!(
        bool_default,
        "environment.treasure-maps.find-already-discovered.loot-tables",
        "default"
    ),
    field!(int, "environment.fire-tick-delay", 30),
    field!(int, "environment.water-over-lava-flow-speed", 5),
    field!(int, "environment.portal-search-radius", 128),
    field!(int, "environment.portal-create-radius", 16),
    field!(
        bool,
        "environment.portal-search-vanilla-dimension-scaling",
        true
    ),
    field!(
        int_disabled,
        "environment.nether-ceiling-void-damage-height",
        "disabled"
    ),
    field!(int, "environment.max-fluid-ticks", 65536),
    field!(int, "environment.max-block-ticks", 65536),
    field!(
        bool,
        "environment.locate-structures-outside-world-border",
        false
    ),
    field!(
        bool,
        "spawn.allow-using-signs-inside-spawn-protection",
        false
    ),
    field!(int, "maps.item-frame-cursor-limit", 128),
    field!(int_disabled, "maps.item-frame-map-update-interval", 10, min 1.0),
    field!(int_disabled, "maps.item-frame-map-cursor-update-interval", 50, min 1.0),
    field!(bool, "fixes.fix-items-merging-through-walls", false),
    field!(
        bool,
        "fixes.disable-unloaded-chunk-enderpearl-exploit",
        false
    ),
    field!(bool, "fixes.prevent-tnt-from-moving-in-water", false),
    field!(bool, "fixes.split-overstacked-loot", true),
    field!(int_disabled, "fixes.falling-block-height-nerf", "disabled"),
    field!(int_disabled, "fixes.tnt-entity-height-nerf", "disabled"),
    field!(
        bool,
        "unsupported-settings.fix-invulnerable-end-crystal-exploit",
        true
    ),
    field!(
        bool,
        "unsupported-settings.disable-world-ticking-when-empty",
        false
    ),
    field!(bool, "unsupported-settings.ticking.chunks", true),
    field!(bool, "unsupported-settings.ticking.block-entities", true),
    field!(bool, "hopper.cooldown-when-full", true),
    field!(bool, "hopper.disable-move-event", false),
    field!(bool, "hopper.ignore-occluding-blocks", false),
    field!(bool, "collisions.only-players-collide", false),
    field!(bool, "collisions.allow-vehicle-collisions", true),
    field!(
        bool,
        "collisions.fix-climbing-bypassing-cramming-rule",
        false
    ),
    field!(int, "collisions.max-entity-collisions", 8),
    field!(bool, "collisions.allow-player-cramming-damage", false),
    field!(autosave, "chunks.auto-save-interval", "default"),
    field!(int, "chunks.max-auto-save-chunks-per-tick", 24),
    field!(int, "chunks.fixed-chunk-inhabited-time", -1),
    field!(int, "chunks.min-chunk-unload-count", 50),
    field!(float, "chunks.min-chunk-unload-fraction", 0.05),
    field!(bool, "chunks.prevent-moving-into-unloaded-chunks", true),
    field!(duration, "chunks.delay-chunk-unloads-by", "10s"),
    field!(
        complex,
        "chunks.entity-per-chunk-save-limit",
        EntityLimits,
        entity_limits()
    ),
    field!(bool, "chunks.flush-regions-on-save", false),
    field!(int, "fishing-time-range.minimum", 100),
    field!(int, "fishing-time-range.maximum", 600),
    field!(int, "tick-rates.grass-spread", 1),
    field!(int, "tick-rates.container-update", 1),
    field!(int, "tick-rates.mob-spawner", 1),
    field!(int, "tick-rates.wet-farmland", 1),
    field!(int, "tick-rates.dry-farmland", 1),
    field!(
        complex,
        "tick-rates.sensor",
        TickTable,
        map([("villager", map([("secondarypoisensor", 40.into())]))])
    ),
    field!(
        complex,
        "tick-rates.behavior",
        TickTable,
        map([("villager", map([("validatenearbypoi", (-1).into())]))])
    ),
    field!(bool, "feature-seeds.generate-random-seeds-for-all", false),
    field!(complex, "feature-seeds.features", FeatureSeeds, Node::map()),
    field!(int, "command-blocks.permissions-level", 2),
    field!(bool, "command-blocks.force-follow-perm-level", true),
    field!(
        date_pattern,
        "command-blocks.time-format-pattern",
        "default"
    ),
    field!(bool, "misc.update-pathfinding-on-block-update", true),
    field!(
        bool,
        "misc.show-sign-click-command-failure-msgs-to-player",
        false
    ),
    field!(
        choice,
        "misc.redstone-implementation",
        "VANILLA",
        &["VANILLA", "EIGENCRAFT", "ALTERNATE_CURRENT"]
    ),
    field!(
        choice,
        "misc.alternate-current-update-order",
        "HORIZONTAL_FIRST_OUTWARD",
        &[
            "HORIZONTAL_FIRST_OUTWARD",
            "HORIZONTAL_FIRST_INWARD",
            "VERTICAL_FIRST_OUTWARD",
            "VERTICAL_FIRST_INWARD"
        ]
    ),
    field!(bool, "misc.disable-end-credits", false),
    field!(double_default, "misc.max-leash-distance", "default"),
    field!(bool, "misc.disable-sprint-interruption-on-attack", false),
    field!(bool, "misc.disable-relative-projectile-velocity", false),
    field!(bool, "misc.legacy-ender-pearl-behavior", false),
    field!(bool, "misc.allow-remote-ender-dragon-respawning", false),
];
