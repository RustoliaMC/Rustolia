import io.canvasmc.canvas.WorldConfig;
import io.netty.buffer.Unpooled;
import io.papermc.paper.threadedregions.RegionizedServer;
import io.papermc.paper.threadedregions.TickRegionScheduler;
import java.io.DataOutputStream;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.List;
import java.util.Optional;
import net.minecraft.SharedConstants;
import net.minecraft.network.RegistryFriendlyByteBuf;
import net.minecraft.network.protocol.Packet;
import net.minecraft.network.protocol.game.ClientGamePacketListener;
import net.minecraft.network.protocol.game.GameProtocols;
import net.minecraft.server.Bootstrap;
import net.minecraft.server.RegistryLayer;
import net.minecraft.server.level.ServerLevel;
import net.minecraft.server.level.ServerPlayer;
import net.minecraft.server.network.ServerGamePacketListenerImpl;
import net.minecraft.server.players.SleepStatus;
import net.minecraft.world.level.Level;
import net.minecraft.world.level.dimension.DimensionType;
import net.minecraft.world.level.gamerules.GameRules;
import net.minecraft.world.level.levelgen.LegacyRandomSource;
import net.minecraft.world.level.saveddata.WeatherData;
import static org.mockito.Mockito.*;

// No server or tick thread. Exercise the real Folia global gate, ServerLevel
// weather and sleep logic, ServerPlayer weather routing and packet codecs.
// Supply a deterministic RandomSource in place of Folia's thread-local RNG.
public class WeatherCycleTrace {
    private static final int DISABLED = 1, PAUSED = 2, SLEEP = 4, STOP_RAIN = 8, STOP_THUNDER = 16;
    private record Case(WeatherData data, int[] actions) {}

    private static void set(Class<?> owner, Object object, String name, Object value) throws Exception {
        var field = owner.getDeclaredField(name);
        field.setAccessible(true);
        field.set(object, value);
    }

    private static void write(DataOutputStream out, WeatherData data) throws Exception {
        out.writeInt(data.getClearWeatherTime());
        out.writeInt(data.getRainTime());
        out.writeInt(data.getThunderTime());
        out.writeBoolean(data.isRaining());
        out.writeBoolean(data.isThundering());
    }

    private static List<Case> cases() {
        var cases = new ArrayList<Case>();
        var rising = new int[110];
        rising[2] = DISABLED;
        rising[3] = PAUSED;
        rising[4] = PAUSED | DISABLED;
        cases.add(new Case(new WeatherData(0, 1, 1, false, false), rising));
        cases.add(new Case(new WeatherData(0, 1, 1, true, true), new int[110]));
        cases.add(new Case(new WeatherData(3, 94, 12, true, true), new int[7]));
        cases.add(new Case(new WeatherData(0, 301, 300, false, true), new int[105]));
        cases.add(new Case(new WeatherData(-3, -12, -99, true, false), new int[3]));
        cases.add(new Case(new WeatherData(), new int[] {PAUSED, DISABLED, 0, 0}));
        for (int flags : new int[]{0, STOP_RAIN, STOP_THUNDER, STOP_RAIN | STOP_THUNDER,
                                  DISABLED | STOP_RAIN | STOP_THUNDER}) {
            cases.add(new Case(new WeatherData(0, 42, 99, true, true), new int[]{SLEEP | flags, 0, 0}));
        }
        cases.add(new Case(new WeatherData(0, 42, 99, false, true), new int[]{SLEEP | STOP_THUNDER, 0}));
        cases.add(new Case(new WeatherData(0, 42, 99, true, false), new int[]{SLEEP, 0}));
        cases.add(new Case(new WeatherData(0, 1, 99, false, false), new int[]{0, SLEEP | STOP_RAIN, 0}));
        cases.add(new Case(new WeatherData(13, 42, 99, true, true), new int[]{SLEEP | STOP_RAIN, 0}));
        return cases;
    }

