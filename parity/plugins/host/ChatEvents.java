import io.netty.buffer.Unpooled;
import io.netty.handler.codec.EncoderException;
import io.papermc.paper.adventure.PaperAdventure;
import io.papermc.paper.chat.ChatRenderer;
import io.papermc.paper.event.player.AsyncChatEvent;
import java.util.ArrayList;
import java.util.Base64;
import java.util.LinkedHashSet;
import java.util.List;
import net.kyori.adventure.audience.Audience;
import net.kyori.adventure.text.Component;
import net.kyori.adventure.text.serializer.legacy.LegacyComponentSerializer;
import net.minecraft.network.RegistryFriendlyByteBuf;
import net.minecraft.network.chat.ComponentSerialization;
import net.minecraft.network.chat.PlayerChatMessage;
import org.bukkit.Bukkit;
import org.bukkit.craftbukkit.CraftRegistry;
import org.bukkit.entity.Player;
import org.bukkit.event.player.AsyncPlayerChatEvent;

/** Local subset of ImprovedChatDecorator and ChatProcessor.
 * The caller is a connection worker, never a region owner. */
final class ChatEvents {
    static final LegacyComponentSerializer LEGACY = LegacyComponentSerializer.builder()
        .character('§')
        .hexColors()
        .useUnusualXRepeatedCharacterHexFormat()
        .build();

    record Delivery(int recipient, Component component) {
        String encoded() {
            return encodeComponent(component);
        }
    }

    private static String encodeComponent(Component component) {
        var vanilla = PaperAdventure.asVanillaNullToEmpty(component);
        // Base64 expands the 192 KiB NBT budget to at most 256 KiB before the prefix.
        var data = new RegistryFriendlyByteBuf(Unpooled.buffer(256, 192 * 1024), CraftRegistry.getMinecraftRegistry());
        try {
            ComponentSerialization.TRUSTED_STREAM_CODEC.encode(data, vanilla);
            var raw = new byte[data.readableBytes()];
            data.readBytes(raw);
            return "\0nbt:" + Base64.getEncoder().encodeToString(raw);
        } catch (EncoderException failure) {
            if (failure.getCause() instanceof IndexOutOfBoundsException) return vanilla.getString();
            throw failure;
        } finally {
            data.release();
        }
    }

    @SuppressWarnings("deprecation")
    static List<Delivery> dispatch(LiveHost host, Player sender, String input) {
        var original = Component.text(input);
        Component decorated = PlayerEntityExtraEvents.decorate(host.manager, sender, original);
        var unsigned = PlayerChatMessage.unsigned(sender.getUniqueId(), input);
        if (!decorated.equals(original)) unsigned = unsigned.withUnsignedContent(PaperAdventure.asVanilla(decorated));

        var online = host.onlinePlayers();
        var viewers = new LinkedHashSet<Audience>(online);
        ChatRenderer renderer = ChatRenderer.defaultRenderer();
        Component message = decorated;
        boolean cancelled = false;
        if (AsyncPlayerChatEvent.getHandlerList().getRegisteredListeners().length > 0) {
            String initial = LEGACY.serialize(decorated);
            var legacy = new AsyncPlayerChatEvent(true, sender, initial, new LinkedHashSet<>(online));
            host.manager.callEvent(legacy);
            cancelled = legacy.isCancelled();
            viewers = new LinkedHashSet<>(legacy.getRecipients());
            if (!legacy.getMessage().equals(initial)) message = LEGACY.deserialize(legacy.getMessage());
            String format = legacy.getFormat();
            if (!format.equals("<%1$s> %2$s")) {
                renderer = ChatRenderer.viewerUnaware((source, name, body) ->
                    LEGACY.deserialize(String.format(format, source.getDisplayName(), LEGACY.serialize(body))));
            }
        }

        viewers.add(Bukkit.getConsoleSender());
        var event = new AsyncChatEvent(true, sender, viewers, renderer, message, decorated, unsigned.adventureView());
        event.setCancelled(cancelled);
        host.manager.callEvent(event);
        if (event.isCancelled()) return List.of();
        var deliveries = new ArrayList<Delivery>();
        for (Player viewer : online) {
            if (!event.viewers().contains(viewer)) continue;
            deliveries.add(new Delivery(viewer.getEntityId(), render(event, sender, viewer)));
        }
        for (Audience viewer : event.viewers()) {
            if (!(viewer instanceof Player)) viewer.sendMessage(render(event, sender, viewer));
        }
        return deliveries;
    }

    private static Component render(AsyncChatEvent event, Player sender, Audience viewer) {
        return event.renderer() instanceof ChatRenderer.Default
            ? Component.translatable("chat.type.text", sender.displayName(), event.message())
            : event.renderer().render(sender, sender.displayName(), event.message(), viewer);
    }
}
