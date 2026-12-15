# Ender Chest compatibility

Run `cargo test --locked --test ender_chest_parity -- --include-ignored`
with the assembled Java sources and JDK 25. The test feeds a Rust
player's 54 populated `EnderItems` slots to [EnderTrace](EnderTrace.java).
The probe runs the real `PlayerEnderChestContainer.fromSlots`, the
private `EnderChestBlock.getEnderChestSixRows` resolver through reflection
when enabled, the selected `ChestMenu` constructor and
`PlayerEnderChestContainer.storeAsSlots`. It mocks player identity and
permission answers. The test compares visible rows and all saved slots
after editing the last visible stack, including a damaged tool in a
potentially hidden slot. The 48 cases include every grant, conflicting
grants, a missing grant, disabled expansion and both persistence modes.

The default inventory uses 27 slots. Expansion allocates 54 at login.
Permission checks run on each successful open, starting with the
six-row grant. With expansion enabled and no grant, all 54 stay visible.
The default `ender-chest-persist-hidden-rows` keeps all 54 on save.
When disabled, saving after opening a smaller menu writes only the
visible prefix. **A later login loses those hidden stacks.** The current
login retains its in-memory contents if the permission changes again.
Turning expansion off also limits loading and saving to 27 slots.

The [launcher test](../../tests/plugin_launcher.rs) exercises the
permission bridge, concurrent access, menu packets and saved profiles
using real Bukkit permission attachments and two TCP clients. The
block stores no player inventory. Menu edits update the owner's storage
immediately, including before a disconnect with the menu still open.
The [plugin API bridge](../plugins/host/EnderInventory.java) shares the
same per-login storage. It exposes only the current prefix and commits
an entire CraftInventory edit against the revision used to produce that
snapshot. Competing menu changes cause the stale edit to fail. Native
tests in [the owner implementation](../../src/play/roster/ender.rs)
cover stale revisions, wrong owners, invalid stacks, hidden slots,
retirement and login with reduced capacity.
Invalid duplicate slots are rejected. Unsupported item component
patches are retained but prevent opening a menu that would expose them.
The probe does not simulate lid animation, sound, statistics or piglins.
