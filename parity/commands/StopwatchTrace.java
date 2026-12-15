import com.mojang.brigadier.CommandDispatcher;
import com.mojang.brigadier.exceptions.CommandSyntaxException;
import io.canvasmc.canvas.threadedregions.command.AbstractCommandExecution;
import io.canvasmc.canvas.threadedregions.command.functionals.CSESupplier;
import io.papermc.paper.threadedregions.RegionizedServer;
import io.papermc.paper.threadedregions.TickRegionScheduler;
import io.papermc.paper.threadedregions.TickRegions;
import java.io.BufferedWriter;
import java.math.BigDecimal;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.Comparator;
import java.util.Set;
import java.util.concurrent.TimeUnit;
import net.minecraft.SharedConstants;
import net.minecraft.commands.CommandSourceStack;
import net.minecraft.data.registries.VanillaRegistries;
import net.minecraft.nbt.CompoundTag;
import net.minecraft.nbt.LongTag;
import net.minecraft.nbt.NbtAccounter;
import net.minecraft.nbt.NbtIo;
import net.minecraft.nbt.NbtOps;
import net.minecraft.network.chat.Component;
import net.minecraft.network.chat.contents.TranslatableContents;
import net.minecraft.resources.Identifier;
import net.minecraft.server.Bootstrap;
import net.minecraft.server.MinecraftServer;
import net.minecraft.server.commands.StopwatchCommand;
import net.minecraft.server.permissions.PermissionSet;
import net.minecraft.util.Util;
import net.minecraft.util.datafix.DataFixers;
import net.minecraft.world.Stopwatch;
import net.minecraft.world.Stopwatches;
import net.minecraft.world.level.storage.LevelResource;
import net.minecraft.world.level.storage.SavedDataStorage;
import static org.mockito.Mockito.*;

/** Run the compiled commands against a disposable global saved-data store. */
public final class StopwatchTrace {
    private final CommandDispatcher<CommandSourceStack> commands = new CommandDispatcher<>();
    private final CommandSourceStack source = mock(CommandSourceStack.class);
    private final Path root;
    private final BufferedWriter out;
    private Stopwatches watches;
    private long now;
    private Integer result;
    private String error;

    private StopwatchTrace(Path root, BufferedWriter out) {
        this.root = root;
        this.out = out;
        var server = mock(MinecraftServer.class);
        when(server.getStopwatches()).thenAnswer(call -> watches);
        when(source.getServer()).thenReturn(server);
        when(source.permissions()).thenReturn(PermissionSet.ALL_PERMISSIONS);
        when(source.hasPermission(any(), anyString())).thenReturn(true);
        StopwatchCommand.register(commands);
    }

    // Canvas's global wrapper drops the supplier's result and always returns
    // SINGLE_SUCCESS. Observe both values while executing each operation once.
    private Integer capture(CSESupplier<Integer> action) throws CommandSyntaxException {
        try {
            return result = action.act();
        } catch (CommandSyntaxException e) {
            var translated = (TranslatableContents)((Component)e.getRawMessage()).getContents();
            error = switch (translated.getKey()) {
                case "commands.stopwatch.already_exists" -> "exists";
                case "commands.stopwatch.does_not_exist" -> "missing";
                default -> throw new AssertionError(translated.getKey());
            };
            throw e;
        }
    }

    private static String bits(double value) {
        return Long.toUnsignedString(Double.doubleToRawLongBits(value));
    }

    private int execute(long time, String operation) throws Exception {
        now = time;
        result = null;
        error = null;
        int wrapper = commands.execute("stopwatch " + operation, source);
        if (wrapper != 1 || (result == null) == (error == null)) throw new AssertionError(operation);
        return wrapper;
    }

