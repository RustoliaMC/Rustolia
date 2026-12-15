import io.papermc.paper.adventure.PaperAdventure;
import java.nio.ByteBuffer;
import java.util.Set;
import java.util.UUID;
import net.kyori.adventure.chat.ChatType;
import net.kyori.adventure.chat.SignedMessage;
import net.kyori.adventure.text.Component;
import net.kyori.adventure.text.ComponentLike;
import net.kyori.adventure.text.minimessage.tag.resolver.TagResolver;
import net.md_5.bungee.api.ChatMessageType;
import net.md_5.bungee.api.chat.BaseComponent;
import net.minecraft.core.registries.Registries;
import net.minecraft.resources.ResourceKey;
import org.bukkit.craftbukkit.CraftRegistry;
import org.bukkit.craftbukkit.util.CraftChatMessage;
import org.bukkit.entity.Player;

import static org.mockito.Mockito.*;

/** Rich messages cross the bridge as registry components. The ordinary
 * synchronous command reply path remains available for unstyled strings. */
@SuppressWarnings({"deprecation", "removal"})
record ViewerMessages(LiveHost host, ComponentWriter writer, int id) {
    private Void legacy(String text) {
        if (text == null) throw new IllegalArgumentException("message cannot be null");
        for (var line : CraftChatMessage.fromString(text)) {
            writer.send(id, 20, null, PaperAdventure.asAdventure(line));
        }
        return null;
    }

    private Void message(Component message, ChatType.Bound bound) {
        if (bound == null) {
            writer.send(id, 20, null, message);
            return null;
        }
        var types = CraftRegistry.getMinecraftRegistry().lookupOrThrow(Registries.CHAT_TYPE);
        var key = ResourceKey.create(Registries.CHAT_TYPE, PaperAdventure.asVanilla(bound.type().key()));
        int type = types.getId(types.getOrThrow(key).value());
        var prefix = ByteBuffer.allocate(5).putInt(type).put((byte) (bound.target() == null ? 0 : 1)).array();
        if (bound.target() == null) writer.send(id, 22, prefix, message, bound.name());
        else writer.send(id, 22, prefix, message, bound.name(), bound.target());
        return null;
    }

    void attach(Player player) {
        doAnswer(c -> legacy(c.getArgument(0))).when(player).sendRawMessage(nullable(String.class));
        doAnswer(c -> legacy(c.getArgument(1))).when(player).sendRawMessage(nullable(UUID.class), nullable(String.class));
        doAnswer(c -> message(c.getArgument(0), null)).when(player).sendMessage(any(Component.class));
        doAnswer(c -> message(c.getArgument(0), c.getArgument(1))).when(player)
            .sendMessage(any(Component.class), any(ChatType.Bound.class));
        doAnswer(c -> {
            SignedMessage signed = c.getArgument(0);
            var content = signed.unsignedContent();
            return message(content == null ? Component.text(signed.message()) : content,
                signed.isSystem() ? c.getArgument(1) : null);
        }).when(player).sendMessage(any(SignedMessage.class), any(ChatType.Bound.class));
        doCallRealMethod().when(player).sendMessage(any(ComponentLike.class));
        doCallRealMethod().when(player).sendMessage(any(ComponentLike.class), any(ChatType.Bound.class));
        doCallRealMethod().when(player).sendRichMessage(anyString());
        doCallRealMethod().when(player).sendRichMessage(anyString(), any(TagResolver[].class));
        doCallRealMethod().when(player).sendPlainMessage(anyString());
        doCallRealMethod().when(player).sendMessage(any(BaseComponent.class));
        doCallRealMethod().when(player).sendMessage(any(BaseComponent[].class));
        when(player.spigot()).thenReturn(new Player.Spigot() {
            @Override public java.net.InetSocketAddress getRawAddress() { return player.getAddress(); }
            @Override public int getPing() { return player.getPing(); }
            @Override public Set<Player> getHiddenPlayers() {
                var result = new java.util.HashSet<Player>();
                for (var other : host.onlinePlayers()) if (!player.canSee(other)) result.add(other);
                return java.util.Collections.unmodifiableSet(result);
            }
            @Override public void sendMessage(BaseComponent one) { sendMessage(new BaseComponent[] { one }); }
            @Override public void sendMessage(BaseComponent... all) { sendMessage(ChatMessageType.SYSTEM, null, all); }
            @Override public void sendMessage(UUID sender, BaseComponent one) {
                sendMessage(ChatMessageType.CHAT, sender, one);
            }
            @Override public void sendMessage(UUID sender, BaseComponent... all) {
                sendMessage(ChatMessageType.CHAT, sender, all);
            }
            @Override public void sendMessage(ChatMessageType position, BaseComponent one) {
                sendMessage(position, null, one);
            }
            @Override public void sendMessage(ChatMessageType position, BaseComponent... all) {
                sendMessage(position, null, all);
            }
            @Override public void sendMessage(ChatMessageType position, UUID sender, BaseComponent one) {
                sendMessage(position, sender, new BaseComponent[] { one });
            }
            @Override public void sendMessage(ChatMessageType position, UUID sender, BaseComponent... all) {
                writer.send(id, position == ChatMessageType.ACTION_BAR ? 21 : 20, null,
                    PaperAdventure.asAdventure(CraftChatMessage.bungeeToVanilla(all)));
            }
        });
    }
}
