# Vanilla registry snapshot

From the repository root, use JDK 25 and the pinned Canvas sources. Apply the
patches once for each new checkout or upstream revision. Rebuild the snapshot
after a clean build, a version change or an upgrade from any earlier format.

```sh
./gradlew applyAllPatches
./gradlew --quiet --no-configuration-cache -I parity/registry/dump.gradle :canvas-server:rustoliaRegistryDump
```

The dedicated and plugin launchers check the version header and request a
fresh export if it is stale. Standalone tests that prepare the registry
automatically can also replace an older snapshot with a valid checksum.
A failed checksum remains an error in the Rust reader.

The second command atomically publishes `target/registry/vanilla.bin` after
successful generation. The directory is ignored by Git. Keep this generated
game data local. The Rust server can read the result without a JVM. To regenerate
and check the entire snapshot against Rust lookups, run

```sh
cargo test --locked --test registry_parity -- --ignored
```

## What the exporter reads

[RegistryDump.java](RegistryDump.java) boots the compiled registries and loads
the built-in vanilla server data, normal world preset, static tags and reloadable
registries. Gradle runs it in a temporary working directory without opening a
world. It enumerates IDs assigned by the game, including every block and fluid
state and their default choices. The snapshot contains registry names and IDs,
not definitions for every item, recipe or world generator.

For protocol 777 and data version 5023, the current export contains 155
registries, 35,723 block states and 37 fluid states. Configuration data uses
the compiled `SynchronizeRegistriesTask` and `ConfigurationProtocols` codec.
The connection sends enabled features (13) and the empty known-pack request
(15), waits for the client's known-pack response, then sends the 32 complete
registry payloads (7) and tags (14). Packet IDs are stored separately from
their bodies. Framing, compression and the finish handshake belong to the
connection. No client-side pack substitution is required.

## Block metadata

`RegistrySnapshot::block_metadata` takes a numeric state ID. The
`chunk_metadata` helper resolves a chunk palette state first. Each state
records its fluid state, air and replacement flags, block entity presence,
emission, light dampening, skylight propagation, support masks, redstone
source and conductor status and physical properties. The two `blocks_motion` fields
represent vanilla tags. The `motion_blocking` fields additionally count
fluids, including waterlogged leaves and aquatic plants.

`ignited_by_lava` records `BlockState.ignitedByLava()` directly for every
state. Lava checks this property independently of ordinary fire spread.
For example, waterlogged oak leaves retain the lava ignition flag even
though their `FireBlock` ignition and burn odds are both zero.

`collision_boxes` returns block-local AABBs from the empty collision context
at the origin. The export shares 338 distinct shapes, including the empty
shape. For the 199 states marked `dynamic_shape`, position, neighbouring
blocks or entities can change the result. Runtime evaluation of those cases
is separate. `placement_state` maps 1,141 block items to their block's default
state. Orientation, survival, waterlogging and multi-block placement still
require a placement context.

`light_blocked(from, to, face)` tests the union of the two opposing face
shapes. The exporter invokes the patched light engine and precomputes
the results for all pairs of the 55 distinct faces. Directions 0 through
5 are down, up, north, south, west and east. Material opacity is applied
separately. The parity test compares a checksum of direct Java calls to
the Rust results across all states, all collision coordinates and six
adjacent face tests per state.

## Map colors

[MapColors.java](MapColors.java) exports a separate table for filled maps.
To add it to an existing registry cache, run

```sh
./gradlew --quiet --no-configuration-cache -I parity/registry/map_colors.gradle :canvas-server:rustoliaMapColorsDump
```

The dedicated launcher includes this table when preparing snapshots,
including `--prepare-only` and `--refresh`. An older complete cache missing
only this table can still launch without Java. The main registry format
stays unchanged.

`target/registry/map_colors.bin` contains an `RMCO` version 1 header,
protocol, data version and state count, then one four-byte record per
state in numeric ID order. Each record holds a 16-bit block ID, a color
ID and a surface color ID. The exporter checks the top face against an
empty world at the origin. A fluid under a non-sturdy top face supplies
the surface color. This fixed context does not evaluate neighbor-dependent
support in a live world. The pinned export has 35,723 records. Surface
correction changes 10,965 colors to water.

The [Rust reader](../../src/maps/colors.rs) validates the length, header,
CRC32, block IDs and color ranges against the registry. Sampling skips
color zero before surface correction. Depth counts fluid-bearing blocks
using the ordinary registry's `has_fluid` flag. The packed pixel stores
the color in the upper six bits. Terrain relief or average water depth
selects low (0), normal (1) or high (2) brightness in the lower two bits.

## Storage and validation

All integers in the snapshot container are big-endian. `RREG`, format version 8,
protocol and data version precede the registry tables, block states, fluid
states, block and item metadata, mining tools, configuration packets and the item display table, in that order. Counts and
IDs are 32-bit unless otherwise specified.
Registry entries and states use their zero-based positions as IDs. Names are
ASCII identifiers with 16-bit byte lengths. States store a default flag, a
one-byte property count and sorted key/value pairs. Packets contain an ID, byte
length and wire payload. The final CRC32 detects accidental corruption.

Format 8 appends the `IDSP` table for [give feedback](../commands/).
There are 1,658 entries in numeric item order. Each stores a length-prefixed
UTF-8 label followed by a length-prefixed anonymous NBT component for the
default one-item stack. [The reader](../../src/registry/display.rs) checks
the text and hover data against the item ID. The version 7 reader can
still load old snapshots without display data. Launchers request a new
export for them.

The metadata section contains counted arrays of six-double collision
boxes, a square byte matrix of face occlusion results, one 45-byte record
per state and an item-to-state table. A record stores flags, fluid ID,
two light bytes, collision shape ID, six 16-bit face IDs, three support
masks and four single-precision physics values. Format 7 adds the lava
ignition flag at bit 18 of the 32-bit flags field. The item mapping uses
`0xffffffff` for items without an associated block.

Each of 1,658 items has a default stack limit, maximum damage, enabled
flag, equipment slot and crafting remainder ID and count. The tool table
stores the default speed, per-block damage, creative breaking flag and
ordered rules over expanded block IDs. The test compares mining speed
and harvest eligibility with Java `ItemStack` calls for each tool and
every default block state.

Rust bounds snapshot size and counts, checks uniqueness, property schemas and
default states, parses every synchronized NBT value, and verifies registry and
tag references. The checksum does not authenticate a snapshot. Generate it
from the local checkout. Custom data packs, runtime plugin registrations,
live reloads and cross-version migrations are outside this fixture.
