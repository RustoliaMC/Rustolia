# Player data and explicit imports

The local player store uses `players/data/<uuid>.dat` under the lab root.
A copied world also contains Java profiles in `world/players/data`. Ordinary
logins only read the outer store. The presence of a Java file never imports
it or authorizes a login.

## Opting into one profile

Use a stopped disposable copy created by `copy-world`. With the pinned
registry snapshot available, select one profile explicitly.

```
rustolia import-player <copy-dir> offline <hyphenated-uuid> <exact-name>
rustolia import-player <copy-dir> online <hyphenated-uuid> <exact-name>
```

The equivalent Rust API is `rustolia::play::import_player(root, mode, uuid,
name, registry)`. Use the directory containing `rustolia.copy`. The command
holds that marker's lock and the inner Java session lock. It reads one
primary file at the given UUID, validates the embedded UUID and checks
`bukkit.lastKnownName` when present. It never scans by name or restores a
donor from a backup. Existing outer profiles and backups prevent import.
Publication uses a synced temporary file and a create-only hard link.

Offline mode requires the name-derived Java offline UUID, including case.
Offline names do not authenticate an account. Use offline imports only in
a trusted local session. Online mode requires a version 4 UUID and the
corresponding verified login mode at play time. The import itself performs
no network lookup. The outer profile has a private `rustolia:copied_player`
field binding mode, UUID and name. A different name or login mode cannot
open that profile. No UUID translation, operator list or permissions are
imported.

## Scope

The donor must have current data, a supported overworld position in an
existing full inline chunk, compatible abilities, health, food, XP and
effects, and inventories the live menu codecs can represent. Invalid slot
layouts, unsupported stack fields or components, sleeping or mounted players,
pending respawn, and pending region recovery are rejected. Hidden ender rows
in imported profiles survive local saves even when fewer rows are visible.
Other profile fields are retained as NBT. This does not implement every
persisted player system, including custom attributes, mounts, achievements
and statistics. Location checks establish the dimension, bounds and chunk
presence. They do not test spawn collision or select a different position.

## Checks

After applying the Canvas patches and exporting the registry snapshot, run

```
cargo test --locked --test player_data --test player_data_parity -- --include-ignored
cargo test --locked --lib import_tests -- --include-ignored
```

The Linux import fixture uses temporary directories and does not open a
listener. `ImportedPlayer.java` constructs an offline donor from Canvas
inventory, equipment, ender chest, food and player codecs. The test imports
it, exercises the local player load and confirmed save paths, then reads it
again in Java. It verifies changed stacks, an unchanged damaged helmet,
hidden slot 53, food, health, XP, pose, UUID and private fields. Both the
original and the copied donor must remain byte-identical. Additional cases
exercise the identity and lock checks, corrupt or missing profiles, unsafe
paths, an existing backup and incompatible data. The online identity case
tests only local binding rules with a synthetic UUID.

## Respawn experience

`PlayerData::respawn_experience` reads the inputs Bukkit carries between
death and the next reset. Missing fields default to false or zero.
`set_respawn_experience` writes a changed value under `bukkit` with a byte
for `keepLevel` and signed ints for `newLevel`, `newTotalExp` and `newExp`.
It preserves `expToDrop`, timestamps, the last known name, plugin fields
and the player's current XP. A no-op leaves the original compound intact,
including an absent compound. Numeric tags use the pinned Java byte and
int conversions. The local editor rejects nonnumeric fields before any
changes to avoid overwriting malformed data.

`PlayerTrace.java` calls the real `CraftPlayer.setExtraData` and
`readExtraData` methods on mocked player handles, using the 26.3 value
codecs. The round trip checks a fresh Rust profile and a Java profile
edited by Rust, including signed integer extremes, the exact NBT tag
types and an unchanged backup. These checks cover storage independently
of the gameplay reset and XP award logic.
