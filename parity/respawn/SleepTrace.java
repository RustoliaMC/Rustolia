import com.google.gson.JsonObject;
import io.canvasmc.canvas.WorldConfig;
import io.papermc.paper.threadedregions.EntityScheduler;
import io.papermc.paper.threadedregions.RegionizedServer;
import io.papermc.paper.threadedregions.TickRegionScheduler;
import java.io.BufferedWriter;
import java.lang.reflect.Field;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.List;
import java.util.concurrent.FutureTask;
import net.minecraft.SharedConstants;
import net.minecraft.core.BlockPos;
import net.minecraft.core.RegistryAccess;
import net.minecraft.core.registries.Registries;
import net.minecraft.server.Bootstrap;
import net.minecraft.server.MinecraftServer;
import net.minecraft.server.level.ServerLevel;
import net.minecraft.server.level.ServerPlayer;
import net.minecraft.server.players.SleepStatus;
import net.minecraft.world.attribute.BedRule;
import net.minecraft.world.attribute.EnvironmentAttributeSystem;
import net.minecraft.world.clock.ClockState;
import net.minecraft.world.clock.ServerClockManager;
import net.minecraft.world.clock.WorldClocks;
import net.minecraft.world.entity.player.Player;
import net.minecraft.world.level.block.Blocks;
import net.minecraft.world.level.dimension.BuiltinDimensionTypes;
import net.minecraft.world.level.gamerules.GameRules;
import net.minecraft.world.level.saveddata.WeatherData;
import org.bukkit.Bukkit;
import org.bukkit.craftbukkit.entity.CraftEntity;
import org.bukkit.craftbukkit.entity.CraftPlayer;
import org.bukkit.craftbukkit.event.CraftEventFactory;
import org.bukkit.event.world.ClockTimeSkipEvent;
import org.bukkit.plugin.PluginManager;
import static org.mockito.Mockito.*;

/** Exercise the global sleep tick and clock on a Canvas global runner. No
 * plugins, network connections or weather transitions during the vote. */
public final class SleepTrace {
    private final ServerLevel level = mock(ServerLevel.class, withSettings().stubOnly());
    private final GameRules rules = new GameRules(List.of(GameRules.PLAYERS_SLEEPING_PERCENTAGE,
        GameRules.ADVANCE_TIME, GameRules.ADVANCE_WEATHER));
    private final WorldConfig config = mock(WorldConfig.class);
    private final CraftPlayer view = mock(CraftPlayer.class);
    private final List<ServerPlayer> players = new ArrayList<>();
    private final ServerClockManager clocks = ServerClockManager.TYPE.constructor().get();
    private final ServerClockManager.ServerClockInstance dayClock;
    private final BufferedWriter votes;
    private final int[] timer = new int[102];
    private int scheduled, rows;

    private static Field field(Class<?> type, String name) throws Exception {
        var f = type.getDeclaredField(name);
        f.setAccessible(true);
        return f;
    }

    private SleepTrace(RegistryAccess.Frozen access, BufferedWriter votes) throws Exception {
        this.votes = votes;
        var server = mock(MinecraftServer.class);
        when(server.registryAccess()).thenReturn(access);
        when(level.getGameRules()).thenReturn(rules);
        when(level.dimensionType()).thenReturn(access.lookupOrThrow(Registries.DIMENSION_TYPE)
            .getOrThrow(BuiltinDimensionTypes.OVERWORLD).value());
        when(level.canvasConfig()).thenReturn(config);
        config.sleeping = new WorldConfig.Sleeping();
        when(level.canHaveWeather()).thenReturn(true);
        when(level.isRaining()).thenCallRealMethod();
        when(level.isDarkOutside()).thenCallRealMethod();
        when(level.isBrightOutside()).thenCallRealMethod();
        when(level.getSkyDarken()).thenCallRealMethod();
        doCallRealMethod().when(level).updateSkyBrightness();
        doCallRealMethod().when(level).tickSleep();
        doCallRealMethod().when(level).resetWeatherCycle();
        field(ServerLevel.class, "players").set(level, players);
        var scheduler = mock(EntityScheduler.class);
        field(CraftEntity.class, "taskScheduler").set(view, scheduler);
        when(scheduler.schedule(any(), isNull(), eq(1L))).thenAnswer(call -> {
            ++scheduled;
            return true;
        });
        clocks.init(server, level);
        dayClock = clocks.getInstance(access.lookupOrThrow(Registries.WORLD_CLOCK).getOrThrow(WorldClocks.OVERWORLD));
        when(level.clockManager()).thenReturn(clocks);
        var attributes = EnvironmentAttributeSystem.builder().addDynamicLayers(level).build();
        when(level.environmentAttributes()).thenReturn(attributes);
        sleepTimers();
    }

