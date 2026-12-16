import com.destroystokyo.paper.event.player.PlayerAdvancementCriterionGrantEvent;
import io.netty.buffer.ByteBufUtil;
import io.netty.buffer.Unpooled;
import io.netty.handler.codec.EncoderException;
import io.papermc.paper.adventure.PaperAdventure;
import java.nio.ByteBuffer;
import java.nio.charset.StandardCharsets;
import net.minecraft.network.RegistryFriendlyByteBuf;
import net.minecraft.network.chat.ComponentSerialization;
import org.bukkit.NamespacedKey;
import org.bukkit.craftbukkit.CraftRegistry;
import org.bukkit.craftbukkit.entity.CraftPlayer;
import org.bukkit.entity.Player;
import org.bukkit.event.player.PlayerAdvancementDoneEvent;

final class AdvancementEvents {
    static String dispatch(LiveAdvancements advancements, Player player, byte[] bytes, int length) {
        var input = ByteBuffer.wrap(bytes, 0, length);
        int action = Byte.toUnsignedInt(input.get());
        int size = Short.toUnsignedInt(input.getShort());
        if (size == 0 || size > input.remaining()) return "cancel";
        var id = NamespacedKey.fromString(new String(bytes, 3, size, StandardCharsets.UTF_8));
        var advancement = advancements.get(id);
        if (advancement == null) return "cancel";
        if (action == 0) {
            String criterion = new String(bytes, 3 + size, length - size - 3, StandardCharsets.UTF_8);
            if (!advancement.getCriteria().contains(criterion)) return "cancel";
            var grant = new PlayerAdvancementCriterionGrantEvent(player, advancement, criterion);
            return grant.callEvent() ? "default" : "cancel";
        }
        if (action != 1 || size + 3 != length) return "cancel";
        var display = advancement.getDisplay();
        var original = display != null && display.doesAnnounceToChat()
            ? PaperAdventure.asAdventure(display.handle().type().createAnnouncement(
                advancement.holder, ((CraftPlayer) player).getHandle()))
            : null;
        var event = new PlayerAdvancementDoneEvent(player, advancement, original);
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
