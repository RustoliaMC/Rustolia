# Anvil storage and grouped writes

`RegionFile::open` validates the region header without modifying it.
`read_limited` enforces separate encoded and decoded byte limits.
`read_chunk` also verifies the embedded coordinates.
`write_new_region` and `write_new_chunks` publish new files only.
The Java fixture exchanges gzip, zlib, uncompressed and LZ4 streams and
an oversized external stream with the patched Canvas region implementation.

## Updating locked disposable worlds

The play server holds the marker lock throughout the session. Copied
overworlds additionally require the Java-compatible session lock.
`Save::write` commits one chunk. `Save::write_pair` accepts two distinct
chunks. The caller holds the affected file stripes in sorted order, stages
off the tick thread, and publishes new in-memory snapshots only after success.
A target external stream is read-only. Unaffected compressed streams,
timestamps and references to existing external files are carried forward.

One region is compacted into a synced sibling and published with one rename.
For multiple regions, all files are staged first. Hard links retain the originals
in a private directory. A bounded binary manifest records signed region
coordinates and SHA-256 digests of the old and new files, with an explicit
absence marker for previously missing files. Renaming this directory to
`.rustolia-pair` and syncing the region directory precedes all replacements.
The journal is retired only after all replacements have been synced.

A pending journal means rollback, including after all destination renames.
Reopening the disposable world checks the manifest, file identities by digest,
and allowed names before restoring any region. Backups remain valid through
a second interruption. Corruption, unexpected files and symbolic links stop
recovery. Leave the directory intact for inspection if recovery fails.
An interruption outside the active journal window can leave unused staging
files. They are ignored on startup.

This protocol requires same-filesystem hard links and atomic renames.
Directory syncing runs on Unix. External readers could observe intermediate
files during a multi-region update. Each journal covers a group of inline
writes in one directory. Terrain, ground entities, POIs, profiles and world
metadata each commit separately. A process failure can still split a pickup
or drop across a player save and a ground checkpoint.

## Reproducing checks

After applying the Canvas patches and exporting the registry snapshot, run

```
cargo test --locked --test storage -- --include-ignored
cargo test --locked --lib pair -- --include-ignored
```

The recovery tests interrupt publication before, between and after the
renames with every prior region presence combination. A child process also
exits during a locked write. The next world open must restore the original
bytes before serving any chunks. Other cases cover failed rollback validation,
concurrent disjoint updates, peer snapshots, external markers and lock order.

## Existing storage in copied Java worlds

The play server can edit ordinary existing single chests, both halves of
a matching double chest, and barrels with the configured one to six rows.
This requires a current-version, full, inline chunk in a disposable
overworld copy. Both halves must be valid, including the unchanged half.
Before writing, the server compares each live inventory with the menu's
previous snapshot. It checks the marker and Java session locks again. Changing the
slot list preserves unrelated block entities and fields. A copied barrel
uses a live palette for its OPEN property while the saved palette, light
layers and heightmaps remain intact.

The [chunk writer](../../src/play/world/save.rs) hashes the exact uncompressed
NBT bytes of each writable record with SHA-256. Menu writes and dirty
checkpoints recheck each affected disk record once against that fingerprint.
Furnace and brewing timers can advance in memory without invalidating that
comparison. The baseline follows unsaved changes across a view reload.
For a player edit, the baseline advances only after the disk write succeeds
and the owner confirms installation of every replacement. If the owner
stops before installation, a later checkpoint rejects the stale snapshot.
An external change detected before writing leaves the affected record
untouched. Other tools must respect the session lock throughout the write.

Menus accept ordinary stacks with the supported item patches and plain
custom names passing the current 50 UTF-16 unit name check. A plain label
on the right half takes precedence over the left. Rich labels, locks,
unresolved loot tables or lootable metadata, packed entities, unrecognized
stack fields, unsupported components, invalid slot layouts and external
streams remain protected. Reducing the barrel row count cannot truncate an
occupied slot. Existing protections against creating, breaking and replacing
copied containers remain in effect. This path does not migrate save versions,
evaluate custom lock predicates or unpack pending loot.

On Linux, after the same build and registry steps, run

```
cargo test --locked --lib copied_storage -- --include-ignored
cargo test --locked --lib copied_timer_
```

The [checkpoint tests](../../src/play/world/save/checkpoints.rs) stage
timer changes on a temporary copy. They check rejection of a changed NaN
payload in an unrelated tag, retry after restoring the original bytes,
paired writes across two region files, loss of the owner after a disk write
and release of unloaded snapshots.

The Rust fixture constructs a minimal level and chunk palettes at signed
coordinates. `CopiedStorage.java` uses the actual Canvas block entities and
region writer to populate a single chest, a six-row barrel and a double
chest spanning two regions. Two Rust views exercise the owner APIs, stale
menu rejection and reopening the copy. Java then reads the edited regions
and checks four slot counts, damaged tools, custom names and private fields.
The original regions must remain byte-identical. Separate rejection tests
cover a protected partner, changed disk state, invalid version, replaced
session lock and external streams. This fixture uses disposable synthetic
terrain and direct owner APIs. It does not launch a client, load a production
world or cover a transaction between a player profile and a container.

### Copied workstations

