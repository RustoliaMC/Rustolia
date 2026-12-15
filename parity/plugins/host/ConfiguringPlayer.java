import com.destroystokyo.paper.ClientOption;
import com.destroystokyo.paper.profile.CraftPlayerProfile;
import com.destroystokyo.paper.profile.ProfileProperty;
import io.netty.buffer.ByteBuf;
import io.netty.buffer.Unpooled;
import io.papermc.paper.adventure.PaperAdventure;
import io.papermc.paper.connection.PlayerConfigurationConnection;
import io.papermc.paper.connection.PluginMessageBridgeImpl;
import java.net.InetSocketAddress;
import java.nio.ByteBuffer;
import java.nio.charset.StandardCharsets;
import java.util.Map;
import java.util.Set;
import java.util.UUID;
import java.util.concurrent.CompletableFuture;
import java.util.function.Consumer;
import net.kyori.adventure.audience.Audience;
import net.kyori.adventure.text.Component;
import net.minecraft.network.protocol.common.ClientboundCustomReportDetailsPacket;
import net.minecraft.network.protocol.common.ClientboundDisconnectPacket;
import net.minecraft.network.protocol.common.ClientboundServerLinksPacket;
import net.minecraft.resources.Identifier;
import org.bukkit.NamespacedKey;
import org.bukkit.ServerLinks;
import org.bukkit.craftbukkit.CraftServerLinks;
import org.bukkit.plugin.Plugin;
import org.bukkit.plugin.messaging.StandardMessenger;

/** Before join the connection owns a profile and channel set. No Player exists yet. */
final class ConfiguringPlayer implements PlayerConfigurationConnection, PluginMessageBridgeImpl, Audience {
    private final PlayerChannels host;
    private final PlayerChannels.Session session;
    private final CraftPlayerProfile profile;
    private volatile boolean open = true;

    ConfiguringPlayer(PlayerChannels host, PlayerChannels.Session session, ByteBuffer input) {
        this.host = host;
        this.session = session;
        var uuid = new UUID(input.getLong(), input.getLong());
        profile = new CraftPlayerProfile(uuid, read(input));
        int count = input.getInt();
        if (count < 0 || count > input.remaining() / 12) throw new IllegalArgumentException("Invalid property count");
        for (int i = 0; i < count; i++) {
            String key = read(input), value = read(input), signature = read(input);
            profile.setProperty(new ProfileProperty(key, value, signature.isEmpty() ? null : signature));
        }
        if (input.hasRemaining()) throw new IllegalArgumentException("Trailing profile data");
    }

    private static String read(ByteBuffer in) {
        int n = in.getInt();
        if (n < 0 || n > in.remaining()) throw new IllegalArgumentException("Invalid profile field");
        byte[] value = new byte[n];
        in.get(value);
        return new String(value, StandardCharsets.UTF_8);
    }

    static byte[] encode(Consumer<ByteBuf> writer) {
        ByteBuf buffer = Unpooled.buffer(64, 1024 * 1024);
        try {
            writer.accept(buffer);
            byte[] bytes = new byte[buffer.readableBytes()];
            buffer.readBytes(bytes);
            return bytes;
        } finally {
            buffer.release();
        }
    }

    static byte[] links(ServerLinks links) {
        var entries = ((CraftServerLinks) links).getServerLinks().untrust();
        return encode(b -> ClientboundServerLinksPacket.STREAM_CODEC.encode(b, new ClientboundServerLinksPacket(entries)));
    }

    static byte[] details(Map<String, String> details) {
        return encode(b -> ClientboundCustomReportDetailsPacket.STREAM_CODEC.encode(b, new ClientboundCustomReportDetailsPacket(details)));
    }

    private void check() {
        if (!open) throw new IllegalStateException("Configuration connection closed");
    }

    void finish() { open = false; }
    private PlayerConnections.Connection info() { return host.connections.snapshot(session.id); }
    public boolean isConnected() { return open; }
    public boolean isTransferred() { return info().transferred(); }
    public InetSocketAddress getAddress() { return info().remote(); }
    public InetSocketAddress getClientAddress() { return info().remote(); }
    public InetSocketAddress getVirtualHost() { return info().virtualHost(); }
    public InetSocketAddress getHAProxyAddress() { return null; }
    public Audience getAudience() { return this; }
    public CraftPlayerProfile getProfile() { return profile.clone(); }
    public String getClientBrandName() { return host.connections.brand(session.id); }
    @SuppressWarnings("unchecked")
    public <T> T getClientOption(ClientOption<T> type) { return (T) info().option(type); }

    public void disconnect(Component component) {
        if (!open) return;
        host.send(session.id, 6, "", encode(b -> ClientboundDisconnectPacket.STREAM_CODEC.encode(
            b, new ClientboundDisconnectPacket(PaperAdventure.asVanilla(component)))));
        finish();
    }

    public Set<String> channels() { return session.channels; }
    public Set<String> getListeningPluginChannels() { return Set.copyOf(channels()); }
    public void sendPluginMessage(Plugin plugin, String channel, byte[] data) {
        check();
        StandardMessenger.validatePluginMessage(host.messenger, plugin, channel, data);
        if (channels().contains(channel)) {
            String name = Identifier.parse(StandardMessenger.validateAndCorrectChannel(channel)).toString();
            host.send(session.id, 0, name, data);
        }
    }
    public void storeCookie(NamespacedKey key, byte[] value) { check(); session.store(key, value); }
    public CompletableFuture<byte[]> retrieveCookie(NamespacedKey key) { check(); return session.request(key); }
    public void sendLinks(ServerLinks links) { check(); host.send(session.id, 3, "", links(links)); }
    public void sendReportDetails(Map<String, String> details) { check(); host.send(session.id, 4, "", details(details)); }
    public void transfer(String address, int port) {
        check();
        if (port < 1 || port > 65535 || !host.send(session.id, 5, address, ByteBuffer.allocate(2).putShort((short)port).array()))
            throw new IllegalArgumentException("Invalid transfer destination");
    }
    public void clearChat() { check(); host.send(session.id, 7, "", new byte[0]); }
    // The initial configuration task controls returnToWorld.
    public void completeReconfiguration() {}
}
