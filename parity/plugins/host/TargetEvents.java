import io.netty.buffer.Unpooled;
import net.minecraft.network.FriendlyByteBuf;
import net.minecraft.network.RegistryFriendlyByteBuf;
import org.bukkit.craftbukkit.CraftRegistry;
import org.bukkit.entity.Item;
import org.bukkit.event.entity.EntityTargetEvent;
import org.bukkit.World;
import org.bukkit.entity.LivingEntity;
import org.bukkit.entity.Mob;
import org.bukkit.entity.Player;
import org.bukkit.event.entity.EntityTargetEvent.TargetReason;
import org.bukkit.event.entity.EntityTargetLivingEntityEvent;

/** Mob.setTarget publishes the selected target only after listener approval. */
final class TargetEvents {
    private static final ThreadLocal<Mob> oldMob = new ThreadLocal<>();

    static boolean previous(Object actor) {
        return actor != null && oldMob.get() == actor;
    }

    private static Player player(LiveHost host, World world, int id) {
        return host.onlinePlayers().stream()
            .filter(p -> p.getEntityId() == id && host.ownsEntity(p) && p.getWorld() == world)
            .findFirst().orElse(null);
    }

    private static Mob actor(LiveHost host, World world, FriendlyByteBuf input, LivingEntity previous) {
        int traits = input.readUnsignedByte();
        if (traits > 7 || traits != 0 && (traits & 1) == 0) throw new IllegalArgumentException("Invalid mob flags");
        var home = (traits & 4) != 0 ? new org.bukkit.Location(world, input.readInt(), input.readInt(), input.readInt()) : null;
        var actor = MobSnapshot.animal(host, input, method -> switch (method) {
            case "getTarget" -> previous;
            case "getHome" -> home == null ? null : home.clone();
            case "isActive" -> (traits & 2) != 0;
            default -> throw new UnsupportedOperationException(method);
        });
        if ((traits != 0) != (actor instanceof org.bukkit.entity.Creaking)) throw new IllegalArgumentException("Invalid actor");
        return actor;
    }

    private static LivingEntity read(LiveHost host, World world, FriendlyByteBuf input, int tag) {
        return switch (tag) {
            case 0 -> null;
            case 1 -> player(host, world, input.readInt());
            case 2 -> actor(host, world, input, null);
            default -> throw new IllegalArgumentException("Invalid target tag");
        };
    }

    static String dispatch(LiveHost host, byte[] data, int length) {
        if (MobSnapshot.current.get() != null || MobSnapshot.target.get() != null || oldMob.get() != null)
            return "cancel";
        var input = new FriendlyByteBuf(Unpooled.wrappedBuffer(data, 0, length));
        try {
            var world = LiveHost.captured(host).world;
            var reason = switch (input.readUnsignedByte()) {
                case 0 -> TargetReason.CLOSEST_PLAYER;
                case 1 -> TargetReason.CLOSEST_ENTITY;
                case 2 -> TargetReason.TARGET_ATTACKED_ENTITY;
                case 3 -> TargetReason.TARGET_DIED;
                case 4 -> TargetReason.TARGET_INVALID;
                case 5 -> TargetReason.FORGOT_TARGET;
                case 6 -> TargetReason.TARGET_ATTACKED_NEARBY_ENTITY;
                case 7 -> TargetReason.DEFEND_VILLAGE;
                case 8 -> TargetReason.TARGET_ATTACKED_OWNER;
                case 9 -> TargetReason.OWNER_ATTACKED_TARGET;
                case 10 -> TargetReason.TEMPT;
                case 11 -> TargetReason.REINFORCEMENT_TARGET;
                default -> throw new IllegalArgumentException("Invalid target reason");
            };
            var previous = read(host, world, input, input.readUnsignedByte());
            int tag = input.readUnsignedByte();
            if (tag == 3) {
                return previous == null && reason == TargetReason.CLOSEST_ENTITY
                    ? item(host, world, input) : "cancel";
            }
            var proposed = read(host, world, input, tag);
            if (tag != 0 && proposed == null) return "cancel";
            var source = actor(host, world, input, previous);
            if (input.isReadable()) return "cancel";
            if (previous instanceof Mob mob) oldMob.set(mob);
            if (proposed instanceof Mob mob) MobSnapshot.target.set(mob);
            MobSnapshot.current.set(source);
            var event = new EntityTargetLivingEntityEvent(source, proposed, reason);
            host.manager.callEvent(event);
            if (event.isCancelled()) return "cancel";
            var chosen = event.getTarget();
            if (chosen == null) return "clear";
            if (chosen.getWorld() != world || chosen.getEntityId() == source.getEntityId()) return "cancel";
            if (chosen instanceof Player p) {
                if (player(host, world, p.getEntityId()) != p) return "cancel";
            } else if (chosen != proposed && chosen != previous && !LiveHost.captured(host).ownsLiving(chosen)) {
                return "cancel";
            }
            return "target " + chosen.getEntityId();
        } catch (IllegalArgumentException | IndexOutOfBoundsException | IllegalStateException
                 | io.netty.handler.codec.DecoderException invalid) {
            return "cancel";
        } finally {
            MobSnapshot.current.remove();
            MobSnapshot.target.remove();
            oldMob.remove();
            input.release();
        }
    }

    private static String item(LiveHost host, World world, FriendlyByteBuf input) {
        var bytes = new RegistryFriendlyByteBuf(input, CraftRegistry.getMinecraftRegistry());
        var proposed = new GroundItemView(bytes, world, true).view;
        var at = proposed.getLocation();
        at.checkFinite();
        if (!host.owns(world, at.getBlockX() >> 4, at.getBlockZ() >> 4)) return "cancel";
        var source = actor(host, world, bytes, null);
        if (!(source instanceof org.bukkit.entity.Allay) || bytes.isReadable()) return "cancel";
        MobSnapshot.current.set(source);
        var event = new EntityTargetEvent(source, proposed, TargetReason.CLOSEST_ENTITY);
        host.manager.callEvent(event);
        if (event.isCancelled()) return "cancel";
        if (!(event.getTarget() instanceof Item chosen)) return "clear";
        if (chosen == proposed) return "target " + proposed.getEntityId();
        if (chosen.getWorld() != world || !chosen.isValid()
            || !(LiveHost.captured(host).liveEntity(chosen.getEntityId()) instanceof Item current)
            || !current.getUniqueId().equals(chosen.getUniqueId())) return "clear";
        return "target " + current.getEntityId();
    }

}
