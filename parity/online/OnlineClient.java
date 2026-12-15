import io.netty.buffer.ByteBuf;
import io.netty.buffer.Unpooled;
import java.io.*;
import java.math.BigInteger;
import java.net.InetSocketAddress;
import java.net.Socket;
import java.nio.file.Files;
import java.nio.file.Path;
import java.nio.file.StandardOpenOption;
import java.util.*;
import java.util.zip.Inflater;
import javax.crypto.Cipher;
import javax.crypto.CipherInputStream;
import javax.crypto.CipherOutputStream;
import net.minecraft.SharedConstants;
import net.minecraft.core.*;
import net.minecraft.network.ConnectionProtocol;
import net.minecraft.network.PacketListener;
import net.minecraft.network.ProtocolInfo;
import net.minecraft.network.RegistryFriendlyByteBuf;
import net.minecraft.network.VarInt;
import net.minecraft.network.protocol.Packet;
import net.minecraft.network.protocol.common.*;
import net.minecraft.network.protocol.configuration.*;
import net.minecraft.network.protocol.game.*;
import net.minecraft.network.protocol.handshake.*;
import net.minecraft.network.protocol.login.*;
import net.minecraft.resources.RegistryDataLoader;
import net.minecraft.resources.ResourceKey;
import net.minecraft.server.Bootstrap;
import net.minecraft.server.RegistryLayer;
import net.minecraft.server.level.ClientInformation;
import net.minecraft.server.packs.resources.ResourceProvider;
import net.minecraft.tags.TagNetworkSerialization.NetworkPayload;
import net.minecraft.util.Crypt;

/** Synthetic client. Never accesses an account or session service. */
public final class OnlineClient {
    private static void check(boolean valid, String reason) {
        if (!valid) throw new AssertionError(reason);
    }

    private static <T extends PacketListener> void send(OutputStream out, ProtocolInfo<T> protocol,
            Packet<? super T> packet, boolean compressed) throws IOException {
        ByteBuf body = Unpooled.buffer();
        ByteBuf frame = Unpooled.buffer();
        try {
            protocol.codec().encode(body, packet);
            check(!compressed || body.readableBytes() < 256, "unexpected large request");
            VarInt.write(frame, body.readableBytes() + (compressed ? 1 : 0));
            if (compressed) frame.writeByte(0);
            frame.writeBytes(body);
            frame.readBytes(out, frame.readableBytes());
            out.flush();
        } finally {
            body.release();
            frame.release();
        }
    }

    private static Packet<?> receive(InputStream in, ProtocolInfo<?> protocol, boolean compressed) throws Exception {
        int length = 0;
        for (int shift = 0; ; shift += 7) {
            if (shift >= 21) throw new IOException("oversized frame");
            int b = in.read();
            if (b == -1) throw new EOFException();
            length |= (b & 127) << shift;
            if (b < 128) break;
        }
        // readNBytes(int) may probe with a zero-sized read, which blocks
        // on CipherInputStream at the boundary between client/server turns.
        byte[] raw = new byte[length];
        new DataInputStream(in).readFully(raw);
        ByteBuf body = Unpooled.wrappedBuffer(raw);
        try {
            if (compressed) {
                int size = VarInt.read(body);
                check(size >= 0 && size <= 8 * 1024 * 1024, "bad size");
                if (size > 0) {
                    var inflater = new Inflater();
                    byte[] output = new byte[size + 1];
                    try {
                        inflater.setInput(raw, body.readerIndex(), body.readableBytes());
                        check(size >= 256 && inflater.inflate(output) == size && inflater.finished()
                            && inflater.getRemaining() == 0, "invalid compressed login");
                    } finally {
                        inflater.end();
                    }
                    body.release();
                    body = Unpooled.wrappedBuffer(output, 0, size);
                } else {
                    check(body.readableBytes() < 256, "missing compression");
                }
            }
            int index = body.readerIndex();
            var packet = protocol.codec().decode(body);
            if (protocol.id() == ConnectionProtocol.PLAY && packet instanceof ClientboundPostEffectsPacket) {
                body.readerIndex(index);
                check(VarInt.read(body) == 83 && VarInt.read(body) == 0, "incorrect empty play post effects frame");
            }
            check(!body.isReadable(), "trailing packet data");
            return packet;
        } finally {
            body.release();
        }
    }

    private static <T> void install(Registry<T> registry, NetworkPayload tags) {
        if (tags != null) registry.prepareTagReload(tags.resolve(registry)).apply();
    }

