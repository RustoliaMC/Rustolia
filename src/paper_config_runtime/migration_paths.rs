//! Path tables from the removed-settings and legacy split transformations.

pub const REMOVED_WORLD: &[&[&str]] = &[
    &["falling-blocks-collide-with-signs"],
    &["fast-drain"],
    &["lava-flow-speed"],
    &["load-chunks"],
    &["misc", "boats-drop-boats"],
    &["player-exhaustion"],
    &["remove-unloaded"],
    &["tick-next-tick-list-cap"],
    &["tick-next-tick-list-cap-ignores-redstone"],
    &["elytra-hit-wall-damage"],
    &["queue-light-updates"],
    &["save-queue-limit-for-auto-save"],
    &["max-chunk-sends-per-tick"],
    &["max-chunk-gens-per-tick"],
    &["fire-physics-event-for-redstone"],
    &["fix-zero-tick-instant-grow-farms"],
    &["bed-search-radius"],
    &["lightning-strike-distance-limit"],
    &["fix-wither-targeting-bug"],
    &["remove-corrupt-tile-entities"],
    &["allow-undead-horse-leashing"],
    &["reset-arrow-despawn-timer-on-fall"],
    &["seed-based-feature-search"],
    &["seed-based-feature-search-loads-chunks"],
    &["viewdistances", "no-tick-view-distance"],
    &["squid-spawn-height"],
    &["viewdistances"],
    &["use-alternate-fallingblock-onGround-detection"],
    &["skip-entity-ticking-in-chunks-scheduled-for-unload"],
    &["tracker-update-distance"],
    &["allow-block-location-tab-completion"],
    &["cache-chunk-maps"],
    &["disable-mood-sounds"],
    &["fix-cannons"],
    &["player-blocking-damage-multiplier"],
    &["remove-invalid-mob-spawner-tile-entities"],
    &["use-hopper-check"],
    &["use-async-lighting"],
    &["tnt-explosion-volume"],
    &["entities", "spawning", "despawn-ranges", "soft"],
    &["entities", "spawning", "despawn-ranges", "hard"],
    &["fixes", "fix-curing-zombie-villager-discount-exploit"],
    &[
        "entities",
        "mob-effects",
        "undead-immune-to-certain-effects",
    ],
    &["entities", "entities-target-with-follow-range"],
    &["environment", "disable-teleportation-suffocation-check"],
    &["misc", "light-queue-size"],
    &["spawn", "keep-spawn-loaded"],
    &["spawn", "keep-spawn-loaded-range"],
    &["misc", "shield-blocking-delay"],
];

pub const REMOVED_GLOBAL: &[&[&str]] = &[
    &["data-value-allowed-items"],
    &["effect-modifiers"],
    &["stackable-buckets"],
    &["async-chunks"],
    &["queue-light-updates-max-loss"],
    &["sleep-between-chunk-saves"],
    &["remove-invalid-statistics"],
    &["min-chunk-load-threads"],
    &["use-versioned-world"],
    &["save-player-data"],
    &["log-named-entity-deaths"],
    &["chunk-tasks-per-tick"],
    &["item-validation", "loc-name"],
    &["commandErrorMessage"],
    &["baby-zombie-movement-speed"],
    &["limit-player-interactions"],
    &["warnWhenSettingExcessiveVelocity"],
    &["logging", "use-rgb-for-named-text-colors"],
    &["unsupported-settings", "allow-grindstone-overstacking"],
    &["unsupported-settings", "allow-tripwire-disarming-exploits"],
    &["commands", "fix-target-selector-tag-completion"],
    &["misc", "fix-entity-position-desync"],
    &["chunk-system", "gen-parallelism"],
    &["logging"],
    &["unsupported-settings", "compression-format"],
    &["commands", "time-command-affects-all-worlds"],
    &["misc", "fix-far-end-terrain-generation"],
    &["misc", "send-full-pos-for-item-entities"],
];

