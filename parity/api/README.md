# Public Canvas API baseline

With the Canvas patches assembled and JDK 25 on `PATH`, run this from the
repository root.

```sh
cargo test --locked --test api_parity -- --include-ignored
```

The ignored test builds `:canvas-api:jar` and reads every class file in that
artifact using the JDK class-file API. It never loads or initializes those
classes. [The snapshot](snapshot.tsv) pins [the source inventory's Canvas
revision](../inventory/snapshot.json) for API 26.3. It covers 2,174 public
classes and interfaces, 18,589 public fields, 12,842 public methods and
1,188 public constructors. Constructors are counted separately.

## What is compared

The first row gives totals and the SHA-256 of all canonical declarations.
Each subsequent tab-separated row records a JVM internal class name, field
count, method count, constructor count and SHA-256 for that class. SHA-256
covers UTF-8 records with LF line endings, ordered first by class name and
then by the complete declaration line, independent of JAR entry order or
timestamps.

The reader selects `ACC_PUBLIC` class files and their declared
`ACC_PUBLIC` members, including compiler bridges, generated API types,
overloads and nested classes. It records JVM descriptors, access flags,
generic signatures, supertypes, nested class modifiers, permitted subclasses,
record components, declared exceptions and class-file constant values.
Inherited methods are recorded at their declaring class. This baseline
excludes non-public members, code bodies, parameter names, annotations and
annotation defaults. Signature agreement cannot verify runtime behavior or
the existence of a corresponding implementation in Rust.

## Inspect changes

Full signatures and reports are generated under the ignored `target/api/`
directory. A successful check saves a verified copy as `reference.tsv`.
A mismatch leaves that copy untouched and writes `changes.txt` with removed,
added or changed owners and their counts and hashes. When a reference matches
the pinned SHA-256, the report also gives exact declaration removals and
additions. Compare fields before accepting any baseline update.

For a clean checkout with drift, use a previous compiled API artifact to
generate the exact previous declarations. Replace the JAR path below with
the file for the pinned revision.

```sh
java parity/api/ApiDump.java /path/to/previous-canvas-api.jar target/api/previous
cmp parity/api/snapshot.tsv target/api/previous/snapshot.tsv
diff -u target/api/previous/signatures.tsv target/api/signatures.tsv
```

For an intentional upstream update, review the report, update the source
inventory and affected compatibility tests, and replace only
`parity/api/snapshot.tsv` with `target/api/snapshot.tsv`. Rerun the checks.
