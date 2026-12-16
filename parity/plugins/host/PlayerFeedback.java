import io.papermc.paper.adventure.PaperAdventure;
import java.lang.foreign.FunctionDescriptor;
import java.lang.foreign.Linker;
import java.lang.foreign.SymbolLookup;
import java.lang.invoke.MethodHandle;
import java.nio.ByteBuffer;
import java.time.Duration;
import net.kyori.adventure.text.Component;
import net.kyori.adventure.title.Title;
import net.kyori.adventure.title.TitlePart;
import net.md_5.bungee.api.chat.BaseComponent;
import net.minecraft.core.BlockPos;
import org.bukkit.Location;
import org.bukkit.craftbukkit.util.CraftChatMessage;
import org.bukkit.entity.Player;

import static java.lang.foreign.ValueLayout.*;
import static org.mockito.Mockito.*;

/** Client-only presentation. A fake experience update never mutates the
 * live level or the persisted total. A compass points at a block. */
@SuppressWarnings({"deprecation", "removal", "unchecked"})
final class PlayerFeedback {
    private final LiveHost host;
    private final ComponentWriter writer;
    private final MethodHandle compass;
    private final ViewerChanges changes;

    PlayerFeedback(LiveHost host, SymbolLookup symbols) {
        this.host = host;
        changes = new ViewerChanges(symbols);
        writer = new ComponentWriter(symbols, "rustolia_live_feedback", 1024 * 1024);
        compass = Linker.nativeLinker().downcallHandle(symbols.findOrThrow("rustolia_live_compass"),
            FunctionDescriptor.of(JAVA_LONG, JAVA_INT));
    }

    private static int ticks(Duration duration) {
        return duration == null ? -1 : (int) (duration.toMillis() / 50L);
    }

    private Void times(int id, int fadeIn, int stay, int fadeOut) {
        writer.sendBytes(id, 3, ByteBuffer.allocate(12).putInt(fadeIn).putInt(stay).putInt(fadeOut));
        return null;
    }

    private void times(int id, Title.Times times) {
        times(id, ticks(times.fadeIn()), ticks(times.stay()), ticks(times.fadeOut()));
    }

    private Void text(int id, int mode, Component value) {
        writer.send(id, mode, null, value);
        return null;
    }

    private Void bungee(int id, int mode, BaseComponent[] message) {
        if (message != null) text(id, mode, PaperAdventure.asAdventure(CraftChatMessage.bungeeToVanilla(message)));
        return null;
    }

    private Void empty(int id, int mode) {
        writer.sendBytes(id, mode, ByteBuffer.allocate(0));
        return null;
    }

