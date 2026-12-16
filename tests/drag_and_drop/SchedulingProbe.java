package fixture;

import org.bukkit.Bukkit;
import org.bukkit.NamespacedKey;
import org.bukkit.World;
import org.bukkit.persistence.PersistentDataType;
import org.bukkit.plugin.java.JavaPlugin;

/** Exercise Folia ownership and persistent plugin data in existing Java chunks. */
public final class SchedulingProbe extends JavaPlugin {
    private static final int CHUNK = 2;

    @Override
    public void onEnable() {
        var key = new NamespacedKey(this, "acceptance_marker");
        for (var world : Bukkit.getWorlds()) {
            Bukkit.getRegionScheduler().run(this, world, CHUNK, CHUNK, task -> {
                checkOwner(world);
                world.getChunkAtAsync(CHUNK, CHUNK, false, chunk -> {
                    checkOwner(world);
                    if (chunk == null || chunk.getWorld() != world || !chunk.isLoaded()) {
                        throw new AssertionError("Region chunk load failed for " + world.getName());
                    }
                    var data = chunk.getPersistentDataContainer();
                    var value = world.getKey().toString();
                    var previous = data.get(key, PersistentDataType.STRING);
                    if (previous == null) {
                        data.set(key, PersistentDataType.STRING, value);
                    }
                    if (!value.equals(data.get(key, PersistentDataType.STRING))) {
                        throw new AssertionError("Region marker mismatch for " + world.getName());
                    }
                    getLogger().info("Folia region marker " + world.getName() + " reopened=" + (previous != null));
                });
            });
        }
    }

    private static void checkOwner(World world) {
        if (!Bukkit.isOwnedByCurrentRegion(world, CHUNK, CHUNK) || Bukkit.isGlobalTickThread()) {
            throw new AssertionError("Expected the region owner for " + world.getName());
        }
    }
}