    private static RegistryAccess configure(InputStream in, OutputStream out) throws Exception {
        var config = ConfigurationProtocols.CLIENTBOUND;
        send(out, ConfigurationProtocols.SERVERBOUND,
            new ServerboundClientInformationPacket(ClientInformation.createDefault()), true);
        check(receive(in, config, true) instanceof ClientboundCustomPayloadPacket, "brand");
        check(receive(in, config, true) instanceof ClientboundUpdateEnabledFeaturesPacket, "features");
        check(((ClientboundSelectKnownPacks)receive(in, config, true)).knownPacks().isEmpty(), "known packs");
        send(out, ConfigurationProtocols.SERVERBOUND, new ServerboundSelectKnownPacks(List.of()), true);

        var entries = new ArrayList<ClientboundRegistryDataPacket>();
        Packet<?> packet;
        while ((packet = receive(in, config, true)) instanceof ClientboundRegistryDataPacket data) {
            entries.add(data);
        }
        var tags = ((ClientboundUpdateTagsPacket)packet).tags();
        var layers = RegistryLayer.createRegistryAccess();
        var builtins = layers.getLayer(RegistryLayer.STATIC);
        builtins.registries().forEach(reg -> install(reg.value(), tags.get(reg.key())));
        Map<ResourceKey<? extends Registry<?>>, RegistryDataLoader.NetworkedRegistryData> data = new HashMap<>();
        for (var entry : entries) {
            var key = entry.registry();
            var payload = new RegistryDataLoader.NetworkedRegistryData(entry.entries(), tags.getOrDefault(key, NetworkPayload.EMPTY));
            check(data.put(key, payload) == null, "duplicate registry");
        }
        check(data.size() == RegistryDataLoader.SYNCHRONIZED_REGISTRIES.size(), "missing registry");
        var world = RegistryDataLoader.load(data, ResourceProvider.EMPTY, builtins.listRegistries().toList(),
            RegistryDataLoader.SYNCHRONIZED_REGISTRIES, Runnable::run).join();
        check(receive(in, config, true) instanceof ClientboundFinishConfigurationPacket, "lost encrypted configuration stream");
        send(out, ConfigurationProtocols.SERVERBOUND, ServerboundFinishConfigurationPacket.INSTANCE, true);
        return layers.replaceFrom(RegistryLayer.WORLD, world).compositeAccess();
    }

    private static void levelInfo(InputStream in, ProtocolInfo<?> game) throws Exception {
        check(receive(in, game, true) instanceof ClientboundInitializeBorderPacket, "border");
        check(receive(in, game, true) instanceof ClientboundSetTimePacket time && !time.clockUpdates().isEmpty(), "clocks");
        check(receive(in, game, true) instanceof ClientboundSetDefaultSpawnPositionPacket, "spawn");
        for (var type : List.of(ClientboundGameEventPacket.START_RAINING, ClientboundGameEventPacket.RAIN_LEVEL_CHANGE,
                ClientboundGameEventPacket.THUNDER_LEVEL_CHANGE, ClientboundGameEventPacket.LEVEL_CHUNKS_LOAD_START)) {
            check(receive(in, game, true) instanceof ClientboundGameEventPacket event
                && event.getEvent() == type && event.getParam() == 0, "level events");
        }
        check(receive(in, game, true) instanceof ClientboundTickingStatePacket, "ticking state");
    }

