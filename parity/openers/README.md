# Container counts, lids and sounds

Use JDK 25 from the repository root with the patched Canvas classes available.

```sh
./gradlew applyAllPatches
cargo test --locked --test registry_parity -- --ignored
cargo test --locked --lib play::world::openers -- --include-ignored
cargo test --locked --lib play::roster::effects
```

[OpenersTrace.java](OpenersTrace.java) drives the actual block entity
callbacks with two viewers. A mock level supplies viewer searches, tick
requests and packet sinks. Independent Java legacy random sources use
seeds 654 for pitch and 987 for sound seeds. The play codec encodes 128
packets across 22 block orientations. Rust compares every byte, including
registered sound IDs, signed coordinates, volume, pitch, seed and lid count.

* Barrels face in six directions and play audio half a block beyond their
  center. The block state changes on the first open and last close.
* Single and Ender Chests play audio at the center. Double chests send lid
  counts for both halves and one sound at the midpoint from the right half.
* The chest comparison includes unchanged five-tick rechecks and a
  one-tick recheck after closing. Viewer leases also expire on disconnect.
  A separate test joins and splits a chest across an Anvil file boundary
  and verifies that stale menus cannot control the replacement lid.
* Recipient selection compares squared distances to published player
  positions. The 16-block sound and 64-block block-event radii exclude
  their exact boundaries. The connection bounds the pending event queue.

[Loopback clients](../play/) check shared inventories, count changes,
sound delivery and state persistence. The [plugin client](../plugins/)
checks two separate private inventories at the same Ender Chest.
The fixtures do not cover trapped or copper chests, dummy Bukkit openers,
non-player viewers, vibration listeners or piglin reactions.
