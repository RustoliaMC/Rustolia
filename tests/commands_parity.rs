//! Compare the filtered tree, parsed argument values and suggestion packet
//! bytes with the pinned Brigadier dispatcher and Canvas game codecs.
use rustolia::chunk_wire::ChunkIds;
use rustolia::commands::{
    BossBarCommand, BossBarOption, BossBarQuery, ClockAction, Command, CommandKind, CommandSet,
    EffectAction, ExperienceAction, ExperienceUnit, GameMode, ScoreOperation, ScoreSuggestions,
    ScoreboardCommand, StopwatchCommand, TeamCommand, TeamOption, TimeQuery, TriggerAction,
};
use rustolia::nbt::Tag;
use rustolia::player_data::BarPlacement;
use rustolia::properties::Difficulty;
use rustolia::registry::{RegistrySnapshot, VANILLA_SNAPSHOT};
use std::fs;
use std::process::Command as Process;

const PARSE: &[&str] = &[
    "regionbar",
    "regionbar tps_bar",
    "/regionbar ram_bar",
    "regionbar TpS_Bar",
    "regionbar TPS_BAR @a",
    "regionbar tps_bar @s",
    "regionbar RAM_BAR Alice",
    "regionbar tps_bar Alex_1 boss_bar",
    "regionbar ram_bar @s action_bar",
    "regionbar ram_bar @a BOSS_BAR",
    "regionbar tps_bar Alice Action_Bar",
    "regionbar bad",
    "regionbar tps",
    "regionbar \"tps_bar\"",
    "regionbar ram_bar @s chat",
    "regionbar tps_bar @a action_bar extra",
    "/canvas regionbar tps_bar",
    "canvas regionbar ram_bar Alice",
    "canvas regionbar TPS_BAR @a action_bar",
    "canvas regionbar ram_bar @a hidden",
    "canvas regionbar",
    "canvas",
    "/canvas:regionbar tps_bar",
    "canvas:regionbar ram_bar @s boss_bar",
    "canvas:regionbar invalid",
    "canvas:regionbar tps_bar Alice other",
    "bossbar",
    "/bossbar list",
    "bossbar add raid \"Incoming raid\"",
    "bossbar add :raid {text:'First wave'}",
    "bossbar add events:raid/stage_2 'Wave 2'",
    "bossbar add minecraft:progress Goal",
    "bossbar add ..:raid Goal",
    "bossbar add BadId Goal",
    "bossbar add raid",
    "bossbar add raid Hello all",
    "bossbar remove raid",
    "bossbar remove events:raid/stage_2",
    "bossbar remove",
    "bossbar remove raid 2",
    "bossbar set raid name \"New objective\"",
    "bossbar set events:raid/stage_2 name {text:\"Stage 2\"}",
    "bossbar set raid color pink",
    "bossbar set raid color blue",
    "bossbar set raid color red",
    "bossbar set raid color green",
    "bossbar set raid color yellow",
    "bossbar set raid color purple",
    "bossbar set raid color white",
    "bossbar set raid color orange",
    "bossbar set raid style progress",
    "bossbar set raid style notched_6",
    "bossbar set raid style notched_10",
    "bossbar set raid style notched_12",
    "bossbar set raid style notched_20",
    "bossbar set raid style notched_8",
    "bossbar set raid value 0",
    "bossbar set raid value -0",
    "bossbar set raid value -1",
    "bossbar set raid value +1",
    "bossbar set raid value 2147483647",
    "bossbar set raid value 2147483648",
    "bossbar set raid max 0",
    "bossbar set raid max 1",
    "bossbar set raid max -1",
    "bossbar set raid visible true",
    "bossbar set raid visible false",
    "bossbar set raid visible True",
    "bossbar set raid players",
    "bossbar set raid players @a",
    "bossbar set raid players @s",
    "bossbar set raid players Alice",
    "bossbar set raid players Alice Riley",
    "bossbar get raid value",
    "bossbar get raid max",
    "bossbar get raid visible",
    "bossbar get raid players",
    "bossbar get raid color",
    "bossbar get raid",
    "bossbar list all",
    "tp 0 64 0",
    "teleport -4 -5 -6",
    "tp -1.5 1.5 3.0",
    "tp ~ ~1 ~-2.75",
    "/tp ~0.25 63.5 -2",
    "teleport ~ ~ ~",
    "tp 10 20",
    "tp 1 2 3 4",
    "tp 5e1 0 0",
    "tp 1 2 +3",
    "spawn",
    "summon cow",
    "summon minecraft:oak_boat",
    "/summon minecraft:pig ~ ~1 ~-2.75",
    "summon sheep -4 65 8",
    "summon chicken -4.0 65.5 8.0",
    "summon cat ~1 64 ~",
    "summon minecraft:witch",
    "summon zombie ~ ~ ~",
    "summon husk",
    "/summon minecraft:husk ~0.5 64 ~-4",
    "summon spider",
    "summon slime",
    "/summon minecraft:slime ~ ~ ~",
    "/summon minecraft:skeleton ~-1 66 12",
    "summon",
    "summon missing_type",
    "summon cow ~ ~",
    "summon cow ~ ~ ~ {}",
    "list",
    "seed",
    "help",
    "help tp",
    "list uuids",
    "SPAWN",
    "unknown",
    "say hello  world",
    "say Hello 👋 🌎",
    "say @a",
    "say",
    "gamerule keep_inventory",
    "gamerule minecraft:natural_health_regeneration true",
    "gamerule minecraft:keep_inventory false",
    "gamerule immediate_respawn 'true'",
    "gamerule keep_inventory False",
    "gamerule doDaylightCycle false",
    "gamerule advance_time false",
    "gamerule random_tick_speed -1",
    "gamerule fire_spread_radius_around_player -1",
    "gamerule max_snow_accumulation_height 8",
    "gamerule max_snow_accumulation_height 9",
    "gamerule random_tick_speed +5",
    "gamerule mob_griefing true invalid",
    "gamerule max_minecart_speed 10",
    "gamerule",
    "gamemode creative",
    "gamemode survival",
    "gamemode spectator",
    "gamemode adventure",
    "gamemode Creative",
    "gamemode 1",
    "gamemode",
    "gamemode survival player",
    "time query time",
    "time query gametime",
    "time query day",
    "time query day repetition",
    "time query daytime",
    "time query",
    "time add 1",
    "time add -1.25s",
    "time pause",
    "time resume",
    "time rate 2.5",
    "time rate 0",
    "time of the_end set 5t",
    "time of the_end pause",
    "time of minecraft:overworld query minecraft:moon repetition",
    "time of the_end query gametime",
    "time query moon",
    "time set day",
    "time set minecraft:midnight",
    "time set noon",
    "time set night",
    "time set 0",
    "time set 1.5s",
    "time set 0.5d",
    "time set 1.5t",
    "time set -0.5t",
    "time set -1",
    "time set invalid",
    "time set 1h",
    "setblock 1 2 3 stone",
    "setblock ~ ~-1 ~ minecraft:oak_log[axis=x]",
    "setblock -12 -64 7 oak_stairs[facing=south,half=top]",
    "setblock ~-.6 ~0.5 ~1.5 oak_log[ 'axis' = \"z\" ]",
    "setblock 0 0 0 oak_log[]",
    "setblock 0 0 0 oak_log[axis=z,]",
    "setblock 0 0 0 water[level=3]",
    "setblock 1.1 2 3 air",
    "setblock 1 2 3",
    "setblock 1 2 3 unknown",
    "setblock 1 2 3 stone[bad=x]",
    "setblock 1 2 3 oak_log[axis=z,axis=y]",
    "setblock 1 2 3 oak_log[axis=no]",
    "setblock 1 2 3 oak_log[axis=z",
    "setblock 1 2 3 stone destroy",
    "stopwatch create race",
    "/stopwatch create minecraft:sprint_lap",
    "stopwatch create timer.dev:season-2/heat_03",
    "stopwatch create :path/to.split",
    "stopwatch create minecraft:",
    "stopwatch create :",
    "stopwatch query race",
    "stopwatch query minecraft:race 1",
    "/stopwatch query timer.dev:season-2/heat_03 2.5",
    "stopwatch query race -.25",
    "stopwatch query race -0.0",
    "stopwatch query race 0",
    "stopwatch query race 1234567890.125",
    "stopwatch query race 1.",
    "stopwatch query  2",
    "stopwatch restart :race",
    "/stopwatch restart training:course/lap_a",
    "stopwatch remove minecraft:sprint_lap",
    "stopwatch remove race",
    "stopwatch",
    "stopwatch create",
    "stopwatch create BadId",
    "stopwatch create ..:race",
    "stopwatch create bad/id:race",
    "stopwatch create bad:race:lap",
    "stopwatch create race🚩",
    "stopwatch create 'race'",
    "stopwatch query",
    "stopwatch query race +1",
    "stopwatch query race 1e3",
    "stopwatch query race NaN",
    "stopwatch query race 0.1.2",
    "stopwatch query race 2 3",
    "stopwatch restart race true",
    "stopwatch remove",
    "stopwatch reset race",
    "difficulty",
    "/difficulty",
    "/difficulty peaceful",
    "difficulty easy",
    "difficulty normal",
    "/difficulty hard",
    "difficulty 1",
    "difficulty Hard",
    "difficulty hardcore",
    "difficulty hard true",
    "difficulty ",
    "difficulty  hard",
    "difficulty minecraft:hard",
    "difficulty peaceful ",
    "team list",
    "/team list Blue",
    "team add Blue",
    "team add red-two.3+4 Flamingo",
    "team add 123 'Three two one'",
    "team add Green {text:\"Green team\"}",
    "team remove Gold",
    "team join Gold",
    "/team join Gold @s",
    "team join red-two.3+4 Player_7",
    "team leave @s",
    "/team leave Player_7",
    "team modify Blue color red",
    "team modify Blue color dark_blue",
    "team modify Blue color white",
    "team modify Blue color reset",
    "team modify Blue friendlyFire true",
    "team modify Blue seeFriendlyInvisibles false",
    "team modify Blue nametagVisibility always",
    "team modify Blue nametagVisibility never",
    "team modify Blue nametagVisibility hideForOwnTeam",
    "team modify Blue deathMessageVisibility hideForOtherTeams",
    "team modify Blue collisionRule never",
    "team modify Blue collisionRule pushOwnTeam",
    "team modify Blue collisionRule pushOtherTeams",
    "team modify Blue displayName \"海\\sBlue\"",
    "team modify Blue prefix '[B] '",
    "team modify Blue suffix \"\"",
    "team modify Blue suffix {text:' ★'}",
    "team modify Blue prefix [\"Ready\"]",
    "team",
    "team add",
    "team add 'Blue Sky'",
    "team add Blue two words",
    "team empty Blue",
    "team leave",
    "team join Red Blue Gold",
    "team remove Blue extra",
    "team modify Blue",
    "team modify Blue color purple",
    "team modify Blue color RED",
    "team modify Blue friendlyfire false",
    "team modify Blue friendlyFire 0",
    "team modify Blue nametagVisibility sometimes",
    "team modify Blue collisionRule pushAllTeams",
    "team modify Blue prefix 'bad",
    "spawnpoint",
    "/spawnpoint @s",
    "spawnpoint @a",
    "spawnpoint Alice",
    "spawnpoint @a 0 64 0",
    "spawnpoint Alex_1 ~ ~ ~",
    "/spawnpoint @s ~-0.6 ~0.5 ~3.75",
    "spawnpoint Alice -40 319 -200 90 45",
    "spawnpoint @a 1 2 3 ~ ~",
    "spawnpoint @s 1 2 3 ~8.25 ~-100",
    "spawnpoint @s ~ ~ ~ 540 100",
    "spawnpoint @s ~ ~ ~ -190.25 -92",
    "spawnpoint @s ~ ~ ~ -0.0 0",
    "spawnpoint @s ~ ~ ~ 179.99999 ~17",
    "spawnpoint Alice -30000000 -20000000 29999999",
    "spawnpoint @a 29999999 19999999 -30000000",
    "spawnpoint @s 30000000 0 0",
    "spawnpoint @s 0 0 -30000001",
    "spawnpoint @a 0 20000000 0",
    "spawnpoint @a 0 -20000001 0",
    "spawnpoint @s 1 2",
    "spawnpoint @s 1.25 2 3",
    "spawnpoint @s 1 2 3 4",
    "spawnpoint @s 1 2 3 4 5 6",
    "spawnpoint @s 1 2 3 ^ ~",
    "spawnpoint @s 1 2 3 +42 5",
    "spawnpoint @s 1 2 3 4 NaN",
    "spawnpoint @a 0 ~2 ^3",
    "spawnpoint @e",
    "spawnpoint @x",
    "spawnpoint ",
    "spawnpoint @s ",
    "spawnpoint @a 1 2 3 ",
    "spawnpoint @s 0 0 0 0 0 ",
    "spawnpoint @s 1 2 3 .25 -.25",
    "scoreboard objectives list",
    "/scoreboard objectives add wins dummy",
    "scoreboard objectives add losses deathCount \"Match losses\"",
    "scoreboard objectives add pvp playerKillCount 'Player kills'",
    "scoreboard objectives add kills totalKillCount",
    "scoreboard objectives add red teamkill.red",
    "scoreboard objectives add blue killedByTeam.dark_blue",
    "scoreboard objectives add hp health {text:'♥ HP'}",
    "scoreboard objectives add hunger food 'Food'",
    "scoreboard objectives add total_XP xp",
    "scoreboard objectives add lvl level",
    "scoreboard objectives add bubbles air",
    "scoreboard objectives add armor-1 armor",
    "scoreboard objectives remove wins",
    "scoreboard objectives setdisplay sidebar",
    "scoreboard objectives setdisplay sidebar.team.dark_blue wins",
    "scoreboard objectives setdisplay list hp",
    "scoreboard objectives setdisplay below_name hp",
    "scoreboard players list",
    "scoreboard players list Alice",
    "scoreboard players list @s",
    "scoreboard players get @s wins",
    "scoreboard players get #counter wins",
    "scoreboard players set Alex_1 wins -2147483648",
    "scoreboard players set @s wins 2147483647",
    "scoreboard players set Alice wins -0",
    "scoreboard players add @s total_XP 0",
    "scoreboard players add Alice wins 023",
    "scoreboard players remove @s wins 2147483647",
    "scoreboard players reset @s",
    "scoreboard players reset #counter wins",
    "scoreboard players operation @s wins = Alice points",
    "/scoreboard players operation Alice points += @s wins",
    "scoreboard players operation @s wins -= @s wins",
    "scoreboard players operation #counter X *= Bob points",
    "scoreboard players operation Alice wins /= Bob wins",
    "scoreboard players operation Alice wins %= #source x",
    "scoreboard players operation @s wins < @s hp",
    "scoreboard players operation @s wins > Alice xp",
    "scoreboard players operation Alice wins >< Alex_1 total_XP",
    "scoreboard players operation Alice wins + Bob wins",
    "scoreboard players operation Alice wins +=",
    "scoreboard players operation Alice wins += Bob",
    "scoreboard players operation Alice wins += Bob wins extra",
    "scoreboard",
    "scoreboard objectives",
    "scoreboard objectives add",
    "scoreboard objectives add a",
    "scoreboard objectives add 'bad name' dummy",
    "scoreboard objectives add hp Health",
    "scoreboard objectives add hp missing",
    "scoreboard objectives add pvp playerkillcount",
    "scoreboard objectives add kills teamKill.red",
    "scoreboard objectives add kills teamkill.reset",
    "scoreboard objectives add deaths killedByTeam.",
    "scoreboard objectives add deaths killedByTeam.cyan",
    "scoreboard objectives add hp dummy not quoted",
    "scoreboard objectives add hp dummy 'broken",
    "scoreboard objectives list extra",
    "scoreboard objectives remove",
    "scoreboard objectives setdisplay",
    "scoreboard objectives setdisplay Sidebar",
    "scoreboard objectives setdisplay sidebar.team.cyan",
    "scoreboard objectives setdisplay belowName hp",
    "scoreboard objectives modify hp displayname 'test'",
    "scoreboard players",
    "scoreboard players set Alex_1 wins 2147483648",
    "scoreboard players set @s wins -2147483649",
    "scoreboard players set @s wins +1",
    "scoreboard players set @s wins 1.0",
    "scoreboard players set A wins 3 extra",
    "scoreboard players add @s wins -1",
    "scoreboard players remove Alice wins -5",
    "scoreboard players remove @s wins",
    "scoreboard players get Alice",
    "scoreboard players list @a",
    "scoreboard players get @a wins",
    "scoreboard players get @x wins",
    "scoreboard players reset @s wins extra",
    "scoreboard objectives add Vote trigger",
    "/scoreboard objectives add Round_Ready trigger 'Ready to play'",
    "scoreboard objectives add Vote Trigger",
    "scoreboard players enable @s wins",
    "/scoreboard players enable @s Vote",
    "scoreboard players enable Alice Round_Ready",
    "scoreboard players enable #counter Vote",
    "scoreboard players enable",
    "scoreboard players enable @s",
    "scoreboard players enable @x Vote",
    "scoreboard players enable Alice Vote extra",
    "/trigger Vote",
    "trigger Round_Ready add -2147483648",
    "trigger round+1 set 2147483647",
    "trigger Vote add 001",
    "trigger Vote set -0",
    "trigger Vote set -16",
    "trigger Locked",
    "trigger unknown",
    "trigger",
    "trigger ",
    "trigger 'Vote'",
    "trigger Vote ",
    "trigger Vote add",
    "trigger Vote remove 1",
    "trigger Vote set +1",
    "trigger Vote set 1.0",
    "trigger Vote set -2147483649",
    "trigger Vote add 2147483648",
    "trigger Vote add 1 extra",
    "setworldspawn",
    "/setworldspawn 44 64 45",
    "setworldspawn ~ ~ ~",
    "setworldspawn ~-0.6 ~0.5 ~3.75",
    "setworldspawn -48 319 -32 90 20",
    "setworldspawn 1 2 3 ~ ~",
    "setworldspawn ~ ~1 ~ ~8.25 ~-100",
    "setworldspawn ~ ~ ~ 540 100",
    "setworldspawn ~ ~ ~ -190.25 -92",
    "setworldspawn 40 64 40 -0.0 0",
    "setworldspawn -30000000 -20000000 29999999",
    "setworldspawn 29999999 19999999 -30000000",
    "setworldspawn 30000000 0 0",
    "setworldspawn 0 0 -30000001",
    "setworldspawn 0 20000000 0",
    "setworldspawn 0 -20000001 0",
    "setworldspawn 1 2",
    "setworldspawn 1.25 2 3",
    "setworldspawn 1 2 3 4",
    "setworldspawn 1 2 3 4 5 6",
    "setworldspawn 1 2 3 ^ ~",
    "setworldspawn @s 1 2 3",
    "setworldspawn 1 2 3 4 NaN",
    "setworldspawn ",
    "setworldspawn 1 2 3 ",
    "effect clear",
    "/effect clear Alice",
    "effect clear @s minecraft:invisibility",
    "effect clear @a",
    "effect clear @a :speed",
    "effect give @s speed",
    "/effect give Alice minecraft:strength 1",
    "effect give @a slowness 1000000 255 true",
    "effect give Alex_1 night_vision 003 000 false",
    "effect give @s slow_falling 30 -0",
    "effect give @a minecraft:fire_resistance infinite",
    "effect give Riley resistance infinite 255",
    "effect give @s infested infinite 1 true",
    "effect give @a oozing infinite 0 false",
    "effect give @s instant_health",
    "effect give @s instant_damage 40 2",
    "effect give @s saturation 3 1 true",
    "effect give @s instant_health infinite",
    "effect",
    "effect ",
    "effect remove @s",
    "effect clear @x",
    "effect clear @s unknown",
    "effect clear @a speed extra",
    "effect give",
    "effect give @s",
    "effect give @s missing",
    "effect give Alice other:speed",
    "effect give @s Speed",
    "effect give @s #minecraft:speed",
    "effect give @s speed -1",
    "effect give @s speed 0",
    "effect give @s speed 1000001",
    "effect give @s speed 1.5",
    "effect give @s speed +1",
    "effect give @s speed Infinite",
    "effect give @s speed 1 -1",
    "effect give @s speed infinite 256",
    "effect give @s speed 1 true",
    "effect give @s speed 1 0 TRUE",
    "effect give @s speed infinite 0 true extra",
    "effect give @s speed 1 0 ",
    "effect give @s speed 5 1 'true'",
    "effect give @s speed infinite 3 \"false\"",
    "effect give @s speed 5 1 'true",
    "enchant @s mending",
    "/enchant Alice minecraft:unbreaking 3",
    "enchant Alex_1 :fortune 0",
    "enchant Riley fire_protection 004",
    "enchant @s sharpness -0",
    "enchant @s vanishing_curse 255",
    "enchant @s minecraft:efficiency 256",
    "enchant @s silk_touch 2147483647",
    "enchant",
    "enchant @s",
    "enchant @s ",
    "enchant @x mending",
    "enchant @s missing_type",
    "enchant Alice other:mending",
    "enchant @s Sharpness 3",
    "enchant @s #minecraft:curse",
    "enchant @s sharpness -1",
    "enchant @s sharpness +2",
    "enchant @s sharpness 1.5",
    "enchant @s sharpness 2147483648",
    "enchant @s sharpness ",
    "enchant @s sharpness 1 2",
    "experience add @s 5",
    "/experience add Alice -4 levels",
    "experience add Alex_1 001 points",
    "experience add @s -2147483648",
    "experience add @s 2147483647 levels",
    "experience set @s 0",
    "experience set Alice 19 points",
    "experience set @s 10 levels",
    "experience query @s points",
    "/experience query Alex_1 levels",
    "xp add @s 0",
    "/xp add @s 32 points",
    "xp add Riley -45 levels",
    "xp set @s -0",
    "xp set @s 2147483647 levels",
    "/xp query Alice points",
    "xp query @s levels",
    "experience",
    "xp",
    "xp set",
    "experience query",
    "xp add Alice",
    "xp set @s -1",
    "experience add @x 1",
    "experience add @s +2",
    "xp add @s 1.0",
    "xp add @s -2147483649",
    "experience set @s 2147483648",
    "xp set @s 1 level",
    "xp set @s 1 POINTS",
    "xp query @s",
    "experience query @a levels",
    "experience query @e points",
    "xp query @s 1",
    "xp query @s levels extra",
    "experience query Alice levels ",
    "xp add @s 4 ",
    "xp @s 3",
    "clear",
    "/clear @s",
    "clear Alice",
    "clear Alex_1 *",
    "/clear @s * 0",
    "clear Riley * 2147483647",
    "clear @s stone",
    "clear @s minecraft:stone 1",
    "clear @s :stone 001",
    "clear @s minecraft:air",
    "clear Alice diamond_sword 0",
    "clear Alice #planks",
    "clear @s #minecraft:planks 5",
    "clear @s #logs 0",
    "clear Alex_1 #minecraft:axes -0",
    "clear @s stone[]",
    "clear @s #planks[] 3",
    "clear @s *[] 0",
    "clear @s missing_item",
    "clear @s other:stone",
    "clear @s #not_a_real_tag",
    "clear Alice #other:planks",
    "clear @x stone",
    "clear @e * 1",
    "clear @s #",
    "clear @s STONE",
    "clear @s stone -1",
    "clear @s * +5",
    "clear @s stone 1.0",
    "clear @s stone 2147483648",
    "clear @s stone 1 2",
    "clear @s stone[",
    "clear @s stone]",
    "clear ",
    "clear @s ",
    "clear @s stone ",
    "clear @s * 0 ",
    "give @s stone",
    "/give Alice minecraft:stone 1",
    "give Alex_1 :stone 0004",
    "give Riley diamond_sword 100",
    "give @s diamond_sword 101",
    "give @s egg 1600",
    "give Alice egg 1601",
    "give Alice stone 6400",
    "/give @s stone 6401",
    "give Alice red_bed 2",
    "give @s iron_pickaxe[] 4",
    "give Alex_1 minecraft:birch_planks",
    "give @s ender_pearl 0016",
    "give @s written_book 1",
    "give @s stone 2147483647",
    "give @s stone 2147483648",
    "give",
    "give @s",
    "give @s ",
    "give @x stone",
    "give @s missing_type",
    "give Alice other:diamond",
    "give @s STONE",
    "give @s #planks",
    "give @s * 1",
    "give @s stone -1",
    "give @s stone -0",
    "give @s stone +1",
    "give @s stone 0",
    "give @s stone 1.5",
    "give @s stone 1 2",
    "give @s stone 2 ",
    "give @s stone ",
    "give @s stone[",
    "give @s stone]",
    "/give @s air",
    "give Alice minecraft:air 100",
    "give @s air 101",
];