pub const LEGACY_GLOBAL_MOVES: &[(&[&str], &[&str])] = &[
    (
        &["incoming-packet-spam-threshold"],
        &["spam-limiter", "incoming-packet-threshold"],
    ),
    (
        &["save-empty-scoreboard-teams"],
        &["scoreboards", "save-empty-scoreboard-teams"],
    ),
    (
        &["track-plugin-scoreboards"],
        &["scoreboards", "track-plugin-scoreboards"],
    ),
    (
        &["suggest-player-names-when-null-tab-completions"],
        &["commands", "suggest-player-names-when-null-tab-completions"],
    ),
    (
        &["fix-target-selector-tag-completion"],
        &["commands", "fix-target-selector-tag-completion"],
    ),
    (
        &["log-player-ip-addresses"],
        &["loggers", "log-player-ip-addresses"],
    ),
    (
        &["use-display-name-in-quit-message"],
        &["messages", "use-display-name-in-quit-message"],
    ),
    (
        &["console-has-all-permissions"],
        &["console", "has-all-permissions"],
    ),
    (
        &["bungee-online-mode"],
        &["proxies", "bungee-cord", "online-mode"],
    ),
    (&["velocity-support"], &["proxies", "velocity"]),
    (&["book-size"], &["item-validation", "book-size"]),
    (
        &["resolve-selectors-in-books"],
        &["item-validation", "resolve-selectors-in-books"],
    ),
    (
        &["enable-player-collisions"],
        &["collisions", "enable-player-collisions"],
    ),
    (
        &["send-full-pos-for-hard-colliding-entities"],
        &["collisions", "send-full-pos-for-hard-colliding-entities"],
    ),
    (&["player-auto-save-rate"], &["player-auto-save", "rate"]),
    (
        &["max-player-auto-save-per-tick"],
        &["player-auto-save", "max-per-tick"],
    ),
    (&["max-joins-per-tick"], &["misc", "max-joins-per-tick"]),
    (
        &["fix-entity-position-desync"],
        &["misc", "fix-entity-position-desync"],
    ),
    (
        &["load-permissions-yml-before-plugins"],
        &["misc", "load-permissions-yml-before-plugins"],
    ),
    (
        &["region-file-cache-size"],
        &["misc", "region-file-cache-size"],
    ),
    (
        &["use-alternative-luck-formula"],
        &["misc", "use-alternative-luck-formula"],
    ),
    (
        &["lag-compensate-block-breaking"],
        &["misc", "lag-compensate-block-breaking"],
    ),
    (
        &["use-dimension-type-for-custom-spawners"],
        &["misc", "use-dimension-type-for-custom-spawners"],
    ),
    (&["proxy-protocol"], &["proxies", "proxy-protocol"]),
];

