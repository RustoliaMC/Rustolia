import io.papermc.paper.plugin.manager.PaperPluginManagerImpl;
import java.lang.foreign.Arena;
import java.nio.file.Path;
import java.util.List;
import java.util.UUID;
import java.util.concurrent.CompletableFuture;
import net.minecraft.core.BlockPos;
import net.minecraft.core.UUIDUtil;
import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.world.item.ItemStack;
import net.minecraft.world.level.block.Block;
import org.bukkit.craftbukkit.block.data.CraftBlockData;
import org.bukkit.entity.Player;
import org.bukkit.event.HandlerList;
import org.bukkit.inventory.EquipmentSlot;
import org.bukkit.permissions.PermissibleBase;
import org.bukkit.permissions.PermissionAttachment;
import org.bukkit.plugin.java.JavaPlugin;

import static org.mockito.Mockito.*;

/** Scripted two-lifetime fixture using the shared JVM host. */
final class LiveGame extends LiveHost {
    private JavaPlugin plugin;
    private PermissibleBase permissions;
    private PermissionAttachment grant;
    private volatile Player player;
    private LocalClient first;

    LiveGame(Arena arena, Path library, PaperPluginManagerImpl manager) throws ReflectiveOperationException {
        super(arena, library, manager, null);
    }

    @Override boolean ownsEntity(org.bukkit.entity.Entity entity) {
        return entity == player && scheduler.ownsEntity(entity.getEntityId());
    }

    @Override List<Player> onlinePlayers() {
        var current = player;
        return current != null && current.isOnline() ? List.of(current) : List.of();
    }

    @Override void onPlayer(String name, UUID uuid, int id, int x, int z, Lifecycle event) {
        if (!plugin.isEnabled()) return; // Second visit reopens the world without a plugin.
        if (x != (event == Lifecycle.QUIT ? 98 : 2) || z != 2) {
            throw new AssertionError("Incorrect lifecycle location or player");
        }
        notifyPlayer(actor(name, uuid), event);
    }

    @Override void onServer(int port) throws Exception {
        blocks.world.setViewDistance(2);
        blocks.world.setSimulationDistance(2);
        if (first == null) exercisePlugin(port);
        else LiveClient.visit(port, first, () -> {}, () -> null, () -> null);
    }

    // The session registration is live only during the native run. Keep
    // enable, disable and all task state queries inside that lifetime.
    private void exercisePlugin(int port) throws Exception {
        manager.enablePlugin(plugin);
        try {
            if (!plugin.isEnabled() || HandlerList.getRegisteredListeners(plugin).size() != 11) {
                throw new AssertionError("Missing live plugin listeners");
            }
            first = LiveClient.visit(port, null,
                () -> grant = permissions.addAttachment(plugin, "fixture.edit", true),
                this::verifyTasks, () -> checkEntity("awaitDestination", List.of(
                    "destination true true NEXT_RUNS_CANCELLED", "arrival true false GRASS_BLOCK", "CANCELLED")));
            checkEntity("awaitDisconnect", List.of("retired true true", "removed true false",
                "CANCELLED", "CANCELLED", "after false true 0"));
            checkEntity("lifecycle", List.of("join PluginPlayer true true true true",
                "loaded false PluginPlayer true true true true", "quit PluginPlayer true true true true"));
            System.out.println("TRACE LiveSession verified join, client loaded and quit on two owners");
            if (scheduler.findEntity(player.getUniqueId()) != -1) throw new AssertionError("Disconnected player retained");
            System.out.println("TRACE LiveEntity verified 11 observations across migration and retirement");
        } finally {
            if (grant != null) permissions.removeAttachment(grant);
            manager.disablePlugin(plugin);
        }
        var cancelled = plugin.getClass().getMethod("cancellations").invoke(plugin);
        if (!List.of("CANCELLED_BY_CALLER", "CANCELLED", "CANCELLED").equals(cancelled)) {
            throw new AssertionError("Task states after disable " + cancelled);
        }
        System.out.println("TRACE LiveScheduler verified 5 task observations and 3 cancellation states");
    }

    private Object checkEntity(String method, List<String> expected) throws ReflectiveOperationException {
        var trace = plugin.getClass().getMethod(method).invoke(plugin);
        if (!expected.equals(trace)) throw new AssertionError(method + " " + trace);
        return trace;
    }

