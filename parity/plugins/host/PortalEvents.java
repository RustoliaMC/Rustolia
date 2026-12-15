import io.canvasmc.canvas.event.EntityPortalAsyncEvent;
import io.canvasmc.canvas.event.EntityTeleportAsyncEvent;
import io.canvasmc.canvas.event.EntityPostTeleportAsyncEvent;
import org.bukkit.event.player.PlayerTeleportEvent.TeleportCause;
import io.canvasmc.canvas.event.EntityPostPortalAsyncEvent;
import io.canvasmc.canvas.event.PlayerViewEndCreditsEvent;
import io.papermc.paper.event.entity.EntityInsideBlockEvent;
import java.nio.ByteBuffer;
import java.util.ArrayList;
import java.util.List;
import org.bukkit.Location;
import org.bukkit.Material;
import org.bukkit.PortalType;
import org.bukkit.World;
import org.bukkit.entity.Player;
import org.bukkit.event.entity.EntityPortalEnterEvent;

/** Nether and End portal callbacks on the entity and touched block owner. */
final class PortalEvents {
    static final int LENGTH = 3 * Integer.BYTES;

    private record Route(Player player, World current, List<World> worlds) {}
    private static final ThreadLocal<Route> active = new ThreadLocal<>();

    static World current(Player player, World primary) {
        var route = active.get();
        return route != null && route.player() == player ? route.current() : primary;
    }

    static List<World> worlds(World primary) {
        var route = active.get();
        if (route != null) return route.worlds();
        return primary == null ? List.of() : List.of(primary);
    }

    static String transfer(LiveHost host, Player player, byte[] data, int length, boolean post) {
        if (length != 3 || data.length < length || !host.ownsEntity(player) || active.get() != null) return "cancel";
        int from = data[0], to = data[1], mask = data[2] & 0x7f;
        var type = data[2] < 0 ? PortalType.ENDER : PortalType.NETHER;
        if (from < 0 || to < 0 || from > 2 || to > 2 || (mask & ~7) != 0 || (mask & 1) == 0
            || (mask & (1 << from)) == 0 || (mask & (1 << to)) == 0) return "cancel";
        if (mask != host.worlds.mounted()) return "cancel";
        World[] levels = new World[3];
        var mounted = new ArrayList<World>(3);
        for (int i = 0; i < levels.length; i++) {
            if ((mask & (1 << i)) == 0) continue;
            levels[i] = host.worlds.world(i);
            mounted.add(levels[i]);
        }
        active.set(new Route(player, levels[post ? to : from], List.copyOf(mounted)));
        try {
            if (player.getWorld() != active.get().current()) return "cancel";
            return travel(host, player, levels[from], levels[to], mounted, type, post);
        } finally {
            active.remove();
        }
    }

    private static String travel(LiveHost host, org.bukkit.entity.Entity entity, World from, World to,
                                 List<World> mounted, PortalType type, boolean post) {
        if (post) {
            host.manager.callEvent(new EntityPostPortalAsyncEvent(entity, from, to, type));
            return "allow";
        }
        var event = new EntityPortalAsyncEvent(entity, from, to, type);
        host.manager.callEvent(event);
        if (event.isCancelled()) return "cancel";
        for (var world : mounted) {
            if (event.getTo() == world) return "world " + world.getKey();
        }
        return "cancel";
    }

    static String contact(LiveHost host, Player player, byte[] data, int length, boolean entering) {
        return contact(host, player, data, length, entering, PortalType.NETHER);
    }

    static String endContact(LiveHost host, Player player, byte[] data, int length) {
        if (length != LENGTH + 1 || data.length < length || (data[LENGTH] & ~3) != 0) return "cancel";
        var type = (data[LENGTH] & 2) == 0 ? PortalType.ENDER : PortalType.END_GATEWAY;
        return contact(host, player, data, LENGTH, (data[LENGTH] & 1) != 0, type);
    }

    static String projectile(LiveHost host, org.bukkit.entity.Entity shot, ByteBuffer input) {
        if (input.remaining() < 16 || active.get() != null) return "cancel";
        int action = input.get() & 255, end = input.get() & 255;
        int from = input.get() & 255, to = input.get() & 255;
        int x = input.getInt(), y = input.getInt(), z = input.getInt();
        boolean gateway = end == 2 && action >= 2;
        if (input.remaining() != (gateway ? 64 : 0)) return "cancel";
        return route(host, shot, action, end, from, to, x, y, z, gateway ? input : null);
    }

    static ByteBuffer gateway(io.netty.buffer.ByteBuf input, int action, int type) {
        if (type != 2 || action < 2) return null;
        return input.readSlice(64).nioBuffer();
    }

