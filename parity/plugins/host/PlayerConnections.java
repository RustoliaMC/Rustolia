import com.destroystokyo.paper.ClientOption;
import com.destroystokyo.paper.PaperSkinParts;
import java.lang.foreign.FunctionDescriptor;
import java.lang.foreign.Linker;
import java.lang.foreign.SymbolLookup;
import java.lang.invoke.MethodHandle;
import java.net.InetAddress;
import java.net.InetSocketAddress;
import java.nio.ByteBuffer;
import java.nio.charset.StandardCharsets;
import java.util.Locale;
import java.util.Objects;
import net.kyori.adventure.translation.Translator;
import org.bukkit.GameMode;
import org.bukkit.entity.Entity;
import org.bukkit.entity.Player;
import org.bukkit.inventory.MainHand;

import static java.lang.foreign.ValueLayout.*;
import static org.mockito.Mockito.*;

/** Address and options belong to a particular connection, never to an
 * offline profile. Read current settings in a single native snapshot. */
final class PlayerConnections {
    private final LiveHost host;
    private final MethodHandle read, transfer, camera;

    PlayerConnections(LiveHost host, SymbolLookup symbols) {
        this.host = host;
        var linker = Linker.nativeLinker();
        read = linker.downcallHandle(symbols.findOrThrow("rustolia_live_client_info"),
            FunctionDescriptor.of(JAVA_LONG, JAVA_INT, JAVA_INT, JAVA_INT));
        transfer = linker.downcallHandle(symbols.findOrThrow("rustolia_live_transfer_server"),
            FunctionDescriptor.of(JAVA_INT, JAVA_INT, JAVA_INT, JAVA_INT, JAVA_LONG, JAVA_INT));
        camera = linker.downcallHandle(symbols.findOrThrow("rustolia_live_spectator_target"),
            FunctionDescriptor.of(JAVA_INT, JAVA_INT, JAVA_INT));
    }

    record Connection(InetSocketAddress remote, InetSocketAddress virtualHost,
                              int protocol, int latency, int viewDistance, boolean transferred,
                              int chatVisibility, boolean colors, int skin, MainHand hand,
                              boolean filtering, boolean listings, int particles, String language) {
        Object option(ClientOption<?> key) {
            if (key == ClientOption.SKIN_PARTS) return new PaperSkinParts(skin);
            if (key == ClientOption.CHAT_COLORS_ENABLED) return colors;
            if (key == ClientOption.CHAT_VISIBILITY) return ClientOption.ChatVisibility.values()[chatVisibility];
            if (key == ClientOption.LOCALE) return language;
            if (key == ClientOption.MAIN_HAND) return hand;
            if (key == ClientOption.VIEW_DISTANCE) return viewDistance;
            if (key == ClientOption.TEXT_FILTERING_ENABLED) return filtering;
            if (key == ClientOption.ALLOW_SERVER_LISTINGS) return listings;
            if (key == ClientOption.PARTICLE_VISIBILITY) return ClientOption.ParticleVisibility.values()[particles];
            throw new RuntimeException("Unknown settings type");
        }
    }

    private byte[] read(int id, int mode) throws Throwable {
        long length = (long) read.invokeExact(id, mode, -1);
        if (length < 0) return null;
        if (length > 2 * 65536 + 64) throw new IllegalStateException("Invalid client snapshot");
        var bytes = new byte[(int) length];
        for (int i = 0; i < bytes.length; i += 8) {
            long word = (long) read.invokeExact(id, mode, i);
            for (int n = 0; n < Math.min(8, bytes.length - i); n++)
                bytes[i + n] = (byte) (word >>> (56 - 8 * n));
        }
        return bytes;
    }

    private static String text(ByteBuffer data) {
        byte[] value = new byte[Short.toUnsignedInt(data.getShort())];
        data.get(value);
        return new String(value, StandardCharsets.UTF_8);
    }

    String brand(int id) {
        try {
            var value = read(id, 2);
            return value == null ? null : new String(value, StandardCharsets.UTF_8);
        } catch (Throwable e) { throw new IllegalStateException(e); }
    }

    Connection snapshot(int id) {
        try { return connection(id); }
        catch (Throwable e) { throw new IllegalStateException(e); }
    }

