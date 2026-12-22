import com.destroystokyo.paper.event.player.PlayerElytraBoostEvent;
import io.netty.buffer.Unpooled;
import java.util.UUID;
import java.util.concurrent.atomic.AtomicBoolean;
import net.minecraft.network.RegistryFriendlyByteBuf;
import net.minecraft.world.damagesource.DamageSource;
import net.minecraft.world.entity.projectile.FireworkRocketEntity;
import net.minecraft.world.item.ItemStack;
import net.minecraft.world.item.Items;
import org.bukkit.Location;
import org.bukkit.craftbukkit.CraftRegistry;
import org.bukkit.craftbukkit.entity.CraftFirework;
import org.bukkit.craftbukkit.entity.CraftPlayer;
import org.bukkit.craftbukkit.entity.CraftLivingEntity;
import org.bukkit.craftbukkit.inventory.CraftItemStack;
import org.bukkit.entity.EntityType;
import org.bukkit.entity.Firework;
import org.bukkit.entity.Player;
import org.bukkit.event.entity.FireworkExplodeEvent;
import org.bukkit.event.entity.ProjectileLaunchEvent;
import org.bukkit.inventory.EquipmentSlot;
import org.bukkit.inventory.ItemType;
import org.bukkit.inventory.meta.FireworkMeta;
import org.bukkit.util.Vector;
import static org.mockito.Mockito.*;

/** A delayed rocket retains a copy of the original stack, including its count. */
final class RocketEvents {
    static final ThreadLocal<Firework> current = new ThreadLocal<>();

    private record Snapshot(CraftFirework actor, ItemStack stack) {}

    static boolean owns(Object entity) {
        var rocket = current.get();
        return rocket != null && rocket.getShooter() == entity;
    }

    private static CraftLivingEntity villager(LiveHost host, org.bukkit.World world, RegistryFriendlyByteBuf input) {
        var actor = BeeEvents.actor(host, world, input, "fireworks");
        if (!(actor instanceof org.bukkit.entity.Villager)) throw new IllegalArgumentException("Invalid rocket owner");
        return actor;
    }

