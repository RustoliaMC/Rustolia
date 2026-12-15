import java.lang.foreign.FunctionDescriptor;
import java.lang.foreign.Linker;
import java.lang.foreign.SymbolLookup;
import java.lang.invoke.MethodHandle;
import java.util.concurrent.ConcurrentHashMap;
import net.minecraft.world.level.border.BorderChangeListener;
import net.minecraft.world.level.border.WorldBorder;
import org.bukkit.WeatherType;
import org.bukkit.craftbukkit.CraftWorldBorder;
import org.bukkit.entity.Player;

import static java.lang.foreign.ValueLayout.*;
import static org.mockito.Mockito.*;

/** Mirrors the CraftPlayer fields that survive a transfer but never enter
 * player data. The connection owns packet delivery, including border edits
 * received through an object shared by several players. */
final class PlayerPresentation {
    private final LiveHost host;
    private final MethodHandle border;
    private final MethodHandle environment;
    private final ConcurrentHashMap<Integer, View> views = new ConcurrentHashMap<>();

    PlayerPresentation(LiveHost host, SymbolLookup symbols) {
        this.host = host;
        var linker = Linker.nativeLinker();
        border = linker.downcallHandle(symbols.findOrThrow("rustolia_live_client_border"),
            FunctionDescriptor.of(JAVA_INT, JAVA_INT, JAVA_INT, JAVA_DOUBLE, JAVA_DOUBLE,
                JAVA_DOUBLE, JAVA_DOUBLE, JAVA_LONG, JAVA_INT, JAVA_INT));
        environment = linker.downcallHandle(symbols.findOrThrow("rustolia_live_client_environment"),
            FunctionDescriptor.of(JAVA_INT, JAVA_INT, JAVA_INT, JAVA_LONG));
    }

    void attach(Player player, int id) {
        var view = new View(id);
        when(player.getWorldBorder()).thenAnswer(call -> view.client);
        if (player instanceof org.bukkit.craftbukkit.entity.CraftPlayer craft)
            when(craft.hasClientWorldBorder()).thenAnswer(call -> view.client != null);
        doAnswer(call -> {
            requireOwner(player);
            view.select(player, call.getArgument(0));
            return null;
        }).when(player).setWorldBorder(nullable(org.bukkit.WorldBorder.class));
        when(player.getPlayerTimeOffset()).thenAnswer(call -> view.clock.offset());
        when(player.isPlayerTimeRelative()).thenAnswer(call -> view.clock.relative());
        when(player.getPlayerTime()).thenAnswer(call -> {
            var clock = view.clock;
            long time = player.getWorld().getFullTime();
            return (clock.relative() ? time : time - time % 24000L) + clock.offset();
        });
        doAnswer(call -> {
            requireOwner(player);
            view.time(call.getArgument(0), call.getArgument(1));
            return null;
        }).when(player).setPlayerTime(anyLong(), anyBoolean());
        doAnswer(call -> {
            requireOwner(player);
            view.time(0L, true);
            return null;
        }).when(player).resetPlayerTime();
        when(player.getPlayerWeather()).thenAnswer(call -> view.weather);
        doAnswer(call -> {
            requireOwner(player);
            view.weather(call.getArgument(0));
            return null;
        }).when(player).setPlayerWeather(nullable(WeatherType.class));
        doAnswer(call -> {
            requireOwner(player);
            view.weather(null);
            return null;
        }).when(player).resetPlayerWeather();
        var previous = views.putIfAbsent(id, view);
        if (previous != null) throw new IllegalStateException("Duplicate player presentation");
    }

    private void requireOwner(Player player) {
        if (!host.ownsEntity(player)) throw new IllegalStateException("Player is outside the current region");
    }

    void detach(int id) {
        var view = views.remove(id);
        if (view != null) view.close();
    }

    private record Clock(long offset, boolean relative) {}

    private final class View implements BorderChangeListener {
        private final int id;
        private volatile CraftWorldBorder client;
        private volatile Clock clock = new Clock(0L, true);
        private volatile WeatherType weather;
        private boolean closed;

        View(int id) {
            this.id = id;
        }

        synchronized void time(long offset, boolean relative) throws Throwable {
            if (closed || (int) environment.invokeExact(id, relative ? 1 : 0, offset) != 1)
                throw new IllegalStateException("Player clock unavailable");
            clock = new Clock(offset, relative);
        }

        synchronized void weather(WeatherType type) throws Throwable {
            int kind = type == null ? 2 : type == WeatherType.DOWNFALL ? 4 : 3;
            if (closed || (int) environment.invokeExact(id, kind, 0L) != 1)
                throw new IllegalStateException("Player weather unavailable");
            weather = type;
        }

        synchronized void select(Player player, org.bukkit.WorldBorder next) {
            if (closed) throw new IllegalStateException("Player border unavailable");
            CraftWorldBorder replacement = null;
            if (next instanceof CraftWorldBorder craft && craft.isVirtual()) {
                replacement = craft;
            } else if (next != null && next != player.getWorld().getWorldBorder()) {
                throw new UnsupportedOperationException("Cannot set player world border to that of another world");
            }
            if (client != null) client.getHandle().removeListener(this);
            client = replacement;
            if (client != null) client.getHandle().addListener(this);
            send(client == null ? 0 : 1, client == null ? null : client.getHandle());
        }

        synchronized void close() {
            closed = true;
            if (client != null) client.getHandle().removeListener(this);
            client = null;
        }

        private synchronized void send(int action, WorldBorder value) {
            if (closed || (value != null && (client == null || client.getHandle() != value))) return;
            try {
                int result = (int) border.invokeExact(id, action,
                    value == null ? 0.0 : value.getCenterX(),
                    value == null ? 0.0 : value.getCenterZ(),
                    value == null ? 0.0 : value.getSize(),
                    value == null ? 0.0 : value.getLerpTarget(),
                    value == null ? 0L : value.getLerpTime(),
                    value == null ? 0 : value.getWarningTime(),
                    value == null ? 0 : value.getWarningBlocks());
                if (result != 1 && action < 2) throw new IllegalStateException("Player border unavailable");
            } catch (RuntimeException | Error failure) {
                throw failure;
            } catch (Throwable failure) {
                throw new IllegalStateException(failure);
            }
        }

        @Override public void onSetCenter(WorldBorder value, double x, double z) { send(90, value); }
        @Override public void onLerpSize(WorldBorder value, double from, double to, long ticks, long gameTime) {
            send(91, value);
        }
        @Override public void onSetSize(WorldBorder value, double size) { send(92, value); }
        @Override public void onSetWarningTime(WorldBorder value, int ticks) { send(93, value); }
        @Override public void onSetWarningBlocks(WorldBorder value, int blocks) { send(94, value); }
        @Override public void onSetDamagePerBlock(WorldBorder value, double damage) {}
        @Override public void onSetSafeZone(WorldBorder value, double safeZone) {}
    }
}
