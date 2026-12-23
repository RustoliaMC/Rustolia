import io.papermc.paper.event.packet.PlayerChunkLoadEvent;
import io.papermc.paper.event.packet.PlayerChunkUnloadEvent;
import java.nio.ByteBuffer;
import java.util.List;
import org.bukkit.Location;
import org.bukkit.PortalType;
import org.bukkit.World;
import org.bukkit.entity.Player;
import org.bukkit.event.world.ChunkLoadEvent;
import org.bukkit.event.world.ChunkPopulateEvent;
import org.bukkit.event.world.ChunkUnloadEvent;
import org.bukkit.event.world.EntitiesLoadEvent;
import org.bukkit.event.world.EntitiesUnloadEvent;
import org.bukkit.event.world.SpawnChangeEvent;
import org.bukkit.event.world.WorldSaveEvent;
import org.bukkit.event.world.WorldUnloadEvent;
import org.bukkit.event.player.PlayerChangedWorldEvent;
import org.bukkit.event.player.PlayerRespawnEvent.RespawnReason;
import org.bukkit.event.server.PluginEnableEvent;
import org.bukkit.event.server.PluginDisableEvent;
import org.bukkit.event.server.MapInitializeEvent;
import com.destroystokyo.paper.event.player.PlayerPostRespawnEvent;
import com.destroystokyo.paper.event.server.ServerTickStartEvent;
import com.destroystokyo.paper.event.server.ServerTickEndEvent;
import io.papermc.paper.event.player.AsyncPlayerSpawnLocationEvent;
import io.papermc.paper.event.entity.EntityPortalReadyEvent;
import io.papermc.paper.event.connection.configuration.AsyncPlayerConnectionConfigureEvent;
import io.papermc.paper.event.server.ServerResourcesReloadedEvent;
import org.bukkit.plugin.Plugin;
import org.bukkit.plugin.PluginManager;

final class WorldLifecycleEvents {
    private WorldLifecycleEvents() {}

    static boolean listeningForUnload() {
        return PaperExtraEvents.listening(WorldUnloadEvent.getHandlerList());
    }

    static boolean allowUnload(PluginManager manager, World world) {
        if (!listeningForUnload()) return true;
        var event = new WorldUnloadEvent(world);
        manager.callEvent(event);
        return !event.isCancelled();
    }

    static boolean listeningForReload() {
        return PaperExtraEvents.listening(ServerResourcesReloadedEvent.getHandlerList());
    }

    static void resourcesReloaded(PluginManager manager, ServerResourcesReloadedEvent.Cause cause) {
        if (listeningForReload()) manager.callEvent(new ServerResourcesReloadedEvent(cause));
    }

    static boolean listeningForRespawn() {
        return PaperExtraEvents.listening(PlayerPostRespawnEvent.getHandlerList());
    }

    static boolean listeningForWorldChange() {
        return PaperExtraEvents.listening(PlayerChangedWorldEvent.getHandlerList());
    }

    static boolean listeningForPortalReady() {
        return PaperExtraEvents.listening(EntityPortalReadyEvent.getHandlerList());
    }

    static String preparePortal(LiveHost host, Player player, byte[] data) {
        int origin = data[0], destination = data[1], mask = data[2] & 0x7f;
        if (origin < 0 || origin > 2 || destination < 0 || destination > 2
                || mask != host.worlds.mounted() || (mask & (1 << origin)) == 0 || (mask & (1 << destination)) == 0
                || host.worlds.world(origin) != player.getWorld()) return "cancel";
        var type = data[2] < 0 ? PortalType.ENDER : PortalType.NETHER;
        var event = new EntityPortalReadyEvent(player, host.worlds.world(destination), type);
        host.manager.callEvent(event);
        if (event.isCancelled() || event.getTargetWorld() == null) return "cancel";
        try {
            data[1] = (byte) host.worlds.index(event.getTargetWorld());
        } catch (IllegalArgumentException unavailable) {
            return "cancel";
        }
        return PortalEvents.transfer(host, player, data, data.length, false);
    }

