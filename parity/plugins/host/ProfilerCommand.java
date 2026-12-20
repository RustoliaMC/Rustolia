import java.util.Comparator;
import java.util.HashMap;
import java.util.List;
import java.util.Locale;
import java.util.Map;
import java.util.concurrent.TimeUnit;
import java.util.function.BiConsumer;
import java.util.function.Supplier;
import net.kyori.adventure.text.Component;
import net.kyori.adventure.text.TextComponent;
import net.kyori.adventure.text.format.TextDecoration;
import org.bukkit.command.Command;
import org.bukkit.command.CommandSender;

final class ProfilerCommand extends Command implements AutoCloseable {
    private static final String[] PHASE_NAMES = {
        "Total", "Region Tasks", "Players", "Chunks", "Entities", "Block Entities", "Autosave", "JVM Bridge"
    };
    private static final long INTERVAL = TimeUnit.MILLISECONDS.toNanos(10);
    private final Supplier<String> healthJson;
    private final BiConsumer<CommandSender, Component> deliver;
    private Session active;
    private boolean closed;

    ProfilerCommand(Supplier<String> healthJson, BiConsumer<CommandSender, Component> deliver) {
        super("profiler", "Reports Rust tick phases, region timings and sampled JVM methods.",
            "/<command> [report|start [seconds]|stop]", List.of("rustolia:profiler", "canvas:profiler"));
        setPermission(CanvasTpsCommand.PERMISSION);
        this.healthJson = healthJson;
        this.deliver = deliver;
    }

    @Override public boolean execute(CommandSender sender, String label, String[] args) {
        if (!testPermission(sender)) return true;
        switch (args.length == 0 ? "report" : args[0].toLowerCase(Locale.ROOT)) {
            case "report" -> {
                var out = Component.text();
                heading(out, "Rustolia Profiler");
                appendHealth(out, CanvasTpsCommand.readHealth(healthJson), null);
                sender.sendMessage(out.build());
            }
            case "start" -> {
                int seconds = 10;
                if (args.length > 1) {
                    try {
                        seconds = Math.clamp(Integer.parseInt(args[1]), 1, 120);
                    } catch (NumberFormatException error) {
                        CanvasTpsCommand.error(sender, "Profiler duration '" + args[1] + "' must be an integer");
                        return true;
                    }
                }
                start(sender, seconds);
            }
            case "stop" -> stop(sender);
            default -> CanvasTpsCommand.error(sender, "Usage: /profiler [report|start [seconds]|stop]");
        }
        return true;
    }

    @Override public List<String> tabComplete(CommandSender sender, String label, String[] args) {
        if (args.length == 1) return CanvasTpsCommand.matching(List.of("report", "start", "stop"), args[0]);
        return List.of();
    }

    private synchronized void start(CommandSender sender, int seconds) {
        if (closed || active != null) {
            CanvasTpsCommand.error(sender, closed ? "Profiler is shutting down" : "Profiler is already sampling");
            return;
        }
        active = new Session(sender, seconds);
        active.thread.start();
        sender.sendMessage(Component.text("Sampling JVM stacks for " + seconds + " seconds", CanvasTpsCommand.PRIMARY));
    }

    private synchronized void stop(CommandSender sender) {
        if (active == null) {
            CanvasTpsCommand.error(sender, "No profiler sampling session is active");
            return;
        }
        active.stopped = true;
        active.thread.interrupt();
        if (sender != active.sender) {
            sender.sendMessage(Component.text("Profiler stopped. The report will be sent to "
                + active.sender.getName(), CanvasTpsCommand.PRIMARY));
        }
    }

    @Override public void close() {
        Thread thread;
        synchronized (this) {
            closed = true;
            if (active == null) return;
            active.stopped = true;
            thread = active.thread;
            thread.interrupt();
        }
        // Shutdown must retire the sampler before the native library arena closes.
        if (thread == Thread.currentThread()) return;
        boolean interrupted = false;
        while (thread.isAlive()) {
            try {
                thread.join();
            } catch (InterruptedException error) {
                interrupted = true;
            }
        }
        if (interrupted) Thread.currentThread().interrupt();
    }

    private synchronized void finish(Session session, Component report) {
        active = null;
        if (!closed) deliver.accept(session.sender, report);
    }

    private final class Session {
        final CommandSender sender;
        final int seconds;
        final CanvasTpsCommand.Health before;
        final Thread thread;
        final Map<String, Long> methods = new HashMap<>();
        volatile boolean stopped;
        long samples;
        long runnable;

        Session(CommandSender sender, int seconds) {
            this.sender = sender;
            this.seconds = seconds;
            this.before = CanvasTpsCommand.readHealth(healthJson);
            this.thread = Thread.ofPlatform().daemon().name("Rustolia JVM profiler").unstarted(this::run);
        }