    private void setDay(long day, boolean raining, boolean thundering) {
        dayClock.loadFrom(new ClockState(day, 0F, 1F, false));
        when(level.getRainLevel(1F)).thenReturn(raining ? 1F : 0F);
        when(level.getThunderLevel(1F)).thenReturn(thundering ? 1F : 0F);
        level.environmentAttributes().invalidateTickCache();
        level.updateSkyBrightness();
    }

    private void sleepTimers() {
        // Stop Player.tick immediately after the sleep section. The vote
        // fixtures use these measured counters, including the deep sleep event.
        class Done extends RuntimeException {}
        setDay(15000, false, false);
        var sleeper = mock(Player.class, withSettings().stubOnly().defaultAnswer(call -> switch (call.getMethod().getName()) {
            case "tick", "getSleepTimer" -> call.callRealMethod();
            case "level" -> level;
            case "getBukkitEntity" -> view;
            case "isSleeping" -> true;
            case "blockPosition" -> BlockPos.ZERO;
            case "getInBlockState" -> Blocks.BED.red().defaultBlockState();
            case "updateIsUnderwater" -> throw new Done();
            case "stopSleepInBed" -> throw new AssertionError("Unexpected dawn");
            default -> RETURNS_DEFAULTS.answer(call);
        }));
        for (int tick = 1; tick < timer.length; ++tick) {
            try {
                sleeper.tick();
                throw new AssertionError("Missing tick boundary");
            } catch (Done boundary) {
                timer[tick] = sleeper.getSleepTimer();
            }
        }
    }

    private int light(BufferedWriter out) throws Exception {
        int count = 0;
        for (int weather = 0; weather < 3; ++weather) {
            for (int day : new int[]{0, 133, 6000, 11867, 12000, 12001, 12002, 12522, 12523, 12524, 13670, 18000,
                    22330, 23476, 23477, 23478, 23900, 23998, 23999}) {
                setDay(day, weather != 0, weather == 2);
                var row = new JsonObject();
                row.addProperty("day", day);
                row.addProperty("raining", weather != 0);
                row.addProperty("thundering", weather == 2);
                row.addProperty("darkening", level.getSkyDarken());
                row.addProperty("can_sleep", BedRule.CAN_SLEEP_WHEN_DARK.canSleep(level));
                out.write(row.toString());
                out.newLine();
                ++count;
            }
        }
        return count;
    }

    private void vote(int active, int spectators, int sleeping, int shallow, int percent, int ticks, long day,
                      boolean advanceTime, boolean advanceWeather, boolean rain, boolean thunder,
                      boolean rainStops, boolean thunderStops) throws Exception {
        rules.set(GameRules.PLAYERS_SLEEPING_PERCENTAGE, percent, null);
        rules.set(GameRules.ADVANCE_TIME, advanceTime, null);
        rules.set(GameRules.ADVANCE_WEATHER, advanceWeather, null);
        config.sleeping.rainStopsAfterSleep = rainStops;
        config.sleeping.thunderStopsAfterSleep = thunderStops;
        var weather = new WeatherData(0, 6000, 6000, rain, thunder);
        when(level.getWeatherData()).thenReturn(weather);
        setDay(day, rain, thunder);
        if (!BedRule.CAN_SLEEP_WHEN_DARK.canSleep(level)) throw new AssertionError("Daylight vote");
        var status = new SleepStatus();
        field(ServerLevel.class, "sleepStatus").set(level, status);
        var counter = field(Player.class, "sleepCounter");
        players.clear();
        scheduled = 0;
        for (int i = 0; i < active + spectators; ++i) {
            var p = mock(ServerPlayer.class, withSettings().stubOnly());
            when(p.isSpectator()).thenReturn(i >= active);
            when(p.isSleeping()).thenReturn(i < sleeping);
            when(p.isSleepingLongEnough()).thenCallRealMethod();
            when(p.getBukkitEntity()).thenReturn(view);
            players.add(p);
        }
        var row = new JsonObject();
        row.addProperty("active", active);
        row.addProperty("spectators", spectators);
        row.addProperty("sleeping", sleeping);
        row.addProperty("shallow", shallow);
        row.addProperty("percent", percent);
        row.addProperty("day", day);
        row.addProperty("ticks", ticks);
        row.addProperty("advance_time", advanceTime);
        row.addProperty("advance_weather", advanceWeather);
        row.addProperty("raining", rain);
        row.addProperty("thundering", thunder);
        row.addProperty("rain_stops", rainStops);
        row.addProperty("thunder_stops", thunderStops);
        for (int tick = 1; tick <= ticks; ++tick) {
            clocks.tick();
            for (int i = 0; i < sleeping; ++i) counter.setInt(players.get(i), timer[tick]);
            if (tick == ticks) {
                for (int i = sleeping; i < sleeping + shallow; ++i) {
                    when(players.get(i).isSleeping()).thenReturn(true);
                    counter.setInt(players.get(i), timer[1]);
                }
            }
            status.update(players);
            if (tick == ticks) {
                row.addProperty("needed", status.sleepersNeeded(percent));
                row.addProperty("enough", status.areEnoughSleeping(percent));
                row.addProperty("deep", status.areEnoughDeepSleeping(percent, players));
            }
            level.tickSleep();
            if (scheduled != 0 && tick < ticks) throw new AssertionError("Unexpected early wake");
        }
        if (scheduled != 0 && scheduled != sleeping + shallow) throw new AssertionError("Wake count");
        row.addProperty("woke", scheduled > 0);
        row.addProperty("target", dayClock.totalTicks());
        row.addProperty("after_rain", weather.isRaining());
        row.addProperty("after_thunder", weather.isThundering());
        votes.write(row.toString());
        votes.newLine();
        ++rows;
    }

