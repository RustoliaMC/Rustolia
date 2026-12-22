import java.lang.foreign.FunctionDescriptor;
import java.lang.foreign.Linker;
import java.lang.foreign.SymbolLookup;
import java.lang.invoke.MethodHandle;
import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.stats.ServerStatsCounter;
import net.minecraft.stats.Stat;
import org.bukkit.Material;
import org.bukkit.Statistic;
import org.bukkit.craftbukkit.CraftStatistic;
import org.bukkit.entity.EntityType;
import org.bukkit.entity.Player;
import org.mockito.invocation.InvocationOnMock;
import org.mockito.stubbing.Answer;
import static java.lang.foreign.ValueLayout.JAVA_INT;
import static java.lang.foreign.ValueLayout.JAVA_LONG;
import static org.mockito.Mockito.*;

/** CraftStatistic performs argument checks and arithmetic. The live counter
 * owns the scores and updates matching objectives on the player's thread. */
final class PlayerStatistics {
    private final LiveHost host;
    private final MethodHandle access;

    PlayerStatistics(LiveHost host, SymbolLookup symbols) {
        this.host = host;
        access = Linker.nativeLinker().downcallHandle(symbols.findOrThrow("rustolia_live_player_statistic"),
            FunctionDescriptor.of(JAVA_LONG, JAVA_INT, JAVA_INT, JAVA_INT, JAVA_INT));
    }

    private <T> int value(int id, Stat<T> stat, int set) throws Throwable {
        int kind = BuiltInRegistries.STAT_TYPE.getId(stat.getType());
        int key = stat.getType().getRegistry().getId(stat.getValue());
        if (kind < 0 || key < 0) throw new IllegalArgumentException("Unknown statistic");
        long result = (long) access.invokeExact(id, kind, key, set);
        if (result == Long.MIN_VALUE) throw new IllegalStateException("Player statistic unavailable");
        return Math.toIntExact(result);
    }

    void attach(Player player, int id) {
        var stats = mock(ServerStatsCounter.class, withSettings().stubOnly());
        doAnswer(call -> value(id, call.getArgument(0), -1)).when(stats).getValue(any(Stat.class));
        doAnswer(call -> {
            value(id, call.getArgument(1), call.getArgument(2));
            return null;
        }).when(stats).setValue(isNull(), any(Stat.class), anyInt());
        Answer<Object> handler = call -> {
            if (!call.getMethod().getName().equals("getStatistic") && !host.ownsEntity(player)) {
                throw new IllegalStateException("Player statistic edit outside its region");
            }
            // StatType interns values lazily in an IdentityHashMap. Use the
            // same guard as the increment adapter, never held across event dispatch.
            Object result;
            synchronized (StatisticEvents.class) {
                result = apply(stats, call);
            }
            // The live counter already assigned the main score. Deliver the
            // private-board updates after releasing the statistic registry lock.
            if (!call.getMethod().getName().equals("getStatistic") && host.commands != null) {
                host.commands.scoreboards.drainAwards();
            }
            return result;
        };
        doAnswer(handler).when(player).getStatistic(any());
        doAnswer(handler).when(player).incrementStatistic(any());
        doAnswer(handler).when(player).decrementStatistic(any());
        doAnswer(handler).when(player).setStatistic(any(), anyInt());
        doAnswer(handler).when(player).incrementStatistic(any(), anyInt());
        doAnswer(handler).when(player).decrementStatistic(any(), anyInt());
        doAnswer(handler).when(player).getStatistic(any(), nullable(Material.class));
        doAnswer(handler).when(player).incrementStatistic(any(), nullable(Material.class));
        doAnswer(handler).when(player).decrementStatistic(any(), nullable(Material.class));
        doAnswer(handler).when(player).setStatistic(any(), nullable(Material.class), anyInt());
        doAnswer(handler).when(player).incrementStatistic(any(), nullable(Material.class), anyInt());
        doAnswer(handler).when(player).decrementStatistic(any(), nullable(Material.class), anyInt());
        doAnswer(handler).when(player).getStatistic(any(), nullable(EntityType.class));
        doAnswer(handler).when(player).incrementStatistic(any(), nullable(EntityType.class));
        doAnswer(handler).when(player).decrementStatistic(any(), nullable(EntityType.class));
        doAnswer(handler).when(player).setStatistic(any(), nullable(EntityType.class), anyInt());
        doAnswer(handler).when(player).incrementStatistic(any(), nullable(EntityType.class), anyInt());
        doAnswer(handler).when(player).decrementStatistic(any(), nullable(EntityType.class), anyInt());
    }

    private static Object apply(ServerStatsCounter stats, InvocationOnMock call) {
        Statistic stat = call.getArgument(0);
        String method = call.getMethod().getName();
        var parameters = call.getMethod().getParameterTypes();
        int last = parameters.length - 1;
        int amount = parameters[last] == int.class ? call.<Integer>getArgument(last) : 1;
        // Dispatch by declared parameter type so null values still reach the
        // corresponding CraftStatistic validation path.
        if (last > 0 && parameters[1] == Material.class) {
            Material target = call.getArgument(1);
            switch (method) {
                case "getStatistic" -> { return CraftStatistic.getStatistic(stats, stat, target); }
                case "setStatistic" -> CraftStatistic.setStatistic(stats, stat, target, amount, null);
                case "incrementStatistic" -> CraftStatistic.incrementStatistic(stats, stat, target, amount, null);
                case "decrementStatistic" -> CraftStatistic.decrementStatistic(stats, stat, target, amount, null);
                default -> throw new AssertionError(method);
            }
        } else if (last > 0 && parameters[1] == EntityType.class) {
            EntityType target = call.getArgument(1);
            switch (method) {
                case "getStatistic" -> { return CraftStatistic.getStatistic(stats, stat, target); }
                case "setStatistic" -> CraftStatistic.setStatistic(stats, stat, target, amount, null);
                case "incrementStatistic" -> CraftStatistic.incrementStatistic(stats, stat, target, amount, null);
                case "decrementStatistic" -> CraftStatistic.decrementStatistic(stats, stat, target, amount, null);
                default -> throw new AssertionError(method);
            }
        } else {
            switch (method) {
                case "getStatistic" -> { return CraftStatistic.getStatistic(stats, stat); }
                case "setStatistic" -> CraftStatistic.setStatistic(stats, stat, amount, null);
                case "incrementStatistic" -> CraftStatistic.incrementStatistic(stats, stat, amount, null);
                case "decrementStatistic" -> CraftStatistic.decrementStatistic(stats, stat, amount, null);
                default -> throw new AssertionError(method);
            }
        }
        return null;
    }
}
