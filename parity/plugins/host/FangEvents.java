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
        var fang = mock(CraftEvokerFangs.class, withSettings().stubOnly());
        when(handle.getBukkitEntity()).thenReturn(fang);
        when(handle.getId()).thenReturn(id);
        when(handle.getUUID()).thenReturn(uuid);
        when(handle.getOwner()).thenAnswer(call -> owner == null ? null : owner.getHandle());
        when(handle.position()).thenReturn(new net.minecraft.world.phys.Vec3(at.getX(), at.getY(), at.getZ()));
        var removed = new java.util.concurrent.atomic.AtomicBoolean();
        doAnswer(call -> { removed.set(true); return null; }).when(fang).remove();
        when(fang.isDead()).thenAnswer(call -> removed.get());
        when(fang.getHandle()).thenReturn(handle);
        when(fang.getOwner()).thenReturn(owner);
        when(fang.getAttackDelay()).thenReturn(delay);
        when(fang.getEntitySpawnReason()).thenReturn(org.bukkit.event.entity.CreatureSpawnEvent.SpawnReason.DEFAULT);
        when(fang.getEntityId()).thenReturn(id);
        when(fang.getUniqueId()).thenReturn(uuid);
        when(fang.getType()).thenReturn(EntityType.EVOKER_FANGS);
        when(fang.getWorld()).thenReturn(world);
        when(fang.getLocation()).thenAnswer(call -> at.clone());
        when(fang.getVelocity()).thenAnswer(call -> motion.clone());
        when(fang.getX()).thenReturn(at.getX());
        when(fang.getY()).thenReturn(at.getY());
        when(fang.getZ()).thenReturn(at.getZ());
        when(fang.getYaw()).thenReturn(at.getYaw());
        when(fang.getPitch()).thenReturn(at.getPitch());
        when(fang.isValid()).thenAnswer(call -> placed && !removed.get() && current.get() == fang);
        when(fang.isInWorld()).thenAnswer(call -> placed && !removed.get() && current.get() == fang);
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
        var actor = mock(org.bukkit.craftbukkit.entity.CraftLlamaSpit.class, withSettings().stubOnly());
        when(handle.getBukkitEntity()).thenReturn(actor);
        when(handle.getId()).thenReturn(id);
        when(handle.getUUID()).thenReturn(uuid);
        when(handle.getOwner()).thenAnswer(call -> owner == null ? null : owner.getHandle());
        when(handle.position()).thenReturn(new net.minecraft.world.phys.Vec3(at.getX(), at.getY(), at.getZ()));
        when(actor.getHandle()).thenReturn(handle);
        when(actor.getShooter()).thenReturn(owner);
        when(actor.getEntityId()).thenReturn(id);
        when(actor.getUniqueId()).thenReturn(uuid);
        when(actor.getType()).thenReturn(EntityType.LLAMA_SPIT);
        when(actor.getWorld()).thenReturn(world);
        when(actor.getLocation()).thenAnswer(call -> at.clone());
        when(actor.getVelocity()).thenAnswer(call -> motion.clone());
        when(actor.getX()).thenReturn(at.getX());
        when(actor.getY()).thenReturn(at.getY());
        when(actor.getZ()).thenReturn(at.getZ());
        when(actor.getYaw()).thenReturn(at.getYaw());
        when(actor.getPitch()).thenReturn(at.getPitch());
        when(actor.isValid()).thenAnswer(call -> spit.get() == actor);
        when(actor.isInWorld()).thenAnswer(call -> spit.get() == actor);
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
