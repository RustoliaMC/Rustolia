import io.papermc.paper.adventure.PaperAdventure;
import io.papermc.paper.chat.ChatRenderer;
import io.papermc.paper.event.player.AsyncChatDecorateEvent;
import io.papermc.paper.event.player.AsyncChatEvent;
import java.util.ArrayList;
import java.util.LinkedHashSet;
import java.util.List;
import net.kyori.adventure.audience.Audience;
import net.kyori.adventure.text.Component;
import net.kyori.adventure.text.serializer.legacy.LegacyComponentSerializer;
import net.kyori.adventure.text.serializer.plain.PlainTextComponentSerializer;
import net.minecraft.network.chat.PlayerChatMessage;
import org.bukkit.entity.Player;
import org.bukkit.event.player.AsyncPlayerChatEvent;

/** Local player-only subset of ImprovedChatDecorator and ChatProcessor.
 * The caller is a connection worker, never a region owner. */
final class ChatEvents {
    record Delivery(int recipient, String text) {}

    @SuppressWarnings("deprecation")
    static List<Delivery> dispatch(LiveHost host, Player sender, String input) {
        var original = Component.text(input);
        var decoration = new AsyncChatDecorateEvent(sender, original);
        host.manager.callEvent(decoration);
        Component decorated = decoration.isCancelled() ? original : decoration.result();
        var unsigned = PlayerChatMessage.unsigned(sender.getUniqueId(), input);
        if (!decorated.equals(original)) unsigned = unsigned.withUnsignedContent(PaperAdventure.asVanilla(decorated));

        var online = host.onlinePlayers();
        var viewers = new LinkedHashSet<Audience>(online);
        ChatRenderer renderer = ChatRenderer.defaultRenderer();
        Component message = decorated;
        boolean cancelled = false;
        if (AsyncPlayerChatEvent.getHandlerList().getRegisteredListeners().length > 0) {
            var serializer = LegacyComponentSerializer.legacySection();
            String initial = serializer.serialize(decorated);
            var legacy = new AsyncPlayerChatEvent(true, sender, initial, new LinkedHashSet<>(online));
            host.manager.callEvent(legacy);
            cancelled = legacy.isCancelled();
            viewers = new LinkedHashSet<>(legacy.getRecipients());
            if (!legacy.getMessage().equals(initial)) message = serializer.deserialize(legacy.getMessage());
            String format = legacy.getFormat();
            if (!format.equals("<%1$s> %2$s")) {
                renderer = ChatRenderer.viewerUnaware((source, name, body) ->
                    serializer.deserialize(String.format(format, source.getDisplayName(), serializer.serialize(body))));
            }
        }

        var event = new AsyncChatEvent(true, sender, viewers, renderer, message, decorated, unsigned.adventureView());
        event.setCancelled(cancelled);
        host.manager.callEvent(event);
        if (event.isCancelled()) return List.of();
        var plain = PlainTextComponentSerializer.plainText();
        var deliveries = new ArrayList<Delivery>();
        for (Player viewer : online) {
            if (!event.viewers().contains(viewer)) continue;
            // Use the same local plain-text fallback as the standalone route.
            String text = event.renderer() instanceof ChatRenderer.Default
                ? "<" + sender.getName() + "> " + plain.serialize(event.message())
                : plain.serialize(event.renderer().render(sender, sender.displayName(), event.message(), viewer));
            deliveries.add(new Delivery(viewer.getEntityId(), text));
        }
        return deliveries;
    }
}