    private Object verifyTasks() throws ReflectiveOperationException {
        var expected = List.of(
            "global true true true NEXT_RUNS_CANCELLED",
            "immediate true GRASS_BLOCK",
            "published true false AIR STONE true true true NEXT_RUNS_CANCELLED",
            "nested true false true",
            "delayed RUNNING true STONE");
        var trace = plugin.getClass().getMethod("awaitTasks").invoke(plugin);
        if (!expected.equals(trace)) throw new AssertionError("Live task trace " + trace);
        checkEntity("awaitOrigin", List.of("execute true", "next RUNNING true", "origin true false true"));
        System.out.println("Live task trace " + trace);
        return trace;
    }

    private synchronized Player actor(String name, UUID id) {
        if (!LiveClient.PLAYER.equals(name) || !UUIDUtil.createOfflinePlayerUUID(name).equals(id)) {
            throw new AssertionError("Incorrect event profile " + name + " " + id);
        }
        if (player == null) {
            int entity = scheduler.findEntity(id);
            if (entity < 0) throw new AssertionError("Missing connected player entity");
            var tasks = scheduler.entity(entity);
            player = mock(Player.class);
            when(player.getEntityId()).thenReturn(entity);
            when(player.getScheduler()).thenReturn(tasks);
            when(player.getName()).thenReturn(name);
            when(player.getUniqueId()).thenReturn(id);
            when(player.isOnline()).thenAnswer(call -> scheduler.findEntity(id) == entity);
            when(player.getWorld()).thenAnswer(call -> worlds.player(entity));
            when(player.hasPermission(anyString())).thenAnswer(call -> {
                synchronized (permissions) {
                    return permissions.hasPermission((String) call.getArgument(0));
                }
            });
        }
        return player;
    }

    @Override int onEdit(long nameHi, long nameLo, long uuidHi, long uuidLo,
                         int x, int y, int z, int old, int next,
                         int ax, int ay, int az, int hand, int item, int count) {
        if (owns(98, 2)) throw new AssertionError("Unexpected live region owner");
        var name = playerName(nameHi, nameLo);
        var player = actor(name, new UUID(uuidHi, uuidLo));
        var pos = new BlockPos(x, y, z);
        var against = new BlockPos(ax, ay, az);
        boolean breaking = hand == -1;
        if (!(breaking ? LiveClient.TARGET : LiveClient.PLACED).equals(pos)
            || (!breaking && !against.equals(pos.below()))) {
            throw new AssertionError("Unexpected live block coordinates");
        }
        var target = blocks.world.getBlockAt(x, y, z);
        var preview = (CraftBlockData) target.getBlockData();
        if (Block.getId(preview.getState()) != (breaking ? old : next)) {
            throw new AssertionError("Incorrect placement preview");
        }
        boolean leaked = CompletableFuture.supplyAsync(() -> {
            if (owns(x >> 4, z >> 4)) return true;
            try {
                target.getType();
                return true;
            } catch (IllegalStateException expected) {
                return false;
            }
        }).join();
        if (leaked) throw new AssertionError("Live block escaped its owner");
        var held = breaking ? null : new ItemStack(BuiltInRegistries.ITEM.byId(item), count);
        var slot = hand == 1 ? EquipmentSlot.OFF_HAND : EquipmentSlot.HAND;
        return BlockEvents.dispatch(manager, blocks.world, player, pos, Block.stateById(old), against, held, slot);
    }

    void exercise(JavaPlugin plugin) throws Throwable {
        this.plugin = plugin;
        permissions = new PermissibleBase(null);
        try {
            runSession();
            runSession();
        } finally {
            permissions.clearPermissions();
        }
        String owner = "owner " + UUIDUtil.createOfflinePlayerUUID(LiveClient.PLAYER) + " true";
        var expected = List.of(
            "break low GRASS_BLOCK false", owner, "break monitor true true 0",
            "place low AIR GRASS_BLOCK GLASS GLASS OFF_HAND false", "held PluginPlayer 3", "place monitor true true",
            "place low AIR GRASS_BLOCK DIRT DIRT HAND true", "held PluginPlayer 4",
            "place high DIRT true", "place monitor false false",
            "place low AIR GRASS_BLOCK STONE STONE HAND true", "held PluginPlayer 5",
            "place high STONE true", "place monitor false true",
            "break low GRASS_BLOCK true", owner, "break high", "break monitor false false 3");
        var trace = plugin.getClass().getMethod("snapshot").invoke(plugin);
        if (!expected.equals(trace)) throw new AssertionError("Live plugin trace " + trace);
        System.out.println("Live plugin trace " + trace);
    }

    void verifyRetired(JavaPlugin plugin) throws Throwable {
        if (plugin.isEnabled() || !HandlerList.getRegisteredListeners(plugin).isEmpty()
            || plugin.getResource("plugin.yml") != null) {
            throw new AssertionError("Live plugin was not disabled");
        }
        blocks.verifyRetired();
    }
}
