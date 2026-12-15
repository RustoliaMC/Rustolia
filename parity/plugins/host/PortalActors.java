import io.netty.buffer.Unpooled;
import java.util.UUID;
import net.minecraft.core.BlockPos;
import net.minecraft.network.RegistryFriendlyByteBuf;
import org.bukkit.Location;
import org.bukkit.World;
import org.bukkit.craftbukkit.CraftRegistry;
import org.bukkit.entity.DragonFireball;
import org.bukkit.entity.Entity;
import org.bukkit.entity.EntityType;
import org.bukkit.entity.Player;
import org.bukkit.entity.ShulkerBullet;
import org.bukkit.util.Vector;

/** Nonliving actors which can change owners during a portal transfer.
 * Shooter links are UUIDs and never cause a foreign region lookup. */
final class PortalActors {
    private static Player localPlayer(LiveHost host, World world, UUID uuid) {
        if (uuid == null) return null;
        return host.onlinePlayers().stream().filter(p -> uuid.equals(p.getUniqueId())
            && host.ownsEntity(p) && p.getWorld() == world).findFirst().orElse(null);
    }

    private static Entity projectile(LiveHost host, World world, RegistryFriendlyByteBuf input, int kind) {
        int id = input.readInt();
        var uuid = input.readUUID();
        var at = new Location(world, input.readDouble(), input.readDouble(), input.readDouble());
        var velocity = new Vector(input.readDouble(), input.readDouble(), input.readDouble());
        at.setYaw(input.readFloat());
        at.setPitch(input.readFloat());
        at.checkFinite();
        velocity.checkFinite();
        var owner = input.readUUID();
        int age = input.readInt(), left = input.readUnsignedByte();
        var target = kind == 0 && input.readableBytes() == 16 ? input.readUUID() : null;
        if (id <= 0 || age < 0 || left > 1 || !host.owns(world, at.getBlockX() >> 4, at.getBlockZ() >> 4))
            throw new IllegalArgumentException("Invalid portal projectile");
        java.lang.reflect.InvocationHandler methods = (proxy, method, args) -> switch (method.getName()) {
            case "getEntityId" -> id;
            case "getUniqueId" -> uuid;
            case "getType" -> kind == 0 ? EntityType.SHULKER_BULLET : EntityType.DRAGON_FIREBALL;
            case "getWorld" -> world;
            case "getShooter" -> localPlayer(host, world, owner);
            case "getOwnerUniqueId" -> owner;
            case "getTarget" -> localPlayer(host, world, target);
            case "getTicksLived" -> age;
            case "hasLeftShooter" -> left == 1;
            case "getVelocity" -> velocity.clone();
            case "isDead" -> false;
            case "isValid", "isInWorld" -> PlateEvents.current.get() == proxy;
            case "getX" -> at.getX();
            case "getY" -> at.getY();
            case "getZ" -> at.getZ();
            case "getYaw" -> at.getYaw();
            case "getPitch" -> at.getPitch();
            case "getLocation" -> {
                if (args == null) yield at.clone();
                var dest = (Location) args[0];
                if (dest == null) yield null;
                dest.setWorld(world);
                dest.setYaw(at.getYaw());
                dest.setPitch(at.getPitch());
                yield dest.set(at.getX(), at.getY(), at.getZ());
            }
            default -> throw new UnsupportedOperationException(method.toString());
        };
        var actor = kind == 0 ? RustWorld.adapter(ShulkerBullet.class, methods)
            : RustWorld.adapter(DragonFireball.class, methods);
        PlateEvents.current.set(actor);
        return actor;
    }

    static String dispatch(LiveHost host, byte[] data, int length) {
        var world = LiveHost.captured(host).world;
        if (BoatEvents.current.get() != null || FallingEvents.current.get() != null || TntEvents.current.get() != null
            || PlateEvents.current.get() != null || StandEvents.current.get() != null) return "cancel";
        var input = new RegistryFriendlyByteBuf(Unpooled.wrappedBuffer(data, 0, length),
            CraftRegistry.getMinecraftRegistry());
        try {
            int action = input.readUnsignedByte(), end = input.readUnsignedByte();
            int from = input.readUnsignedByte(), to = input.readUnsignedByte();
            int x = input.readInt(), y = input.readInt(), z = input.readInt();
            var gateway = PortalEvents.gateway(input, action, end);
            int kind = input.readUnsignedByte();
            Entity actor;
            switch (kind) {
                case 0, 1 -> actor = projectile(host, world, input, kind);
                case 2 -> {
                    var vehicle = BoatEvents.contact(host, input);
                    BoatEvents.current.set(vehicle);
                    actor = vehicle;
                }
                case 3 -> {
                    var start = new BlockPos(input.readInt(), input.readInt(), input.readInt());
                    var block = FallingEvents.read(host, world, input.readSlice(FallingEvents.ACTOR).nioBuffer(), start);
                    FallingEvents.current.set(block);
                    actor = block;
                }
                case 4 -> {
                    var stand = StandEvents.target(host, world, input.readInt(), input);
                    StandEvents.current.set(stand);
                    actor = stand;
                }
                case 5 -> {
                    var tnt = TntEvents.portal(host, world, input.readSlice(input.readableBytes()).nioBuffer());
                    TntEvents.current.set(tnt);
                    actor = tnt;
                }
                default -> { return "cancel"; }
            }
            if (input.isReadable() || !host.ownsEntity(actor) || actor.isDead()) return "cancel";
            return PortalEvents.route(host, actor, action, end, from, to, x, y, z, gateway);
        } finally {
            TntEvents.current.remove();
            StandEvents.current.remove();
            FallingEvents.current.remove();
            BoatEvents.current.remove();
            PlateEvents.current.remove();
            input.release();
        }
    }
}
