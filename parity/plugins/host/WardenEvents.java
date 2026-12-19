import io.netty.buffer.Unpooled;
import io.papermc.paper.event.entity.WardenAngerChangeEvent;
import net.minecraft.network.RegistryFriendlyByteBuf;
import org.bukkit.craftbukkit.CraftRegistry;
import org.bukkit.entity.Entity;
import org.bukkit.entity.Warden;
import static org.mockito.Mockito.doReturn;

final class WardenEvents {
    static String anger(LiveHost host, byte[] data, int length) {
        if (MobSnapshot.current.get() != null || MobSnapshot.target.get() != null) return "cancel";
        var world = LiveHost.captured(host).world;
        var input = new RegistryFriendlyByteBuf(Unpooled.wrappedBuffer(data, 0, length), CraftRegistry.getMinecraftRegistry());
        try {
            int old = input.readInt(), next = input.readInt();
            if (!(BeeEvents.actor(host, world, input, "sonic_boom") instanceof Warden warden)) return "cancel";
            int targetId = input.readInt();
            Entity target;
            if (input.isReadable()) {
                var other = MobSnapshot.read(host, targetId, input, 0, null, null, world);
                if (input.isReadable() || other.isDead()) return "cancel";
                MobSnapshot.target.set(other);
                target = other;
            } else {
                target = host.onlinePlayers().stream().filter(p -> p.getEntityId() == targetId
                    && host.ownsEntity(p) && p.getWorld() == world).findFirst().orElse(null);
                if (target == null) return "cancel";
            }
            MobSnapshot.current.set(warden);
            doReturn(old).when(warden).getAnger(target);
            var event = new WardenAngerChangeEvent(warden, target, old, next);
            host.manager.callEvent(event);
            return event.isCancelled() ? "cancel" : "anger " + event.getNewAnger();
        } finally {
            MobSnapshot.target.remove();
            MobSnapshot.current.remove();
            input.release();
        }
    }
}