    @SuppressWarnings("removal") // Preserve the legacy Firework life getters on event snapshots.
    private static Snapshot read(LiveHost host, org.bukkit.World world, CraftLivingEntity owner, UUID shooter,
                                 RegistryFriendlyByteBuf input, boolean placed, boolean attached) {
        int id = input.readInt();
        var uuid = input.readUUID();
        var at = new Location(world, input.readDouble(), input.readDouble(), input.readDouble());
        var velocity = new Vector(input.readDouble(), input.readDouble(), input.readDouble());
        at.setYaw(input.readFloat());
        at.setPitch(input.readFloat());
        at.checkFinite();
        velocity.checkFinite();
        int lifetime = input.readInt(), age = input.readInt();
        var item = ItemStack.STREAM_CODEC.decode(input);
        if (id <= 0 || lifetime < 1 || age < 0 || !placed && age != 0
            || owner != null && (id == owner.getEntityId() || owner instanceof Player && !host.ownsEntity(owner)
                || owner.getWorld() != world || !owner.getUniqueId().equals(shooter))
            || !item.is(Items.FIREWORK_ROCKET) || current.get() != null
            || !host.owns(world, at.getBlockX() >> 4, at.getBlockZ() >> 4))
            throw new IllegalArgumentException("Invalid attached rocket");

        var handle = mock(FireworkRocketEntity.class, withSettings().stubOnly());
        var actor = mock(CraftFirework.class, EntityAdapterDefaults.mockSettings());
        doReturn(actor).when(handle).getBukkitEntity();
        doReturn(uuid).when(handle).getUUID();
        doReturn(id).when(handle).getId();
        doAnswer(call -> owner == null ? null : owner.getHandle()).when(handle).getOwner();
        doReturn(new net.minecraft.world.phys.Vec3(at.getX(), at.getY(), at.getZ())).when(handle).position();
        doReturn(handle).when(actor).getHandle();
        doReturn(id).when(actor).getEntityId();
        doReturn(uuid).when(actor).getUniqueId();
        doReturn(EntityType.FIREWORK_ROCKET).when(actor).getType();
        doReturn(world).when(actor).getWorld();
        doAnswer(call -> at.clone()).when(actor).getLocation();
        doAnswer(call -> {
            Location target = call.getArgument(0);
            if (target == null) return null;
            target.setWorld(world);
            target.setYaw(at.getYaw());
            target.setPitch(at.getPitch());
            return target.set(at.getX(), at.getY(), at.getZ());
        }).when(actor).getLocation(nullable(Location.class));
        doReturn(at.getX()).when(actor).getX();
        doReturn(at.getY()).when(actor).getY();
        doReturn(at.getZ()).when(actor).getZ();
        doReturn(at.getYaw()).when(actor).getYaw();
        doReturn(at.getPitch()).when(actor).getPitch();
        doAnswer(call -> velocity.clone()).when(actor).getVelocity();
        if (!placed) {
            doAnswer(call -> {
                Vector value = call.getArgument(0);
                value.checkFinite();
                velocity.copy(value);
                return null;
            }).when(actor).setVelocity(any(Vector.class));
        }
        doReturn(LaunchEvents.ownerId(shooter)).when(actor).getOwnerUniqueId();
        doReturn(LaunchEvents.ownerId(shooter)).when(actor).getSpawningEntity();
        doReturn(owner).when(actor).getShooter();
        doReturn(attached ? owner : null).when(actor).getAttachedTo();
        doReturn(attached ? owner : null).when(actor).getBoostedEntity();
        doReturn(age).when(actor).getTicksFlown();
        doReturn(age).when(actor).getTicksLived();
        doReturn(age).when(actor).getLife();
        doReturn(lifetime).when(actor).getTicksToDetonate();
        doReturn(lifetime).when(actor).getMaxLife();
        doReturn(age > lifetime).when(actor).isDetonated();
        doAnswer(call -> CraftItemStack.asBukkitCopy(item)).when(actor).getItem();
        doAnswer(call -> (FireworkMeta) CraftItemStack.getItemMeta(item, ItemType.FIREWORK_ROCKET)).when(actor).getFireworkMeta();
        var removed = new AtomicBoolean();
        doAnswer(call -> placed && current.get() == actor && !removed.get()).when(actor).isInWorld();
        doAnswer(call -> actor.isInWorld()).when(actor).isValid();
        doAnswer(call -> removed.get()).when(actor).isDead();
        doAnswer(call -> { removed.set(true); return null; }).when(actor).remove();
        return new Snapshot(actor, item);
    }

    static DamageSource source(LiveHost host, Player victim, int id, RegistryFriendlyByteBuf input) {
        var shooter = input.readUUID();
        int playerId = id == -1 ? victim.getEntityId() : id;
        CraftLivingEntity owner = host.onlinePlayers().stream().filter(p -> p.getEntityId() == playerId
            && p.getUniqueId().equals(shooter) && host.ownsEntity(p) && p.getWorld() == victim.getWorld())
            .filter(CraftPlayer.class::isInstance).map(CraftPlayer.class::cast).findFirst().orElse(null);
        int attached = input.readUnsignedByte();
        if (attached > 2 || !host.ownsEntity(victim)) return null;
        if (attached == 2) {
            if (id != -1) return null;
            owner = villager(host, victim.getWorld(), input);
        }
        var rocket = read(host, victim.getWorld(), owner, shooter, input, true, attached == 1).actor;
        return new DamageSource(LifeEvents.source("fireworks").typeHolder(), rocket.getHandle(),
            owner == null ? null : owner.getHandle());
    }

