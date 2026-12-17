# Component host integration

`Host::discover` scans the immediate children of the operator-owned
`plugins` directory. Install only components approved for their declared
plugin identity. A name selects persistent storage across upgrades.
Names use ASCII letters, digits, underscores and hyphens. Case collisions
and Windows device names are rejected.

An adjacent `<stem>.plugin.toml` overrides embedded metadata. A single
component can alternatively use `plugins/plugin.toml`. The manifest fields
are `name`, `version`, `api_version`, `folia_supported`, and optional
`description`, `authors`, `depend`, `soft_depend`, `load_before`.
The host requires an explicit Folia opt-in. The WIT package version governs
linking. Metadata probes use a disposable store with no preopens and
trapping server imports. Keep the metadata export free of side effects.

## Server backend

1. Instantiate each candidate with a fresh plugin-scoped `ServerBackend`.
   The generated `abi` traits define the server calls. Use `/data` for
   `server.data-folder`. Keep the parent directory under exclusive operator
   control during discovery and activation. Linux pins directory descriptors
   through procfs. Other platforms validate canonical paths before opening.
2. Load in discovery order, then enable in that order. Installed optional
   peers and load-before constraints participate in the same dependency graph.
   Reject cycles before activation. Rustolia rolls back the component startup
   when a plugin fails to load or enable.
3. Resolve `Job.schedule.owner` when the job runs. Keep guest calls serialized
   per instance. Queue callbacks without synchronous reentry. Invoke
   `Instance::task` with the guest handler ID, using the retired handler
   on entity retirement. Set `finished` on the last invocation.
4. Validate handle ownership, permissions and region access on each import.
   Use stable priority order across stores, then validate event edits before
   applying them. Bound async workers and queued tasks. Store fuel limits
   guest instructions only. Backend I/O and queue budgets belong to the server.
5. Disable in reverse order. Backend shutdown must revoke registrations,
   cancel outstanding jobs and invalidate handles, including on guest traps.