    private Connection connection(int id) throws Throwable {
        var bytes = read(id, 0);
        if (bytes == null) throw new IllegalStateException("No player connection");
        var data = ByteBuffer.wrap(bytes);
        var address = new byte[Byte.toUnsignedInt(data.get())];
        data.get(address);
        var remote = new InetSocketAddress(InetAddress.getByAddress(address), Short.toUnsignedInt(data.getShort()));
        int port = Short.toUnsignedInt(data.getShort());
        int protocol = data.getInt(), latency = data.getInt(), distance = data.getInt();
        boolean moved = data.get() != 0;
        int chat = Byte.toUnsignedInt(data.get());
        boolean colors = data.get() != 0;
        int skin = Byte.toUnsignedInt(data.get());
        var hand = data.get() == 0 ? MainHand.LEFT : MainHand.RIGHT;
        boolean filter = data.get() != 0, listings = data.get() != 0;
        int particles = Byte.toUnsignedInt(data.get());
        var language = text(data);
        // The handshake has already removed a trailing dot and FML suffix.
        var virtual = InetSocketAddress.createUnresolved(text(data), port);
        return new Connection(remote, virtual, protocol, latency, distance, moved,
            chat, colors, skin, hand, filter, listings, particles, language);
    }

    private boolean send(int id, String address, int port) throws Throwable {
        if (port <= 0 || port > 65535 || address.length() > 32767) return false;
        var bytes = address.getBytes(StandardCharsets.UTF_8);
        for (int i = 0; i < bytes.length; i += 8) {
            long word = 0;
            int count = Math.min(8, bytes.length - i);
            for (int n = 0; n < count; n++) word |= Byte.toUnsignedLong(bytes[i + n]) << (56 - 8 * n);
            if ((int) transfer.invokeExact(id, port, i, word, count) != 1) return false;
        }
        return (int) transfer.invokeExact(id, port, bytes.length, 0L, 0) == 1;
    }

    @SuppressWarnings({"unchecked", "deprecation", "removal"})
    void attach(Player player, int id) {
        when(player.getClientBrandName()).thenAnswer(c -> {
            var bytes = read(id, 2);
            return bytes == null ? null : new String(bytes, StandardCharsets.UTF_8);
        });
        when(player.getAddress()).thenAnswer(c -> connection(id).remote());
        when(player.getSocketAddress()).thenAnswer(c -> connection(id).remote());
        when(player.getVirtualHost()).thenAnswer(c -> connection(id).virtualHost());
        when(player.getProtocolVersion()).thenAnswer(c -> connection(id).protocol());
        when(player.isTransferred()).thenAnswer(c -> connection(id).transferred());
        when(player.getPing()).thenAnswer(c -> connection(id).latency());
        when(player.getMainHand()).thenAnswer(c -> connection(id).hand());
        when(player.getLocale()).thenAnswer(c -> connection(id).language());
        when(player.locale()).thenAnswer(c -> Objects.requireNonNullElse(Translator.parseLocale(connection(id).language()), Locale.US));
        when(player.isAllowingServerListings()).thenAnswer(c -> connection(id).listings());
        doAnswer(c -> connection(id).option(c.getArgument(0))).when(player).getClientOption(nullable(ClientOption.class));
        doAnswer(c -> {
            if (!send(id, c.getArgument(0), c.getArgument(1))) throw new IllegalStateException("Cannot transfer this connection");
            return null;
        }).when(player).transfer(nullable(String.class), anyInt());
        when(player.getSpectatorTarget()).thenAnswer(c -> {
            var pending = SpectatorEvents.pending(player);
            if (pending != null) return pending == player ? null : pending;
            return SpectatorEvents.target(host, player, read(id, 1));
        });
        doAnswer(c -> {
            if (player.getGameMode() != GameMode.SPECTATOR)
                throw new IllegalArgumentException("Player must be in spectator mode");
            Entity other = c.getArgument(0);
            if (other != null && other != player) {
                if (other instanceof Player peer) {
                    if (host.onlinePlayers().stream().noneMatch(candidate -> candidate == peer)) return null;
                } else if (!host.ownsEntity(other) || other.getWorld() != player.getWorld()) return null;
            }
            int target = other == null || other == player ? 0 : other.getEntityId();
            int accepted = (int) camera.invokeExact(id, target);
            if (accepted < 0) throw new IllegalStateException("Spectator target unavailable");
            return null;
        }).when(player).setSpectatorTarget(nullable(Entity.class));
    }
}
