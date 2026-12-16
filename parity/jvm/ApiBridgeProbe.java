import java.lang.foreign.Arena;
import java.lang.foreign.SymbolLookup;
import java.nio.file.Path;
import java.util.List;
import org.bukkit.plugin.PluginLoadOrder;

import static java.nio.charset.StandardCharsets.UTF_8;

final class ApiBridgeProbe {
    private static final String BASE = """
        name: base
        main: probe.Base
        version: '1.0'
        folia-supported: true
        description: "Base — café"
        """;

    private static final String CONSUMER = """
        name: consumer
        main: probe.Consumer
        version: '1.0'
        canvas-supported: true
        depend: [BASE]
        """;

    private static final String PAPER = """
        name: paperProbe
        main: probe.Paper
        version: '1.0'
        api-version: '26.3'
        canvas-supported: true
        dependencies:
          bootstrap:
            absent:
              required: true
              load: BEFORE
          server:
            base:
              required: true
              load: BEFORE
        """;

    private static RustApiBridge.Descriptor bukkit(String yaml) {
        return new RustApiBridge.Descriptor(null, yaml.getBytes(UTF_8));
    }

    private static void check(RustApiBridge bridge, String scenario, PluginLoadOrder phase,
                              List<RustApiBridge.Descriptor> descriptors, int status, List<Integer> order) {
        var actual = bridge.preflight(descriptors, phase);
        var expected = new RustApiBridge.PreflightResult(status, order);
        if (!expected.equals(actual)) {
            throw new AssertionError(scenario + " expected " + expected + ", got " + actual);
        }
    }

    static void run(Arena arena, Path library) throws ReflectiveOperationException {
        var bridge = new RustApiBridge(SymbolLookup.libraryLookup(library, arena));
        var server = PluginLoadOrder.POSTWORLD;
        var base = bukkit(BASE);
        var consumer = bukkit(CONSUMER);
        check(bridge, "hard dependency order", server, List.of(consumer, base), 0, List.of(1, 0));
        check(bridge, "duplicate name", server, List.of(base, base), 2, List.of());
        check(bridge, "duplicate alias", server, List.of(
            bukkit(BASE + "provides: [service]\n"), bukkit(CONSUMER + "provides: [Service]\n")), 2, List.of());
        check(bridge, "missing dependency", server, List.of(consumer), 2, List.of());
        check(bridge, "cyclic dependencies", server, List.of(
            bukkit(BASE + "depend: [consumer]\n"), consumer), 2, List.of());
        check(bridge, "missing support flag", server, List.of(
            bukkit(BASE.replace("folia-supported: true\n", ""))), 1, List.of());

        byte[] paper = PAPER.getBytes(UTF_8);
        var paperOnly = new RustApiBridge.Descriptor(paper, null);
        check(bridge, "mixed dependency order", server, List.of(paperOnly, base), 0, List.of(1, 0));
        check(bridge, "missing mixed dependency", server, List.of(paperOnly), 2, List.of());
        var dual = new RustApiBridge.Descriptor(paper, base.bukkit());
        check(bridge, "dual descriptors", server, List.of(dual, base), 0, List.of(1, 0));
        check(bridge, "invalid Bukkit metadata alongside Paper", server, List.of(
            new RustApiBridge.Descriptor(paper, "invalid: [".getBytes(UTF_8))), 1, List.of());
        check(bridge, "invalid Paper metadata alongside Bukkit", server, List.of(
            new RustApiBridge.Descriptor("invalid: [".getBytes(UTF_8), base.bukkit())), 1, List.of());
        check(bridge, "missing bootstrap dependency", PluginLoadOrder.STARTUP, List.of(dual), 2, List.of());

        if (bridge.blockStateId("minecraft:oak_log[axis=y]") != -1) {
            throw new AssertionError("Block state ID resolved without an active session");
        }
        if (bridge.blockStateAt(0, 1, 64, -1) != -1 || bridge.blockSet(0, 1, 64, -1, 0) != -1) {
            throw new AssertionError("Block position resolved without an active session");
        }
        if (bridge.spawnEntity(0, "minecraft:sheep", 1.5, 64, -1, 0, 0) != -1) {
            throw new AssertionError("Entity spawned without an active session");
        }
        if (bridge.dropItem(0, "minecraft:diamond", 1.5, 64, -1, false, 1) != -1
            || bridge.highestBlockY(0, 1, -1) != RustApiBridge.HEIGHT_UNAVAILABLE
            || bridge.setDifficulty(0, 3) != -1) {
            throw new AssertionError("World API resolved without an active session");
        }
        if (bridge.removeEntity(0, 1) != -1) {
            throw new AssertionError("Entity removal accepted without an active session");
        }
        if (bridge.registryId("minecraft:block", "minecraft:stone") != -1) {
            throw new AssertionError("Registry ID resolved without an active session");
        }
        if (!Double.isNaN(bridge.playerHealth(1))) {
            throw new AssertionError("Player health resolved without an active session");
        }
        if (bridge.playerSendMessage(1, "héllo") != -1 || bridge.playerHasPermission(1, "probe.use") != -1
            || bridge.playerSetGameMode(1, 0) != -1 || bridge.playerSetItem(1, 40, "", 0) != -1
            || bridge.playerSetVitals(1, 0, 14) != -1 || bridge.configFlags() != -1) {
            throw new AssertionError("Live player or configuration API resolved without an active session");
        }
        System.out.println("Rust plugin API preflight and inactive-session sentinels passed.");
    }
}