Furnaces, smokers, blast furnaces and brewing stands can resume timers
in full, inline overworld chunks while they are block ticking. Their
menus compare current slots before applying an edit, so intervening
progress survives. They do not authorize placing or replacing the
underlying block. Locked, named, packed or ambiguous block entities,
unsupported components and unrecognized recipe ledgers stay protected.
A machine can be skipped while compatible neighbors keep running.

The [owner checks](../../src/play/world/copied_storage/tests/machines.rs)
exercise staggered timers, unload, replacement, stale views, defaults and
unrelated fields. The [Java fixture](../copy/machines.gradle) creates
four active machines. A [survival client](../../tests/play_parity.rs)
withdraws gold, XP and a potion, then rejoins before Java reopens the
data. The original level and region files are compared byte for byte.
Lighting caches can be invalidated on lit transitions. Bottle changes
preserve them. Both transitions preserve heightmaps.

## Ground items and experience orbs in a copied overworld

Current Java copies require no import command. During ground installation,
Rust holds the disposable marker and Java session locks, recovers any pending
entity journal, and scans the copied overworld's `entities/r.X.Z.mca` files.
It indexes supported standalone items and experience orbs once. Owners
advance them when their terrain is entity ticking. Unloading a view retains
the index, and opening the same view again cannot reload a collected entity.
Ordinary flat worlds and terrain previews retain their existing wrapper file.

Activation requires current data version 5023, a full inline terrain chunk
and an inline entity record. Mounts, passengers, other entity types, opaque
root fields, plugin data, unsupported stacks and unknown orb metadata remain
inert. The importer also protects hidden, invulnerable, glowing, silent,
burning and tagged entities. Missing or unsuitable terrain leaves the
corresponding records inactive. An external entity stream is kept opaque and
its slot cannot receive new entities. Invalid headers, incompatible versions,
malformed common entity data and duplicate UUIDs in the scanned inline data
stop startup. The importer does not enumerate UUIDs inside external streams.

A checkpoint serializes immutable snapshots outside the owner lock. It
compares the canonical representations of active entities with the previous
checkpoint and checks the SHA-256 digest of each changed disk record before
replacing it. Only managed roots can move or disappear. Unchanged and
unsupported records preserve their NBT values and list order. A no-op leaves
region bytes intact. A move between regions, a merge or a pickup is included
in one grouped entity checkpoint. The separate auxiliary editor rejects
pending entity journals until ground installation has recovered them.

This bounded startup scan accepts up to 1,024 regions, 65,536 chunk slots,
262,144 inline entities including passengers, and 16,384 active roots.
Individual active roots are limited to 64 KiB. Each inline stream allows
8 MiB encoded and decoded, and the combined decoded data allows 64 MiB.
The per-record NBT decoder also caps estimated allocations at 32 MiB,
depth at 64 and tags at 250,000. Larger inputs fail explicitly. Replacements
must fit the 255-sector inline limit. This path does not implement arbitrary
world streaming, old-version conversion, general mob simulation, or Paper
per-type save limits. The index represents one copied overworld.

### Older Rustolia copies with a separate items file

A nonempty `rustolia.items.dat` in a copy can overlap Java entities. Play
leaves it intact and requires explicit migration. Stop the copy first and
use its outer directory. The command requires the matching registry snapshot.

```
cargo run --locked -- migrate-ground <copy-dir>
```

`play::migrate_ground` accepts only a locked disposable Java copy with
current metadata. It requires canonical, losslessly representable v1 records
and full inline terrain at all destinations. External entity streams prevent
a complete UUID check, so migration refuses such copies. The old gzip and its
decoded content each have an 8 MiB limit. A conflicting UUID, archive or
unsupported record leaves the wrapper file unconsumed. An empty or missing
wrapper requires no action.

The migration writes a byte-identical `rustolia.items.dat.migrating` backup,
publishes one entity checkpoint and re-reads every migrated UUID and NBT
digest before archiving the gzip as `rustolia.items.dat.migrated`. The old
file is removed last. After an interruption, rerun the same command. The
journal restores an unfinished publication. A matching backup allows an
already completed transfer to finish archival without reinserting entities.
Partial or divergent matches fail closed. An archive alone is never replayed.

### Offline verification

On Linux, with the patched classes and exported registry, run

```
cargo test --locked --lib play::world::ground:: -- --include-ignored
cargo test --locked --test storage_ground -- --include-ignored
cargo test --locked --test auxiliary --test auxiliary_parity -- --include-ignored
```

`CopiedGround.java` uses Moonrise's forced chunk save and entity list merge,
the ordinary pose codecs, and Canvas's actual item and orb additional save
and load methods with mocked live fields. Java writes a mixed region, then
Rust owner callbacks collect two of 42 stones and one of two 130,001-point
orb units. Java reopens it and verifies the retained counts, UUIDs, positions,
metadata, protected drop, minecart and rider. Rust collects the rest and
reopens without duplicating any active roots. Other cases exercise
cross-region motion, new drops and awards, stale or replaced files, locked
and ambiguous saves, process exit after the first region rename, bounded
loading, external neighbors, migration retries and the CLI. The tests use
synthetic terrain and temporary copies without starting a game listener.