    private void run(long time, String operation) throws Exception {
        int wrapper = execute(time, operation);
        String[] fields = operation.split(" ");
        Identifier id = Identifier.parse(fields[1]);
        var watch = watches.get(id);
        String scale = fields.length == 3 ? fields[2] : "1";
        String elapsed = watch == null ? "- -" : watch.elapsedMilliseconds(now) + " " + bits(watch.elapsedSeconds(now));
        out.write("cmd " + now + " " + fields[0] + " " + id + " " + scale + " "
            + (error == null ? "ok" : error) + " " + elapsed + " " + (result == null ? "-" : result)
            + " " + wrapper + " " + watches.isDirty());
        out.newLine();
    }

    private void elapsed(long creation, long accumulated, long time, double scale) throws Exception {
        var watch = new Stopwatch(creation, accumulated);
        var id = Identifier.parse("probe:limits");
        if (!watches.add(id, watch)) throw new AssertionError(id);
        // Brigadier reads decimal scales without exponent notation.
        execute(time, "query " + id + " " + BigDecimal.valueOf(scale).toPlainString());
        if (result == null || !watches.remove(id)) throw new AssertionError(id);
        double seconds = watch.elapsedSeconds(time);
        out.write("elapsed " + creation + " " + accumulated + " " + time + " " + scale + " "
            + watch.elapsedMilliseconds(time) + " " + bits(seconds) + " " + result);
        out.newLine();
    }

    private Path file(String name) {
        return root.resolve(name).resolve("data/minecraft/stopwatches.dat");
    }

    private void snapshot(String action, String name) throws Exception {
        var tag = NbtIo.readCompressed(file(name), NbtAccounter.unlimitedHeap());
        var data = tag.getCompoundOrEmpty("data");
        var values = data.getCompoundOrEmpty("stopwatches");
        if (!tag.keySet().equals(Set.of("DataVersion", "data"))
            || tag.getIntOr("DataVersion", -1) != SharedConstants.getCurrentVersion().dataVersion().version()
            || !data.keySet().equals(Set.of("stopwatches")) || values.size() != watches.ids().size()) {
            throw new AssertionError(tag);
        }
        out.write(action + " " + now + " " + name + " " + watches.isDirty() + " " + values.size());
        for (var id : watches.ids().stream().sorted(Comparator.comparing(Identifier::toString)).toList()) {
            long ms = watches.get(id).elapsedMilliseconds(now);
            if (!(values.get(id.toString()) instanceof LongTag n) || n.value() != ms) throw new AssertionError(tag);
            out.write(" " + id + " " + ms);
        }
        out.newLine();
    }

    private void trace() throws Exception {
        var registry = VanillaRegistries.createWorldLookup();
        var fixer = DataFixers.getDataFixer();
        for (var name : new String[] {"initial", "resumed", "empty"}) {
            String from = name.equals("resumed") ? "initial" : "resumed";
            if (!name.equals("initial")) {
                Files.createDirectories(file(name).getParent());
                Files.copy(file(from), file(name));
            }
            var data = root.resolve(name).resolve(LevelResource.DATA.id());
            try (var storage = new SavedDataStorage(data, fixer, registry)) {
                if (name.equals("initial")) {
                    now = 1000;
                    watches = storage.computeIfAbsent(Stopwatches.TYPE);
                    run(1000, "query absent");
                    run(1000, "restart absent");
                    run(1000, "remove absent");
                    run(1000, "create timer");
                    run(1013, "create minecraft:timer");
                    run(1375, "create race:lap/a");
                    run(1999, "query timer");
                    run(2357, "query timer -2.5");
                    run(2357, "query timer 1000");
                    run(2357, "query timer -0.0");
                    run(2357, "query timer 2147483648");
                    run(2357, "query timer -2147483649");
                    run(2543, "restart race:lap/a");
                    run(2550, "query race:lap/a 1000");
                    now = 3001;
                } else {
                    now = name.equals("resumed") ? 70000 : 250;
                    watches = storage.get(Stopwatches.TYPE);
                    if (watches == null) throw new AssertionError("Failed to reload " + from);
                    snapshot("load", from);
                    if (name.equals("resumed")) {
                        run(70000, "query timer 1000");
                        run(70123, "query race:lap/a -1000");
                        run(71000, "restart timer");
                        run(71001, "query timer 0.5");
                        now = 71543;
                    } else {
                        run(250, "remove race:lap/a");
                        run(251, "remove race:lap/a");
                        run(252, "remove timer");
                    }
                }
            }
            snapshot("save", name);
        }

        now = 500;
        try (var storage = new SavedDataStorage(root.resolve("empty").resolve(LevelResource.DATA.id()), fixer, registry)) {
            watches = storage.get(Stopwatches.TYPE);
            if (watches == null || watches.isDirty()) throw new AssertionError("Empty store did not reopen clean");
            snapshot("load", "empty");
        }
        watches = Stopwatches.TYPE.constructor().get();
        elapsed(75, 2, 1, -1.5);
        elapsed(0, 0, 1001, 1000);
        elapsed(0, 0, 2147483647L, 1000);
        elapsed(0, 0, -2147483649L, 1000);
        elapsed(Long.MIN_VALUE, 0, Long.MAX_VALUE, 1000);
        elapsed(0, Long.MAX_VALUE, 1, -1);
        elapsed(0, Long.MIN_VALUE, -1, 1);
        elapsed(-50, 9007199254740993L, 5, 0.000001);
    }

