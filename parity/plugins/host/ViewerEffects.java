import io.netty.buffer.Unpooled;
import java.nio.ByteBuffer;
import java.util.List;
import java.util.stream.IntStream;
import net.minecraft.core.particles.ParticleTypes;
import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.network.RegistryFriendlyByteBuf;
import org.bukkit.Effect;
import org.bukkit.EntityEffect;
import org.bukkit.Location;
import org.bukkit.Particle;
import org.bukkit.World;
import org.bukkit.craftbukkit.CraftEffect;
import org.bukkit.craftbukkit.CraftParticle;
import org.bukkit.craftbukkit.CraftRegistry;
import org.bukkit.craftbukkit.potion.CraftPotionEffectType;
import org.bukkit.craftbukkit.potion.CraftPotionUtil;
import org.bukkit.entity.Entity;
import org.bukkit.entity.LivingEntity;
import org.bukkit.entity.Player;
import org.bukkit.potion.PotionEffect;
import org.bukkit.potion.PotionEffectType;

import static org.mockito.Mockito.*;

@SuppressWarnings({"deprecation", "removal"})
record ViewerEffects(ViewerChanges changes, ComponentWriter writer, int id) {
    private Void hurt(float yaw, Entity target) {
        writer.sendBytes(id, 5, ByteBuffer.allocate(8).putInt(target.getEntityId()).putFloat(yaw));
        return null;
    }

    private Void level(Location at, Effect effect, int value) {
        if (at == null || effect == null) throw new IllegalArgumentException("Missing effect or location");
        writer.sendBytes(id, 8, ByteBuffer.allocate(20).putInt(at.getBlockX()).putInt(at.getBlockY())
            .putInt(at.getBlockZ()).putInt(effect.getId()).putInt(value));
        return null;
    }

    private Void particle(org.mockito.invocation.InvocationOnMock call) {
        particle(changes, IntStream.of(id), call.getArgument(0),
            call.getArgument(1), call.getArgument(2), call.getArgument(3), call.getArgument(4),
            call.getArgument(5), call.getArgument(6), call.getArgument(7),
            call.getArgument(8), call.getArgument(9), call.getArgument(10),
            call.getArgument(11), call.getArgument(12), call.getArgument(13));
        return null;
    }

    @SuppressWarnings("unchecked")
    static void spawnWorldParticle(World world, ViewerChanges changes, java.lang.reflect.Method method, Object[] args) {
        var params = method.getParameterTypes();
        if (params.length == 16) {
            spawnWorldParticle(world, changes, args);
            return;
        }
        var type = (Particle) args[0];
        List<Player> receivers = null;
        Player sender = null;
        double x, y, z;
        int idx;
        boolean defaultForce = false;
        if (params[1] == Location.class) {
            var location = java.util.Objects.requireNonNull((Location) args[1], "location cannot be null");
            x = location.getX();
            y = location.getY();
            z = location.getZ();
            idx = 2;
        } else if (params[1] == List.class) {
            receivers = (List<Player>) args[1];
            sender = (Player) args[2];
            x = (double) args[3];
            y = (double) args[4];
            z = (double) args[5];
            idx = 6;
            defaultForce = true;
        } else {
            x = (double) args[1];
            y = (double) args[2];
            z = (double) args[3];
            idx = 4;
        }
        int count = (int) args[idx++];
        double offsetX = 0.0, offsetY = 0.0, offsetZ = 0.0;
        double extra = 1.0;
        Object data = null;
        boolean force = defaultForce;
        int rem = params.length - idx;
        if (rem == 1) {
            data = args[idx];
        } else if (rem >= 3 && params[idx] == double.class && params[idx + 1] == double.class && params[idx + 2] == double.class) {
            offsetX = (double) args[idx];
            offsetY = (double) args[idx + 1];
            offsetZ = (double) args[idx + 2];
            idx += 3;
            rem = params.length - idx;
            if (rem == 1) {
                if (params[idx] == double.class) extra = (double) args[idx];
                else data = args[idx];
            } else if (rem == 2) {
                extra = (double) args[idx];
                data = args[idx + 1];
            } else if (rem == 3) {
                extra = (double) args[idx];
                data = args[idx + 1];
                force = (boolean) args[idx + 2];
            }
        }
        spawnWorldParticle(world, changes, new Object[] {
            type, receivers, sender, x, y, z, count,
            offsetX, offsetY, offsetZ, extra, extra, extra,
            data, force, Particle.RandomizationType.DEFAULT
        });
    }

