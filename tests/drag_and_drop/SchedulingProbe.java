package fixture;

import java.io.File;
import java.util.Arrays;
import java.util.UUID;
import net.kyori.adventure.text.Component;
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
        verifyServerApi();
        getLogger().info("Folia server API verified");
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

    @Override
    public void onDisable() {
        Bukkit.getScheduler().cancelTasks(this);
        getLogger().info("Folia legacy scheduler cleanup verified");
    }

    private void verifyServerApi() {
        if (!"Rustolia".equals(Bukkit.getName()) || !"26.3".equals(Bukkit.getMinecraftVersion())) {
            throw new AssertionError("Unexpected server name or Minecraft version");
        }
        var scheduler = Bukkit.getScheduler();
        if (scheduler == null) throw new AssertionError("Missing legacy scheduler");
        scheduler.cancelTasks(this);
        scheduler.cancelTask(1);
        if (!scheduler.getPendingTasks().isEmpty() || !scheduler.getActiveWorkers().isEmpty()
            || scheduler.isCurrentlyRunning(1) || scheduler.isQueued(1)) {
            throw new AssertionError("Expected an empty legacy scheduler");
        }
        try {
            scheduler.runTask(this, () -> {});
            throw new AssertionError("Legacy scheduling should be unsupported");
        } catch (UnsupportedOperationException expected) {
            if (!"Unsupported in region threading".equals(expected.getMessage())) throw expected;
        }

        if (Bukkit.getOfflinePlayer("Alex") == null || Bukkit.getOfflinePlayer(UUID.randomUUID()) == null
            || Bukkit.getOfflinePlayers() == null || Bukkit.getOperators() == null
            || Bukkit.getWhitelistedPlayers() == null) {
            throw new AssertionError("Missing player directory");
        }
        var root = Bukkit.getWorldContainer();
        var plugins = getDataFolder().getParentFile();
        if (root == null || !root.equals(plugins.getParentFile()) || !new File(root, "server.properties").isFile()) {
            throw new AssertionError("World container is not the server root: " + root);
        }
        if (!"update".equals(Bukkit.getUpdateFolder()) || !new File(plugins, "update").equals(Bukkit.getUpdateFolderFile())) {
            throw new AssertionError("Unexpected plugin update directory");
        }
        if (!"127.0.0.1".equals(Bukkit.getIp()) || Bukkit.getPort() <= 0 || Bukkit.getOnlineMode()
            || !Bukkit.getAllowNether() || !Bukkit.getAllowEnd()
            || Bukkit.getViewDistance() != 3 || Bukkit.getSimulationDistance() != 3
            || !"Standalone acceptance".equals(Bukkit.getMotd())
            || !Component.text("Standalone acceptance").equals(Bukkit.motd())) {
            throw new AssertionError("Unexpected server settings");
        }
        var tps = Bukkit.getTPS();
        if (tps == null || tps.length != 3 || Arrays.stream(tps).anyMatch(rate -> !Double.isFinite(rate))) {
            throw new AssertionError("Invalid server TPS");
        }
        if (Bukkit.getCommandMap() == null || Bukkit.getMessenger() == null || Bukkit.getAsyncScheduler() == null) {
            throw new AssertionError("Missing server service");
        }
    }

    private static void checkOwner(World world) {
        if (!Bukkit.isOwnedByCurrentRegion(world, CHUNK, CHUNK) || Bukkit.isGlobalTickThread()) {
            throw new AssertionError("Expected the region owner for " + world.getName());
        }
    }
}