    private static void rejected(String reason, Runnable operation) {
        try {
            operation.run();
            throw new AssertionError("Expected owner guard: " + reason);
        } catch (IllegalStateException e) {
            if (!reason.equals(e.getMessage())) throw e;
        }
    }

    private static void offOwner() {
        var data = Stopwatches.TYPE.constructor().get();
        var id = Identifier.parse("probe:owner");
        var empty = new CompoundTag();
        empty.put("stopwatches", new CompoundTag());
        rejected("Cannot add stopwatch async", () -> data.add(id, new Stopwatch(0)));
        rejected("Cannot update stopwatch async", () -> data.update(id, watch -> watch));
        rejected("Cannot remove stopwatch async", () -> data.remove(id));
        rejected("Cannot pack stopwatches async", () -> Stopwatches.TYPE.codec().encodeStart(NbtOps.INSTANCE, data));
        rejected("Cannot unpack stopwatches async", () -> Stopwatches.TYPE.codec().parse(NbtOps.INSTANCE, empty));
        if (data.get(id) != null || data.isDirty()) throw new AssertionError("Unexpected off-owner mutation");
    }

    public static void main(String[] args) throws Exception {
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        Path dir = Path.of(args[0]);
        var global = RegionizedServer.getGlobalTickData();
        try (var out = Files.newBufferedWriter(dir.resolve("stopwatch.txt"));
             var clock = mockStatic(Util.class, CALLS_REAL_METHODS);
             var scheduler = mockStatic(TickRegionScheduler.class, CALLS_REAL_METHODS);
             var regions = mockStatic(TickRegions.class, CALLS_REAL_METHODS);
             var execution = mockStatic(AbstractCommandExecution.class)) {
            var trace = new StopwatchTrace(dir, out);
            clock.when(Util::getMillis).thenAnswer(call -> trace.now);
            scheduler.when(TickRegionScheduler::getCurrentTickingTask).thenReturn(global);
            regions.when(TickRegions::hasStarted).thenReturn(true);
            if (!RegionizedServer.isGlobalTickThread()) throw new AssertionError("Expected global owner");
            execution.when(() -> AbstractCommandExecution.executeOnGlobal(
                org.mockito.ArgumentMatchers.<CSESupplier<Integer>>any(), same(trace.source))).thenAnswer(call -> {
                    CSESupplier<Integer> action = call.getArgument(0);
                    call.getRawArguments()[0] = (CSESupplier<Integer>)() -> trace.capture(action);
                    return call.callRealMethod();
                });
            trace.trace();
            scheduler.when(TickRegionScheduler::getCurrentTickingTask).thenReturn(null);
            offOwner();
        } finally {
            Util.DIMENSION_DATA_IO_POOL.shutdownAndAwait(5, TimeUnit.SECONDS);
        }
    }
}
