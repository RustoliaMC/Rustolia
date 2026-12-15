import io.netty.buffer.Unpooled;
import java.nio.ByteBuffer;
import net.minecraft.core.particles.ParticleTypes;
import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.network.RegistryFriendlyByteBuf;
import org.bukkit.Effect;
import org.bukkit.EntityEffect;
import org.bukkit.Location;
import org.bukkit.Particle;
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
        var out = new RegistryFriendlyByteBuf(Unpooled.buffer(128, 1024 * 1024), CraftRegistry.getMinecraftRegistry());
        try {
            Particle type = call.getArgument(0);
            Object data = call.getArgument(11);
            for (int axis = 1; axis <= 3; axis++) out.writeDouble(call.getArgument(axis, Double.class));
            for (int axis = 5; axis <= 10; axis++) out.writeFloat(call.getArgument(axis, Double.class).floatValue());
            out.writeInt(call.getArgument(4, Integer.class));
            out.writeBoolean(call.getArgument(12, Boolean.class));
            out.writeByte(call.getArgument(13, Particle.RandomizationType.class).ordinal());
            ParticleTypes.STREAM_CODEC.encode(out, CraftParticle.createParticleParam(type, data));
            changes.submit(id, 10, out);
            return null;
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
