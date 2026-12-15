# Signs

[SignTrace.java](SignTrace.java) uses the pinned sign classes and packet
codecs. The [Rust replay](../../src/play/game/interaction/signs/comparison.rs)
compares six block entity saves and updates, six editor and submission pairs,
520 facing decisions, 80 ordinary placements, 240 hanging placements and
120 chaining decisions. Signs include standing, wall, ceiling hanging and
wall hanging variants across 13 wood types. Standing and ceiling signs use
rotation 8 when the palette omits the default rotation.

The native server keeps front and back text, colors and glow separate. Wax
protects both sides. [A login owns an editor](../../src/play/world/signs.rs)
for one position and side. Replacement, leaving range or losing the block
invalidates the edit. The server decodes four strings, applies the default
80 code point limit to each and strips formatting codes. Block updates
carry the text of their own revision, including when two changes are queued
before the client reads either one.

The [support test](../../src/play/world/signs/support.rs) removes a block
beneath stacked signs and beside a waterlogged wall sign across an Anvil
file boundary. It checks restoration of still water, the drops, a failed
write and the reopened chunks. The pinned wall hanging sign checks support
on placement and can remain after support loss.

[Two native client scenarios](../../tests/play_parity.rs) cover ownership,
editing both sides, hanging chains and restart.

## Plugin checks

The [JVM launcher](../../tests/plugin_launcher.rs) checks both stages.
Cancelling `UncheckedSignChangeEvent` leaves the editor open without a
correction. This event receives the position, side and submitted lines
before the server checks the real sign. Cancelling the subsequent
`SignChangeEvent` closes that edit and resends the old text. On a later
back-side edit, GardenGuard replaces two lines and clears one. The bridge
accepts four plain text components of at most 384 UTF-16 units each and
treats a null line as empty. Styled or nested replacements veto the edit.

## Disposable copies

Main-hand use can open an existing unwaxed ordinary or hanging sign with
a complete, unambiguous literal record. Only the selected side's messages
and filtered messages can change. Placement, removal, chaining, dye,
ink and wax are disabled for copied signs.

The [owner test](../../src/play/world/signs/copied.rs) checks vetoes,
replacement text, stale disk edits and preservation of the original world.
The [Java client](../play/LocalClient.java) edits the front and back of
two copied oak signs and verifies the text, color and glow after restart.
A third sign with private metadata has no client tag, refuses the editor
and ignores a forged submission.

## Scope

External text filtering, interactive rich components and custom sign
commands are outside this implementation. Support propagation covers
native edits through the world mutation path in loaded neighborhoods.
The [seam checks](../../src/play/world/signs/seams.rs) defer work until
the neighboring chunk is visible and recheck the current attachment before
dropping a sign. Hand and signal changes to trapdoors, scheduled thaw,
fire, natural decay and the other half of a paired block share this check.
Pending seam work is memory-only. Restart during a deferral and other
mutation paths still need comparison.

With a current registry export and the assembled JDK 25 server, run

```sh
cargo test --locked --lib --test play_parity -- --include-ignored sign_storage sign_edit sign_update hanging_sign support_loss_detaches
cargo test --locked --test play_parity -- --ignored canvas_copied_workstations
cargo test --locked --test plugin_launcher -- --ignored redstone_listener_matches
```