pub const LEGACY_WORLD_MOVES: &[(&[&str], &[&str])] = &[
    (&["anti-xray"], &["anticheat", "anti-xray"]),
    (
        &["armor-stands-do-collision-entity-lookups"],
        &["entities", "armor-stands", "do-collision-entity-lookups"],
    ),
    (
        &["armor-stands-tick"],
        &["entities", "armor-stands", "tick"],
    ),
    (&["auto-save-interval"], &["chunks", "auto-save-interval"]),
    (
        &["delay-chunk-unloads-by"],
        &["chunks", "delay-chunk-unloads-by"],
    ),
    (
        &["entity-per-chunk-save-limit"],
        &["chunks", "entity-per-chunk-save-limit"],
    ),
    (
        &["fixed-chunk-inhabited-time"],
        &["chunks", "fixed-chunk-inhabited-time"],
    ),
    (
        &["max-auto-save-chunks-per-tick"],
        &["chunks", "max-auto-save-chunks-per-tick"],
    ),
    (
        &["prevent-moving-into-unloaded-chunks"],
        &["chunks", "prevent-moving-into-unloaded-chunks"],
    ),
    (
        &["entities-target-with-follow-range"],
        &["entities", "entities-target-with-follow-range"],
    ),
    (&["mob-effects"], &["entities", "mob-effects"]),
    (
        &["filter-nbt-data-from-spawn-eggs-and-related"],
        &[
            "entities",
            "spawning",
            "filter-nbt-data-from-spawn-eggs-and-related",
        ],
    ),
    (
        &[
            "game-mechanics",
            "disable-mob-spawner-spawn-egg-transformation",
        ],
        &[
            "entities",
            "spawning",
            "disable-mob-spawner-spawn-egg-transformation",
        ],
    ),
    (
        &["per-player-mob-spawns"],
        &["entities", "spawning", "per-player-mob-spawns"],
    ),
    (
        &["game-mechanics", "scan-for-legacy-ender-dragon"],
        &["entities", "spawning", "scan-for-legacy-ender-dragon"],
    ),
    (&["spawn-limits"], &["entities", "spawning", "spawn-limits"]),
    (
        &["despawn-ranges"],
        &["entities", "spawning", "despawn-ranges"],
    ),
    (
        &["wateranimal-spawn-height"],
        &["entities", "spawning", "wateranimal-spawn-height"],
    ),
    (
        &["slime-spawn-height"],
        &["entities", "spawning", "slime-spawn-height"],
    ),
    (
        &["wandering-trader"],
        &["entities", "spawning", "wandering-trader"],
    ),
    (
        &["all-chunks-are-slime-chunks"],
        &["entities", "spawning", "all-chunks-are-slime-chunks"],
    ),
    (
        &["skeleton-horse-thunder-spawn-chance"],
        &[
            "entities",
            "spawning",
            "skeleton-horse-thunder-spawn-chance",
        ],
    ),
    (
        &["iron-golems-can-spawn-in-air"],
        &["entities", "spawning", "iron-golems-can-spawn-in-air"],
    ),
    (
        &["alt-item-despawn-rate"],
        &["entities", "spawning", "alt-item-despawn-rate"],
    ),
    (
        &["count-all-mobs-for-spawning"],
        &["entities", "spawning", "count-all-mobs-for-spawning"],
    ),
    (
        &["creative-arrow-despawn-rate"],
        &["entities", "spawning", "creative-arrow-despawn-rate"],
    ),
    (
        &["non-player-arrow-despawn-rate"],
        &["entities", "spawning", "non-player-arrow-despawn-rate"],
    ),
    (
        &["monster-spawn-max-light-level"],
        &["entities", "spawning", "monster-spawn-max-light-level"],
    ),
    (
        &["duplicate-uuid-saferegen-delete-range"],
        &[
            "entities",
            "spawning",
            "duplicate-uuid",
            "safe-regen-delete-range",
        ],
    ),
    (
        &["baby-zombie-movement-modifier"],
        &["entities", "behavior", "baby-zombie-movement-modifier"],
    ),
    (
        &["disable-creeper-lingering-effect"],
        &["entities", "behavior", "disable-creeper-lingering-effect"],
    ),
    (
        &["door-breaking-difficulty"],
        &["entities", "behavior", "door-breaking-difficulty"],
    ),
    (
        &["game-mechanics", "disable-chest-cat-detection"],
        &["entities", "behavior", "disable-chest-cat-detection"],
    ),
    (
        &["game-mechanics", "disable-player-crits"],
        &["entities", "behavior", "disable-player-crits"],
    ),
    (
        &["experience-merge-max-value"],
        &["entities", "behavior", "experience-merge-max-value"],
    ),
    (
        &["mobs-can-always-pick-up-loot"],
        &["entities", "behavior", "mobs-can-always-pick-up-loot"],
    ),
    (
        &["game-mechanics", "nerf-pigmen-from-nether-portals"],
        &["entities", "behavior", "nerf-pigmen-from-nether-portals"],
    ),
    (
        &["parrots-are-unaffected-by-player-movement"],
        &[
            "entities",
            "behavior",
            "parrots-are-unaffected-by-player-movement",
        ],
    ),
    (
        &["phantoms-do-not-spawn-on-creative-players"],
        &[
            "entities",
            "behavior",
            "phantoms-do-not-spawn-on-creative-players",
        ],
    ),
    (
        &["phantoms-only-attack-insomniacs"],
        &["entities", "behavior", "phantoms-only-attack-insomniacs"],
    ),
    (
        &["piglins-guard-chests"],
        &["entities", "behavior", "piglins-guard-chests"],
    ),
    (
        &["spawner-nerfed-mobs-should-jump"],
        &["entities", "behavior", "spawner-nerfed-mobs-should-jump"],
    ),
    (
        &["zombie-villager-infection-chance"],
        &["entities", "behavior", "zombie-villager-infection-chance"],
    ),
    (
        &["zombies-target-turtle-eggs"],
        &["entities", "behavior", "zombies-target-turtle-eggs"],
    ),
    (
        &["ender-dragons-death-always-places-dragon-egg"],
        &[
            "entities",
            "behavior",
            "ender-dragons-death-always-places-dragon-egg",
        ],
    ),
    (
        &["game-mechanics", "disable-pillager-patrols"],
        &["game-mechanics", "pillager-patrols", "disable"],
    ),
    (
        &["game-mechanics", "pillager-patrols"],
        &["entities", "behavior", "pillager-patrols"],
    ),
    (
        &["should-remove-dragon"],
        &["entities", "behavior", "should-remove-dragon"],
    ),
    (
        &["map-item-frame-cursor-limit"],
        &["maps", "item-frame-cursor-limit"],
    ),
    (
        &["map-item-frame-cursor-update-interval"],
        &["maps", "item-frame-cursor-update-interval"],
    ),
    (&["mob-spawner-tick-rate"], &["tick-rates", "mob-spawner"]),
    (
        &["container-update-tick-rate"],
        &["tick-rates", "container-update"],
    ),
    (&["grass-spread-tick-rate"], &["tick-rates", "grass-spread"]),
    (
        &["allow-non-player-entities-on-scoreboards"],
        &["scoreboards", "allow-non-player-entities-on-scoreboards"],
    ),
    (
        &["use-vanilla-world-scoreboard-name-coloring"],
        &["scoreboards", "use-vanilla-world-scoreboard-name-coloring"],
    ),
    (&["disable-thunder"], &["environment", "disable-thunder"]),
    (
        &["disable-ice-and-snow"],
        &["environment", "disable-ice-and-snow"],
    ),
    (
        &["optimize-explosions"],
        &["environment", "optimize-explosions"],
    ),
    (
        &["disable-explosion-knockback"],
        &["environment", "disable-explosion-knockback"],
    ),
    (&["frosted-ice"], &["environment", "frosted-ice"]),
    (
        &["disable-teleportation-suffocation-check"],
        &["environment", "disable-teleportation-suffocation-check"],
    ),
    (
        &["portal-create-radius"],
        &["environment", "portal-create-radius"],
    ),
    (
        &["portal-search-radius"],
        &["environment", "portal-search-radius"],
    ),
    (
        &["portal-search-vanilla-dimension-scaling"],
        &["environment", "portal-search-vanilla-dimension-scaling"],
    ),
    (
        &["enable-treasure-maps"],
        &["environment", "treasure-maps", "enabled"],
    ),
    (
        &["treasure-maps-find-already-discovered"],
        &["environment", "treasure-maps", "find-already-discovered"],
    ),
    (
        &["water-over-lava-flow-speed"],
        &["environment", "water-over-lava-flow-speed"],
    ),
    (
        &["nether-ceiling-void-damage-height"],
        &["environment", "nether-ceiling-void-damage-height"],
    ),
    (&["keep-spawn-loaded"], &["spawn", "keep-spawn-loaded"]),
    (
        &["keep-spawn-loaded-range"],
        &["spawn", "keep-spawn-loaded-range"],
    ),
    (
        &["allow-using-signs-inside-spawn-protection"],
        &["spawn", "allow-using-signs-inside-spawn-protection"],
    ),
    (
        &["max-entity-collisions"],
        &["collisions", "max-entity-collisions"],
    ),
    (
        &["allow-vehicle-collisions"],
        &["collisions", "allow-vehicle-collisions"],
    ),
    (
        &["fix-climbing-bypassing-cramming-rule"],
        &["collisions", "fix-climbing-bypassing-cramming-rule"],
    ),
    (
        &["only-players-collide"],
        &["collisions", "only-players-collide"],
    ),
    (
        &["allow-player-cramming-damage"],
        &["collisions", "allow-player-cramming-damage"],
    ),
    (
        &["falling-block-height-nerf"],
        &["fixes", "falling-block-height-nerf"],
    ),
    (
        &["fix-items-merging-through-walls"],
        &["fixes", "fix-items-merging-through-walls"],
    ),
    (
        &["prevent-tnt-from-moving-in-water"],
        &["fixes", "prevent-tnt-from-moving-in-water"],
    ),
    (
        &["remove-corrupt-tile-entities"],
        &["fixes", "remove-corrupt-tile-entities"],
    ),
    (
        &["split-overstacked-loot"],
        &["fixes", "split-overstacked-loot"],
    ),
    (
        &["tnt-entity-height-nerf"],
        &["fixes", "tnt-entity-height-nerf"],
    ),
    (
        &["fix-wither-targeting-bug"],
        &["fixes", "fix-wither-targeting-bug"],
    ),
    (
        &[
            "game-mechanics",
            "disable-unloaded-chunk-enderpearl-exploit",
        ],
        &["fixes", "disable-unloaded-chunk-enderpearl-exploit"],
    ),
    (
        &[
            "game-mechanics",
            "fix-curing-zombie-villager-discount-exploit",
        ],
        &["fixes", "fix-curing-zombie-villager-discount-exploit"],
    ),
    (&["light-queue-size"], &["misc", "light-queue-size"]),
    (
        &["update-pathfinding-on-block-update"],
        &["misc", "update-pathfinding-on-block-update"],
    ),
    (
        &["show-sign-click-command-failure-msgs-to-player"],
        &["misc", "show-sign-click-command-failure-msgs-to-player"],
    ),
    (&["max-leash-distance"], &["misc", "max-leash-distance"]),
];
