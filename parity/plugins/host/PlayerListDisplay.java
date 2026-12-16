import io.papermc.paper.adventure.PaperAdventure;
import net.kyori.adventure.text.Component;
import net.kyori.adventure.text.ComponentLike;
import net.kyori.adventure.text.serializer.gson.GsonComponentSerializer;
import net.kyori.adventure.text.serializer.legacy.LegacyComponentSerializer;
import net.md_5.bungee.api.chat.BaseComponent;
import org.bukkit.ChatColor;
import org.bukkit.craftbukkit.util.CraftChatMessage;
import org.bukkit.entity.Player;

import static org.mockito.Mockito.*;

/** Retain the original Adventure components for getters, including the
 * distinction between an absent header/footer and an empty component. */
@SuppressWarnings("deprecation")
final class PlayerListDisplay {
    private final int id;
    private final PlayerVisibility visibility;
    private final ComponentWriter writer;
    private record DisplayName(Component component, String legacy) {}
    private volatile DisplayName displayName;
    private volatile Component name;
    private volatile Component header;
    private volatile Component footer;
    private volatile int order;

    PlayerListDisplay(int id, PlayerVisibility visibility, ComponentWriter writer) {
        this.id = id;
        this.visibility = visibility;
        this.writer = writer;
    }

    void attach(Player player) {
        var original = Component.text(player.getName());
        displayName = new DisplayName(original, null);
        var legacy = LegacyComponentSerializer.legacySection();
        when(player.displayName()).thenAnswer(c -> displayName.component());
        when(player.getDisplayName()).thenAnswer(c -> {
            var current = displayName;
            return legacy.serialize(current.component())
                + (current.legacy() == null ? "" : ChatColor.getLastColors(current.legacy()));
        });
        doAnswer(c -> {
            Component value = c.getArgument(0);
            displayName = new DisplayName(value == null ? original : value, null);
            return null;
        }).when(player).displayName(nullable(Component.class));
        doAnswer(c -> {
            String value = c.getArgument(0);
            displayName = new DisplayName(value == null ? original : legacy.deserialize(value), value);
            return null;
        }).when(player).setDisplayName(nullable(String.class));

        when(player.getPlayerListOrder()).thenAnswer(c -> order);
        doAnswer(c -> {
            int value = c.getArgument(0);
            synchronized (this) {
                if (visibility.setOrder(id, value)) order = value;
            }
            return null;
        }).when(player).setPlayerListOrder(anyInt());
        when(player.playerListName()).thenAnswer(c -> {
            var current = name;
            return current == null ? Component.text(player.getName()) : current;
        });
        when(player.getPlayerListName()).thenAnswer(c -> {
            var current = name;
            return current == null ? player.getName() : CraftChatMessage.fromComponent(PaperAdventure.asVanilla(current));
        });
        doAnswer(c -> rename(c.getArgument(0))).when(player).playerListName(nullable(Component.class));
        doAnswer(c -> {
            String value = c.getArgument(0);
            var converted = value == null || value.equals(player.getName()) ? null : CraftChatMessage.fromStringOrNull(value);
            return rename(converted == null ? null : PaperAdventure.asAdventure(converted));
        }).when(player).setPlayerListName(nullable(String.class));
        when(player.playerListHeader()).thenAnswer(c -> header);
        when(player.playerListFooter()).thenAnswer(c -> footer);
        when(player.getPlayerListHeader()).thenAnswer(c -> legacy(header));
        when(player.getPlayerListFooter()).thenAnswer(c -> legacy(footer));
        doAnswer(c -> update(true, c.getArgument(0), false, null)).when(player).sendPlayerListHeader(nullable(Component.class));
        doAnswer(c -> update(false, null, true, c.getArgument(0))).when(player).sendPlayerListFooter(nullable(Component.class));
        doAnswer(c -> update(true, c.getArgument(0), true, c.getArgument(1)))
            .when(player).sendPlayerListHeaderAndFooter(nullable(Component.class), nullable(Component.class));
        doCallRealMethod().when(player).sendPlayerListHeader(any(ComponentLike.class));
        doCallRealMethod().when(player).sendPlayerListFooter(any(ComponentLike.class));
        doCallRealMethod().when(player).sendPlayerListHeaderAndFooter(any(ComponentLike.class), any(ComponentLike.class));
        doAnswer(c -> update(true, parse(c.getArgument(0)), false, null)).when(player).setPlayerListHeader(nullable(String.class));
        doAnswer(c -> update(false, null, true, parse(c.getArgument(0)))).when(player).setPlayerListFooter(nullable(String.class));
        doAnswer(c -> update(true, parse(c.getArgument(0)), true, parse(c.getArgument(1))))
            .when(player).setPlayerListHeaderFooter(nullable(String.class), nullable(String.class));
        doAnswer(c -> update(true, bungee(c.getArgument(0)), true, bungee(c.getArgument(1))))
            .when(player).setPlayerListHeaderFooter(nullable(BaseComponent[].class), nullable(BaseComponent[].class));
        doCallRealMethod().when(player).setPlayerListHeaderFooter(nullable(BaseComponent.class), nullable(BaseComponent.class));
    }

    private synchronized Void rename(Component value) {
        if (value == null ? writer.send(id, 0, null) : writer.send(id, 0, null, value)) name = value;
        return null;
    }

    private synchronized Void update(boolean setHeader, Component top, boolean setFooter, Component bottom) {
        if (!setHeader) top = header;
        if (!setFooter) bottom = footer;
        if (writer.send(id, 1, null, top, bottom)) {
            header = top;
            footer = bottom;
        }
        return null;
    }

    private static Component parse(String value) {
        return value == null ? null : LegacyComponentSerializer.legacySection().deserialize(value);
    }

    private static String legacy(Component value) {
        return value == null ? null : LegacyComponentSerializer.legacySection().serialize(value);
    }

    private static Component bungee(BaseComponent[] value) {
        return value == null ? null : GsonComponentSerializer.gson().deserialize(CraftChatMessage.bungeeToJson(value));
    }
}
