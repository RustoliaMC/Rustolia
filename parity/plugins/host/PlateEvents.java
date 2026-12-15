import io.netty.buffer.Unpooled;
import io.papermc.paper.event.entity.EntityInsideBlockEvent;
import net.minecraft.network.RegistryFriendlyByteBuf;
import org.bukkit.block.BlockFace;
import org.bukkit.craftbukkit.CraftRegistry;
import org.bukkit.entity.Entity;
import org.bukkit.entity.Player;
import org.bukkit.event.block.Action;
import org.bukkit.event.entity.EntityInteractEvent;
import org.bukkit.event.player.PlayerInteractEvent;

final class PlateEvents {
    static final ThreadLocal<Entity> current = new ThreadLocal<>();

    @SuppressWarnings("deprecation") // CraftEventFactory uses the Paper subclass for both listener types.
    static String bell(LiveHost host, Player player, byte[] data, int length) {
        if (MobSnapshot.current.get() != null) return "cancel";
        var world = LiveHost.captured(host).world;
        var input = new net.minecraft.network.FriendlyByteBuf(Unpooled.wrappedBuffer(data, 0, length));
        try {
            int face = input.readUnsignedByte(), x = input.readInt(), y = input.readInt(), z = input.readInt();
            if (face > 5 || !host.owns(world, x >> 4, z >> 4)) return "cancel";
            Entity actor = player;
            if (player != null) {
                if (player.getWorld() != world || !host.ownsEntity(player)
                    || !input.readUUID().equals(player.getUniqueId())) return "cancel";
            } else if (input.isReadable()) {
                var mob = MobSnapshot.read(host, input.readInt(), input, 0, null, null, world);
                if (!(mob instanceof org.bukkit.entity.Villager) || mob.isDead()) return "cancel";
                MobSnapshot.current.set(mob);
                actor = mob;
            }
            var block = world.getBlockAt(x, y, z);
            if (input.isReadable() || block.getType() != org.bukkit.Material.BELL) return "cancel";
            var direction = org.bukkit.craftbukkit.block.CraftBlock.notchToBlockFace(
                net.minecraft.core.Direction.from3DDataValue(face));
            var event = new io.papermc.paper.event.block.BellRingEvent(block, direction, actor);
            host.manager.callEvent(event);
            return event.isCancelled() ? "cancel" : "allow";
        } finally {
            MobSnapshot.current.remove();
            input.release();
        }
    }

    private static Entity actor(LiveHost host, Player player, RegistryFriendlyByteBuf input, int kind) {
        var world = LiveHost.captured(host).world;
        return switch (kind) {
            case 0 -> player;
            case 1 -> MobSnapshot.read(host, input.readInt(), input, 0, null, null, world);
            case 2 -> new GroundItemView(input, world, true).view;
            case 4 -> BoatEvents.contact(host, input);
            case 5 -> ArrowEvents.contact(host, world, input);
            case 6 -> TntEvents.portal(host, world, input.readSlice(input.readableBytes()).nioBuffer());
            case 8 -> StandEvents.target(host, world, input.readInt(), input);
            case 7 -> {
                var start = new net.minecraft.core.BlockPos(input.readInt(), input.readInt(), input.readInt());
                yield FallingEvents.read(host, world, input.readSlice(FallingEvents.ACTOR).nioBuffer(), start);
            }
            case 3 -> {
                int id = input.readInt();
                if (input.readInt() != 0) throw new IllegalArgumentException("Invalid orb header");
                yield ExperienceEvents.snapshot(id, input.readNbt(), world);
            }
            default -> throw new IllegalArgumentException("Unknown plate contact");
        };
    }

    static String geyser(LiveHost host, Player player, byte[] data, int length) {
        if (current.get() != null) return "cancel";
        var world = LiveHost.captured(host).world;
        var input = new RegistryFriendlyByteBuf(Unpooled.wrappedBuffer(data, 0, length), CraftRegistry.getMinecraftRegistry());
        try {
            int x = input.readInt(), y = input.readInt(), z = input.readInt();
            int sx = input.readInt(), sy = input.readInt(), sz = input.readInt();
            int kind = input.readUnsignedByte();
            if (x != sx || z != sz || sy <= y || !host.owns(world, x >> 4, z >> 4)
                || (kind == 0) != (player != null)) return "cancel";
            var block = world.getBlockAt(x, y, z);
            if (block.getType() != org.bukkit.Material.POTENT_SULFUR) return "cancel";
            var entity = actor(host, player, input, kind);
            if (entity == null || entity.getWorld() != world || input.isReadable()) return "cancel";
            var at = entity.getLocation();
            if (!host.owns(world, at.getBlockX() >> 4, at.getBlockZ() >> 4)) return "cancel";
            if (player == null) current.set(entity);
            host.manager.callEvent(new io.papermc.paper.event.entity.EntityPotentSulfurLaunchEvent(
                entity, block, new org.bukkit.Location(world, sx, sy, sz), new org.bukkit.util.Vector(0D, 0.2F, 0D)));
            return "allow";
        } finally {
            current.remove();
            input.release();
        }
    }

