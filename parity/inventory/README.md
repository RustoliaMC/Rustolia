# Canvas source inventory

## Implementation pass

[Open the full 9,060-file checklist](implementation.tsv). Each row names a production
Java source in the pinned tree. Filter by path, class, implementation module, or state.
These commands read the checklist alone and work without an assembled Java checkout.

```sh
python3 parity/inventory implementation
python3 parity/inventory implementation --find /raid/
python3 parity/inventory implementation --state unmapped --find io/canvasmc/
```

| State | Meaning |
| --- | --- |
| `unmapped` | The implementation status has yet to be reviewed. Existing code might cover part of this file. |
| `untouched` | Review found no corresponding production implementation. |
| `partial` | The listed Rust code implements the behavior described in the scope column. Other behavior remains open for review. |
| `bridge` | The named paths adapt a Java API to the native implementation. |
| `ported` | The implementation pass has accounted for the full source, including its integration points. Verification is tracked separately. |

Edit the state, space-separated production paths and scope in the TSV as code lands.
Use one row per Java path even when a Rust module serves several Java classes or
a Java class spans several Rust modules. The initial mapping covers selected
subsystems. Unmapped files are an inventory of work to review, including generated
definitions and package metadata. A count of files does not assign a weight to them.

The implementation pass and later verification pass are independent. Existing
behavior records remain in [evidence.json](evidence.json). After a change to the
pinned source tree, `python3 parity/inventory implementation --refresh` adds new
assembled paths while retaining existing annotations.

## Pinned inputs

Use Git and Python 3.9+ from the repository root. The checker works in shallow clones.

```sh
python3 parity/inventory check
python3 parity/inventory list | grep ThreadedRegionizer
python3 parity/inventory/test_inventory.py
```

`check` compares the current input paths and bytes with the SHA-256 digest and counts in
[snapshot.json](snapshot.json). It includes tracked and nonignored new files under
`canvas-api`, `canvas-server`, `build-data`, `gradle`, the Gradle launchers, root build
and settings scripts, and `gradle.properties`. This check uses the cached list of inherited
source IDs linked to test evidence. It works before the Java build.

`list` prints a tab-separated group and source ID. Each ordinary file has its repository
path as its ID. Each patch has one ID per target using `patch-path::target-path`, including
new and deleted files. Different patches can change the same target. Groups summarize
packages and modules, so source counts cannot measure feature parity.

## Check the assembled server

With JDK 25 and Git author details configured, run

```sh
./gradlew applyAllPatches
python3 parity/inventory assembled
python3 parity/inventory list --assembled | grep StatusProtocols.java
```

`assembled` checks all eight production Java roots, including the generated API and
server sources, inherited Minecraft code and the Log4j plugin. [assembled.json](assembled.json)
pins the Canvas baseline, counts per root and a digest of sorted repository-relative
Java paths. It excludes file contents because generated output can vary across builds.
The two inventories overlap. For example, a class edited by several patches still has
one assembled path. These checks cannot detect behavioral changes in generated code.

## Measure evidence reach

After applying the patches, run either command to inspect the current ledger.

```sh
python3 parity/inventory coverage
python3 parity/inventory coverage --json
```

The percentage answers one question. **What fraction of assembled Java files does
the evidence ledger reference?** The numerator counts distinct Java paths linked to
at least one behavior record. The denominator counts all Java files in the pinned
production roots. Each root also gets its own fraction, including roots with no
links. The overall percentage uses the total file counts across all roots and rounds
to two decimal places.

A direct path counts once, even when several tests reference it. A patch ID such as
`canvas-server/base.patch::pkg/Foo.java` resolves only when exactly one assembled
path ends with the complete `pkg/Foo.java` path. Multiple patches and direct links
to that same file contribute one file in total. The report lists ambiguous and
unmapped IDs separately and excludes them from the numerator. JSON includes the
resolved patch mappings, ambiguous candidates, baseline and path digest.

`coverage` performs the same input, assembled listing and evidence checks as
`assembled` and writes no snapshots. It does not execute the referenced tests or
measure test coverage or line coverage. A single record may describe only one case in a large
class, and one feature may span many classes. A percentage of Canvas feature
parity would require a separate inventory of features and their acceptance criteria.

## Record behavior

For each tested behavior, add a record to [evidence.json](evidence.json). Copy a source
ID from `list` or `list --assembled`, describe the specific behavior and reference a Rust test as
`path/to/file.rs#function`. Use `unit` for local assertions, `integration` for interactions
between components, or `differential` for comparisons with the Java reference. One test
can cover behavior from several inputs. After adding or removing a link to an inherited
source, run `python3 parity/inventory assembled --update` against the patched baseline to
validate the path and refresh the list for clean checkouts.

`check` validates record structure, source IDs and test declarations. Run the referenced
tests separately, including ignored Java comparisons. A record covers only the stated
case. The inventory does not certify entire classes, patches or subsystems.

## Refresh a baseline

To target another Canvas revision, bring its inputs into the working tree and inspect
the changes against the previous commit. Review affected tests and records even when
the source IDs are unchanged. Run `python3 parity/inventory update <canvas-commit>` with
the revision available locally. The update verifies the inputs against that revision
and rewrites only the input snapshot. Reapply the patches, run
`python3 parity/inventory assembled --update`, then recheck both inventories and rerun
the comparisons.
