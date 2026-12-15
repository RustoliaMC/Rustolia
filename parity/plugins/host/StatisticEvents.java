import java.nio.ByteBuffer;
import java.nio.charset.StandardCharsets;
import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.resources.Identifier;
import net.minecraft.stats.Stat;
import net.minecraft.stats.StatType;
import org.bukkit.craftbukkit.entity.CraftPlayer;
import org.bukkit.craftbukkit.event.CraftEventFactory;
import org.bukkit.entity.Player;

final class StatisticEvents {
    private static synchronized <T> Stat<T> resolve(StatType<T> type, Identifier key) {
        T value = type.getRegistry().getOptional(key).orElseThrow();
        // StatType lazily interns values in an IdentityHashMap shared across region threads.
        return type.get(value);
    }

    static String increment(Player player, byte[] data, int length) {
        var input = ByteBuffer.wrap(data, 0, length);
        int typeLength = Byte.toUnsignedInt(input.get());
        int previous = input.getInt(), next = input.getInt();
        if (typeLength == 0 || typeLength >= input.remaining()) return "cancel";
        String kind = new String(data, 9, typeLength, StandardCharsets.US_ASCII);
        String value = new String(data, 9 + typeLength, length - 9 - typeLength, StandardCharsets.US_ASCII);
        if (!kind.startsWith("minecraft:") || !value.startsWith("minecraft:")) return "cancel";
        var type = BuiltInRegistries.STAT_TYPE.getOptional(Identifier.parse(kind)).orElseThrow();
        var stat = resolve(type, Identifier.parse(value));
        var event = CraftEventFactory.handleStatisticsIncrease(((CraftPlayer) player).getHandle(), stat, previous, next);
        return event != null && event.isCancelled() ? "cancel" : "allow";
    }
}
