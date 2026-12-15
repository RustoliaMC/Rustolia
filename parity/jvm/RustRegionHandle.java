import io.canvasmc.canvas.region.RegionThreadingTickManager.RegionHandle;
import java.lang.foreign.Arena;
import java.lang.foreign.FunctionDescriptor;
import java.lang.foreign.Linker;
import java.lang.foreign.SymbolLookup;
import java.lang.invoke.MethodHandle;
import java.lang.invoke.MethodHandles;
import java.nio.file.Path;
import java.util.concurrent.ConcurrentHashMap;
import java.util.concurrent.atomic.AtomicReference;
import java.util.function.ObjLongConsumer;

import static java.lang.foreign.ValueLayout.ADDRESS;
import static java.lang.foreign.ValueLayout.JAVA_INT;
import static java.lang.foreign.ValueLayout.JAVA_LONG;

/** A Canvas handle backed by a numeric registration in the Rust scheduler. */
final class RustRegionHandle implements RegionHandle {
    private record Tick(boolean running, boolean sprinting) {}

    private final long id;
    private final MethodHandle post;
    private final ThreadLocal<Tick> current = new ThreadLocal<>();

    private RustRegionHandle(long id, MethodHandle post) {
        this.id = id;
        this.post = post;
    }

    private Tick tick() {
        Tick tick = current.get();
        if (tick == null) throw new IllegalStateException("Calling thread does not own this region");
        return tick;
    }

    private void post(int action, int ticks) {
        int status;
        try {
            status = (int) post.invokeExact(id, action, ticks);
        } catch (Throwable error) {
            throw new AssertionError("Rust downcall failed", error);
        }
        if (status != 0) throw new IllegalStateException("Retired region " + id);
    }

    @Override public void pause() { post(0, 0); }
    @Override public void play() { post(1, 0); }
    @Override public void sprint(int ticks) { post(2, ticks); }
    @Override public void walk() { post(3, 0); }
    @Override public boolean doesRunGameElements() { return tick().running(); }
    @Override public boolean isSprinting() { return tick().sprinting(); }

    static void runDemo(Arena arena, Path library, ObjLongConsumer<RegionHandle> consumer) throws Throwable {
        Linker linker = Linker.nativeLinker();
        SymbolLookup symbols = SymbolLookup.libraryLookup(library, arena);
        MethodHandle post = linker.downcallHandle(symbols.findOrThrow("rustolia_post"),
            FunctionDescriptor.of(JAVA_INT, JAVA_LONG, JAVA_INT, JAVA_INT));
        MethodHandle run = linker.downcallHandle(symbols.findOrThrow("rustolia_run_demo"),
            FunctionDescriptor.of(JAVA_INT, ADDRESS));
        var handles = new ConcurrentHashMap<Long, RustRegionHandle>();
        var failure = new AtomicReference<Throwable>();

        class Callback {
            void visit(long id, long number, int running, int sprinting) {
                // An exception escaping a Java upcall can terminate the JVM.
                try {
                    var handle = handles.computeIfAbsent(id, key -> new RustRegionHandle(key, post));
                    handle.current.set(new Tick(running != 0, sprinting != 0));
                    try {
                        consumer.accept(handle, number);
                    } finally {
                        handle.current.remove();
                    }
                } catch (Throwable error) {
                    failure.compareAndSet(null, error);
                }
            }
        }
        var signature = FunctionDescriptor.ofVoid(JAVA_LONG, JAVA_LONG, JAVA_INT, JAVA_INT);
        var visit = MethodHandles.lookup().findVirtual(Callback.class, "visit", signature.toMethodType());
        var stub = linker.upcallStub(visit.bindTo(new Callback()), signature, arena);
        int status = (int) run.invokeExact(stub);
        // Rust joins the workers before returning. Surface failures on the caller's stack.
        if (failure.get() != null) throw failure.get();
        if (status != 0) throw new AssertionError("Rust scheduler failed with " + status);
    }
}
