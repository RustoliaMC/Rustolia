import io.canvasmc.canvas.region.RegionThreadingTickManager.RegionHandle;
import java.lang.foreign.Arena;
import java.nio.file.Path;
import java.util.concurrent.CompletableFuture;
import java.util.concurrent.ConcurrentHashMap;
import java.util.concurrent.atomic.AtomicReference;

/** The consumer sees only the existing Canvas API, including for retained handles. */
public final class RegionHandleProbe {
    private final AtomicReference<RegionHandle> controlled = new AtomicReference<>();
    private final ConcurrentHashMap<RegionHandle, Long> ticks = new ConcurrentHashMap<>();

    private static void expectRejected(Runnable operation) {
        try {
            operation.run();
        } catch (IllegalStateException expected) {
            return;
        }
        throw new AssertionError("Expected handle access to fail");
    }

    private void visit(RegionHandle handle, long tick) {
        if (ticks.merge(handle, 1L, Long::sum) != tick) throw new AssertionError("Out of order tick " + tick);
        // Either worker can arrive first. Leave the other region untouched.
        controlled.compareAndSet(null, handle);
        boolean active = controlled.get() == handle;
        if (active) {
            switch (Math.toIntExact(tick)) {
                case 1 -> CompletableFuture.runAsync(() -> {
                    expectRejected(handle::doesRunGameElements);
                    expectRejected(handle::isSprinting);
                    handle.pause();
                }).join();
                case 2 -> handle.play();
                case 3 -> handle.sprint(10);
                case 4 -> handle.walk();
            }
        }
        // Posts must leave this tick's observed state unchanged.
        boolean expectedRunning = !active || tick != 2;
        boolean expectedSprint = active && tick == 4;
        if (handle.doesRunGameElements() != expectedRunning || handle.isSprinting() != expectedSprint) {
            throw new AssertionError("Unexpected region state at tick " + tick + ", controlled=" + active);
        }
    }

    public static void main(String[] args) throws Throwable {
        var probe = new RegionHandleProbe();
        Path library = Path.of(args[0]).toAbsolutePath();
        try (Arena arena = Arena.ofShared()) {
            RustRegionHandle.runDemo(arena, library, probe::visit);
            if (probe.ticks.size() != 2 || probe.ticks.values().stream().anyMatch(n -> n != 5L)) {
                throw new AssertionError("Expected five ticks per region, got " + probe.ticks);
            }
            // Keep the native library open so the rejection comes from Rust.
            for (RegionHandle stale : probe.ticks.keySet()) {
                expectRejected(stale::isSprinting);
                expectRejected(stale::play);
            }
            System.out.println("Canvas RegionHandle passed on two Rust regions, five ticks each.");
            ApiBridgeProbe.run(arena, library);
        }
    }
}
