import io.netty.buffer.Unpooled;
import io.papermc.paper.event.player.PlayerNameEntityEvent;
import java.nio.charset.StandardCharsets;
import net.kyori.adventure.text.Component;
import net.kyori.adventure.text.TextComponent;
import net.minecraft.network.RegistryFriendlyByteBuf;
import org.bukkit.craftbukkit.CraftRegistry;
import org.bukkit.entity.LivingEntity;
import org.bukkit.entity.Player;
import static org.mockito.Mockito.when;

/** The native name-tag interaction commits a single literal on the
 * validated entity. Redirects cannot take another entity's ownership. */
final class NameEvents {
    private static String text(RegistryFriendlyByteBuf input) {
        return input.readCharSequence(input.readUnsignedShort(), StandardCharsets.UTF_8).toString();
    }

    static String dispatch(LiveHost host, Player player, byte[] data, int length) {
        var world = LiveHost.captured(host).world;
        if (player.getWorld() != world || MobSnapshot.current.get() != null || StandEvents.current.get() != null)
            return "cancel";
        var input = new RegistryFriendlyByteBuf(Unpooled.wrappedBuffer(data, 0, length),
            CraftRegistry.getMinecraftRegistry());
        try {
            int kind = input.readUnsignedByte();
            boolean persistent = input.readBoolean(), named = input.readBoolean();
            var name = Component.text(text(input));
            String original = named ? text(input) : null;
            Component previous = original == null ? null : Component.text(original);
            LivingEntity entity;
            if (kind == 0) {
                var mob = MobSnapshot.animal(host, input, method -> switch (method) {
                    case "customName" -> previous;
                    case "getCustomName" -> original;
                    case "getRemoveWhenFarAway" -> !persistent;
                    case "isPersistent" -> true;
                    default -> throw new UnsupportedOperationException(method);
                });
                MobSnapshot.current.set(mob);
                entity = mob;
            } else if (kind == 1) {
                var stand = StandEvents.target(host, world, input.readInt(), input);
                when(stand.getCustomName()).thenReturn(original);
                when(stand.customName()).thenReturn(previous);
                when(stand.isPersistent()).thenReturn(true);
                StandEvents.current.set(stand);
                entity = stand;
            } else return "cancel";
            if (input.isReadable() || entity.isDead() || !host.ownsEntity(entity)) return "cancel";
            var event = new PlayerNameEntityEvent(player, entity, name, true);
            host.manager.callEvent(event);
            if (event.isCancelled() || event.getEntity() != entity) return "cancel";
            if (event.getName() == null) return event.isPersistent() + " clear";
            if (!(event.getName() instanceof TextComponent literal)
                || !literal.equals(Component.text(literal.content()))
                || literal.content().getBytes(StandardCharsets.UTF_8).length > 8170) return "cancel";
            return event.isPersistent() + " name " + literal.content();
        } finally {
            StandEvents.current.remove();
            MobSnapshot.current.remove();
            input.release();
        }
    }
}
