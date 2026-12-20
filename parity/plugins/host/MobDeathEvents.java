import io.netty.buffer.Unpooled;
import java.util.ArrayList;
import java.util.UUID;
import net.minecraft.network.RegistryFriendlyByteBuf;
import org.bukkit.attribute.Attribute;
import org.bukkit.craftbukkit.CraftRegistry;
import org.bukkit.craftbukkit.damage.CraftDamageSource;
import org.bukkit.craftbukkit.entity.CraftEntity;
import org.bukkit.craftbukkit.inventory.CraftItemStack;
import org.bukkit.entity.Entity;
import org.bukkit.entity.LivingEntity;
import org.bukkit.event.entity.EntityDeathEvent;
import org.bukkit.inventory.ItemStack;

import static org.mockito.Mockito.*;

final class MobDeathEvents {
    static final int ACTION = 266;
    static final int HEADER = 4 * Integer.BYTES + 2 * Long.BYTES + 2 * Short.BYTES;
    private static final ThreadLocal<LivingEntity> dying = new ThreadLocal<>();

    static boolean isDispatching() {
        return dying.get() != null;
    }

    static boolean isDying(Object entity) {
        return dying.get() == entity;
    }
    private static net.minecraft.world.entity.Entity handle(Entity entity) {
        if (entity == null) return null;
        if (entity instanceof CraftEntity craft) return craft.getHandle();
        var handle = mock(net.minecraft.world.entity.Entity.class, withSettings().stubOnly());
        doAnswer(call -> {
            var at = entity.getLocation();
            return new net.minecraft.world.phys.Vec3(at.getX(), at.getY(), at.getZ());
        }).when(handle).position();
        return handle;
    }

    static CraftDamageSource source(String type, Entity direct, Entity causing) {
        var key = net.minecraft.resources.ResourceKey.create(net.minecraft.core.registries.Registries.DAMAGE_TYPE,
            net.minecraft.resources.Identifier.parse(type));
        var holder = CraftRegistry.getMinecraftRegistry().lookupOrThrow(net.minecraft.core.registries.Registries.DAMAGE_TYPE)
            .getOrThrow(key);
        var cause = handle(causing);
        return new CraftDamageSource(new net.minecraft.world.damagesource.DamageSource(holder,
            direct == causing ? cause : handle(direct), cause)) {
            @Override public Entity getDirectEntity() { return direct; }
            @Override public Entity getCausingEntity() { return causing; }
        };
    }

    @SuppressWarnings("deprecation")
    private static double initializeReviveHealth(EntityDeathEvent event) {
        var mob = event.getEntity();
        try {
            var maxHealth = mob.getAttribute(Attribute.MAX_HEALTH);
            if (maxHealth != null) {
                double health = maxHealth.getValue();
                if (Double.isFinite(health) && health > 0) {
                    // Paper's setter also reads the attribute to validate the value.
                    event.setReviveHealth(health);
                    return health;
                }
            }
        } catch (UnsupportedOperationException unavailable) {
            // Some entity adapters expose only the legacy accessor.
        }
        try {
            double health = mob.getMaxHealth();
            if (Double.isFinite(health) && health > 0) return health;
        } catch (UnsupportedOperationException unavailable) {
            // Use the default when neither accessor is available.
        }
        return 20.0;
    }

    static byte[] dispatch(LiveHost host, byte[] payload, int length) {
        var world = LiveHost.captured(host);
        var registry = CraftRegistry.getMinecraftRegistry();
        var input = new RegistryFriendlyByteBuf(Unpooled.wrappedBuffer(payload, 0, length), registry);
        try {
            int id = input.readInt();
            var uuid = new UUID(input.readLong(), input.readLong());
            int attacker = input.readInt(), projectile = input.readInt(), experience = input.readInt();
            String type = input.readCharSequence(input.readUnsignedShort(), java.nio.charset.StandardCharsets.UTF_8).toString();
            int count = input.readUnsignedShort();
            if (count > input.readableBytes() || !(world.liveEntity(id) instanceof LivingEntity mob)
                || !uuid.equals(mob.getUniqueId())) return null;
            var drops = new ArrayList<ItemStack>(count);
            for (int i = 0; i < count; i++) {
                var stack = net.minecraft.world.item.ItemStack.OPTIONAL_STREAM_CODEC.decode(input);
                drops.add(CraftItemStack.asBukkitCopy(stack));
            }
            if (input.isReadable()) return null;
            var causing = world.liveEntity(attacker);
            var direct = projectile == 0 ? causing : world.liveEntity(projectile);
            var before = drops.stream().map(ItemStack::clone).toList();
            var event = new EntityDeathEvent(mob, source(type, direct, causing), drops, experience);
            double defaultReviveHealth = initializeReviveHealth(event);
            var previous = dying.get();
            dying.set(mob);
            try {
                host.manager.callEvent(event);
            } finally {
                if (previous == null) dying.remove();
                else dying.set(previous);
            }
            if (event.isCancelled()) {
                double health = event.getReviveHealth();
                if (!Double.isFinite(health) || health <= 0) health = defaultReviveHealth;
                return java.nio.ByteBuffer.allocate(9).put((byte) 1).putDouble(health).array();
            }
            if (event.getDroppedExp() == experience && drops.equals(before)) return new byte[0];

            var output = new RegistryFriendlyByteBuf(Unpooled.buffer(128, PluginMenus.LIMIT), registry);
            var scratch = new RegistryFriendlyByteBuf(Unpooled.buffer(128, PluginMenus.LIMIT), registry);
            try {
                output.writeByte(2);
                output.writeInt(event.getDroppedExp());
                int countIndex = output.writerIndex();
                output.writeShort(0);
                int written = 0;
                for (var drop : drops) {
                    if (drop == null || drop.isEmpty()) continue;
                    if (++written > 65535) return null;
                    PluginMenus.writeDelimitedStack(output, scratch, drop);
                }
                output.setShort(countIndex, written);
                byte[] reply = new byte[output.writerIndex()];
                output.getBytes(0, reply);
                return reply;
            } finally {
                scratch.release();
                output.release();
            }
        } finally {
            input.release();
        }
    }
}
