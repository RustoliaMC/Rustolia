import net.minecraft.network.RegistryFriendlyByteBuf;
import net.minecraft.world.damagesource.DamageSource;
import net.minecraft.world.entity.projectile.EvokerFangs;
import org.bukkit.Location;
import org.bukkit.World;
import org.bukkit.craftbukkit.entity.CraftEvoker;
import org.bukkit.craftbukkit.entity.CraftEvokerFangs;
import org.bukkit.entity.EntityType;
import org.bukkit.entity.Player;
import org.bukkit.util.Vector;
import static org.mockito.Mockito.*;

/** The fang is the direct event damager. Its caster may already be gone. */
final class FangEvents {
    static final ThreadLocal<CraftEvokerFangs> current = new ThreadLocal<>();

    private static CraftEvokerFangs read(LiveHost host, World world, RegistryFriendlyByteBuf input,
                                          boolean owned, int delay, boolean placed) {
        int id = input.readInt();
        var uuid = input.readUUID();
        var at = new Location(world, input.readDouble(), input.readDouble(), input.readDouble());
        var motion = new Vector(input.readDouble(), input.readDouble(), input.readDouble());
        at.setYaw(input.readFloat());
        at.setPitch(input.readFloat());
        at.checkFinite();
        motion.checkFinite();
        if (id <= 0 || current.get() != null || MobSnapshot.current.get() != null
            || !host.owns(world, at.getBlockX() >> 4, at.getBlockZ() >> 4)) return null;
        var owner = owned ? (CraftEvoker) BeeEvents.actor(host, world, input, "fangs") : null;
        if (owned && (owner == null || id == owner.getEntityId())) return null;

        var handle = mock(EvokerFangs.class, withSettings().stubOnly());
        var fang = mock(CraftEvokerFangs.class, EntityAdapterDefaults.mockSettings());
        doReturn(fang).when(handle).getBukkitEntity();
        doReturn(id).when(handle).getId();
        doReturn(uuid).when(handle).getUUID();
        doAnswer(call -> owner == null ? null : owner.getHandle()).when(handle).getOwner();
        doReturn(new net.minecraft.world.phys.Vec3(at.getX(), at.getY(), at.getZ())).when(handle).position();
        var removed = new java.util.concurrent.atomic.AtomicBoolean();
        doAnswer(call -> { removed.set(true); return null; }).when(fang).remove();
        doAnswer(call -> removed.get()).when(fang).isDead();
        doReturn(handle).when(fang).getHandle();
        doReturn(owner).when(fang).getOwner();
        doReturn(delay).when(fang).getAttackDelay();
        doReturn(org.bukkit.event.entity.CreatureSpawnEvent.SpawnReason.DEFAULT).when(fang).getEntitySpawnReason();
        doReturn(id).when(fang).getEntityId();
        doReturn(uuid).when(fang).getUniqueId();
        doReturn(EntityType.EVOKER_FANGS).when(fang).getType();
        doReturn(world).when(fang).getWorld();
        doAnswer(call -> at.clone()).when(fang).getLocation();
        doAnswer(call -> motion.clone()).when(fang).getVelocity();
        doReturn(at.getX()).when(fang).getX();
        doReturn(at.getY()).when(fang).getY();
        doReturn(at.getZ()).when(fang).getZ();
        doReturn(at.getYaw()).when(fang).getYaw();
        doReturn(at.getPitch()).when(fang).getPitch();
        doAnswer(call -> placed && !removed.get() && current.get() == fang).when(fang).isValid();
        doAnswer(call -> placed && !removed.get() && current.get() == fang).when(fang).isInWorld();
        return fang;
    }

    static String spawn(LiveHost host, byte[] data, int length) {
        if (current.get() != null || MobSnapshot.current.get() != null) return "cancel";
        var input = new RegistryFriendlyByteBuf(io.netty.buffer.Unpooled.wrappedBuffer(data, 0, length),
            org.bukkit.craftbukkit.CraftRegistry.getMinecraftRegistry());
        try {
            int delay = input.readInt();
            var fang = read(host, LiveHost.captured(host).world, input, true, delay, false);
            if (delay < 0 || fang == null || input.isReadable()) return "cancel";
            current.set(fang);
            MobSnapshot.current.set((CraftEvoker) fang.getOwner());
            var event = new org.bukkit.event.entity.EntitySpawnEvent(fang);
            host.manager.callEvent(event);
            return event.isCancelled() || fang.isDead() ? "cancel" : "allow";
        } finally {
            exit();
            input.release();
        }
    }