    static String dispatch(LiveHost host, Player player, byte[] data, int length) {
        if (current.get() != null) return "cancel";
        var world = LiveHost.captured(host).world;
        var input = new RegistryFriendlyByteBuf(Unpooled.wrappedBuffer(data, 0, length), CraftRegistry.getMinecraftRegistry());
        try {
            int inside = input.readUnsignedByte(), x = input.readInt(), y = input.readInt(), z = input.readInt();
            int kind = input.readUnsignedByte();
            if (inside > 1 || (player != null) != (kind == 0) || !host.owns(world, x >> 4, z >> 4)) return "cancel";
            var block = world.getBlockAt(x, y, z);
            Entity actor = actor(host, player, input, kind);
            if (input.isReadable() || actor.getWorld() != world || actor.isDead()) return "cancel";
            var pos = actor.getLocation();
            if (!host.owns(world, pos.getBlockX() >> 4, pos.getBlockZ() >> 4)) return "cancel";
            if (player != null) {
                if (!host.ownsEntity(player)) return "cancel";
            } else current.set(actor);
            if (inside == 1) {
                var event = new EntityInsideBlockEvent(actor, block);
                host.manager.callEvent(event);
                return event.isCancelled() ? "cancel" : "allow";
            }
            if (player != null) {
                var event = new PlayerInteractEvent(player, Action.PHYSICAL, null, block, BlockFace.SELF, null);
                host.manager.callEvent(event);
                return event.isCancelled() ? "cancel" : "allow";
            }
            var event = new EntityInteractEvent(actor, block);
            host.manager.callEvent(event);
            return event.isCancelled() ? "cancel" : "allow";
        } finally {
            current.remove();
            input.release();
        }
    }

    static String game(LiveHost host, Player player, byte[] data, int length) {
        if (current.get() != null) return "cancel";
        var world = LiveHost.captured(host).world;
        var input = new RegistryFriendlyByteBuf(Unpooled.wrappedBuffer(data, 0, length), CraftRegistry.getMinecraftRegistry());
        try {
            int listener = input.readUnsignedByte(), cancelled = input.readUnsignedByte();
            int x = input.readInt(), y = input.readInt(), z = input.readInt(), radius = input.readInt();
            if (listener > 1 || cancelled > 1 || !host.owns(world, x >> 4, z >> 4)
                || y < world.getMinHeight() || y >= world.getMaxHeight()) return "cancel";
            var name = input.readCharSequence(input.readUnsignedByte(), java.nio.charset.StandardCharsets.US_ASCII);
            var key = org.bukkit.NamespacedKey.fromString(name.toString());
            var event = key == null ? null : org.bukkit.Registry.GAME_EVENT.get(key);
            int kind = input.readUnsignedByte();
            if (event == null || (kind == 0) != (player != null)) return "cancel";
            var source = kind == 255 ? null : actor(host, player, input, kind);
            if (input.isReadable() || player != null && !host.ownsEntity(player)) return "cancel";
            if (source != null) {
                var pos = source.getLocation();
                if (source.getWorld() != world || !host.owns(world, pos.getBlockX() >> 4, pos.getBlockZ() >> 4)) return "cancel";
                if (player == null) current.set(source);
            }
            if (listener == 1) {
                var receive = new org.bukkit.event.block.BlockReceiveGameEvent(event, world.getBlockAt(x, y, z), source);
                receive.setCancelled(cancelled != 0);
                host.manager.callEvent(receive);
                return receive.isCancelled() ? "cancel" : "radius " + radius;
            }
            var generic = new org.bukkit.event.world.GenericGameEvent(event, new org.bukkit.Location(world, x, y, z),
                source, radius, !org.bukkit.Bukkit.isPrimaryThread());
            generic.setCancelled(cancelled != 0);
            host.manager.callEvent(generic);
            return generic.isCancelled() ? "cancel" : "radius " + generic.getRadius();
        } finally {
            current.remove();
            input.release();
        }
    }

    static String bloom(LiveHost host, byte[] data, int length) {
        var world = LiveHost.captured(host).world;
        var input = java.nio.ByteBuffer.wrap(data, 0, length);
        int x = input.getInt(), y = input.getInt(), z = input.getInt(), charge = input.getInt();
        if (charge < 0 || charge > 1000 || !host.owns(world, x >> 4, z >> 4)
            || y < world.getMinHeight() || y >= world.getMaxHeight()) return "cancel";
        var event = new org.bukkit.event.block.SculkBloomEvent(world.getBlockAt(x, y, z), charge);
        host.manager.callEvent(event);
        return event.isCancelled() ? "cancel" : "charge " + event.getCharge();
    }
}