    void attach(Player player, int id) {
        changes.attach(host, player, id);
        new PlayerSounds(writer, id).attach(player);
        when(player.getCompassTarget()).thenAnswer(c -> {
            long packed = (long) compass.invokeExact(id);
            if (packed == Long.MIN_VALUE) return player.getWorld().getSpawnLocation();
            var block = BlockPos.of(packed);
            return new Location(player.getWorld(), block.getX(), block.getY(), block.getZ());
        });
        doAnswer(c -> {
            var location = c.getArgument(0, Location.class);
            if (location == null) throw new IllegalArgumentException("Location cannot be null");
            if (location.getWorld() == null) throw new IllegalArgumentException("Location must have a world");
            int dimension = host.worlds.index(location.getWorld());
            writer.sendBytes(id, 6, ByteBuffer.allocate(24).putInt(dimension)
                .putInt(location.getBlockX()).putInt(location.getBlockY()).putInt(location.getBlockZ())
                .putFloat(location.getYaw()).putFloat(location.getPitch()));
            return null;
        }).when(player).setCompassTarget(nullable(Location.class));
        doCallRealMethod().when(player).sendExperienceChange(anyFloat());
        doAnswer(c -> {
            float progress = c.getArgument(0);
            int level = c.getArgument(1);
            if (!(progress >= 0 && progress <= 1))
                throw new IllegalArgumentException("Experience progress must be between 0.0 and 1.0 (" + progress + ")");
            if (level < 0) throw new IllegalArgumentException("Experience level must not be negative (" + level + ")");
            writer.sendBytes(id, 7, ByteBuffer.allocate(12).putFloat(progress).putInt(level).putInt(player.getTotalExperience()));
            return null;
        }).when(player).sendExperienceChange(anyFloat(), anyInt());
        doAnswer(c -> empty(id, 11)).when(player).showDemoScreen();
        doAnswer(c -> text(id, 0, c.getArgument(0))).when(player).sendActionBar(any(Component.class));
        doCallRealMethod().when(player).sendActionBar(any(net.kyori.adventure.text.ComponentLike.class));
        doCallRealMethod().when(player).sendActionBar(anyChar(), nullable(String.class));
        doAnswer(c -> {
            String message = c.getArgument(0);
            if (message == null || message.isEmpty()) return null;
            return text(id, 0, PaperAdventure.asAdventure(CraftChatMessage.fromStringOrNull(message)));
        }).when(player).sendActionBar(nullable(String.class));
        doAnswer(c -> bungee(id, 0, (BaseComponent[]) c.getRawArguments()[0]))
            .when(player).sendActionBar(any(BaseComponent[].class));
        doAnswer(c -> {
            var title = c.getArgument(0, Title.class);
            if (title.times() != null) times(id, title.times());
            text(id, 2, title.subtitle());
            return text(id, 1, title.title());
        }).when(player).showTitle(any(Title.class));
        doAnswer(c -> {
            var part = c.getArgument(0);
            if (part == null || c.getArgument(1) == null) throw new IllegalArgumentException("Title part and value required");
            if (part == TitlePart.TITLE) return text(id, 1, c.getArgument(1));
            if (part == TitlePart.SUBTITLE) return text(id, 2, c.getArgument(1));
            if (part != TitlePart.TIMES) throw new IllegalArgumentException("Unknown TitlePart");
            times(id, c.getArgument(1, Title.Times.class));
            return null;
        }).when(player).sendTitlePart(nullable(TitlePart.class), any());
        doAnswer(c -> times(id, c.getArgument(0), c.getArgument(1), c.getArgument(2)))
            .when(player).setTitleTimes(anyInt(), anyInt(), anyInt());
        doCallRealMethod().when(player).sendTitle(nullable(String.class), nullable(String.class));
        doAnswer(c -> {
            String title = c.getArgument(0), subtitle = c.getArgument(1);
            times(id, c.getArgument(2), c.getArgument(3), c.getArgument(4));
            if (title != null) text(id, 1, PaperAdventure.asAdventure(CraftChatMessage.fromString(title)[0]));
            if (subtitle != null) text(id, 2, PaperAdventure.asAdventure(CraftChatMessage.fromString(subtitle)[0]));
            return null;
        }).when(player).sendTitle(nullable(String.class), nullable(String.class), anyInt(), anyInt(), anyInt());
        doAnswer(c -> bungee(id, 1, c.getArgument(0))).when(player).showTitle(nullable(BaseComponent[].class));
        doAnswer(c -> bungee(id, 2, c.getArgument(0))).when(player).setSubtitle(nullable(BaseComponent[].class));
        doCallRealMethod().when(player).showTitle(nullable(BaseComponent.class));
        doCallRealMethod().when(player).setSubtitle(nullable(BaseComponent.class));
        doCallRealMethod().when(player).showTitle(nullable(BaseComponent[].class), nullable(BaseComponent[].class),
            anyInt(), anyInt(), anyInt());
        doCallRealMethod().when(player).showTitle(nullable(BaseComponent.class), nullable(BaseComponent.class),
            anyInt(), anyInt(), anyInt());
        doCallRealMethod().when(player).sendTitle(nullable(com.destroystokyo.paper.Title.class));
        doCallRealMethod().when(player).updateTitle(nullable(com.destroystokyo.paper.Title.class));
        doAnswer(c -> empty(id, 4)).when(player).hideTitle();
        doAnswer(c -> empty(id, 4)).when(player).clearTitle();
        doAnswer(c -> empty(id, 5)).when(player).resetTitle();
    }
}
