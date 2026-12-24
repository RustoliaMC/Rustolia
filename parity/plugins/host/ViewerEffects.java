import io.netty.buffer.Unpooled;
import java.nio.ByteBuffer;
import java.util.Arrays;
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

    private Void spawnPlayerParticle(org.mockito.invocation.InvocationOnMock call) {
        spawnParticle(null, changes, null, 0, id, call.getMethod(), call.getRawArguments());
        return null;
    }

    static void spawnWorldParticle(World world, ViewerChanges changes, RustApiBridge api, int dimension,
                                   java.lang.reflect.Method method, Object[] args) {
        spawnParticle(world, changes, api, dimension, 0, method, args);
    }

    @SuppressWarnings("unchecked")
    private static void spawnParticle(World world, ViewerChanges changes, RustApiBridge api, int dimension,
                                      int playerId, java.lang.reflect.Method method, Object[] args) {
        if (playerId != 0 && args.length == 14) {
            particle(changes, new int[] {playerId}, (Particle) args[0],
                (double) args[1], (double) args[2], (double) args[3], (int) args[4],
                (double) args[5], (double) args[6], (double) args[7],
                (double) args[8], (double) args[9], (double) args[10], args[11], (boolean) args[12],
                (Particle.RandomizationType) args[13]);
            return;
        }
        if (args.length == 16) {
            spawnWorldParticle(world, changes, api, dimension, (Particle) args[0], (List<Player>) args[1],
                (Player) args[2], (double) args[3], (double) args[4], (double) args[5], (int) args[6],
                (double) args[7], (double) args[8], (double) args[9],
                (double) args[10], (double) args[11], (double) args[12], args[13], (boolean) args[14],
                (Particle.RandomizationType) args[15]);
            return;
        }
        var params = method.getParameterTypes();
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
        if (playerId != 0) {
            particle(changes, new int[] {playerId}, type, x, y, z, count, offsetX, offsetY, offsetZ,
                extra, extra, extra, data, force, Particle.RandomizationType.DEFAULT);
        } else {
            spawnWorldParticle(world, changes, api, dimension, type, receivers, sender, x, y, z, count,
                offsetX, offsetY, offsetZ, extra, extra, extra, data, force, Particle.RandomizationType.DEFAULT);
        }
    }

    private static void spawnWorldParticle(World world, ViewerChanges changes, RustApiBridge api, int dimension,
                                           Particle type, List<Player> receivers, Player sender,
                                           double x, double y, double z, int count,
                                           double offsetX, double offsetY, double offsetZ,
                                           double speedX, double speedY, double speedZ, Object data,
                                           boolean force, Particle.RandomizationType randomization) {
        double range = force ? 512.0 : 32.0;
        int[] ids;
        if (receivers == null && api != null) {
            ids = api.nearbyPlayers(dimension, x, y, z, range * range);
            if (ids.length != 0 && sender != null) ids = visibleViewers(ids, sender);
        } else {
            ids = (receivers == null ? world.getPlayers() : receivers).stream()
                .filter(player -> RustWorld.viewerDistanceSquared(world, player, x, y, z) <= range * range)
                .filter(player -> sender == null || player.canSee(sender))
                .mapToInt(Player::getEntityId).toArray();
        }
        particle(changes, ids, type, x, y, z, count, offsetX, offsetY, offsetZ,
            speedX, speedY, speedZ, data, force, randomization);
    }

    private static int[] visibleViewers(int[] ids, Player sender) {
        // Rust returns IDs in roster order (ascending entity ID).
        var visible = IntStream.builder();
        for (var player : org.bukkit.Bukkit.getOnlinePlayers()) {
            int id = player.getEntityId();
            if (Arrays.binarySearch(ids, id) >= 0 && player.canSee(sender)) visible.add(id);
        }
        return visible.build().toArray();
    }

    private static void particle(ViewerChanges changes, int[] ids, Particle type,
                                 double x, double y, double z, int count,
                                 double offsetX, double offsetY, double offsetZ,
                                 double speedX, double speedY, double speedZ, Object data,
                                 boolean force, Particle.RandomizationType randomization) {
        if (ids.length == 0) {
            // Keep CraftBukkit's data validation, including legacy conversions.
            if (type == null || data != null || type.getDataType() != Void.class) {
                CraftParticle.createParticleParam(type, data);
            }
            return;
        }
        var options = CraftParticle.createParticleParam(type, data);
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

        // Resolve Bukkit's convenience arguments once, without redispatching
        // through Mockito for every intermediate overload.
        doAnswer(this::spawnPlayerParticle).when(player).spawnParticle(nullable(Particle.class), nullable(Location.class), anyInt());
        doAnswer(this::spawnPlayerParticle).when(player).spawnParticle(nullable(Particle.class), anyDouble(), anyDouble(), anyDouble(), anyInt());
        doAnswer(this::spawnPlayerParticle).when(player).spawnParticle(nullable(Particle.class), nullable(Location.class), anyInt(), nullable(Object.class));
        doAnswer(this::spawnPlayerParticle).when(player).spawnParticle(nullable(Particle.class), anyDouble(), anyDouble(), anyDouble(), anyInt(), nullable(Object.class));
        doAnswer(this::spawnPlayerParticle).when(player).spawnParticle(nullable(Particle.class), nullable(Location.class), anyInt(), anyDouble(), anyDouble(), anyDouble());
        doAnswer(this::spawnPlayerParticle).when(player).spawnParticle(nullable(Particle.class), anyDouble(), anyDouble(), anyDouble(), anyInt(), anyDouble(), anyDouble(), anyDouble());
        doAnswer(this::spawnPlayerParticle).when(player).spawnParticle(nullable(Particle.class), nullable(Location.class), anyInt(), anyDouble(), anyDouble(), anyDouble(), nullable(Object.class));
        doAnswer(this::spawnPlayerParticle).when(player).spawnParticle(nullable(Particle.class), anyDouble(), anyDouble(), anyDouble(), anyInt(), anyDouble(), anyDouble(), anyDouble(), nullable(Object.class));
        doAnswer(this::spawnPlayerParticle).when(player).spawnParticle(nullable(Particle.class), nullable(Location.class), anyInt(), anyDouble(), anyDouble(), anyDouble(), anyDouble());
        doAnswer(this::spawnPlayerParticle).when(player).spawnParticle(nullable(Particle.class), anyDouble(), anyDouble(), anyDouble(), anyInt(), anyDouble(), anyDouble(), anyDouble(), anyDouble());
        doAnswer(this::spawnPlayerParticle).when(player).spawnParticle(nullable(Particle.class), nullable(Location.class), anyInt(), anyDouble(), anyDouble(), anyDouble(), anyDouble(), nullable(Object.class));
        doAnswer(this::spawnPlayerParticle).when(player).spawnParticle(nullable(Particle.class), anyDouble(), anyDouble(), anyDouble(), anyInt(), anyDouble(), anyDouble(), anyDouble(), anyDouble(), nullable(Object.class));
        doAnswer(this::spawnPlayerParticle).when(player).spawnParticle(nullable(Particle.class), nullable(Location.class), anyInt(), anyDouble(), anyDouble(), anyDouble(), anyDouble(), nullable(Object.class), anyBoolean());
        doAnswer(this::spawnPlayerParticle).when(player).spawnParticle(nullable(Particle.class), anyDouble(), anyDouble(), anyDouble(), anyInt(), anyDouble(), anyDouble(), anyDouble(), anyDouble(), nullable(Object.class), anyBoolean());
        doAnswer(this::spawnPlayerParticle).when(player).spawnParticle(nullable(Particle.class), anyDouble(), anyDouble(), anyDouble(),
            anyInt(), anyDouble(), anyDouble(), anyDouble(), anyDouble(), anyDouble(), anyDouble(), nullable(Object.class),
            anyBoolean(), nullable(Particle.RandomizationType.class));
    }
}