    static String route(LiveHost host, org.bukkit.entity.Entity actor, int action, int end, int from, int to,
                        int x, int y, int z, ByteBuffer locations) {
        var world = LiveHost.captured(host).world;
        if (action > 3 || end > 2 || world != actor.getWorld() || host.worlds.index(world) != (action == 3 ? to : from)
            || !host.owns(world, x >> 4, z >> 4)) return "cancel";
        var type = end == 2 ? PortalType.END_GATEWAY : end == 0 ? PortalType.NETHER : PortalType.ENDER;
        if (action < 2) return contact(host, actor, x, y, z, action == 1, type);
        if (host.worlds.level(from) == null || host.worlds.level(to) == null) return "cancel";
        if (type == PortalType.END_GATEWAY) {
            if (locations == null) return "cancel";
            var origin = PlayerLocations.location(locations, host.worlds.world(from));
            var dest = PlayerLocations.location(locations, host.worlds.world(to));
            if (action == 3) {
                host.manager.callEvent(new EntityPostTeleportAsyncEvent(actor, origin, dest, TeleportCause.END_GATEWAY));
                return "allow";
            }
            var event = new EntityTeleportAsyncEvent(actor, origin, dest.clone(), TeleportCause.END_GATEWAY);
            host.manager.callEvent(event);
            if (event.isCancelled() || event.getTo() == null) return "cancel";
            var edited = event.getTo();
            if (edited.equals(dest)) return "allow";
            var target = edited.getWorld() == null ? dest.getWorld() : edited.getWorld();
            for (var level : host.worlds.list()) {
                if (target == level) return "world " + level.getKey() + " " + PlayerLocations.destination(edited);
            }
            return "cancel";
        }
        return travel(host, actor, host.worlds.world(from), host.worlds.world(to), host.worlds.list(), type, action == 3);
    }

    static String mob(LiveHost host, byte[] data, int length) {
        if (MobSnapshot.current.get() != null || HopperEvents.current.get() != null || active.get() != null || PlateEvents.current.get() != null)
            return "cancel";
        var input = new net.minecraft.network.RegistryFriendlyByteBuf(io.netty.buffer.Unpooled.wrappedBuffer(data, 0, length),
            org.bukkit.craftbukkit.CraftRegistry.getMinecraftRegistry());
        try {
            int flags = input.readUnsignedByte(), action = flags & 3, end = input.readUnsignedByte();
            int from = input.readUnsignedByte(), to = input.readUnsignedByte();
            int x = input.readInt(), y = input.readInt(), z = input.readInt();
            var world = LiveHost.captured(host).world;
            if (flags > 11) return "cancel";
            var gateway = gateway(input, action, end);
            org.bukkit.entity.Entity actor;
            GroundItemView item = null;
            if ((flags & 8) != 0) {
                int id = input.readInt();
                if (input.readInt() != 0) return "cancel";
                actor = ExperienceEvents.snapshot(id, input.readNbt(), world);
                PlateEvents.current.set(actor);
            } else if ((flags & 4) != 0) {
                item = new GroundItemView(input, world, true);
                HopperEvents.current.set(item.view);
                actor = item.view;
            } else {
                if (input.readableBytes() != 4 + MobSnapshot.LENGTH) return "cancel";
                var mob = MobSnapshot.read(host, input.readInt(), input, 0, null, null, world);
                MobSnapshot.current.set(mob);
                actor = mob;
            }
            if (actor.isDead() || input.isReadable()) return "cancel";
            String decision = route(host, actor, action, end, from, to, x, y, z, gateway);
            return item != null && item.change() != 0 ? "cancel" : decision;
        } finally {
            PlateEvents.current.remove();
            HopperEvents.current.remove();
            MobSnapshot.current.remove();
            input.release();
        }
    }

    static String credits(LiveHost host, Player player, byte[] data, int length) {
        if (length != 1 || data.length < length || (data[0] & ~1) != 0 || !host.ownsEntity(player)) return "cancel";
        var event = new PlayerViewEndCreditsEvent(player, data[0] == 1);
        host.manager.callEvent(event);
        return event.willShowCredits() ? "show" : "hide";
    }

    private static String contact(LiveHost host, Player player, byte[] data, int length, boolean entering, PortalType type) {
        if (length != LENGTH || data.length < length || !host.ownsEntity(player)) return "cancel";
        var input = ByteBuffer.wrap(data);
        return contact(host, player, input.getInt(), input.getInt(), input.getInt(), entering, type);
    }

    private static String contact(LiveHost host, org.bukkit.entity.Entity entity, int x, int y, int z,
                                  boolean entering, PortalType type) {
        var world = entity.getWorld();
        if (y < world.getMinHeight() || y >= world.getMaxHeight() || !host.owns(world, x >> 4, z >> 4)) return "cancel";
        var block = world.getBlockAt(x, y, z);
        var material = switch (type) {
            case NETHER -> Material.NETHER_PORTAL;
            case ENDER -> Material.END_PORTAL;
            case END_GATEWAY -> Material.END_GATEWAY;
            default -> throw new IllegalArgumentException("Unsupported portal " + type);
        };
        if (block.getType() != material) return "cancel";
        if (entering) {
            var event = new EntityPortalEnterEvent(entity, new Location(world, x, y, z), type);
            host.manager.callEvent(event);
            return event.isCancelled() ? "cancel" : "allow";
        }
        var event = new EntityInsideBlockEvent(entity, block);
        host.manager.callEvent(event);
        return event.isCancelled() ? "cancel" : "allow";
    }
}
