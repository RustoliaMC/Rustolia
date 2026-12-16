import java.util.Objects;
import java.util.concurrent.ConcurrentHashMap;
import java.util.concurrent.atomic.AtomicInteger;
import net.minecraft.core.registries.BuiltInRegistries;
import org.bukkit.Registry;
import org.bukkit.craftbukkit.util.CraftNamespacedKey;
import org.bukkit.entity.EntityType;

/** Minecraft-to-Bukkit conversion scoped to one Rust host. */
final class EntityTypeConversion {
    private final RustApiBridge api;
    private final ConcurrentHashMap<net.minecraft.world.entity.EntityType<?>, EntityType> cache =
        new ConcurrentHashMap<>();
    private final AtomicInteger lookups = new AtomicInteger();

    EntityTypeConversion(RustApiBridge api) {
        this.api = api;
    }

    EntityType toBukkit(net.minecraft.world.entity.EntityType<?> type) {
        int flags = api.configFlags();
        if (flags < 0) throw new IllegalStateException("Unavailable live Canvas configuration");
        return (flags & RustApiBridge.CACHE_ENTITY_TYPES) != 0
            ? cache.computeIfAbsent(type, this::lookup) : lookup(type);
    }

    int lookups() {
        return lookups.get();
    }

    private EntityType lookup(net.minecraft.world.entity.EntityType<?> type) {
        lookups.incrementAndGet();
        var key = CraftNamespacedKey.fromMinecraft(BuiltInRegistries.ENTITY_TYPE.getKey(type));
        return Objects.requireNonNull(Registry.ENTITY_TYPE.get(key), "Unregistered Bukkit entity type " + key);
    }
}