const OBJECTIVES: &[&str] = &[
    "wins",
    "total_XP",
    "hp",
    "losses",
    "Armor_Bonus",
    "2",
    "10",
    "Vote",
    "Round_Ready",
    "Locked",
    "Missing",
];

const PLAYERS: &[&str] = &["Alice", "Alex_1", "Riley"];

const BOSSBARS: &[&str] = &[
    "minecraft:raid",
    "events:raid/stage_2",
    "minecraft:finished_raid",
];

const TEAMS: &[&str] = &["Blue", "Red", "azure_Birds", "2", "10"];

const STOPWATCHES: &[&str] = &[
    "minecraft:sprint_lap",
    "minecraft:race",
    "training:course/lap_a",
    "training:course/lap_b",
    "timer.dev:season-2/heat_03",
];

const SUGGEST: &[&str] = &[
    "/",
    "/c",
    "/ca",
    "/canvas",
    "/canvas ",
    "/canvas r",
    "/canvas regionbar ",
    "/canvas regionbar tp",
    "/canvas regionbar ram_bar A",
    "/canvas regionbar tps_bar Alice ",
    "/canvas:",
    "/canvas:regionbar ",
    "/canvas:regionbar tps_bar R",
    "/canvas:regionbar tps_bar @s b",
    "/re",
    "/regionbar",
    "/regionbar ",
    "/regionbar t",
    "/regionbar ram_bar",
    "/regionbar nonsense",
    "/regionbar tps_bar A",
    "/regionbar ram_bar R",
    "/regionbar tps_bar @s ",
    "/regionbar ram_bar Alice a",
    "/regionbar ram_bar @a boss_bar",
    "/regionbar ram_bar @a none",
    "/b",
    "/bossbar",
    "/bossbar ",
    "bossbar s",
    "/bossbar add ",
    "/bossbar add ra",
    "/bossbar get ",
    "/bossbar get ra",
    "/bossbar get raid ",
    "/bossbar get raid v",
    "/bossbar set ",
    "/bossbar set events:",
    "/bossbar set stage",
    "/bossbar set raid ",
    "/bossbar set raid p",
    "/bossbar set raid color ",
    "/bossbar set raid color p",
    "/bossbar set raid style ",
    "/bossbar set raid style n",
    "/bossbar set raid style notched_1",
    "/bossbar set raid value ",
    "/bossbar set raid max ",
    "/bossbar set raid visible ",
    "/bossbar set raid visible f",
    "/bossbar set raid players A",
    "/bossbar set raid players R",
    "/bossbar remove ",
    "/bossbar remove minecraft:r",
    "/bossbar remove events:raid/stage_2",
    "/bossbar remove nowhere",
    "/t",
    "/tp",
    "/time",
    "/se",
    "ga",
    "/NoPe",
    "/tp ",
    "/tp ~",
    "teleport 10 ",
    "/tp ~1 65",
    "/tp -1 ~ ",
    "/tp ~ ~ ~",
    "/su",
    "/summon ",
    "/summon c",
    "/summon minecraft:z",
    "/summon h",
    "/summon minecraft:hu",
    "/summon s",
    "/summon sp",
    "/summon minecraft:sk",
    "/summon spider ~ ~1 ",
    "/summon cow ",
    "/summon pig ~",
    "/summon minecraft:cat -1 64 ",
    "/summon zombie ~ ~ ~",
    "/gam",
    "/gamerule ",
    "/gamerule minecraft:adv",
    "/gamerule nat",
    "/gamerule keep_inventory ",
    "/gamerule minecraft:fall_damage f",
    "/gamerule mob_drops false",
    "/gamerule random_tick_speed ",
    "/gamemode ",
    "/gamemode s",
    "gamemode C",
    "/gamemode creative",
    "/time ",
    "/time s",
    "/time q",
    "/time query ",
    "/time query d",
    "/time query day ",
    "/time set ",
    "/time set m",
    "/time set ni",
    "/time set minecraft:n",
    "/time set 1.5",
    "/time set 3s",
    "/say hi",
    "/list ",
    "/setblock ",
    "/setblock ~ ",
    "/setblock 1 2",
    "/setblock 1 2 3 ",
    "/setblock ~ ~ ~ oak_l",
    "/setblock ~ ~ ~ minecraft:diamond",
    "/setblock ~ ~ ~ stone",
    "/setblock ~ ~ ~ oak_log",
    "/setblock ~ ~ ~ oak_log[",
    "/setblock ~ ~ ~ oak_log[a",
    "/setblock ~ ~ ~ oak_log[axis",
    "/setblock ~ ~ ~ oak_log[axis=",
    "/setblock ~ ~ ~ water[level=",
    "/setblock ~ ~ ~ oak_slab[waterlogged=",
    "/setblock ~ ~ ~ oak_stairs[facing=east",
    "/setblock ~ ~ ~ oak_log[axis=y",
    "/setblock ~ ~ ~ oak_stairs[facing=n",
    "/setblock ~ ~ ~ oak_stairs[facing=south,",
    "/setblock ~ ~ ~ oak_stairs[facing=south,half=top",
    "/st",
    "/stopwatch",
    "/stopwatch ",
    "/stopwatch r",
    "stopwatch q",
    "/stopwatch create ",
    "/stopwatch create ra",
    "/stopwatch query ",
    "/stopwatch query ra",
    "/stopwatch query lap",
    "/stopwatch query minecraft:s",
    "/stopwatch query training:course/lap_",
    "/stopwatch query minecraft:race",
    "/stopwatch query race ",
    "/stopwatch query race -",
    "/stopwatch restart ",
    "/stopwatch restart course",
    "stopwatch restart dev",
    "/stopwatch remove ",
    "/stopwatch remove heat",
    "/stopwatch remove training:",
    "/stopwatch remove nope",
    "/dif",
    "/difficulty",
    "/difficulty ",
    "difficulty p",
    "/difficulty e",
    "/difficulty n",
    "/difficulty H",
    "/difficulty hard",
    "/difficulty easy ",
    "/difficulty 0",
    "/tea",
    "/team",
    "/team ",
    "/team l",
    "/team list ",
    "/team list B",
    "team list birds",
    "/team remove r",
    "/team join ",
    "/team modify blu",
    "/team modify Blue ",
    "/team modify Blue frien",
    "/team modify Blue color ",
    "/team modify Blue color r",
    "/team modify Blue color blue",
    "/team modify Blue friendlyFire ",
    "/team modify Blue seeFriendlyInvisibles f",
    "/team modify Blue nametagVisibility ",
    "/team modify Blue deathMessageVisibility hideF",
    "/team modify Blue collisionRule ",
    "team modify Blue collisionRule push",
    "/sp",
    "spawn",
    "/spawnp",
    "/spawnpoint",
    "/spawnpoint A",
    "spawnpoint al",
    "/spawnpoint R",
    "/spawnpoint Nobody",
    "/spawnpoint @s ",
    "spawnpoint @a ~",
    "/spawnpoint Alice 22 ",
    "/spawnpoint Alex_1 -18 67 ",
    "/spawnpoint @s ~1 ~-0.5",
    "/spawnpoint @a 1 2 3",
    "/spawnpoint @s 1 2 3 ",
    "/spawnpoint Alice ~ ~ ~ 30 ",
    "/spawnpoint Alex_1",
    "/spawnpoint 1",
    "/sc",
    "/scoreboard",
    "/scoreboard ",
    "scoreboard o",
    "/scoreboard p",
    "/scoreboard objectives ",
    "/scoreboard objectives a",
    "/scoreboard objectives add ",
    "scoreboard objectives add wins ",
    "/scoreboard objectives add wins d",
    "/scoreboard objectives add Vote t",
    "/scoreboard objectives add wins a",
    "/scoreboard objectives add pvp playerK",
    "/scoreboard objectives add kills totalK",
    "/scoreboard objectives add red teamkill.",
    "/scoreboard objectives add deaths killedByTeam.d",
    "/scoreboard objectives add blue blue",
    "/scoreboard objectives add team TEAMKILL.l",
    "/scoreboard objectives remove ",
    "scoreboard objectives remove 1",
    "/scoreboard objectives remove w",
    "/scoreboard objectives setdisplay ",
    "/scoreboard objectives setdisplay team.",
    "/scoreboard objectives setdisplay b",
    "/scoreboard objectives setdisplay dark_",
    "/scoreboard objectives setdisplay sidebar ",
    "/scoreboard objectives setdisplay list h",
    "/scoreboard players ",
    "scoreboard players re",
    "/scoreboard players list A",
    "/scoreboard players get R",
    "/scoreboard players set al",
    "/scoreboard players add 1",
    "/scoreboard players remove Nobody",
    "/scoreboard players reset A",
    "/scoreboard players get @s ",
    "/scoreboard players set Alice ",
    "/scoreboard players set @s h",
    "/scoreboard players add Alex_1 l",
    "/scoreboard players remove @s B",
    "/scoreboard players reset Alice ",
    "/scoreboard players op",
    "/scoreboard players operation A",
    "/scoreboard players operation Alice ",
    "/scoreboard players operation @s wins ",
    "/scoreboard players operation @s wins +",
    "/scoreboard players operation Alice wins >",
    "/scoreboard players operation Alice wins += Al",
    "/scoreboard players operation @s wins >< Alice ",
    "/scoreboard players operation Alice wins = @s w",
    "/scoreboard players set Alice wins ",
    "/scoreboard players en",
    "/scoreboard players enable A",
    "/scoreboard players enable @s ",
    "/scoreboard players enable @s V",
    "scoreboard players enable @s lo",
    "/scoreboard players enable Alice ",
    "/scoreboard players enable #counter r",
    "/tri",
    "/trigger",
    "/trigger ",
    "trigger vo",
    "/trigger re",
    "/trigger L",
    "/trigger Vote ",
    "/trigger Locked a",
    "/trigger Vote s",
    "/trigger Vote add ",
    "/trigger Vote set -",
    "/setw",
    "/setworldspawn",
    "setworldspawn ",
    "/setworldspawn ~",
    "/setworldspawn 22 ",
    "setworldspawn -18 67 ",
    "/setworldspawn ~1 ~-0.5",
    "/setworldspawn 1 2 3",
    "/setworldspawn 1 2 3 ",
    "/setworldspawn ~ ~ ~ 30 ",
    "/en",
    "/ef",
    "/effect",
    "/effect ",
    "/effect c",
    "effect g",
    "effect clear A",
    "/effect give Al",
    "/effect give 1",
    "/effect clear Nobody",
    "effect clear @s ",
    "/effect give @a ",
    "/effect give Alice minecraft:",
    "/effect clear Riley minecraft:fi",
    "/effect give @s fire",
    "/effect give @s vision",
    "/effect clear @a SPEED",
    "/effect give @s minecraft:speed",
    "effect give @s missing",
    "/effect give @s speed ",
    "/effect give @s speed inf",
    "/effect give @s speed infinite",
    "/effect give @s speed 1 ",
    "/effect give @s speed infinite ",
    "/effect give @s speed 1 0 ",
    "/effect give @s speed infinite 255 ",
    "/effect give @s speed 1 0 f",
    "/effect give @s speed infinite 1 t",
    "/effect give @s speed 1 0 true",
    "/effect give @s speed 0 1 ",
    "/effect give @s speed infinite 256 ",
    "/enchant",
    "/enchant A",
    "enchant al",
    "/enchant 1",
    "/enchant R",
    "/enchant Nobody",
    "enchant @s ",
    "/enchant Alex_1 sh",
    "/enchant @s minecraft:",
    "/enchant Alice minecraft:m",
    "/enchant @s prot",
    "/enchant @s curse",
    "/enchant @s SILK",
    "enchant @s mending",
    "/enchant @s minecraft:mending",
    "/enchant @s nonexistent",
    "/enchant @s sharpness ",
    "/enchant @s sharpness 2",
    "/e",
    "/ex",
    "/x",
    "/experience",
    "/xp",
    "/experience ",
    "xp ",
    "/xp q",
    "/experience a",
    "/experience set A",
    "xp set Al",
    "/experience add R",
    "/xp add 1",
    "/experience query N",
    "/xp query Alice",
    "/experience query Alice ",
    "/xp query @s l",
    "/xp query Alice p",
    "/experience add Alex_1 ",
    "/xp add @s -4 ",
    "/xp add Alice 33 p",
    "/experience set Riley 10 l",
    "/xp set @s 0 ",
    "/experience set Alice -1 ",
    "xp query @s levels",
    "/c",
    "/cle",
    "/clear",
    "/clear A",
    "clear 1",
    "/clear Ri",
    "/clear Nobody",
    "/clear @s ",
    "/clear Alice sto",
    "/clear @s STON",
    "/clear @s ston",
    "/clear @s stone",
    "/clear @s minecraft:stone",
    "/clear @s minecraft:air",
    "/clear @s *",
    "/clear @s #",
    "clear @s #plan",
    "/clear @s #planks",
    "/clear Alex_1 #minecraft:plan",
    "/clear @s #minecraft:planks",
    "/clear Alice #no_such",
    "clear @s #planks[]",
    "/clear @s unknown",
    "/clear @s stone ",
    "/clear @s stone 0",
    "/clear @s * 0",
    "/clear @s stone[]",
    "/gi",
    "/giv",
    "/give",
    "/give A",
    "/give Al",
    "give 1",
    "/give Ri",
    "/give Nobody",
    "give Alice",
    "/give @s ",
    "/give Alice ston",
    "/give Alex_1 minecraft:ston",
    "give Riley STON",
    "/give @s diamond_sw",
    "/give @s pick",
    "/give @s stone",
    "/give @s minecraft:stone",
    "/give Alice :stone",
    "/give Alice diamond_sword",
    "/give Alex_1 unknown",
    "give @s #plan",
    "/give Riley stone ",
    "/give @s stone 1",
    "/give @s stone[]",
    "/give Alice ai",
    "/give @s air",
];