    @SuppressWarnings("unchecked")
    static void spawnWorldParticle(World world, ViewerChanges changes, Object[] args) {
        var receivers = (List<Player>) args[1];
        var sender = (Player) args[2];
        double x = (double) args[3], y = (double) args[4], z = (double) args[5];
        boolean force = (boolean) args[14];
        double range = force ? 512.0 : 32.0;
        var viewers = (receivers == null ? world.getPlayers() : receivers).stream()
            .filter(player -> RustWorld.viewerDistanceSquared(world, player, x, y, z) <= range * range)
            .filter(player -> sender == null || player.canSee(sender))
            .mapToInt(Player::getEntityId);
        particle(changes, viewers, (Particle) args[0], x, y, z, (int) args[6],
            (double) args[7], (double) args[8], (double) args[9],
            (double) args[10], (double) args[11], (double) args[12],
            args[13], force, (Particle.RandomizationType) args[15]);
    }

    private static void particle(ViewerChanges changes, IntStream viewers, Particle type,
                                 double x, double y, double z, int count,
                                 double offsetX, double offsetY, double offsetZ,
                                 double speedX, double speedY, double speedZ, Object data,
                                 boolean force, Particle.RandomizationType randomization) {
        var options = CraftParticle.createParticleParam(type, data);
        var ids = viewers.toArray();
        if (ids.length == 0) return;
        var out = new RegistryFriendlyByteBuf(Unpooled.buffer(128, 1024 * 1024), CraftRegistry.getMinecraftRegistry());
        try {
            out.writeDouble(x).writeDouble(y).writeDouble(z);
            out.writeFloat((float) offsetX).writeFloat((float) offsetY).writeFloat((float) offsetZ);
            out.writeFloat((float) speedX).writeFloat((float) speedY).writeFloat((float) speedZ);
            out.writeInt(count).writeBoolean(force).writeByte(randomization.ordinal());
            ParticleTypes.STREAM_CODEC.encode(out, options);
            for (int viewerId : ids) changes.submit(viewerId, 10, out);
        } finally {
            out.release();
        }
    }