    static void afterTransfer(LiveHost host, Player player, int action, byte[] payload, World respawnOrigin) {
        World origin = respawnOrigin;
        if (action == 80 || action == 200) {
            var old = host.worlds.level(Byte.toUnsignedInt(payload[action == 80 ? 0 : 64]));
            origin = old == null ? null : old.world;
        }
        if (origin != null && origin != player.getWorld() && listeningForWorldChange()) {
            host.manager.callEvent(new PlayerChangedWorldEvent(player, origin));
        }
        if (action == 30 && listeningForRespawn()) {
            int flags = Byte.toUnsignedInt(payload[32]);
            int source = flags & 3;
            var reason = (flags & 0x80) == 0 ? RespawnReason.DEATH : RespawnReason.END_PORTAL;
            host.manager.callEvent(new PlayerPostRespawnEvent(player, player.getLocation(),
                source == 1, source == 3, source == 2, reason));
        }
    }

    // PaperPluginInstanceManager produces both events as part of its state transition.
    static boolean pluginEnabled(PluginEnableEvent event, Plugin plugin) {
        return event.getPlugin() == plugin && plugin.isEnabled();
    }

    static boolean pluginDisabling(PluginDisableEvent event, Plugin plugin) {
        return event.getPlugin() == plugin && plugin.isEnabled();
    }

    static boolean listeningSupplemental(int sub) {
        if (sub == 6) return true; // Native only calls this for maps with changed renderers.
        if (sub == 4) return true; // Commands and help reload even when no plugin listens.
        var handlers = switch (sub) {
            case 0 -> ServerTickStartEvent.getHandlerList();
            case 1 -> ServerTickEndEvent.getHandlerList();
            case 2 -> MapInitializeEvent.getHandlerList();
            case 3 -> AsyncPlayerSpawnLocationEvent.getHandlerList();
            case 5 -> AsyncPlayerConnectionConfigureEvent.getHandlerList();
            default -> null;
        };
        return handlers != null && PaperExtraEvents.listening(handlers);
    }

    private static String renderMap(LiveHost host, int id, ByteBuffer data) {
        int mapId = data.getInt();
        var map = net.minecraft.server.MinecraftServer.getServer().mapDataCache.get(
            new net.minecraft.world.level.saveddata.maps.MapId(mapId));
        if (map == null) return "allow";
        for (Player player : host.onlinePlayers()) {
            if (player.getEntityId() != id || !(player instanceof org.bukkit.craftbukkit.entity.CraftPlayer craft)) continue;
            byte[] pixels = new byte[128 * 128];
            data.get(pixels);
            byte[] colors;
            List<org.bukkit.map.MapCursor> visible;
            boolean includeNative;
            synchronized (map) {
                map.colors = pixels;
                var output = map.mapView.render(craft);
                colors = output.buffer.clone();
                visible = output.cursors.stream().filter(org.bukkit.map.MapCursor::isVisible).limit(256).toList();
                includeNative = map.mapView.getRenderers().stream()
                    .anyMatch(renderer -> renderer instanceof org.bukkit.craftbukkit.map.CraftMapRenderer);
            }
            var encoder = java.util.HexFormat.of();
            var reply = new StringBuilder("map ").append(includeNative ? '1' : '0')
                .append(' ').append(encoder.formatHex(colors)).append(' ').append(visible.size());
            for (var cursor : visible) {
                String caption = "-";
                if (cursor.caption() != null) {
                    var component = net.kyori.adventure.text.serializer.gson.GsonComponentSerializer.gson().serialize(cursor.caption());
                    byte[] json = component.getBytes(java.nio.charset.StandardCharsets.UTF_8);
                    if (json.length <= 4096 && reply.length() + 2 * json.length < 192 * 1024) {
                        caption = encoder.formatHex(json);
                    }
                }
                reply.append(' ').append(cursor.getType().getKey()).append(' ').append(cursor.getX())
                    .append(' ').append(cursor.getY()).append(' ').append(cursor.getDirection()).append(' ').append(caption);
            }
            return reply.toString();
        }
        return "allow";
    }