    static String dispatch(LiveHost host, Player player, int action, byte[] data, int length) {
        boolean freeImpact = action == 107 || action == 170 || action == 192 || action == 199 || action == 205 || action == 226 || action == 175 || action == 176;
        if (current.get() != null || (player == null ? !freeImpact : !(player instanceof CraftPlayer))) return "cancel";
        var world = freeImpact ? LiveHost.captured(host).world : player.getWorld();
        var input = new RegistryFriendlyByteBuf(Unpooled.wrappedBuffer(data, 0, length),
            CraftRegistry.getMinecraftRegistry());
        try {
            boolean impact = action == 103 || freeImpact;
            int contact = action == 175 ? input.readUnsignedByte() : 0;
            if (action == 175 && contact != 63 && contact != 69) return "cancel";
            int hand = impact ? 0 : input.readUnsignedByte();
            var crossbow = action == 272 ? ItemStack.STREAM_CODEC.decode(input) : null;
            if (action == 272 && !crossbow.is(Items.CROSSBOW)) return "cancel";
            var shooter = freeImpact ? input.readUUID() : player.getUniqueId();
            int mode = freeImpact ? input.readUnsignedByte() : 0;
            if (mode != 0 && (mode != 2 || player != null) || action == 176 && mode != 2) return "cancel";
            CraftLivingEntity owner = mode == 2 ? villager(host, world, input) : (CraftPlayer) player;
            var shot = read(host, world, owner, shooter, input, impact && action != 176, action == 102 || action == 103);
            if (hand > 1 || action != 170 && action != 192 && action != 199 && action != 205 && action != 226 && action != 175 && input.isReadable()) return "cancel";
            var rocket = shot.actor;
            current.set(rocket);
            if (action == 170) return EnvironmentEvents.change(host, rocket, input.nioBuffer());
            if (action == 192) return PortalEvents.projectile(host, rocket, input.nioBuffer());
            if (action == 199) return DecorationEvents.projectile(host, rocket, input);
            if (action == 205) return TntEvents.projectile(host, rocket, input.nioBuffer());
            if (action == 226) return FireEvents.projectile(host, rocket, input.nioBuffer());
            if (action == 175) return SplashEvents.dispatch(host, rocket, input, contact, 0);
            if (action == 176) {
                var launch = new ProjectileLaunchEvent(rocket);
                host.manager.callEvent(launch);
                return launch.isCancelled() || rocket.isDead() ? "cancel" : new LaunchEvents.Edits(rocket.getVelocity()).reply("velocity");
            }
            if (impact) {
                var event = new FireworkExplodeEvent(rocket);
                host.manager.callEvent(event);
                return event.isCancelled() ? "cancel" : "allow";
            }
            if (action == 272) {
                var event = new org.bukkit.event.entity.EntityShootBowEvent(player,
                    CraftItemStack.asBukkitCopy(crossbow), CraftItemStack.asBukkitCopy(shot.stack), rocket,
                    hand == 0 ? EquipmentSlot.HAND : EquipmentSlot.OFF_HAND, 1.0F, true);
                host.manager.callEvent(event);
                if (event.isCancelled() || event.getProjectile() != rocket || rocket.isDead()) return "cancel";
                var launch = new ProjectileLaunchEvent(rocket);
                host.manager.callEvent(launch);
                if (launch.isCancelled() || rocket.isDead()) return "cancel";
                return new LaunchEvents.Edits(rocket.getVelocity()).reply("keep");
            }
            if (action == 106) {
                var use = new com.destroystokyo.paper.event.player.PlayerLaunchProjectileEvent(
                    player, CraftItemStack.asBukkitCopy(shot.stack), rocket);
                host.manager.callEvent(use);
                if (use.isCancelled() || rocket.isDead()) return "cancel";
                var launch = new ProjectileLaunchEvent(rocket);
                host.manager.callEvent(launch);
                if (launch.isCancelled() || rocket.isDead() || ItemChanges.encode(shot.stack, use.getItemStack()) != 0)
                    return "cancel";
                var motion = rocket.getVelocity();
                return (use.shouldConsume() ? "consume " : "keep ")
                    + motion.getX() + " " + motion.getY() + " " + motion.getZ();
            }
            var boost = new PlayerElytraBoostEvent(player, CraftItemStack.asBukkitCopy(shot.stack), rocket,
                hand == 0 ? EquipmentSlot.HAND : EquipmentSlot.OFF_HAND);
            host.manager.callEvent(boost);
            if (boost.isCancelled() || rocket.isDead() || ItemChanges.encode(shot.stack, boost.getItemStack()) != 0)
                return "cancel";
            var launch = new ProjectileLaunchEvent(rocket);
            host.manager.callEvent(launch);
            if (launch.isCancelled() || rocket.isDead()) return "cancel";
            return new LaunchEvents.Edits(rocket.getVelocity()).reply(boost.shouldConsume() ? "consume" : "keep");
        } finally {
            current.remove();
            input.release();
        }
    }
}
