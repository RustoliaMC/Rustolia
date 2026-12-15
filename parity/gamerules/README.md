# Local game rules

The default 26.3 feature set contains 47 booleans and 11 integers. The
[rule registry](../../src/gamerules.rs) supplies their identifiers, defaults,
Brigadier arguments and validation limits. The minecart improvements
experiment is disabled. Loading a copied world prefers the overworld's
`data/minecraft/game_rules.dat` and falls back to the global file. Changes
are saved to the disposable outer directory at shutdown. Existing custom
NBT entries are retained. The reader requires current-version saved data
and the byte and integer tag types produced by the Java codec.

Use `/gamerule keep_inventory` to read a value and
`/gamerule minecraft:keep_inventory true` to change it. Both the local
command and game-rule settings packets use the same global owner and
underlying store. This loopback route gives all connected players access
to game-master controls. It has no operator broadcast service. Storing
a rule does not enable subsystems that have yet to be ported. Login
flags and live client events cover immediate respawn, limited crafting
and reduced debug information. Connections can coalesce rapid flag
updates before the next socket poll. The time manager handles
`advance_time` and publishes new clock rates.

## Verification

Run the following after applying Canvas patches and selecting JDK 25.

```sh
cargo test --locked --test gamerules
cargo test --locked --test registry_parity -- --ignored
cargo test --locked --test commands_parity --test gamerules_parity -- --ignored
```

[CommandTrace](../commands/CommandTrace.java) compares command tree bytes,
argument parsing and tab suggestions against the assembled dispatcher.
Java's game rule key set is unordered. The probe sorts the actual short
and qualified node pairs by short ID before encoding both trees.

[RuleClient](RuleClient.java) compares all 58 default values and edited
values using the assembled Java registry, GameRuleMap codec and two TCP
connections. It verifies queries, changes, unchanged-value errors, feedback
suppression, unknown and invalid UI entries, notifications, time freeze and
resume, the login flags and state across a restart. Java also decodes the
Rust file and Rust decodes Java files. These are isolated test worlds.
No Java game server or data upgrade runs.