    void attach(Player player) {
        doAnswer(c -> hurt(c.getArgument(0), player)).when(player).sendHurtAnimation(anyFloat());
        if (player instanceof org.bukkit.craftbukkit.entity.CraftPlayer craft) {
            doAnswer(c -> hurt(c.getArgument(0), c.getArgument(1))).when(craft)
                .sendHurtAnimation(anyFloat(), nullable(Entity.class));
        }
        doAnswer(c -> {
            EntityEffect effect = c.getArgument(0);
            Entity target = c.getArgument(1);
            if (!effect.isApplicableTo(target)) throw new IllegalArgumentException("Inapplicable entity effect");
            writer.sendBytes(id, 6, ByteBuffer.allocate(5).putInt(target.getEntityId()).put(effect.getData()));
            return null;
        }).when(player).sendEntityEffect(any(EntityEffect.class), any(Entity.class));
        doCallRealMethod().when(player).showElderGuardian();
        doAnswer(c -> {
            writer.sendBytes(id, 7, ByteBuffer.allocate(1).put((byte) ((boolean) c.getArgument(0) ? 1 : 0)));
            return null;
        }).when(player).showElderGuardian(anyBoolean());
        doAnswer(c -> level(c.getArgument(0), c.getArgument(1), c.getArgument(2)))
            .when(player).playEffect(nullable(Location.class), nullable(Effect.class), anyInt());
        doAnswer(c -> {
            Effect effect = c.getArgument(1);
            Object data = c.getArgument(2);
            if (effect == null || data != null && (effect.getData() == null || !effect.isApplicable(data))
                || data == null && effect.getData() != null && effect != Effect.ELECTRIC_SPARK)
                throw new IllegalArgumentException("Inapplicable effect data");
            return level(c.getArgument(0), effect, CraftEffect.getDataValue(effect, data, CraftRegistry.getMinecraftRegistry()));
        }).when(player).playEffect(nullable(Location.class), nullable(Effect.class), nullable(Object.class));
        doAnswer(c -> {
            LivingEntity target = c.getArgument(0);
            PotionEffect effect = c.getArgument(1);
            if (target == null || effect == null) throw new IllegalArgumentException("Missing target or potion effect");
            var value = CraftPotionUtil.fromBukkit(effect);
            int flags = (value.isAmbient() ? 1 : 0) | (value.isVisible() ? 2 : 0) | (value.showIcon() ? 4 : 0);
            int kind = BuiltInRegistries.MOB_EFFECT.getId(value.getEffect().value());
            writer.sendBytes(id, 9, ByteBuffer.allocate(14).putInt(target.getEntityId()).putInt(kind)
                .putInt(value.getDuration()).put((byte) value.getAmplifier()).put((byte) flags));
            return null;
        }).when(player).sendPotionEffectChange(nullable(LivingEntity.class), nullable(PotionEffect.class));
        doAnswer(c -> {
            LivingEntity target = c.getArgument(0);
            PotionEffectType type = c.getArgument(1);
            if (target == null || type == null) throw new IllegalArgumentException("Missing target or potion effect type");
            int kind = BuiltInRegistries.MOB_EFFECT.getId(CraftPotionEffectType.bukkitToMinecraftHolder(type).value());
            writer.sendBytes(id, 9, ByteBuffer.allocate(8).putInt(target.getEntityId()).putInt(kind));
            return null;
        }).when(player).sendPotionEffectChangeRemove(nullable(LivingEntity.class), nullable(PotionEffectType.class));

        // Route each convenience overload through the API's own defaults
        // for particle speed, force, data and randomization.
        doCallRealMethod().when(player).spawnParticle(any(Particle.class), any(Location.class), anyInt());
        doCallRealMethod().when(player).spawnParticle(any(Particle.class), anyDouble(), anyDouble(), anyDouble(), anyInt());
        doCallRealMethod().when(player).spawnParticle(any(Particle.class), any(Location.class), anyInt(), nullable(Object.class));
        doCallRealMethod().when(player).spawnParticle(any(Particle.class), anyDouble(), anyDouble(), anyDouble(), anyInt(), nullable(Object.class));
        doCallRealMethod().when(player).spawnParticle(any(Particle.class), any(Location.class), anyInt(), anyDouble(), anyDouble(), anyDouble());
        doCallRealMethod().when(player).spawnParticle(any(Particle.class), anyDouble(), anyDouble(), anyDouble(), anyInt(), anyDouble(), anyDouble(), anyDouble());
        doCallRealMethod().when(player).spawnParticle(any(Particle.class), any(Location.class), anyInt(), anyDouble(), anyDouble(), anyDouble(), nullable(Object.class));
        doCallRealMethod().when(player).spawnParticle(any(Particle.class), anyDouble(), anyDouble(), anyDouble(), anyInt(), anyDouble(), anyDouble(), anyDouble(), nullable(Object.class));
        doCallRealMethod().when(player).spawnParticle(any(Particle.class), any(Location.class), anyInt(), anyDouble(), anyDouble(), anyDouble(), anyDouble());
        doCallRealMethod().when(player).spawnParticle(any(Particle.class), anyDouble(), anyDouble(), anyDouble(), anyInt(), anyDouble(), anyDouble(), anyDouble(), anyDouble());
        doCallRealMethod().when(player).spawnParticle(any(Particle.class), any(Location.class), anyInt(), anyDouble(), anyDouble(), anyDouble(), anyDouble(), nullable(Object.class));
        doCallRealMethod().when(player).spawnParticle(any(Particle.class), anyDouble(), anyDouble(), anyDouble(), anyInt(), anyDouble(), anyDouble(), anyDouble(), anyDouble(), nullable(Object.class));
        doCallRealMethod().when(player).spawnParticle(any(Particle.class), any(Location.class), anyInt(), anyDouble(), anyDouble(), anyDouble(), anyDouble(), nullable(Object.class), anyBoolean());
        doCallRealMethod().when(player).spawnParticle(any(Particle.class), anyDouble(), anyDouble(), anyDouble(), anyInt(), anyDouble(), anyDouble(), anyDouble(), anyDouble(), nullable(Object.class), anyBoolean());
        doAnswer(this::particle).when(player).spawnParticle(any(Particle.class), anyDouble(), anyDouble(), anyDouble(),
            anyInt(), anyDouble(), anyDouble(), anyDouble(), anyDouble(), anyDouble(), anyDouble(), nullable(Object.class),
            anyBoolean(), any(Particle.RandomizationType.class));
    }
}
