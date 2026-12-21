# Comparing region topology and data

From a Git checkout with JDK 25 on `PATH` and Git author details configured, run

```sh
./gradlew applyAllPatches
cargo test --test region_parity -- --ignored
```

The tests write their commands to `target/tmp/regions.txt` and
`target/tmp/region-data.txt` with Cargo's default target directory. A Gradle init
script builds the patched server classes and runs [RegionTrace.java](RegionTrace.java)
with their runtime classpath. The driver uses the actual Canvas `ThreadedRegionizer`
with a null world and the same constructor parameters as `ServerLevel` at the
requested grid shift.

After every command, the test compares each region's lifecycle state, sorted packed
chunk keys, owned section keys, center chunk and exact floating-point dead section
fraction. It also checks Rust's reverse ownership lookup for every section. The
comparison ignores opaque region IDs, merge survivor choice and iteration order.

`cargo test -p rustolia-core region::` runs the native topology checks.
The lineage test removes a bridge while both owners are ticking and checks
both release orders. It observes ownership before and after each merge,
then checks reclamation before the split and the new section owners after it.
The resulting region views include loaded chunk bounds and the center of
the owned sections.

The driver can hold individual regions in the ticking state across load and unload
operations. It compares whether each start succeeds and whether the original handle
is ready, transient or dead after release. The traces bridge two ticking owners in
both release orders, try to start busy and transient regions, expand a ticking
region's buffer, remove a bridge before release and forward pending merges across
three owners. A separate bulk release acquires and releases each ready region once.

The topology trace leaves region data empty. The data trace supplies a test
implementation of `RegionTickData.IRegionizedData.IRegionizedCallback`. A seed
command sets a synthetic region clock and adds a deadline for one chunk. Each
snapshot includes the clock and sorted absolute deadlines for every region.
Both release orders exercise migration between different clocks. Removing the
bridge before the final release triggers a merge and split in the same operation.
The test callback discards the bridge deadline and retains an empty buffer
section's deadline using Canvas's section key helper and split ownership map.

These operations are interleaved on one thread. The fixture models tick offsets
and clock inheritance. It does not run the server's `TickRegions` handles, live
world data, plugin callbacks or simultaneous worker mutations.