    public static void main(String[] args) throws Exception {
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        var protocol = GameProtocols.CLIENTBOUND_TEMPLATE.bind(
            RegistryFriendlyByteBuf.decorator(RegistryLayer.createRegistryAccess().compositeAccess()));
        var prepare = ServerLevel.class.getDeclaredMethod("prepareWeather", WeatherData.class);
        prepare.setAccessible(true);
        var advance = RegionizedServer.class.getDeclaredMethod("advanceWeatherCycle", ServerLevel.class);
        advance.setAccessible(true);
        var global = mock(RegionizedServer.class);
        var handle = mock(TickRegionScheduler.RegionScheduleHandle.class, RETURNS_DEEP_STUBS);
        var action = new int[1];
        when(handle.getTickManager().doesRunGameElements()).thenAnswer(call -> (action[0] & PAUSED) == 0);
        var rules = mock(GameRules.class);
        when(rules.get(GameRules.PLAYERS_SLEEPING_PERCENTAGE)).thenReturn(100);
        when(rules.get(GameRules.ADVANCE_TIME)).thenReturn(false);
        when(rules.get(GameRules.ADVANCE_WEATHER)).thenAnswer(call -> (action[0] & DISABLED) == 0);
        var config = new WorldConfig();
        var dimension = mock(DimensionType.class);
        when(dimension.defaultClock()).thenReturn(Optional.empty());
        var sleep = mock(SleepStatus.class);
        when(sleep.areEnoughSleeping(anyInt())).thenReturn(true);
        when(sleep.areEnoughDeepSleeping(anyInt(), anyList())).thenReturn(true);
        var player = mock(ServerPlayer.class);
        player.connection = mock(ServerGamePacketListenerImpl.class);
        doCallRealMethod().when(player).tickWeather();
        doCallRealMethod().when(player).setPlayerWeather(any(), anyBoolean());
        doCallRealMethod().when(player).updateWeather(anyFloat(), anyFloat(), anyFloat(), anyFloat());
        var packets = new ArrayList<byte[]>();
        doAnswer(call -> {
            Packet<? super ClientGamePacketListener> packet = call.getArgument(0);
            var buf = Unpooled.buffer();
            try {
                protocol.codec().encode(buf, packet);
                var bytes = new byte[buf.readableBytes()];
                buf.readBytes(bytes);
                packets.add(bytes);
            } finally {
                buf.release();
            }
            return null;
        }).when(player.connection).send(any(Packet.class));
        try (var owner = mockStatic(RegionizedServer.class);
             var out = new DataOutputStream(Files.newOutputStream(Path.of(args[0])))) {
            owner.when(RegionizedServer::getGlobalTickData).thenReturn(handle);
            owner.when(RegionizedServer::isGlobalTickThread).thenReturn(true);
            var cases = cases();
            out.writeInt(cases.size());
            int i = 0;
            for (var test : cases) {
                long seed = -32784532123321L + i;
                var data = test.data;
                var level = mock(ServerLevel.class);
                set(ServerLevel.class, level, "sleepStatus", sleep);
                set(ServerLevel.class, level, "players", List.of(player));
                set(Level.class, level, "random", new LegacyRandomSource(seed));
                when(player.level()).thenReturn(level);
                when(level.getWeatherData()).thenReturn(data);
                when(level.dimensionType()).thenReturn(dimension);
                when(level.canvasConfig()).thenReturn(config);
                when(level.getGameRules()).thenReturn(rules);
                when(level.canHaveWeather()).thenReturn(true);
                doCallRealMethod().when(level).getRainLevel(anyFloat());
                doCallRealMethod().when(level).getThunderLevel(anyFloat());
                doCallRealMethod().when(level).isRaining();
                doCallRealMethod().when(level).isThundering();
                doCallRealMethod().when(level).advanceWeatherCycle();
                doCallRealMethod().when(level).tickSleep();
                doCallRealMethod().when(level).resetWeatherCycle();
                prepare.invoke(level, data);
                out.writeLong(seed);
                write(out, data);
                out.writeInt(test.actions.length);
                int step = 0;
                for (int flags : test.actions) {
                    packets.clear();
                    action[0] = flags;
                    config.sleeping.rainStopsAfterSleep = (flags & STOP_RAIN) != 0;
                    config.sleeping.thunderStopsAfterSleep = (flags & STOP_THUNDER) != 0;
                    boolean rain = level.isRaining(), thunder = level.isThundering();
                    if ((flags & SLEEP) != 0) level.tickSleep();
                    else advance.invoke(global, level);
                    out.writeByte(flags);
                    write(out, data);
                    out.writeFloat(level.rainLevel);
                    out.writeFloat(level.thunderLevel);
                    out.writeBoolean(level.isRaining());
                    out.writeBoolean(level.isThundering());
                    out.writeByte(packets.size());
                    for (var packet : packets) {
                        out.writeInt(packet.length);
                        out.write(packet);
                    }
                    ++step;
                    if (rain != level.isRaining() || thunder != level.isThundering() || flags != 0 || step <= 2) {
                        Bootstrap.realStdoutPrintln("TRACE " + i + "/" + step + " action=" + flags +
                            " timers=" + data.getClearWeatherTime() + "," + data.getRainTime() + "," +
                            data.getThunderTime() + " flags=" + data.isRaining() + "," + data.isThundering() +
                            " levels=" + level.rainLevel + "," + level.thunderLevel + " events=" +
                            packets.stream().map(bytes -> bytes[0] + "/" + bytes[1]).toList());
                    }
                }
                i++;
            }
        }
    }
}