    static final ThreadLocal<org.bukkit.craftbukkit.entity.CraftLlamaSpit> spit = new ThreadLocal<>();

    private static DamageSource spitSource(LiveHost host, World world, RegistryFriendlyByteBuf input, boolean owned) {
        int id = input.readInt();
        var uuid = input.readUUID();
        var at = new Location(world, input.readDouble(), input.readDouble(), input.readDouble());
        var motion = new Vector(input.readDouble(), input.readDouble(), input.readDouble());
        at.setYaw(input.readFloat());
        at.setPitch(input.readFloat());
        at.checkFinite();
        motion.checkFinite();
        if (id <= 0 || spit.get() != null || MobSnapshot.current.get() != null
            || !host.owns(world, at.getBlockX() >> 4, at.getBlockZ() >> 4)) return null;
        var owner = owned ? (org.bukkit.craftbukkit.entity.CraftLlama) BeeEvents.actor(host, world, input, "spit") : null;
        if (owned && (owner == null || id == owner.getEntityId())) return null;
        var handle = mock(net.minecraft.world.entity.projectile.LlamaSpit.class, withSettings().stubOnly());
        var actor = mock(org.bukkit.craftbukkit.entity.CraftLlamaSpit.class, EntityAdapterDefaults.mockSettings());
        doReturn(actor).when(handle).getBukkitEntity();
        doReturn(id).when(handle).getId();
        doReturn(uuid).when(handle).getUUID();
        doAnswer(call -> owner == null ? null : owner.getHandle()).when(handle).getOwner();
        doReturn(new net.minecraft.world.phys.Vec3(at.getX(), at.getY(), at.getZ())).when(handle).position();
        doReturn(handle).when(actor).getHandle();
        doReturn(owner).when(actor).getShooter();
        doReturn(id).when(actor).getEntityId();
        doReturn(uuid).when(actor).getUniqueId();
        doReturn(EntityType.LLAMA_SPIT).when(actor).getType();
        doReturn(world).when(actor).getWorld();
        doAnswer(call -> at.clone()).when(actor).getLocation();
        doAnswer(call -> motion.clone()).when(actor).getVelocity();
        doReturn(at.getX()).when(actor).getX();
        doReturn(at.getY()).when(actor).getY();
        doReturn(at.getZ()).when(actor).getZ();
        doReturn(at.getYaw()).when(actor).getYaw();
        doReturn(at.getPitch()).when(actor).getPitch();
        doAnswer(call -> spit.get() == actor).when(actor).isValid();
        doAnswer(call -> spit.get() == actor).when(actor).isInWorld();
        return new DamageSource(LifeEvents.source("spit").typeHolder(), handle, owner == null ? null : owner.getHandle());
    }

    static DamageSource source(LiveHost host, Player victim, RegistryFriendlyByteBuf input) {
        int owned = input.readUnsignedByte();
        if (owned > 3 || !host.ownsEntity(victim)) return null;
        if (owned >= 2) return spitSource(host, victim.getWorld(), input, owned == 3);
        var fang = read(host, victim.getWorld(), input, owned == 1, -8, true);
        if (fang == null) return null;
        if (fang.getOwner() instanceof CraftEvoker caster) {
            return new DamageSource(LifeEvents.source("indirect_magic").typeHolder(),
                fang.getHandle(), caster.getHandle());
        }
        return new DamageSource(LifeEvents.source("magic").typeHolder()).eventEntityDamager(fang.getHandle());
    }

    static boolean matches(DamageSource source, String cause) {
        if (source.getDirectEntity() instanceof net.minecraft.world.entity.projectile.LlamaSpit) return cause.equals("spit");
        return cause.equals(source.getEntity() == null ? "magic" : "indirect_magic");
    }

    static void enter(DamageSource source) {
        var direct = source.getDirectEntity() == null ? source.eventEntityDamager() : source.getDirectEntity();
        if (direct.getBukkitEntity() instanceof org.bukkit.craftbukkit.entity.CraftLlamaSpit actor) {
            spit.set(actor);
            if (actor.getShooter() instanceof org.bukkit.entity.Llama owner) MobSnapshot.current.set(owner);
            return;
        }
        var fang = (CraftEvokerFangs) direct.getBukkitEntity();
        current.set(fang);
        if (fang.getOwner() instanceof CraftEvoker caster) MobSnapshot.current.set(caster);
    }

    static void exit() {
        current.remove();
        spit.remove();
        MobSnapshot.current.remove();
    }
}