        private void run() {
            long started = System.nanoTime();
            long duration = TimeUnit.SECONDS.toNanos(seconds);
            Component report = Component.text("JVM stack sampling failed", net.kyori.adventure.text.format.NamedTextColor.RED);
            try {
                while (!stopped && System.nanoTime() - started < duration) {
                    long sweep = System.nanoTime();
                    sample();
                    long delay = Math.min(INTERVAL - (System.nanoTime() - sweep), duration - (System.nanoTime() - started));
                    if (delay > 0 && !stopped) {
                        try {
                            TimeUnit.NANOSECONDS.sleep(delay);
                        } catch (InterruptedException error) {
                            break;
                        }
                    }
                }
                double elapsed = (System.nanoTime() - started) / 1_000_000_000.0;
                if (!closedForSampling()) {
                    var out = Component.text();
                    heading(out, "Rustolia Profiler Sampling Report");
                    line(out, "Duration / Total samples / Active runnable samples: ",
                        CanvasTpsCommand.two(elapsed) + " s / " + samples + " / " + runnable);
                    heading(out, "Top 12 Hot JVM Methods");
                    methods.entrySet().stream().sorted(Map.Entry.<String, Long>comparingByValue().reversed()
                        .thenComparing(Map.Entry.comparingByKey())).limit(12).forEach(entry ->
                            line(out, entry.getKey() + " ", CanvasTpsCommand.percent((double) entry.getValue() / runnable)
                                + "% (" + entry.getValue() + ")"));
                    if (methods.isEmpty()) line(out, "Samples: ", "No active JVM CPU hotspots observed");
                    appendHealth(out, CanvasTpsCommand.readHealth(healthJson), before);
                    report = out.build();
                }
            } finally {
                finish(this, report);
            }
        }

        private void sample() {
            for (var entry : Thread.getAllStackTraces().entrySet()) {
                Thread candidate = entry.getKey();
                var stack = entry.getValue();
                if (candidate == thread || stack.length == 0) continue;
                samples++;
                if (candidate.getState() != Thread.State.RUNNABLE || idle(stack[0])) continue;
                var frame = hotFrame(stack);
                if (profilerFrame(frame.getClassName())) continue;
                runnable++;
                methods.merge(frame.getClassName() + "." + frame.getMethodName(), 1L, Long::sum);
            }
        }
    }

    private synchronized boolean closedForSampling() {
        return closed;
    }

    private static boolean idle(StackTraceElement top) {
        String type = top.getClassName();
        String method = top.getMethodName();
        if (profilerFrame(type)) return true;
        return switch (type) {
            case "java.lang.VirtualThread" -> method.equals("takeVirtualThreadListToUnblock");
            case "java.lang.ref.Reference" -> method.equals("waitForReferencePendingList");
            case "sun.nio.fs.LinuxWatchService", "sun.nio.ch.KQueue" -> method.equals("poll");
            case "sun.nio.ch.EPoll" -> method.equals("wait");
            case "sun.nio.ch.Net" -> method.equals("poll") || method.equals("accept") || method.equals("read0");
            case "java.net.PlainSocketImpl" -> method.equals("socketAccept");
            case "sun.nio.ch.SocketDispatcher", "java.io.FileInputStream" ->
                method.equals("read0") || method.equals("readBytes");
            case "jdk.internal.misc.Unsafe", "sun.misc.Unsafe" -> method.equals("park");
            case "java.lang.Object" -> method.startsWith("wait");
            case "java.lang.Thread" -> method.startsWith("sleep");
            default -> false;
        };
    }

    private static boolean profilerFrame(String type) {
        return type.equals("ProfilerCommand") || type.startsWith("ProfilerCommand$");
    }

    private static StackTraceElement hotFrame(StackTraceElement[] stack) {
        StackTraceElement application = null;
        for (var frame : stack) {
            String loader = frame.getClassLoaderName();
            if (loader != null && !loader.equals("app") && !loader.equals("platform") && !loader.equals("bootstrap")) {
                return frame;
            }
            String name = frame.getClassName();
            if (application == null && !name.startsWith("java.") && !name.startsWith("jdk.")
                    && !name.startsWith("sun.")) application = frame;
        }
        return application == null ? stack[0] : application;
    }

    private static void heading(TextComponent.Builder out, String text) {
        out.append(Component.text(text + "\n", CanvasTpsCommand.HEADER, TextDecoration.BOLD));
    }

    private static void line(TextComponent.Builder out, String label, String value) {
        CanvasTpsCommand.bullet(out, label).append(Component.text(value + "\n", CanvasTpsCommand.INFORMATION));
    }