fn gradle(script: &str, task: &str, options: &[String]) {
    let output = Process::new(if cfg!(windows) {
        "gradlew.bat"
    } else {
        "./gradlew"
    })
    .args([
        "--quiet",
        "--console=plain",
        "--no-configuration-cache",
        "-I",
        script,
        task,
    ])
    .args(options)
    .output()
    .expect("start Gradle wrapper");
    assert!(
        output.status.success(),
        "Command reference failed:\n{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

fn literal(value: Tag) -> String {
    match value {
        Tag::String(text) => text.to_string_lossy(),
        _ => panic!("expected a literal component"),
    }
}

fn bossbar(command: BossBarCommand) -> String {
    use BossBarCommand::*;
    match command {
        List => "bossbar list".into(),
        Add(id, name) => format!("bossbar add {id} {}", literal(name)),
        Remove(id) => format!("bossbar remove {id}"),
        Get(id, query) => {
            let field = match query {
                BossBarQuery::Value => "value",
                BossBarQuery::Max => "max",
                BossBarQuery::Visible => "visible",
                BossBarQuery::Players => "players",
            };
            format!("bossbar get {id} {field}")
        }
        Set(id, option) => {
            use BossBarOption::*;
            let field = match option {
                Name(name) => format!("name {}", literal(name)),
                Color(color) => format!("color {}", color.name()),
                Style(style) => format!("style {}", style.name()),
                Value(value) => format!("value {value}"),
                Max(max) => format!("max {max}"),
                Visible(visible) => format!("visible {visible}"),
                Players(None) => "players".into(),
                Players(Some(target)) => format!("players {target}"),
            };
            format!("bossbar set {id} {field}")
        }
    }
}

fn scoreboard(command: ScoreboardCommand) -> String {
    use ScoreboardCommand::*;
    match command {
        ListObjectives => "scoreboard objectives list".into(),
        Add(name, criterion, None) => format!("scoreboard objectives add {name} {criterion}"),
        Add(name, criterion, Some(label)) => {
            format!(
                "scoreboard objectives add {name} {criterion} {}",
                literal(label)
            )
        }
        Remove(name) => format!("scoreboard objectives remove {name}"),
        Display(slot, None) => format!("scoreboard objectives setdisplay {slot}"),
        Display(slot, Some(name)) => format!("scoreboard objectives setdisplay {slot} {name}"),
        ListPlayers(None) => "scoreboard players list".into(),
        ListPlayers(Some(owner)) => format!("scoreboard players list {owner}"),
        Get(owner, name) => format!("scoreboard players get {owner} {name}"),
        Set(owner, name, points) => format!("scoreboard players set {owner} {name} {points}"),
        AddScore(owner, name, points) => format!("scoreboard players add {owner} {name} {points}"),
        RemoveScore(owner, name, points) => {
            format!("scoreboard players remove {owner} {name} {points}")
        }
        Reset(owner, None) => format!("scoreboard players reset {owner}"),
        Reset(owner, Some(name)) => format!("scoreboard players reset {owner} {name}"),
        Enable(owner, name) => format!("scoreboard players enable {owner} {name}"),
        Operation(owner, name, op, source, key) => format!(
            "scoreboard players operation {owner} {name} {} {source} {key}",
            op.symbol()
        ),
    }
}

fn team(command: TeamCommand) -> String {
    match command {
        TeamCommand::List(None) => "team list".into(),
        TeamCommand::List(Some(name)) => format!("team list {name}"),
        TeamCommand::Add(name, None) => format!("team add {name}"),
        TeamCommand::Add(name, Some(text)) => format!("team add {name} {}", literal(text)),
        TeamCommand::Remove(name) => format!("team remove {name}"),
        TeamCommand::Join(name, None) => format!("team join {name}"),
        TeamCommand::Join(name, Some(member)) => format!("team join {name} {member}"),
        TeamCommand::Leave(member) => format!("team leave {member}"),
        TeamCommand::Modify(name, option) => {
            let value = match option {
                TeamOption::Display(text) => format!("displayName {}", literal(text)),
                TeamOption::Prefix(text) => format!("prefix {}", literal(text)),
                TeamOption::Suffix(text) => format!("suffix {}", literal(text)),
                TeamOption::Color(None) => "color reset".into(),
                TeamOption::Color(Some(id)) => format!("color {id}"),
                TeamOption::FriendlyFire(on) => format!("friendlyFire {on}"),
                TeamOption::SeeInvisibles(on) => format!("seeFriendlyInvisibles {on}"),
                TeamOption::NameTag(id) => format!("nametagVisibility {id}"),
                TeamOption::DeathMessage(id) => format!("deathMessageVisibility {id}"),
                TeamOption::Collision(id) => format!("collisionRule {id}"),
            };
            format!("team modify {name} {value}")
        }
    }
}

// The Java trace registers this command subset in an isolated dispatcher.
fn comparison_commands() -> CommandSet {
    use CommandKind::*;
    CommandSet::only(&[
        BossBar,
        RegionBar,
        Clear,
        Difficulty,
        Effect,
        Enchant,
        Experience,
        GameMode,
        GameRule,
        Give,
        Help,
        List,
        Say,
        Scoreboard,
        Seed,
        SetBlock,
        SetWorldSpawn,
        Spawn,
        SpawnPoint,
        Stopwatch,
        Summon,
        Team,
        Teleport,
        TimeQuery,
        TimeSet,
        Trigger,
        Weather,
    ])
}

fn mode_name(mode: GameMode) -> &'static str {
    match mode {
        GameMode::Creative => "creative",
        GameMode::Survival => "survival",
        GameMode::Adventure => "adventure",
        GameMode::Spectator => "spectator",
    }
}

fn parse(input: &str, registry: &RegistrySnapshot) -> String {
    let Ok(command) = comparison_commands().parse(input, [40.5, 64., 40.5], registry) else {
        return "invalid".into();
    };
    match command {
        Command::RegionBar {
            bar,
            target,
            placement,
        } => {
            let mut command = format!("regionbar {}", bar.name());
            if let Some(player) = target {
                command.push(' ');
                command.push_str(&player);
            }
            if let Some(mode) = placement {
                command.push_str(match mode {
                    BarPlacement::BossBar => " BOSS_BAR",
                    BarPlacement::ActionBar => " ACTION_BAR",
                });
            }
            command
        }
        Command::BossBar(action) => bossbar(action),
        Command::Clear {
            target,
            item,
            max_count,
        } => {
            format!(
                "clear {target} {} {max_count}",
                item.as_deref().unwrap_or("*")
            )
        }
        Command::Experience {
            target,
            action,
            unit,
        } => {
            let unit = match unit {
                ExperienceUnit::Points => "points",
                ExperienceUnit::Levels => "levels",
            };
            match action {
                ExperienceAction::Add(amount) => format!("experience add {target} {amount} {unit}"),
                ExperienceAction::Set(amount) => format!("experience set {target} {amount} {unit}"),
                ExperienceAction::Query => format!("experience query {target} {unit}"),
            }
        }
        Command::Effect { target, ref action } => match action {
            EffectAction::Clear(None) => format!("effect clear {target}"),
            EffectAction::Clear(Some(effect)) => format!("effect clear {target} {effect}"),
            EffectAction::Give {
                effect,
                seconds,
                amplifier,
                hide_particles,
            } => {
                let instant = matches!(
                    effect.as_str(),
                    "minecraft:instant_health"
                        | "minecraft:instant_damage"
                        | "minecraft:saturation"
                );
                let ticks = action.duration_ticks(instant).unwrap();
                let seconds = seconds.map_or_else(|| String::from("default"), |s| s.to_string());
                format!(
                    "effect give {target} {effect} {seconds} {amplifier} {hide_particles} {ticks}"
                )
            }
        },
        Command::Enchant {
            target,
            enchantment,
            level,
        } => format!("enchant {target} {enchantment} {level}"),
        Command::Scoreboard(action) => scoreboard(action),
        Command::Trigger { objective, action } => match action {
            TriggerAction::Simple => format!("trigger {objective}"),
            TriggerAction::Add(n) => format!("trigger {objective} add {n}"),
            TriggerAction::Set(n) => format!("trigger {objective} set {n}"),
        },
        Command::Team(action) => team(action),
        Command::Difficulty(None) => "difficulty".into(),
        Command::Difficulty(Some(level)) => format!(
            "difficulty {}",
            match level {
                Difficulty::Peaceful => "peaceful",
                Difficulty::Easy => "easy",
                Difficulty::Normal => "normal",
                Difficulty::Hard => "hard",
            }
        ),
        Command::Teleport([x, y, z]) => format!("tp {x:?} {y:?} {z:?}"),
        Command::Execute(command) => {
            use rustolia::commands::execute::{Destination, Run};
            match command.run {
                Run::Teleport {
                    target: Some(target),
                    destination: Destination::Position { values, relative },
                } if command.contexts.is_empty() => {
                    let [x, y, z] = std::array::from_fn(|i| {
                        values[i] + if relative[i] { command.origin[i] } else { 0. }
                    });
                    format!("tp {target} {x:?} {y:?} {z:?}")
                }
                _ => format!("unexpected teleport: {input}"),
            }
        }
        Command::TeleportTo {
            target,
            destination,
        } => match target {
            Some(target) => format!("tp {target} {destination}"),
            None => format!("tp {destination}"),
        },
        Command::Spawn => "spawn".into(),
        Command::SetWorldSpawn {
            pos: [x, y, z],
            rotation,
        } => {
            let [yaw, pitch] = rotation.resolve([175.25, -17.5]);
            format!(
                "setworldspawn {x} {y} {z} {:x} {:x}",
                yaw.to_bits(),
                pitch.to_bits()
            )
        }
        Command::SpawnPoint {
            target,
            pos: [x, y, z],
            rotation,
        } => {
            let [yaw, pitch] = rotation.resolve([175.25, -17.5]);
            format!(
                "spawnpoint {} {x} {y} {z} {:x} {:x}",
                target.as_deref().unwrap_or("<self>"),
                yaw.to_bits(),
                pitch.to_bits()
            )
        }
        Command::Stopwatch(action) => match action {
            StopwatchCommand::Create(id) => format!("stopwatch create {id}"),
            StopwatchCommand::Query(id, scale) => {
                format!("stopwatch query {id} {:x}", scale.to_bits())
            }
            StopwatchCommand::Restart(id) => format!("stopwatch restart {id}"),
            StopwatchCommand::Remove(id) => format!("stopwatch remove {id}"),
        },
        Command::Summon {
            entity,
            pos: [x, y, z],
        } => format!("summon {entity} {x:?} {y:?} {z:?}"),
        Command::List => "list".into(),
        Command::ListUuids => "list uuids".into(),
        Command::Help => "help".into(),
        Command::Give {
            target,
            item,
            count,
        } => {
            let id = if let Some(item) = item {
                assert_eq!(item.count, 1, "{input}");
                assert!(item.components().is_empty(), "{input}");
                item.id
            } else {
                "minecraft:air".into()
            };
            format!("give {target} {id} {count}")
        }
        Command::Seed => "seed".into(),
        Command::Say(message) => format!("say {message}"),
        Command::TimeMarker(marker) => format!(
            "set {}",
            match marker {
                "minecraft:day" => 1000,
                "minecraft:noon" => 6000,
                "minecraft:night" => 13000,
                "minecraft:midnight" => 18000,
                _ => panic!("unexpected marker {marker}"),
            }
        ),
        Command::TimeSet(ticks) => format!("set {ticks}"),
        Command::Clock { clock, action } => {
            let prefix = clock.map_or_else(String::new, |id| format!("of {id} "));
            let action = match action {
                ClockAction::QueryTime => "query time".into(),
                ClockAction::QueryTimeline { id, repetition } => {
                    let suffix = if repetition { " repetition" } else { "" };
                    format!("query {id}{suffix}")
                }
                ClockAction::Set(ticks) => format!("set {ticks}"),
                ClockAction::SetMarker(id) => format!("marker {id}"),
                ClockAction::Add(ticks) => format!("add {ticks}"),
                ClockAction::Pause(true) => "pause".into(),
                ClockAction::Pause(false) => "resume".into(),
                ClockAction::Rate(rate) => format!("rate {rate}"),
            };
            format!("{prefix}{action}")
        }
        Command::Weather(_, _) => "weather".into(),
        Command::TimeQuery(query) => format!(
            "query {}",
            match query {
                TimeQuery::Time => "time",
                TimeQuery::GameTime => "gametime",
                TimeQuery::Day => "day",
                TimeQuery::DayRepetition => "repetition",
            }
        ),
        Command::GameRule(rule, value) => match value {
            Some(value) => format!("gamerule {} {value}", rule.id()),
            None => format!("gamerule {}", rule.id()),
        },
        Command::GameMode(mode) => format!("gamemode {}", mode_name(mode)),
        Command::GameModeTargets(mode, _) => {
            let target = input.split_whitespace().nth(2).unwrap();
            format!("gamemode {} {target}", mode_name(mode))
        }
        Command::SetBlock {
            pos: [x, y, z],
            state,
        } => format!(
            "setblock {x} {y} {z} {}",
            registry.block_id(&state).unwrap()
        ),
        other => format!("unexpected parse: {other:?}"),
    }
}

#[test]
#[ignore = "requires JDK 25 and ./gradlew applyAllPatches"]
fn command_trees_parses_and_suggestions_match_canvas() {
    if RegistrySnapshot::needs_export(VANILLA_SNAPSHOT).unwrap() {
        gradle(
            "parity/registry/dump.gradle",
            ":canvas-server:rustoliaRegistryDump",
            &[],
        );
    }
    let registry = RegistrySnapshot::load(VANILLA_SNAPSHOT).unwrap();
    let temp = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).unwrap();
    let dir = temp.path();
    fs::write(dir.join("parse"), PARSE.join("\n")).unwrap();
    fs::write(dir.join("suggest"), SUGGEST.join("\n")).unwrap();
    fs::write(dir.join("objectives"), OBJECTIVES.join("\n")).unwrap();
    fs::write(dir.join("bossbars"), BOSSBARS.join("\n")).unwrap();
    fs::write(dir.join("stopwatches"), STOPWATCHES.join("\n")).unwrap();
    fs::write(dir.join("teams"), TEAMS.join("\n")).unwrap();
    fs::write(dir.join("players"), PLAYERS.join("\n")).unwrap();
    let summon = CommandSet::only(&[CommandKind::Summon]);
    let summonable = registry
        .entries("minecraft:entity_type")
        .unwrap()
        .iter()
        .filter(|id| {
            summon
                .parse(&format!("summon {id}"), [0.; 3], &registry)
                .is_ok()
        })
        .map(String::as_str)
        .collect::<Vec<_>>()
        .join("\n");
    fs::write(dir.join("summonable"), summonable).unwrap();
    gradle(
        "parity/commands/trace.gradle",
        ":canvas-server:rustoliaCommandsTrace",
        &[format!("-PrustoliaTrace={}", dir.display())],
    );

    let arithmetic = fs::read_to_string(dir.join("operations")).unwrap();
    assert_eq!(arithmetic.lines().count(), 9 * 8 * 8);
    for row in arithmetic.lines() {
        let mut fields = row.split(' ');
        let symbol = fields.next().unwrap();
        let left = fields.next().unwrap().parse().unwrap();
        let right = fields.next().unwrap().parse().unwrap();
        let input = format!("scoreboard players operation @s wins {symbol} Alice points");
        let Command::Scoreboard(ScoreboardCommand::Operation(_, _, op, _, _)) =
            CommandSet::all().parse(&input, [0.; 3], &registry).unwrap()
        else {
            panic!("{input}");
        };
        let actual = op.apply(left, right).map_or_else(
            || "div0".to_owned(),
            |target| {
                format!(
                    "{target} {}",
                    if op == ScoreOperation::Swap {
                        left
                    } else {
                        right
                    }
                )
            },
        );
        assert_eq!(actual, fields.collect::<Vec<_>>().join(" "), "{row}");
    }

    for (name, set) in [
        ("all", comparison_commands()),
        (
            "travel",
            CommandSet::only(&[CommandKind::Teleport, CommandKind::Spawn]),
        ),
        ("empty", CommandSet::only(&[])),
        ("set", CommandSet::only(&[CommandKind::TimeSet])),
        ("query", CommandSet::only(&[CommandKind::TimeQuery])),
        ("bossbar", CommandSet::only(&[CommandKind::BossBar])),
        ("regionbar", CommandSet::only(&[CommandKind::RegionBar])),
        ("stopwatch", CommandSet::only(&[CommandKind::Stopwatch])),
        ("difficulty", CommandSet::only(&[CommandKind::Difficulty])),
        ("effect", CommandSet::only(&[CommandKind::Effect])),
        ("enchant", CommandSet::only(&[CommandKind::Enchant])),
        ("experience", CommandSet::only(&[CommandKind::Experience])),
        ("clear", CommandSet::only(&[CommandKind::Clear])),
        ("give", CommandSet::only(&[CommandKind::Give])),
        ("team", CommandSet::only(&[CommandKind::Team])),
        ("spawnpoint", CommandSet::only(&[CommandKind::SpawnPoint])),
        ("scoreboard", CommandSet::only(&[CommandKind::Scoreboard])),
        ("trigger", CommandSet::only(&[CommandKind::Trigger])),
        (
            "setworldspawn",
            CommandSet::only(&[CommandKind::SetWorldSpawn]),
        ),
    ] {
        let java = fs::read(dir.join(format!("tree_{name}"))).unwrap();
        assert_eq!(java[0], 16);
        assert_eq!(set.tree(), java[1..], "tree {name}");
    }

    let mut differences = Vec::new();
    for (i, &input) in PARSE.iter().enumerate() {
        let java = fs::read_to_string(dir.join(format!("parse_{i}"))).unwrap();
        let rust = parse(input, &registry);
        if java != rust {
            differences.push(format!("{input:?}: Rust {rust:?} Canvas {java:?}"));
        }
    }
    let ids: Vec<_> = STOPWATCHES.iter().map(|id| id.to_string()).collect();
    let bars: Vec<_> = BOSSBARS.iter().map(|id| id.to_string()).collect();
    let teams: Vec<_> = TEAMS.iter().map(|name| name.to_string()).collect();
    let players: Vec<_> = PLAYERS.iter().map(|name| name.to_string()).collect();
    let objectives: Vec<_> = OBJECTIVES.iter().map(|name| name.to_string()).collect();
    let triggers = ["Vote", "Round_Ready"].map(String::from);
    let locked = ["Locked", "Missing"].map(String::from);
    let all_triggers = [triggers.as_slice(), &locked].concat();
    let scores = |input: &str| ScoreSuggestions {
        objectives: &objectives,
        players: &players,
        triggers: &triggers,
        enable: match ScoreSuggestions::enable_target(input) {
            Some("@s") => &locked,
            Some(_) => &all_triggers,
            None => &[],
        },
    };
    for (i, &input) in SUGGEST.iter().enumerate() {
        let id = if i == 0 { -1 } else { 500 + i as i32 };
        let java = fs::read(dir.join(format!("suggest_{i}"))).unwrap();
        assert_eq!(java[0], 15);
        let body = input.strip_prefix('/').unwrap_or(input);
        let rust = if body.starts_with("stopwatch ")
            || body.starts_with("bossbar ")
            || body.starts_with("regionbar ")
            || body.starts_with("canvas ")
            || body.starts_with("canvas:regionbar ")
            || body.starts_with("effect ")
            || body.starts_with("enchant ")
            || body.starts_with("experience ")
            || body.starts_with("xp ")
            || body.starts_with("clear ")
            || body.starts_with("give ")
            || body.starts_with("team ")
            || body.starts_with("spawnpoint ")
            || body.starts_with("scoreboard ")
            || body.starts_with("trigger ")
        {
            let response = if body.starts_with("stopwatch ") {
                comparison_commands().suggestions_with_stopwatches(id, input, &registry, &ids)
            } else if body.starts_with("bossbar ") {
                comparison_commands()
                    .suggestions_with_bossbars(id, input, &registry, &bars, &players)
            } else if body.starts_with("scoreboard ") || body.starts_with("trigger ") {
                comparison_commands().suggestions_with_scoreboard(
                    id,
                    input,
                    &registry,
                    scores(input),
                )
            } else {
                comparison_commands().suggestions_with_teams(id, input, &registry, &teams, &players)
            };
            // The command handler suppresses an empty response. The Java
            // fixture still serializes the corresponding empty packet.
            let empty = CommandSet::only(&[]).suggestions(id, input, &registry);
            assert_eq!(response.is_none(), java[1..] == empty, "{input:?}");
            response.unwrap_or(empty)
        } else {
            comparison_commands().suggestions(id, input, &registry)
        };
        if java[1..] != rust {
            let start = rust
                .iter()
                .zip(&java[1..])
                .take_while(|(a, b)| a == b)
                .count();
            differences.push(format!(
                "{input:?} byte {start}: Rust {:?} Canvas {:?}",
                &rust[start..rust.len().min(start + 48)],
                &java[start + 1..java.len().min(start + 49)]
            ));
        }
    }
    assert!(differences.is_empty(), "{}", differences.join("\n"));
    let travel = CommandSet::only(&[CommandKind::Teleport, CommandKind::Spawn]);
    for root in ["regionbar", "canvas:regionbar", "canvas regionbar"] {
        assert!(
            travel
                .parse(&format!("{root} tps_bar"), [0.; 3], &registry)
                .is_err()
        );
        assert!(
            travel
                .suggestions_with_teams(21, &format!("/{root} "), &registry, &teams, &players)
                .is_none()
        );
    }
    assert!(travel.parse("bossbar list", [0.; 3], &registry).is_err());
    assert!(
        travel
            .suggestions_with_bossbars(18, "/bossbar get ", &registry, &bars, &players)
            .is_none()
    );
    for unsupported in [
        "bossbar set raid players @p",
        "bossbar add raid {text:Hi,color:red}",
    ] {
        assert!(
            CommandSet::all()
                .parse(unsupported, [0.; 3], &registry)
                .is_err()
        );
    }
    assert!(
        travel
            .parse("give Alice stone", [0.; 3], &registry)
            .is_err()
    );
    assert!(
        travel
            .suggestions_with_teams(17, "/give A", &registry, &[], &players)
            .is_none()
    );
    assert!(travel.parse("clear", [0.; 3], &registry).is_err());
    assert!(
        travel
            .suggestions_with_teams(16, "/clear @s st", &registry, &[], &players)
            .is_none()
    );
    for root in ["experience", "xp"] {
        assert!(
            travel
                .parse(&format!("{root} query @s levels"), [0.; 3], &registry)
                .is_err()
        );
        assert!(
            travel
                .suggestions_with_teams(15, &format!("/{root} add A"), &registry, &[], &players)
                .is_none()
        );
    }
    assert!(
        travel
            .parse("scoreboard players list", [0.; 3], &registry)
            .is_err()
    );
    let guest = CommandSet::only(&[CommandKind::Trigger]);
    assert!(
        guest
            .parse(
                "scoreboard players operation @s wins = Alice points",
                [0.; 3],
                &registry
            )
            .is_err()
    );
    assert!(guest.parse("trigger Vote", [0.; 3], &registry).is_ok());
    assert!(
        guest
            .parse("scoreboard players enable @s Vote", [0.; 3], &registry)
            .is_err()
    );
    let remove = "/scoreboard objectives remove ";
    for restricted in [guest, travel] {
        assert!(
            restricted
                .parse("effect clear", [0.; 3], &registry)
                .is_err()
        );
        assert!(
            restricted
                .suggestions_with_teams(14, "/effect give @a ", &registry, &[], &players)
                .is_none()
        );
        assert!(
            restricted
                .suggestions_with_scoreboard(11, remove, &registry, scores(remove))
                .is_none()
        );
    }
    assert!(
        travel
            .parse("enchant @s mending", [0.; 3], &registry)
            .is_err()
    );
    assert!(
        travel
            .suggestions_with_teams(14, "/enchant @s ", &registry, &[], &players)
            .is_none()
    );
    assert!(travel.parse("spawnpoint @a", [0.; 3], &registry).is_err());
    assert!(travel.parse("setworldspawn", [0.; 3], &registry).is_err());
    assert!(
        travel
            .suggestions_if_any(13, "/setworldspawn ", &registry)
            .is_none()
    );
    assert!(
        travel
            .suggestions_with_teams(10, "/spawnpoint A", &registry, &teams, &players)
            .is_none()
    );
    assert!(travel.parse("team list", [0.; 3], &registry).is_err());
    assert!(
        travel
            .suggestions_with_teams(12, "/team join ", &registry, &teams, &[])
            .is_none()
    );
    assert!(travel.parse("difficulty", [0.; 3], &registry).is_err());
    assert!(travel.parse("difficulty hard", [0.; 3], &registry).is_err());
    assert!(
        travel
            .suggestions_if_any(12, "/difficulty ", &registry)
            .is_none()
    );
    assert!(travel.parse("seed", [0.; 3], &registry).is_err());
    assert!(travel.parse("summon pig", [0.; 3], &registry).is_err());
    assert!(
        travel
            .parse("stopwatch create race", [0.; 3], &registry)
            .is_err()
    );
    assert!(
        travel
            .suggestions_with_stopwatches(33, "/stopwatch query ", &registry, &ids)
            .is_none()
    );
    assert!(travel.suggestions_if_any(12, "/se", &registry).is_none());
    assert!(travel.suggestions_if_any(12, "/t", &registry).is_some());
    assert!(
        CommandSet::all()
            .parse("setblock 0 0 0 chest{}", [0.; 3], &registry)
            .is_err()
    );
}
