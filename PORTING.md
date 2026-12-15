# Rustolia porting plan

## Target and scope

Match all observable behavior of [Canvas 0cb80d2c](https://github.com/CraftCanvasMC/Canvas/tree/0cb80d2cc5bbbf1d3c9eb4cbd5052cc912f0437f) for Minecraft 26.3, protocol 777. The assembled Java code is the reference. Rust owns simulation, networking and saves. The JVM hosts existing plugins. Preserve Folia ownership and callback order.

## Current implementation pass

**Implement first.** Defer builds, probes, new tests, parity runs and evidence updates until the source pass finishes or the user resumes verification. Set the working directory directly. Skip toolchain setup for searches and edits.

1. **Finish work in flight.** Integrate outstanding patches before reassigning their files. Edit disjoint files directly in the checkout. Give shared files one writer.
2. **Find missing behavior.** Prioritize server paths that unblock other work. Filter the [checklist](parity/inventory/README.md#implementation-pass) by package or class and trace the matching Java and Rust entry points. An unmapped row can already have code. Check [world mounting](src/play/dimensions.rs) and [portal travel](src/play/game/portal/travel.rs), for example, before assigning dimension work.
3. **Batch related classes.** Assign up to eight independent areas. Start new workers without the full chat history. Send only the behavior, Java entry points, Rust write scope, constraints and finish condition. Reuse each worker for adjacent changes.
4. **Integrate as batches land.** Follow the live path through state changes, saves, packets and plugin hooks where applicable. Workers return changed paths, implemented scope and gaps. The coordinator handles shared wiring and records the result once in the matching TSV rows. Continue without waiting for unrelated batches.

## How to count progress

```sh
python3 parity/inventory implementation --find /raid/
python3 parity/inventory implementation
```

Replace `/raid/` with the current area. Use the summary for checkpoints. Report what landed, what remains blocked and what's next. File counts measure source review. Keep incomplete work `partial` and reserve `ported` for full implementation and integration. Account for all 9,060 sources, including generated definitions and metadata, without requiring a Rust file per Java file.

## Reference

Consult only the relevant [backlog item](PORTING-REFERENCE.md#backlog-by-subsystem) or [past comparison](PORTING-REFERENCE.md#recorded-behavior-and-gaps). Use the [verification procedure](PORTING-REFERENCE.md#verification) and [nine release gates](PORTING-REFERENCE.md#release-gates) when verification resumes. Full parity stays open until all gates pass.
