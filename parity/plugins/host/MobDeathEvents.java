import io.netty.buffer.Unpooled;
import java.util.ArrayList;
import java.util.UUID;
import net.minecraft.network.RegistryFriendlyByteBuf;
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
    static final int ACTION = 253;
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
        when(handle.position()).thenAnswer(call -> {
            var at = entity.getLocation();
            return new net.minecraft.world.phys.Vec3(at.getX(), at.getY(), at.getZ());
        });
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

    static boolean matches(LiveHost host, byte[] payload) {
        var input = java.nio.ByteBuffer.wrap(payload);
        var entity = LiveHost.captured(host).liveEntity(input.getInt());
        return entity instanceof LivingEntity
            && entity.getUniqueId().equals(new UUID(input.getLong(), input.getLong()));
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
            event.setReviveHealth(mob.getAttribute(org.bukkit.attribute.Attribute.MAX_HEALTH).getValue());
            dying.set(mob);
            try {
                host.manager.callEvent(event);
            } finally {
                dying.remove();
            }
            if (event.isCancelled()) {
                return java.nio.ByteBuffer.allocate(9).put((byte) 1).putDouble(event.getReviveHealth()).array();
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