    @SuppressWarnings("deprecation")
    static String dispatchSupplemental(LiveHost host, RustWorld level, int id, int sub, ByteBuffer data) {
        switch (sub) {
            case 0 -> host.manager.callEvent(new ServerTickStartEvent(data.getInt()));
            case 1 -> host.manager.callEvent(new ServerTickEndEvent(data.getInt(), data.getDouble(), data.getLong()));
            case 2 -> org.bukkit.Bukkit.getMap(data.getInt());
            case 3 -> {
                var connection = host.commands.channels.configuration(id);
                if (connection == null || !connection.isConnected()) return null;
                var spawn = PlayerLocations.location(data, level.world);
                var event = new AsyncPlayerSpawnLocationEvent(connection, spawn, data.get() != 0);
                var previous = host.enterEvent(false);
                try {
                    host.manager.callEvent(event);
                } finally {
                    host.leaveEvent(previous);
                }
                var destination = event.getSpawnLocation();
                try {
                    if (destination.getWorld() == null) return "allow";
                    destination.checkFinite();
                    if (destination.getWorld() == level.world) return PlayerLocations.destination(destination);
                    return "world " + host.worlds.index(destination.getWorld()) + " "
                        + PlayerLocations.destination(destination).substring(3);
                } catch (IllegalArgumentException invalid) {
                    return "allow";
                }
            }
            case 4 -> {
                int cause = Byte.toUnsignedInt(data.get());
                var causes = ServerResourcesReloadedEvent.Cause.values();
                if (cause >= causes.length) return null;
                host.onResourcesReloaded(causes[cause]);
            }
            case 5 -> {
                var connection = host.commands.channels.configuration(id);
                if (connection == null || !connection.isConnected()) return null;
                var previous = host.enterEvent(false);
                try {
                    host.manager.callEvent(new AsyncPlayerConnectionConfigureEvent(connection));
                } finally {
                    host.leaveEvent(previous);
                }
            }
            case 6 -> { return renderMap(host, id, data); }
            default -> { return null; }
        }
        return "allow";
    }

    static String dispatch(PluginManager manager, World world, byte[] data, int length) {
        var input = ByteBuffer.wrap(data, 0, length);
        switch (data[0]) {
            case 0 -> {
                var chunk = world.getChunkAt(input.getInt(2), input.getInt(6), false);
                manager.callEvent(new ChunkLoadEvent(chunk, data[10] != 0));
                manager.callEvent(new EntitiesLoadEvent(chunk, List.of(chunk.getEntities())));
            }
            case 1 -> {
                var chunk = world.getChunkAt(input.getInt(2), input.getInt(6), false);
                manager.callEvent(new EntitiesUnloadEvent(chunk, List.of(chunk.getEntities())));
                // Canvas starts with saving allowed. A listener can suppress a pending
                // write, but cannot force a clean or read-only chunk to be saved.
                var event = new ChunkUnloadEvent(chunk, true);
                manager.callEvent(event);
                return event.isSaveChunk() ? "allow" : "discard";
            }
            case 2 -> manager.callEvent(new ChunkPopulateEvent(world.getChunkAt(input.getInt(2), input.getInt(6), false)));
            case 3 -> manager.callEvent(new WorldSaveEvent(world));
            case 4 -> {
                if (length >= 23) {
                    manager.callEvent(new SpawnChangeEvent(world,
                        new Location(world, input.getInt(11), input.getInt(15), input.getInt(19))));
                }
            }
            default -> {}
        }
        return "allow";
    }

    static String dispatchPlayer(PluginManager manager, World world, Player player, byte[] data) {
        var input = ByteBuffer.wrap(data);
        switch (data[0]) {
            case 0 -> manager.callEvent(new PlayerChunkLoadEvent(world.getChunkAt(input.getInt(2), input.getInt(6), false), player));
            case 1 -> manager.callEvent(new PlayerChunkUnloadEvent(world.getChunkAt(input.getInt(2), input.getInt(6), false), player));
            default -> {}
        }
        return "allow";
    }
}
