use rustolia::commands::{CommandKind, CommandSet, ScoreSuggestions};

#[test]
fn travel_alias_redirects_to_teleport_and_root_is_last() {
    let travel = CommandSet::only(&[CommandKind::Spawn, CommandKind::Teleport]);
    // The restricted alias redirects to node 2. Teleport has direct and
    // target-prefixed coordinate and entity destinations. The root index
    // follows all nine breadth-first node records.
    assert_eq!(
        travel.tree(),
        b"\x09\x00\x03\x01\x02\x03\x05\x00\x05spawn\
          \x21\x03\x04\x05\x06\x08teleport\x29\x00\x02\x02tp\
          \x06\x00\x08location\x0a\x06\x00\x0bdestination\x06\x01\
          \x02\x02\x07\x08\x07targets\x06\x00\
          \x06\x00\x08location\x0a\x06\x00\x0bdestination\x06\x01\x00"
    );
    assert_eq!(
        travel.usage(),
        [
            "/spawn",
            "/teleport [player] <x> <y> <z>",
            "/teleport [player] <destination>",
            "/tp [player] <x> <y> <z>",
            "/tp [player] <destination>",
        ]
    );
    let none = travel
        .without(CommandKind::Teleport)
        .without(CommandKind::Spawn);
    assert!(none.usage().is_empty());
    assert_eq!(none.tree(), [1, 0, 0, 0]);
}

#[test]
fn time_query_and_mutation_can_be_filtered_separately() {
    let query = CommandSet::only(&[CommandKind::TimeQuery]);
    let set = CommandSet::only(&[CommandKind::TimeSet]);
    assert!(query.contains(CommandKind::TimeQuery));
    assert!(!query.contains(CommandKind::TimeSet));
    assert!(query.usage()[0].starts_with("/time query"));
    assert!(!query.tree().windows(3).any(|s| s == b"set"));
    assert!(set.usage()[0].starts_with("/time set"));
    assert!(!set.tree().windows(5).any(|s| s == b"query"));
    assert!(set.tree().windows(20).any(|s| s == b"minecraft:ask_server"));
    let usages = CommandSet::default().usage();
    assert_eq!(usages.len(), 101);
    assert!(usages.contains(&"/stop"));
    assert!(usages.contains(&"/schedule <function <id|#tag> <time> [append|replace]|clear <id>>"));
    assert!(usages.contains(&"/save-all [flush]"));
    assert!(usages.contains(&"/regionbar <tps_bar|ram_bar> [players] [action_bar|boss_bar]"));
    assert!(usages.contains(&"/enchant <@s|player> <enchantment> [level]"));
    assert!(usages.contains(&"/setworldspawn [<x> <y> <z> [<yaw> <pitch>]]"));
    assert_eq!(
        &usages[..4],
        [
            "/advancement <grant|revoke> <@s|@a|player> <only|from|until|through|everything> [advancement] [criterion]",
            "/attribute <target> <attribute> <get|base|modifier> ...",
            "/bossbar <add|remove|list|set|get> ...",
            "/clear [@s|player] [item|#tag|*] [maxCount]",
        ]
    );
    assert_eq!(
        &usages[7..9],
        [
            "/difficulty [peaceful|easy|normal|hard]",
            "/effect <clear|give> [targets] [effect] [seconds|infinite] [amplifier] [hideParticles]",
        ]
    );
}

#[test]
fn experience_and_xp_share_one_permission_and_one_command_tree() {
    let xp = CommandSet::only(&[CommandKind::Experience]);
    assert_eq!(
        xp.usage(),
        [
            "/experience <add|set|query> <@s|player> [amount] [points|levels]",
            "/xp <add|set|query> <@s|player> [amount] [points|levels]",
        ]
    );
    // Root children 1 and 2. Both are restricted, xp redirects to 1.
    let tree = xp.tree();
    assert!(
        tree.starts_with(
            b"\x11\x00\x02\x01\x02\x21\x03\x03\x04\x05\x0aexperience\x29\x00\x01\x02xp"
        )
    );
    let none = xp.without(CommandKind::Experience);
    assert!(none.usage().is_empty());
    assert_eq!(
        none.tree_with_plugins(&["experience".into(), "xp".into()]),
        [1, 0, 0, 0]
    );
}

#[test]
fn clear_uses_an_item_predicate_and_a_nonnegative_count() {
    let clear = CommandSet::only(&[CommandKind::Clear]);
    // All four nodes execute. The target is players(), item is parser 15
    // and maxCount is an integer with an inclusive lower bound of zero.
    assert_eq!(clear.tree(), b"\x05\x00\x01\x01\x25\x01\x02\x05clear\x06\x01\x03\x07targets\x06\x02\x06\x01\x04\x04item\x0f\x06\x00\x08maxCount\x03\x01\x00\x00\x00\x00\x00");
    let weather =
        CommandSet::only(&[CommandKind::Clear, CommandKind::Weather]).without(CommandKind::Clear);
    assert_eq!(
        weather.usage(),
        ["/weather <clear|rain|thunder> [duration]"]
    );
    assert_eq!(weather.tree_with_plugins(&["clear".into()]), weather.tree());
    assert!(weather.tree().windows(5).any(|s| s == b"clear"));
}

#[test]
fn trigger_is_public_and_independent_of_scoreboard_administration() {
    let trigger = CommandSet::only(&[CommandKind::Trigger]);
    assert_eq!(trigger.usage(), ["/trigger <objective> [add|set <value>]"]);
    // The unrestricted root has no executor. The objective executes by
    // itself and requests server completions. Both child values are signed.
    assert_eq!(trigger.tree(), b"\x07\x00\x01\x01\x01\x01\x02\x07trigger\x16\x02\x03\x04\x09objective\x18\x14minecraft:ask_server\x01\x01\x05\x03add\x01\x01\x06\x03set\x06\x00\x05value\x03\x00\x06\x00\x05value\x03\x00\x00");
    assert_eq!(
        trigger
            .without(CommandKind::Trigger)
            .tree_with_plugins(&["trigger".into()]),
        [1, 0, 0, 0]
    );
}

#[test]
fn enable_completion_uses_the_requested_score_holder() {
    let target = ScoreSuggestions::enable_target;
    assert_eq!(target("/scoreboard players enable @s "), Some("@s"));
    assert_eq!(
        target("scoreboard players enable #counter ta"),
        Some("#counter")
    );
    assert_eq!(target("scoreboard players enable Sam"), None);
    assert_eq!(target("scoreboard players enable Sam Goal "), None);
    assert_eq!(target("scoreboard players enable @a "), None);
    assert_eq!(target("scoreboard players set Sam "), None);
}

#[test]
fn datapack_roots_expose_reload_function_and_pack_selection() {
    let commands = CommandSet::only(&[
        CommandKind::Reload,
        CommandKind::Function,
        CommandKind::DataPack,
    ]);
    let tree = commands.tree();
    for name in [
        "reload",
        "function",
        "datapack",
        "list",
        "enabled",
        "available",
        "enable",
        "disable",
        "with",
        "storage",
    ] {
        assert!(
            tree.windows(name.len())
                .any(|entry| entry == name.as_bytes()),
            "missing {name}"
        );
    }
    assert!(!CommandSet::only(&[CommandKind::Help]).contains(CommandKind::Function));
}