    private static void appendHealth(TextComponent.Builder out, CanvasTpsCommand.Health health,
                                     CanvasTpsCommand.Health before) {
        if (health == null) {
            line(out, "Rust timings: ", "Rustolia health snapshot unavailable");
            return;
        }
        heading(out, "Global Region & Runtime");
        var global = health.global();
        globalWindow(out, "5s", global.tps_5s(), global.mspt_5s(), global.util_5s(), health);
        globalWindow(out, "15s", global.tps_15s(), global.mspt_15s(), global.util_15s(), health);
        globalWindow(out, "1m", global.tps_1m(), global.mspt_1m(), global.util_1m(), health);
        line(out, "Workers: ", Integer.toString(health.workers()));
        var runtime = Runtime.getRuntime();
        line(out, "Heap Used/Max MB: ", (runtime.totalMemory() - runtime.freeMemory()) / (1024 * 1024)
            + " / " + runtime.maxMemory() / (1024 * 1024));
        line(out, "Load/Gen Rate: ", CanvasTpsCommand.two(health.load_rate()) + " / " + CanvasTpsCommand.two(health.gen_rate()));

        var phases = health.phases();
        if (phases != null) {
            line(out, "Stream Queues (FG/BG): ", phases.stream_q_fg() + " / " + phases.stream_q_bg());
            line(out, "Gen Queues (FG/BG): ", phases.gen_fg() + " / " + phases.gen_bg());
            appendPhases(out, phases, before == null ? null : before.phases());
        }

        heading(out, "Per-Region MSPT Percentiles (Top Slowest Regions)");
        var slowest = health.regions().stream().sorted(Comparator
            .comparingDouble((CanvasTpsCommand.LocatedRegion entry) -> entry.region().mspt_p95()).reversed()
            .thenComparing(Comparator.comparingDouble(
                (CanvasTpsCommand.LocatedRegion entry) -> entry.region().mspt_15s()).reversed())).limit(5).toList();
        if (slowest.isEmpty()) line(out, "Regions: ", "No active regions");
        for (var entry : slowest) {
            var region = entry.region();
            CanvasTpsCommand.bullet(out, "").append(Component.text(entry.label() + "\n", CanvasTpsCommand.INFORMATION))
                .append(Component.text("   "));
            CanvasTpsCommand.metrics(out, region.util_15s(), region.mspt_15s(), region.tps_15s(),
                health.target_tps(), region.sprinting());
            out.append(Component.text("   MSPT min / p50 / p95 / max: ", CanvasTpsCommand.PRIMARY));
            for (double value : new double[] {region.mspt_min(), region.mspt_p50(), region.mspt_p95()}) {
                out.append(Component.text(CanvasTpsCommand.two(value), CanvasTpsCommand.msptColour(value, health.target_tps())))
                    .append(Component.text(" / ", CanvasTpsCommand.LIST));
            }
            out.append(Component.text(CanvasTpsCommand.two(region.mspt_max()) + "\n",
                CanvasTpsCommand.msptColour(region.mspt_max(), health.target_tps())));
            CanvasTpsCommand.stats(out.append(Component.text("   ")), region).append(Component.newline());
        }
    }

    private static void globalWindow(TextComponent.Builder out, String window, Double tps, double mspt, double util,
                                     CanvasTpsCommand.Health health) {
        CanvasTpsCommand.metrics(CanvasTpsCommand.bullet(out, window + ": "), util, mspt,
            tps == null ? health.target_tps() : tps, health.target_tps(), health.global().sprinting());
    }

    private static double[] phaseAverages(CanvasTpsCommand.Phases phases) {
        return new double[] {phases.avg_total_ms(), phases.avg_region_tasks_ms(), phases.avg_players_ms(),
            phases.avg_chunks_ms(), phases.avg_entities_ms(), phases.avg_block_entities_ms(),
            phases.avg_autosave_ms(), phases.avg_jvm_bridge_ms()};
    }

    private static void appendPhases(TextComponent.Builder out, CanvasTpsCommand.Phases after,
                                     CanvasTpsCommand.Phases before) {
        heading(out, "Rust Tick Phase Breakdown");
        double[] averages = phaseAverages(after);
        if (before != null) {
            long ticks = after.ticks() - before.ticks();
            if (ticks <= 0) {
                line(out, "Sampling window: ", "No new Rust phase samples");
                return;
            }
            line(out, "Sampling window: ", ticks + " Rust phase samples");
            var previous = phaseAverages(before);
            for (int i = 0; i < averages.length; ++i) {
                // Tasks through Block Entities run once per region tick.
                boolean region = i >= 1 && i <= 5;
                long end = region ? after.region_ticks() : after.ticks();
                long start = region ? before.region_ticks() : before.ticks();
                averages[i] = end <= start ? 0.0
                    : Math.max(0.0, (averages[i] * end - previous[i] * start) / (end - start));
            }
        }
        String maxLabel = "max";
        if (before != null) maxLabel = after.max_total_ms() > before.max_total_ms() ? "window max" : "lifetime max";
        line(out, PHASE_NAMES[0] + " (avg/" + maxLabel + " ms): ",
            CanvasTpsCommand.two(averages[0]) + " / " + CanvasTpsCommand.two(after.max_total_ms()));
        for (int i = 1; i < averages.length; ++i) {
            line(out, PHASE_NAMES[i] + " (avg ms): ", CanvasTpsCommand.two(averages[i]));
        }
    }
}
