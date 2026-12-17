package fixture;

import java.io.File;
import java.lang.reflect.InvocationTargetException;
import java.util.Arrays;
import java.util.UUID;
import net.kyori.adventure.text.Component;
import org.bukkit.Bukkit;
import org.bukkit.Chunk;
import org.bukkit.Material;
import org.bukkit.NamespacedKey;
import org.bukkit.World;
import org.bukkit.inventory.ItemStack;
import org.bukkit.persistence.PersistentDataType;
import org.bukkit.plugin.java.JavaPlugin;

/** Exercise Folia ownership and persistent plugin data in existing Java chunks. */
public final class SchedulingProbe extends JavaPlugin {
    private static final int CHUNK = 2;

    @Override
    public void onEnable() {
        verifyServerApi();
        verifyPluginHost();
        getLogger().info("Folia server API verified");
        var key = new NamespacedKey(this, "acceptance_marker");
        for (var world : Bukkit.getWorlds()) {
            verifyWorldHandle(world);
            Bukkit.getRegionScheduler().run(this, world, CHUNK, CHUNK, task -> {
                checkOwner(world);
                world.getChunkAtAsync(CHUNK, CHUNK, false, chunk -> {
                    checkOwner(world);
                    if (chunk == null || chunk.getWorld() != world || !chunk.isLoaded()) {
                        throw new AssertionError("Region chunk load failed for " + world.getName());
                    }
                    verifyCraftHandles(world, chunk);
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

    private static void verifyPluginHost() {
        try {
            var manager = Bukkit.getPluginManager();
            var simple = Class.forName("org.bukkit.plugin.SimplePluginManager");
            if (manager.getClass() != simple || manager != Bukkit.getServer().getPluginManager()) {
                throw new AssertionError("Bukkit did not expose Canvas's SimplePluginManager");
            }
            var probe = new org.bukkit.permissions.Permission("acceptance.manager",
                org.bukkit.permissions.PermissionDefault.OP);
            var console = Bukkit.getConsoleSender();
            manager.addPermission(probe);
            manager.subscribeToPermission(probe.getName(), console);
            try {
                var permissions = (java.util.Map<?, ?>) simple.getDeclaredField("permissions").get(manager);
                var defaults = (java.util.Map<?, ?>) simple.getDeclaredField("defaultPerms").get(manager);
                var subscriptions = (java.util.Map<?, ?>) simple.getDeclaredField("permSubs").get(manager);
                if (permissions.get(probe.getName()) != probe
                    || !((java.util.Set<?>) defaults.get(true)).contains(probe)
                    || !((java.util.Map<?, ?>) subscriptions.get(probe.getName())).containsKey(console)) {
                    throw new AssertionError("Paper permission storage is detached from SimplePluginManager");
                }
            } finally {
                probe.setDefault(org.bukkit.permissions.PermissionDefault.FALSE);
                manager.unsubscribeFromPermission(probe.getName(), console);
                manager.removePermission(probe);
            }

            var craft = Bukkit.getServer();
            var dedicated = craft.getClass().getMethod("getServer").invoke(craft);
            var listener = dedicated.getClass().getMethod("getConnection").invoke(dedicated);
            var listenerType = Class.forName("net.minecraft.server.network.ServerConnectionListener");
            var channels = listenerType.getDeclaredField("channels");
            channels.setAccessible(true);
            var futures = (java.util.List<?>) channels.get(listener);
            var future = Class.forName("io.netty.channel.ChannelFuture");
            var channelType = Class.forName("io.netty.channel.Channel");
            if (listener.getClass() != listenerType || futures.isEmpty() || !future.isInstance(futures.getFirst())) {
                throw new AssertionError("Missing virtual listener bind future");
            }
            var channel = future.getMethod("channel").invoke(futures.getFirst());
            if (!(boolean) channelType.getMethod("isActive").invoke(channel)
                || channelType.getMethod("pipeline").invoke(channel) == null) {
                throw new AssertionError("Missing live virtual server channel");
            }
        } catch (ReflectiveOperationException error) {
            throw new AssertionError("Plugin host reflection contract failed", error);
        }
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

    private static Class<?> craft(String name, Object value) throws ClassNotFoundException {
        var type = Class.forName("org.bukkit.craftbukkit." + name);
        if (!type.isInstance(value)) throw new AssertionError("Expected " + type.getName());
        return type;
    }

    private static void verifyWorldHandle(World world) {
        try {
            var handle = craft("CraftWorld", world).getMethod("getHandle").invoke(world);
            var type = Class.forName("net.minecraft.server.level.ServerLevel");
            if (!type.isInstance(handle) || type.getMethod("getWorld").invoke(handle) != world
                || type.getMethod("dimension").invoke(handle) == null
                || type.getMethod("dimensionType").invoke(handle) == null
                || type.getMethod("registryAccess").invoke(handle) == null
                || !(type.getMethod("players").invoke(handle) instanceof java.util.List<?>)
                || (int) type.getMethod("getMinY").invoke(handle) != world.getMinHeight()
                || (int) type.getMethod("getMaxY").invoke(handle) != world.getMaxHeight() - 1
                || (long) type.getMethod("getSeed").invoke(handle) != world.getSeed()
                || type.getMethod("getWorldBorder").invoke(handle) == null) {
                throw new AssertionError("Inconsistent ServerLevel view in " + world.getName());
            }
        } catch (ReflectiveOperationException error) {
            throw new AssertionError("ServerLevel lookup failed", error);
        }
    }

    private static void verifyCraftHandles(World world, Chunk chunk) {
        try {
            var server = craft("CraftServer", Bukkit.getServer());
            if (server.getMethod("getServer").invoke(Bukkit.getServer()) == null) {
                throw new AssertionError("Missing server handle");
            }
            craft("CraftWorld", world);
            craft("CraftChunk", chunk);
            var block = chunk.getBlock(0, 64, 0);
            var type = craft("block.CraftBlock", block);
            var data = craft("block.data.CraftBlockData", block.getBlockData());
            var other = world.getBlockAt(block.getLocation());
            var same = world.getChunkAt(CHUNK, CHUNK);
            if (!block.equals(other) || block.hashCode() != other.hashCode()
                || !chunk.equals(same) || chunk.hashCode() != same.hashCode()
                || !chunk.equals(world.getChunkAt(block)) || !chunk.equals(world.getChunkAt(block.getLocation()))
                || !block.getBlockData().equals(world.getBlockData(block.getLocation()))
                || type.getMethod("getNMS").invoke(block) != data.getMethod("getState").invoke(block.getBlockData())) {
                throw new AssertionError("Inconsistent Craft views in " + world.getName());
            }
            var pos = type.getMethod("getPosition").invoke(block);
            if ((int) pos.getClass().getMethod("getX").invoke(pos) != block.getX()
                || (int) pos.getClass().getMethod("getY").invoke(pos) != block.getY()
                || (int) pos.getClass().getMethod("getZ").invoke(pos) != block.getZ()) {
                throw new AssertionError("Wrong block position");
            }
            var levelType = Class.forName("net.minecraft.server.level.ServerLevel");
            var level = craft("CraftWorld", world).getMethod("getHandle").invoke(world);
            var state = data.getMethod("getState").invoke(block.getBlockData());
            if (levelType.getMethod("getBlockStateIfLoaded", pos.getClass()).invoke(level, pos) != state) {
                throw new AssertionError("ServerLevel did not read the owner region's loaded block");
            }
            var stateType = Class.forName("net.minecraft.world.level.block.state.BlockState");
            try {
                levelType.getMethod("setBlock", pos.getClass(), stateType, int.class).invoke(level, pos, state, 3);
                throw new AssertionError("ServerLevel accepted a direct block mutation");
            } catch (InvocationTargetException error) {
                if (!(error.getCause() instanceof UnsupportedOperationException)) throw error;
            }

            var stacks = Class.forName("org.bukkit.craftbukkit.inventory.CraftItemStack");
            var item = ItemStack.of(Material.DIAMOND, 3);
            var copy = (ItemStack) stacks.getMethod("asCraftCopy", ItemStack.class).invoke(null, item);
            var nativeStack = stacks.getMethod("asNMSCopy", ItemStack.class).invoke(null, copy);
            var restored = stacks.getMethod("asBukkitCopy", Class.forName("net.minecraft.world.item.ItemInstance"))
                .invoke(null, nativeStack);
            copy.setAmount(1);
            if (!stacks.isInstance(copy) || item.getAmount() != 3 || !item.equals(restored)) {
                throw new AssertionError("Craft item copy lost data or shared mutable state");
            }
        } catch (ReflectiveOperationException error) {
            throw new AssertionError("Craft handle lookup failed", error);
        }
    }

    private static void checkOwner(World world) {
        if (!Bukkit.isOwnedByCurrentRegion(world, CHUNK, CHUNK) || Bukkit.isGlobalTickThread()) {
            throw new AssertionError("Expected the region owner for " + world.getName());
        }
    }
}
