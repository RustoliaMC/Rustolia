import java.lang.foreign.Arena;
import java.lang.foreign.FunctionDescriptor;
import java.lang.foreign.Linker;
import java.lang.foreign.SymbolLookup;
import java.lang.invoke.MethodHandle;
import java.lang.invoke.MethodHandles;
import java.nio.charset.StandardCharsets;
import java.util.ArrayList;
import java.util.List;
import org.bukkit.plugin.PluginLoadOrder;

import static java.lang.foreign.ValueLayout.ADDRESS;
import static java.lang.foreign.ValueLayout.JAVA_DOUBLE;
import static java.lang.foreign.ValueLayout.JAVA_INT;

/** Synchronous Java bindings for the Rust plugin API. */
final class RustApiBridge {
    record Descriptor(byte[] paper, byte[] bukkit) {}
    record PreflightResult(int status, List<Integer> order) {}

    private static final FunctionDescriptor READ_DESCRIPTOR = FunctionDescriptor.of(JAVA_INT, JAVA_INT, JAVA_INT, JAVA_INT);
    private static final FunctionDescriptor VISIT = FunctionDescriptor.ofVoid(JAVA_INT);
    private static final FunctionDescriptor READ_BYTE = FunctionDescriptor.of(JAVA_INT, JAVA_INT);
    private static final FunctionDescriptor READ_KEY = FunctionDescriptor.of(JAVA_INT, JAVA_INT, JAVA_INT);

    private final Linker linker = Linker.nativeLinker();
    private final MethodHandle preflight, blockState, blockAt, registry, health;
    private final MethodHandle readDescriptor, visit, readKey;

    RustApiBridge(SymbolLookup symbols) throws ReflectiveOperationException {
        preflight = linker.downcallHandle(symbols.findOrThrow("rustolia_plugin_api_preflight"),
            FunctionDescriptor.of(JAVA_INT, JAVA_INT, JAVA_INT, ADDRESS, ADDRESS));
        blockState = linker.downcallHandle(symbols.findOrThrow("rustolia_plugin_api_block_state"),
            FunctionDescriptor.of(JAVA_INT, JAVA_INT, ADDRESS));
        blockAt = linker.downcallHandle(symbols.findOrThrow("rustolia_plugin_api_block_at"),
            FunctionDescriptor.of(JAVA_INT, JAVA_INT, JAVA_INT, JAVA_INT, JAVA_INT));
        registry = linker.downcallHandle(symbols.findOrThrow("rustolia_plugin_api_registry_id"),
            FunctionDescriptor.of(JAVA_INT, JAVA_INT, JAVA_INT, ADDRESS));
        health = linker.downcallHandle(symbols.findOrThrow("rustolia_plugin_api_player_health"),
            FunctionDescriptor.of(JAVA_DOUBLE, JAVA_INT));

        var lookup = MethodHandles.lookup();
        readDescriptor = lookup.findVirtual(PreflightCallbacks.class, "read", READ_DESCRIPTOR.toMethodType());
        visit = lookup.findVirtual(PreflightCallbacks.class, "visit", VISIT.toMethodType());
        readKey = lookup.findVirtual(TextReader.class, "read", READ_KEY.toMethodType());
    }

    private static final class PreflightCallbacks {
        final List<Descriptor> descriptors;
        final List<Integer> order = new ArrayList<>();
        Throwable failure;

        PreflightCallbacks(List<Descriptor> descriptors) {
            this.descriptors = List.copyOf(descriptors);
        }

        int read(int index, int kind, int offset) {
            try {
                var descriptor = descriptors.get(index);
                byte[] bytes = switch (kind) {
                    case 0 -> descriptor.paper();
                    case 1 -> descriptor.bukkit();
                    default -> throw new IllegalArgumentException("Unknown descriptor kind " + kind);
                };
                if (bytes == null) return -1;
                return offset == -1 ? bytes.length : Byte.toUnsignedInt(bytes[offset]);
            } catch (Throwable error) {
                failure = error;
                return -1;
            }
        }

        void visit(int index) {
            try {
                order.add(index);
            } catch (Throwable error) {
                failure = error;
            }
        }
    }

    private static final class TextReader {
        final byte[] first;
        final byte[] second;
        Throwable failure;

        TextReader(String first, String second) {
            this.first = first.getBytes(StandardCharsets.UTF_8);
            this.second = second == null ? null : second.getBytes(StandardCharsets.UTF_8);
        }

        int read(int index, int offset) {
            try {
                byte[] bytes = switch (index) {
                    case 0 -> first;
                    case 1 -> second;
                    default -> throw new IllegalArgumentException("Unknown key index " + index);
                };
                return Byte.toUnsignedInt(bytes[offset]);
            } catch (Throwable error) {
                failure = error;
                return -1;
            }
        }
    }

    PreflightResult preflight(List<Descriptor> descriptors, PluginLoadOrder phase) {
        int dependencyPhase = switch (phase) {
            case STARTUP -> 0;   // Paper bootstrap dependencies
            case POSTWORLD -> 1; // Server dependencies
        };
        var callbacks = new PreflightCallbacks(descriptors);
        try (var arena = Arena.ofConfined()) {
            var read = linker.upcallStub(readDescriptor.bindTo(callbacks), READ_DESCRIPTOR, arena);
            var accept = linker.upcallStub(visit.bindTo(callbacks), VISIT, arena);
            int status = (int) preflight.invokeExact(callbacks.descriptors.size(), dependencyPhase, read, accept);
            if (callbacks.failure != null) throw callbacks.failure;
            return new PreflightResult(status, List.copyOf(callbacks.order));
        } catch (Throwable error) {
            throw new IllegalStateException("Rust plugin preflight call failed", error);
        }
    }

    int blockStateId(String blockState) {
        var reader = new TextReader(blockState, null);
        try (var arena = Arena.ofConfined()) {
            var read = linker.upcallStub(MethodHandles.insertArguments(readKey.bindTo(reader), 0, 0), READ_BYTE, arena);
            int state = (int) this.blockState.invokeExact(reader.first.length, read);
            if (reader.failure != null) throw reader.failure;
            return state;
        } catch (Throwable error) {
            throw new IllegalStateException("Rust block state lookup failed", error);
        }
    }

    int blockStateAt(int dimension, int x, int y, int z) {
        try {
            return (int) blockAt.invokeExact(dimension, x, y, z);
        } catch (Throwable error) {
            throw new IllegalStateException("Rust block lookup failed", error);
        }
    }

    int registryId(String registry, String entry) {
        var reader = new TextReader(registry, entry);
        try (var arena = Arena.ofConfined()) {
            var read = linker.upcallStub(readKey.bindTo(reader), READ_KEY, arena);
            int id = (int) this.registry.invokeExact(reader.first.length, reader.second.length, read);
            if (reader.failure != null) throw reader.failure;
            return id;
        } catch (Throwable error) {
            throw new IllegalStateException("Rust registry lookup failed", error);
        }
    }

    double playerHealth(int id) {
        try {
            return (double) health.invokeExact(id);
        } catch (Throwable error) {
            throw new IllegalStateException("Rust player health lookup failed", error);
        }
    }
}