    private static void join(InputStream in, OutputStream out, com.mojang.authlib.GameProfile user) throws Exception {
        var decorator = RegistryFriendlyByteBuf.decorator(configure(in, out));
        var game = GameProtocols.CLIENTBOUND_TEMPLATE.bind(decorator);
        var server = GameProtocols.SERVERBOUND_TEMPLATE.bind(decorator, new GameProtocols.Context() {
            public boolean hasInfiniteMaterials() { return true; }
            public boolean canUseCommandBlocks() { return false; }
        });
        var login = (ClientboundLoginPacket)receive(in, game, true);
        check(login.onlineMode() && login.commonPlayerSpawnInfo().dimensionType().value().height() == 384,
            "online game mode and dimension");
        check(receive(in, game, true) instanceof ClientboundChangeDifficultyPacket, "difficulty");
        check(receive(in, game, true) instanceof ClientboundPlayerAbilitiesPacket, "abilities");
        check(receive(in, game, true) instanceof ClientboundSetHeldSlotPacket held && held.slot() == 0, "selection");
        check(receive(in, game, true) instanceof ClientboundEntityEventPacket level && level.getEventId() == 28, "permissions");
        check(receive(in, game, true) instanceof ClientboundCommandsPacket, "commands");
        var teleport = (ClientboundPlayerPositionPacket)receive(in, game, true);
        var change = teleport.change();
        var pos = change.position();
        send(out, server, new ServerboundAcceptTeleportationPacket(teleport.id(), pos.x, pos.y, pos.z,
            change.yRot(), change.xRot()), true);
        levelInfo(in, game);
        check(receive(in, game, true) instanceof ClientboundSetChunkCacheRadiusPacket, "radius");
        check(receive(in, game, true) instanceof ClientboundSetSimulationDistancePacket, "simulation distance");
        check(receive(in, game, true) instanceof ClientboundSetChunkCacheCenterPacket, "center");
        var info = (ClientboundPlayerInfoUpdatePacket)receive(in, game, true);
        var entry = info.entries().getFirst();
        check(entry.profileId().equals(user.id()) && entry.profile().name().equals(user.name())
            && entry.profile().properties().equals(user.properties()), "online identity lost at join");
        levelInfo(in, game);
        check(receive(in, game, true) instanceof ClientboundPostEffectsPacket effects && effects.postEffects().isEmpty(),
            "online login post effects");
        check(receive(in, game, true) instanceof ClientboundChunkBatchStartPacket, "batch start");
        for (int i = 0; i < 25; ++i) {
            check(receive(in, game, true) instanceof ClientboundLevelChunkWithLightPacket, "missing chunk");
        }
        check(((ClientboundChunkBatchFinishedPacket)receive(in, game, true)).batchSize() == 25, "batch size");
        send(out, server, new ServerboundChunkBatchReceivedPacket(10.0f), true);
        send(out, server, new ServerboundPlayerLoadedPacket(), true);
    }

    @SuppressWarnings("deprecation") // Public handshake constructor in the server mappings.
    public static void main(String[] args) throws Exception {
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        try (Socket socket = new Socket()) {
            int port = Integer.parseInt(args[0]);
            socket.connect(new InetSocketAddress("127.0.0.1", port), 3000);
            socket.setSoTimeout(15000);
            socket.setTcpNoDelay(true);
            var in = socket.getInputStream();
            var out = socket.getOutputStream();
            int version = SharedConstants.getCurrentVersion().protocolVersion();
            check(version == 777, "protocol version");
            send(out, HandshakeProtocols.SERVERBOUND, new ClientIntentionPacket(version, "localhost", port, ClientIntent.LOGIN), false);
            send(out, LoginProtocols.SERVERBOUND, new ServerboundHelloPacket("OnlineProbe", UUID.randomUUID()), false);
            var hello = (ClientboundHelloPacket)receive(in, LoginProtocols.CLIENTBOUND, false);
            check(hello.shouldAuthenticate() && hello.getChallenge().length == 4 && hello.getServerId().isEmpty(),
                "incorrect challenge");
            var secret = Crypt.generateSecretKey();
            var key = hello.getPublicKey();
            var digest = new BigInteger(Crypt.digestData(hello.getServerId(), key, secret)).toString(16);
            // The Rust fake verifier consumes the expected digest exactly once.
            Files.writeString(Path.of(args[1]), digest, StandardOpenOption.CREATE_NEW);
            send(out, LoginProtocols.SERVERBOUND, new ServerboundKeyPacket(secret, key, hello.getChallenge()), false);
            in = new CipherInputStream(in, Crypt.getCipher(Cipher.DECRYPT_MODE, secret));
            out = new CipherOutputStream(out, Crypt.getCipher(Cipher.ENCRYPT_MODE, secret));
            var compression = (ClientboundLoginCompressionPacket)receive(in, LoginProtocols.CLIENTBOUND, false);
            check(compression.getCompressionThreshold() == 256, "threshold");
            var login = (ClientboundLoginFinishedPacket)receive(in, LoginProtocols.CLIENTBOUND, true);
            var user = login.gameProfile();
            check(user.name().equals("OnlineProbe") && user.id().equals(UUID.fromString("00112233-4455-4677-8899-aabbccddeeff")),
                "server did not use the verifier identity");
            var property = user.properties().get("fixture").iterator().next();
            check(property.value().equals("x".repeat(512)) && property.signature().equals("synthetic"),
                "profile property mismatch");
            send(out, LoginProtocols.SERVERBOUND, ServerboundLoginAcknowledgedPacket.INSTANCE, true);
            join(in, out, user);
        }
        Bootstrap.realStdoutPrintln("TRACE authenticated synthetic profile, online join and 25 chunks");
    }
}
