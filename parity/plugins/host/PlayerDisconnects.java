import io.netty.buffer.Unpooled;
import io.papermc.paper.adventure.PaperAdventure;
import java.lang.foreign.SymbolLookup;
import java.nio.charset.StandardCharsets;
import java.util.concurrent.ConcurrentHashMap;
import net.kyori.adventure.text.Component;
import net.kyori.adventure.text.format.NamedTextColor;
import net.minecraft.network.RegistryFriendlyByteBuf;
import net.minecraft.network.chat.ComponentSerialization;
import org.bukkit.craftbukkit.CraftRegistry;
import org.bukkit.craftbukkit.util.CraftChatMessage;
import org.bukkit.entity.Player;
import org.bukkit.event.player.PlayerKickEvent;
import org.bukkit.event.player.PlayerQuitEvent;

import static org.mockito.Mockito.*;

/** Player.kick may originate on another region. Dispatch and quit are
 * delivered on the current login owner, including after a world change. */
final class PlayerDisconnects {
    private record Departure(Component message) {}
    private final ConcurrentHashMap<Integer, Departure> departures = new ConcurrentHashMap<>();
    private final LiveHost host;
    private final ComponentWriter writer;

    PlayerDisconnects(LiveHost host, SymbolLookup symbols) {
        this.host = host;
        writer = new ComponentWriter(symbols, "rustolia_live_disconnect", HopperEvents.MAX_BYTES);
    }

    @SuppressWarnings("deprecation")
    void attach(Player player, int id) {
        doCallRealMethod().when(player).kick();
        doCallRealMethod().when(player).kick(nullable(Component.class));
        doAnswer(call -> {
            var message = call.getArgument(0, Component.class);
            var cause = call.getArgument(1, PlayerKickEvent.Cause.class);
            send(id, 0, cause, message == null ? Component.empty() : message);
            return null;
        }).when(player).kick(nullable(Component.class), any(PlayerKickEvent.Cause.class));
        doAnswer(call -> {
            String text = call.getArgument(0);
            send(id, 0, PlayerKickEvent.Cause.PLUGIN,
                PaperAdventure.asAdventure(CraftChatMessage.fromStringOrEmpty(text, true)));
            return null;
        }).when(player).kickPlayer(nullable(String.class));
    }

    String dispatch(Player player, byte[] bytes, int length) {
        var input = new RegistryFriendlyByteBuf(Unpooled.wrappedBuffer(bytes, 0, length), CraftRegistry.getMinecraftRegistry());
        try {
            var cause = PlayerKickEvent.Cause.valueOf(
                input.readCharSequence(input.readUnsignedByte(), StandardCharsets.US_ASCII).toString());
            var original = PaperAdventure.asAdventure(ComponentSerialization.TRUSTED_STREAM_CODEC.decode(input));
            if (input.isReadable()) return "allow";
            var leave = Component.translatable("multiplayer.player.left", NamedTextColor.YELLOW, player.displayName());
            var event = new PlayerKickEvent(player, original, leave, cause);
            host.manager.callEvent(event);
            if (event.isCancelled()) return "cancel";
            int id = player.getEntityId();
            departures.put(id, new Departure(event.leaveMessage()));
            if (event.reason().equals(original)) return "allow";
            return send(id, 1, null, event.reason()) ? "reason" : "allow";
        } finally {
            input.release();
        }
    }

    void quit(Player player) {
        int id = player.getEntityId();
        var kick = departures.remove(id);
        var event = new PlayerQuitEvent(player, kick == null ? null : kick.message(),
            kick == null ? PlayerQuitEvent.QuitReason.DISCONNECTED : PlayerQuitEvent.QuitReason.KICKED);
        host.manager.callEvent(event);
        if (event.quitMessage() != null) send(id, 2, null, event.quitMessage());
    }

    private boolean send(int id, int mode, PlayerKickEvent.Cause cause, Component message) {
        return writer.send(id, mode, cause == null ? null : cause.name().getBytes(StandardCharsets.US_ASCII), message);
    }
}
