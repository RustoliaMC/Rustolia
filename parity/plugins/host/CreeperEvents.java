import java.nio.ByteBuffer;
import java.util.UUID;
import org.bukkit.Location;
import org.bukkit.World;
import org.bukkit.craftbukkit.entity.CraftCreeper;
import org.bukkit.entity.EntityType;
import org.bukkit.event.entity.ExplosionPrimeEvent;
import org.bukkit.util.Vector;
import static org.mockito.Mockito.*;

final class CreeperEvents {
    static final int ACTOR = 81;

    static boolean validLength(int action, int length) {
        if (action == 120) return length == ACTOR + Float.BYTES;
        if (action == 122) return length == ACTOR;
        if (action == 123) return length == ACTOR + LightningEvents.LENGTH;
        int blocks = length - ACTOR - Float.BYTES - 1;
        return action == 121 && blocks >= 0 && blocks <= 2048 * 12 && blocks % 12 == 0;
    }

    static CraftCreeper read(LiveHost host, World world, ByteBuffer input, boolean removed) {
        int id = input.getInt();
        var uuid = new UUID(input.getLong(), input.getLong());
        var at = new Location(world, input.getDouble(), input.getDouble(), input.getDouble());
        var velocity = new Vector(input.getDouble(), input.getDouble(), input.getDouble());
        at.setYaw(input.getFloat());
        at.setPitch(input.getFloat());
        float health = input.getFloat();
        int flags = Byte.toUnsignedInt(input.get());
        at.checkFinite();
        velocity.checkFinite();
        if (id <= 0 || flags > 3 || !Float.isFinite(health) || health < 0 || MobSnapshot.current.get() != null
            || !host.owns(world, at.getBlockX() >> 4, at.getBlockZ() >> 4))
            throw new IllegalArgumentException("Invalid creeper snapshot");
        var handle = mock(net.minecraft.world.entity.monster.Creeper.class, withSettings().stubOnly());
        var mob = mock(CraftCreeper.class, withSettings().stubOnly());
        when(handle.getBukkitEntity()).thenReturn(mob);
        when(handle.getId()).thenReturn(id);
        when(handle.getUUID()).thenReturn(uuid);
        when(handle.position()).thenReturn(new net.minecraft.world.phys.Vec3(at.getX(), at.getY(), at.getZ()));
        when(mob.getHandle()).thenReturn(handle);
        when(mob.getEntityId()).thenReturn(id);
        when(mob.getUniqueId()).thenReturn(uuid);
        when(mob.getType()).thenReturn(EntityType.CREEPER);
        when(mob.getWorld()).thenReturn(world);
        when(mob.getLocation()).thenAnswer(call -> at.clone());
        when(mob.getVelocity()).thenAnswer(call -> velocity.clone());
        when(mob.getX()).thenReturn(at.getX());
        when(mob.getY()).thenReturn(at.getY());
        when(mob.getZ()).thenReturn(at.getZ());
        when(mob.getYaw()).thenReturn(at.getYaw());
        when(mob.getPitch()).thenReturn(at.getPitch());
        when(mob.getHealth()).thenReturn((double) health);
        when(mob.isPowered()).thenReturn((flags & 1) != 0);
        when(mob.isIgnited()).thenReturn((flags & 2) != 0);
        when(mob.getMaxFuseTicks()).thenReturn(30);
        when(mob.getExplosionRadius()).thenReturn(3);
        when(mob.isDead()).thenReturn(removed || health <= 0);
        when(mob.isValid()).thenAnswer(call -> !removed && health > 0 && MobSnapshot.current.get() == mob);
        when(mob.isInWorld()).thenAnswer(call -> !removed && MobSnapshot.current.get() == mob);
        return mob;
    }

    static String dispatch(LiveHost host, int action, byte[] data, int length) {
        if (!validLength(action, length) || data.length < length || MobSnapshot.current.get() != null) return "cancel";
        var level = LiveHost.captured(host);
        var input = ByteBuffer.wrap(data, 0, length);
        var mob = read(host, level.world, input, false);
        MobSnapshot.current.set(mob);
        try {
            if (action == 122) {
                if (mob.isIgnited()) return "cancel";
                var ignite = new com.destroystokyo.paper.event.entity.CreeperIgniteEvent(mob, true);
                host.manager.callEvent(ignite);
                return ignite.isCancelled() ? "cancel" : Boolean.toString(ignite.isIgnited());
            }
            if (action == 123) {
                var bolt = LightningEvents.read(host, level.world, input, true);
                LightningEvents.current.set(bolt);
                try {
                    var power = new org.bukkit.event.entity.CreeperPowerEvent(mob, bolt,
                        org.bukkit.event.entity.CreeperPowerEvent.PowerCause.LIGHTNING);
                    host.manager.callEvent(power);
                    return power.isCancelled() ? "cancel" : "true";
                } finally {
                    LightningEvents.current.remove();
                }
            }
            float radius = input.getFloat();
            if (!Float.isFinite(radius) || radius < 0) return "cancel";
            if (action == 120) {
                var event = new ExplosionPrimeEvent(mob, radius, false);
                host.manager.callEvent(event);
                return event.isCancelled() ? "cancel" : "prime " + event.getRadius() + " " + event.getFire();
            }
            int decay = Byte.toUnsignedInt(input.get());
            if (decay > 1 || radius <= 0) return "cancel";
            return ExplosionEvents.targets(host, level, input, decay == 1, null, null, mob,
                decay == 1 ? 1.0F / radius : 1.0F);
        } finally {
            MobSnapshot.current.remove();
        }
    }
}
