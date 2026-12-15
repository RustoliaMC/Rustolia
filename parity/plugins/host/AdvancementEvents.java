import com.destroystokyo.paper.event.player.PlayerAdvancementCriterionGrantEvent;
import io.netty.buffer.ByteBufUtil;
import io.netty.buffer.Unpooled;
import io.netty.handler.codec.EncoderException;
import io.papermc.paper.adventure.PaperAdventure;
import java.nio.ByteBuffer;
import java.nio.charset.StandardCharsets;
import net.minecraft.network.RegistryFriendlyByteBuf;
import net.minecraft.network.chat.ComponentSerialization;
import net.minecraft.resources.Identifier;
import net.minecraft.server.ServerAdvancementManager;
import org.bukkit.craftbukkit.CraftRegistry;
import org.bukkit.craftbukkit.entity.CraftPlayer;
import org.bukkit.entity.Player;
import org.bukkit.event.player.PlayerAdvancementDoneEvent;

final class AdvancementEvents {
    // Load only after the launcher publishes the complete reloadable registries.
    private static final class Definitions {
        static final ServerAdvancementManager MANAGER =
            new ServerAdvancementManager(CraftRegistry.getMinecraftRegistry());
    }

    static String dispatch(Player player, byte[] bytes, int length) {
        var input = ByteBuffer.wrap(bytes, 0, length);
        int action = Byte.toUnsignedInt(input.get());
        int size = Short.toUnsignedInt(input.getShort());
        if (size == 0 || size > input.remaining()) return "cancel";
        var id = Identifier.parse(new String(bytes, 3, size, StandardCharsets.UTF_8));
        var holder = Definitions.MANAGER.get(id);
        if (holder == null) return "cancel";
        if (action == 0) {
            String criterion = new String(bytes, 3 + size, length - size - 3, StandardCharsets.UTF_8);
            if (!holder.value().criteria().containsKey(criterion)) return "cancel";
            var grant = new PlayerAdvancementCriterionGrantEvent(player, holder.toBukkit(), criterion);
            return grant.callEvent() ? "default" : "cancel";
        }
        if (action != 1 || size + 3 != length) return "cancel";
        var original = holder.value().display()
            .filter(display -> display.announceToChat())
            .map(display -> PaperAdventure.asAdventure(
                display.type().createAnnouncement(holder, ((CraftPlayer)player).getHandle())))
            .orElse(null);
        var event = new PlayerAdvancementDoneEvent(player, holder.toBukkit(), original);
        event.callEvent();
        if (event.message() == null) return "cancel";
        if (event.message().equals(original)) return "default";
        var output = new RegistryFriendlyByteBuf(Unpooled.buffer(128, 4090), CraftRegistry.getMinecraftRegistry());
        try {
            ComponentSerialization.TRUSTED_STREAM_CODEC.encode(output, PaperAdventure.asVanilla(event.message()));
            return "message " + ByteBufUtil.hexDump(output);
        } catch (IndexOutOfBoundsException | EncoderException unsupported) {
            return "cancel";
        } finally {
            output.release();
        }
    }
}
