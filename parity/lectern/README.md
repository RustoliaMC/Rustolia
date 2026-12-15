# Lecterns

[LecternTrace.java](LecternTrace.java) saves and reloads seven detached
lecterns. [Rust](../../src/play/world/lectern/comparison.rs) compares the
books, 49 page clamps and comparator output. Two Java menu openings and 20
button requests produce 22 clientbound packets. The trace checks offhand
synchronization on open, denied takes and the ordering of the empty book
slot and page reset.

On native worlds either hand can insert one book. Main-hand use opens a
filled lectern. The block owner validates the reader, position, book and
page before accepting a button. A page change updates the readers and
comparator. Rapid changes retain the first two-tick pulse deadline.
Reloading a blank draft clamps its page to -1. A take transfers the book
or stages a survival overflow drop. Cancelling that drop leaves the book
on the stand.

The [live peer](../play/LocalClient.java) places a lectern, inserts a
three-page writable book, reopens it after a restart and watches another
reader change pages. Taking it closes both screens.

## Plugin checks

The [JVM bridge](../plugins/host/LecternEvents.java) exposes a read-only
snapshot of the lectern and its inventory. In the live launcher,
[GardenGuard](../plugins/fixture/GardenGuard.java) cancels the first
insertion, page turn and take. On retry, `PlayerInsertLecternBookEvent`
replaces a one-page draft with a three-page book and
`PlayerLecternPageChangeEvent` redirects Next to the last page.
`PlayerTakeLecternBookEvent` then allows removal. The launcher checks
one saved book and an empty lectern.

Insertion replacements must be one supported writable or written book.
Only literal book content and an optional supported custom name can be
changed, within a 4,090-byte component patch. The page-change callback
covers Previous and Next. Direct page jumps bypass it.

## Disposable copies

An existing unpowered lectern with a complete, supported book record can
be opened and paged through. Only `Page` changes on disk. Readers share the
new page and hear the turn without a redstone pulse. Insertion and take
are disabled. The [owner test](../../src/play/world/copied_storage/tests/lectern.rs)
checks a redirected turn, a veto, a direct jump, rejection of invalid and
stale records, and preservation of the source world.

## Scope

Dynamic selectors, arbitrary rich pages, custom block entity data and
hopper transfers involving lecterns are outside this implementation.

With a current registry export and the assembled JDK 25 server, run

```sh
cargo test --locked --lib --test play_parity -- --include-ignored lectern
cargo test --locked --test plugin_launcher -- --ignored redstone_listener_matches
```