    private void cases() throws Exception {
        for (int ticks : new int[]{99, 100})
            vote(1, 0, 1, 0, 100, ticks, 15000, true, true, false, false, true, true);
        vote(2, 0, 1, 0, 100, 101, 15000, true, true, false, false, true, true);
        vote(0, 2, 0, 0, 0, 100, 15000, true, true, false, false, true, true);
        vote(3, 1, 1, 0, 0, 100, 15000, true, true, false, false, true, true);
        vote(2, 3, 2, 0, 100, 100, 15000, true, true, false, false, true, true);
        vote(2, 0, 2, 0, 101, 100, 15000, true, true, false, false, true, true);
        for (int percent : new int[]{33, 34, 66, 67})
            vote(3, 1, 1, 1, percent, 100, 39000, true, true, false, false, true, true);
        for (int options = 0; options < 4; ++options)
            vote(1, 0, 1, 0, 100, 100, 6000, true, true, true, true, (options & 1) != 0, (options & 2) != 0);
        vote(1, 0, 1, 0, 100, 100, 23900, true, true, true, true, true, true);
        vote(1, 0, 1, 0, 100, 100, 15000, false, true, true, false, true, true);
        vote(1, 0, 1, 0, 100, 100, 15000, true, false, true, true, true, true);
        vote(1, 0, 1, 0, 100, 100, 15000, false, false, true, true, true, true);
    }

    private static void run(Path root) throws Exception {
        var access = RegistryDump.load().compositeAccess();
        var plugins = mock(PluginManager.class);
        var clock = mock(io.papermc.paper.world.WorldClock.class);
        try (var out = Files.newBufferedWriter(root.resolve("trace.jsonl"));
             var light = Files.newBufferedWriter(root.resolve("light.jsonl"));
             var bukkit = mockStatic(Bukkit.class);
             var events = mockStatic(CraftEventFactory.class)) {
            bukkit.when(Bukkit::getPluginManager).thenReturn(plugins);
            events.when(() -> CraftEventFactory.createTimeSkipEvent(any(ServerLevel.class), any(), any(), anyLong()))
                .thenAnswer(call -> new ClockTimeSkipEvent(clock, call.getArgument(2), call.getArgument(3)));
            var trace = new SleepTrace(access, out);
            int lights = trace.light(light);
            trace.cases();
            Bootstrap.realStdoutPrintln("TRACE sleep " + trace.rows + " votes, " + lights + " light samples");
        }
    }

    public static void main(String[] args) throws Exception {
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        var task = new FutureTask<Void>(() -> {
            run(Files.createDirectories(Path.of(args[0])));
            return null;
        });
        var thread = new TickRegionScheduler.TickThreadRunner(Thread.currentThread().getThreadGroup(), task, "Sleep fixture");
        thread.currentTickingTask = RegionizedServer.getGlobalTickData();
        thread.start();
        thread.join();
        task.get();
    }
}
