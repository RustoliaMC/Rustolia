// SPDX-License-Identifier: GPL-3.0-only
// Virtual channel design adapted from PatchBukkit (https://github.com/Pumpkin-MC/PatchBukkit).

import com.mojang.authlib.GameProfile;
import io.netty.buffer.ByteBuf;
import io.netty.channel.ChannelDuplexHandler;
import io.netty.channel.ChannelFuture;
import io.netty.channel.ChannelHandlerContext;
import io.netty.channel.ChannelInboundHandlerAdapter;
import io.netty.channel.ChannelPipeline;
import io.netty.channel.DefaultEventLoop;
import io.netty.channel.embedded.EmbeddedChannel;
import io.netty.util.ReferenceCountUtil;
import io.papermc.paper.network.ChannelInitializeListenerHolder;
import java.lang.foreign.Arena;
import java.lang.foreign.FunctionDescriptor;
import java.lang.foreign.Linker;
import java.lang.foreign.MemorySegment;
import java.lang.foreign.SymbolLookup;
import java.lang.invoke.MethodHandle;
import java.lang.invoke.MethodHandles;
import java.net.SocketAddress;
import java.util.List;
import java.util.concurrent.ConcurrentHashMap;
import java.util.concurrent.TimeUnit;
import java.util.logging.Level;
import java.util.logging.Logger;
import net.minecraft.SharedConstants;
import net.minecraft.network.Connection;
import net.minecraft.network.HandlerNames;
import net.minecraft.network.RegistryFriendlyByteBuf;
import net.minecraft.network.UnconfiguredPipelineHandler;
import net.minecraft.network.Utf8String;
import net.minecraft.network.VarInt;
import net.minecraft.network.protocol.PacketFlow;
import net.minecraft.network.protocol.game.GameProtocols;
import net.minecraft.server.network.CommonListenerCookie;
import net.minecraft.server.network.ServerConnectionListener;
import net.minecraft.server.network.ServerGamePacketListenerImpl;
import net.minecraft.server.network.TextFilter;
import org.bukkit.craftbukkit.CraftRegistry;
import org.bukkit.craftbukkit.CraftServer;
import org.bukkit.craftbukkit.entity.CraftPlayer;

import static java.lang.foreign.ValueLayout.*;
import static org.mockito.Mockito.*;

final class VirtualChannelManager implements AutoCloseable {
    private static final int MAX_PACKET = 1024 * 1024;
    private static final long WARNING_INTERVAL = TimeUnit.SECONDS.toNanos(10);
    private static final Logger LOGGER = Logger.getLogger("Rustolia");
    private static final String LOGIN_SINK = "rustolia_login_sink";
    private final ServerConnectionListener listener;
    private final EmbeddedChannel serverChannel;
    private final DefaultEventLoop loop = new DefaultEventLoop(
        Thread.ofPlatform().daemon().name("Rustolia virtual Netty").factory());
    private final MethodHandle send, setInterceptor, rewrite;
    private final MemorySegment callback;
    private final ConcurrentHashMap<Integer, VirtualPlayerChannel> players = new ConcurrentHashMap<>();
    private final Object scratchLock = new Object();
    private final Arena scratchArena;
    private MemorySegment scratch = MemorySegment.NULL;
    private final Object warningLock = new Object();
    private int initialWarnings;
    private long lastWarning;
    private long suppressedWarnings;

    @SuppressWarnings("unchecked")
    VirtualChannelManager(CraftServer craft, SymbolLookup symbols, Arena arena) throws ReflectiveOperationException {
        send = Linker.nativeLinker().downcallHandle(symbols.findOrThrow("rustolia_live_virtual_packet"),
            FunctionDescriptor.of(JAVA_INT, JAVA_INT, ADDRESS, JAVA_INT));
        var linker = Linker.nativeLinker();
        setInterceptor = linker.downcallHandle(symbols.findOrThrow("rustolia_live_virtual_intercept"),
            FunctionDescriptor.of(JAVA_INT, JAVA_INT, ADDRESS));
        rewrite = linker.downcallHandle(symbols.findOrThrow("rustolia_live_virtual_rewrite"),
            FunctionDescriptor.of(JAVA_INT, ADDRESS, JAVA_INT));
        var signature = FunctionDescriptor.of(JAVA_INT, JAVA_INT, JAVA_INT, JAVA_INT, ADDRESS, JAVA_INT);
        callback = linker.upcallStub(MethodHandles.lookup().findVirtual(VirtualChannelManager.class,
            "intercept", signature.toMethodType()).bindTo(this), signature, arena);
        var server = craft.getServer();
        var consoleField = CraftServer.class.getDeclaredField("console");
        consoleField.setAccessible(true);
        consoleField.set(craft, server);
        var serverField = net.minecraft.server.MinecraftServer.class.getDeclaredField("SERVER");
        serverField.setAccessible(true);
        serverField.set(null, server);
        doCallRealMethod().when(server).getConnection();
        listener = server.getConnection();
        var connectionField = net.minecraft.server.MinecraftServer.class.getDeclaredField("connection");
        connectionField.setAccessible(true);
        connectionField.set(server, listener);
        var channels = ServerConnectionListener.class.getDeclaredField("channels");
        channels.setAccessible(true);
        // This parent exposes the same accept notification as a server channel.
        serverChannel = new EmbeddedChannel() {
            @Override protected void handleInboundMessage(Object message) {
                ReferenceCountUtil.release(message);
            }
        };
        ((List<ChannelFuture>) channels.get(listener)).add(serverChannel.newSucceededFuture());
        server.server = craft;
        scratchArena = Arena.ofShared();
        loop.scheduleWithFixedDelay(() -> players.forEach((id, channel) -> channel.refresh(active -> enable(id, active))),
            250, 250, TimeUnit.MILLISECONDS);
    }

    void attach(CraftPlayer player, SocketAddress remote) {
        int id = player.getEntityId();
        var channel = new VirtualPlayerChannel(serverChannel, remote, packet -> send(id, packet));
        var handle = player.getHandle();
        doReturn(TextFilter.DUMMY).when(handle).getTextFilter();
        boolean transferred = player.isTransferred();
        loop.submit(() -> {
            var connection = new Connection(PacketFlow.SERVERBOUND);
            var pipeline = channel.pipeline();
            try {
                configure(pipeline, connection);
                channel.monitor(active -> enable(id, active));
                // Packet plugins must install their initializers before channelRegistered fires.
                serverChannel.writeInbound(channel);
                loop.register(channel).syncUninterruptibly();
                ChannelInitializeListenerHolder.callListeners(channel);
                var server = listener.getServer();
                var game = new ServerGamePacketListenerImpl(server, connection, handle,
                    CommonListenerCookie.createInitial(handle.getGameProfile(), transferred));
                var registries = RegistryFriendlyByteBuf.decorator(CraftRegistry.getMinecraftRegistry());
                connection.setupInboundProtocol(GameProtocols.SERVERBOUND_TEMPLATE.bind(registries, new GameProtocols.Context() {
                    @Override public boolean hasInfiniteMaterials() { return false; }
                    @Override public boolean canUseCommandBlocks() { return false; }
                }), game);
                connection.setupOutboundProtocol(GameProtocols.CLIENTBOUND_TEMPLATE.bind(registries));
                if (channel.hasCustomHandlers()) {
                    int protocolVersion = player.getProtocolVersion();
                    if (protocolVersion <= 0) protocolVersion = SharedConstants.getProtocolVersion();
                    simulateLoginLifecycle(channel, handle.getGameProfile(), protocolVersion);
                }
                listener.getConnections().add(connection);
                channel.closeFuture().addListener(ignored -> listener.getConnections().remove(connection));
                players.put(id, channel);
                channel.closeFuture().addListener(ignored -> players.remove(id, channel));
                channel.refresh(active -> enable(id, active));
            } catch (Throwable failure) {
                if (channel.isRegistered()) channel.close();
                else channel.unsafe().closeForcibly();
                throw failure;
            }
        }).syncUninterruptibly();
    }

    private static void simulateLoginLifecycle(VirtualPlayerChannel channel, GameProfile profile, int protocolVersion) {
        // Rust has already completed login. Replay the transitions for packet plugins only.
        var pipeline = channel.pipeline();
        channel.setSuppressOutbound(true);
        try {
            String before = pipeline.context(HandlerNames.DECODER) != null
                ? HandlerNames.DECODER : HandlerNames.PACKET_HANDLER;
            pipeline.addBefore(before, LOGIN_SINK, new ChannelInboundHandlerAdapter() {
                @Override public void channelRead(ChannelHandlerContext ctx, Object message) {
                    ReferenceCountUtil.release(message);
                }
            });

            var handshake = VarInt.write(channel.alloc().buffer(), 0x00);
            VarInt.write(handshake, protocolVersion);
            Utf8String.write(handshake, "127.0.0.1", 255);
            handshake.writeShort(25565);
            VarInt.write(handshake, 2); // Login intention
            pipeline.fireChannelRead(handshake);

            var loginSuccess = VarInt.write(channel.alloc().buffer(), 0x02);
            loginSuccess.writeLong(profile.id().getMostSignificantBits());
            loginSuccess.writeLong(profile.id().getLeastSignificantBits());
            Utf8String.write(loginSuccess, profile.name(), 16);
            VarInt.write(loginSuccess, 0); // Profile properties
            loginSuccess.writeLong(0L).writeLong(0L); // Session UUID
            channel.writeAndFlush(loginSuccess);

            pipeline.fireChannelRead(VarInt.write(channel.alloc().buffer(1), 0x03)); // Login acknowledged
            channel.writeAndFlush(VarInt.write(channel.alloc().buffer(1), 0x03)); // Finish configuration
            pipeline.fireChannelRead(VarInt.write(channel.alloc().buffer(1), 0x03)); // Configuration acknowledged
        } finally {
            try {
                if (pipeline.context(LOGIN_SINK) != null) pipeline.remove(LOGIN_SINK);
            } finally {
                channel.setSuppressOutbound(false);
            }
        }
    }

    private static void configure(ChannelPipeline pipeline, Connection connection) {
        Connection.configureSerialization(pipeline, PacketFlow.SERVERBOUND, false, null);
        // Virtual I/O starts after frame decoding and ends before frame encoding.
        pipeline.replace(HandlerNames.SPLITTER, HandlerNames.SPLITTER, new ChannelInboundHandlerAdapter());
        pipeline.replace(HandlerNames.PREPENDER, HandlerNames.PREPENDER, new ChannelDuplexHandler());
        pipeline.replace(HandlerNames.DECODER, HandlerNames.INBOUND_CONFIG, new UnconfiguredPipelineHandler.Inbound());
        connection.configurePacketHandler(pipeline);
        pipeline.addBefore(HandlerNames.PACKET_HANDLER, "rustolia_virtual_inbound", new ChannelInboundHandlerAdapter() {
            @Override public void channelRead(ChannelHandlerContext ctx, Object message) {
                // Rust owns gameplay. An injected read can traverse Netty handlers
                // without invoking the headless NMS gameplay listener.
                ReferenceCountUtil.release(message);
            }
        });
    }

    void detach(CraftPlayer player) {
        var game = player.getHandle().connection;
        if (game != null) game.connection.channel.close();
    }

    private void enable(int id, boolean active) {
        try {
            MemorySegment target = active ? callback : MemorySegment.NULL;
            int ignored = (int) setInterceptor.invokeExact(id, target);
        } catch (Throwable failure) {
            Logger.getLogger("Rustolia").log(Level.WARNING, "Virtual packet interception registration failed", failure);
        }
    }

    private int intercept(int id, int outbound, int packetId, MemorySegment data, int length) {
        try {
            var channel = players.get(id);
            if (channel == null || !channel.isActive()) return -1;
            if (length < 0 || length > VirtualPlayerChannel.MAX_FRAME) return -1;
            byte[] frame = interceptOnLoop(channel, outbound != 0, packetId, data, length);
            if (frame == VirtualPlayerChannel.UNCHANGED) return -1;
            if (frame == null) return 0;
            synchronized (scratchLock) {
                if (!scratchArena.scope().isAlive()) return -1;
                var bytes = scratch(frame.length);
                bytes.copyFrom(MemorySegment.ofArray(frame));
                return (int) rewrite.invokeExact(bytes, frame.length);
            }
        } catch (Throwable failure) {
            if (failure instanceof InterruptedException) Thread.currentThread().interrupt();
            warnPipelineFailure(failure);
            return -1;
        }
    }

    private byte[] interceptOnLoop(VirtualPlayerChannel channel, boolean outbound, int packetId,
                                   MemorySegment data, int length) throws Throwable {
        var request = loop.<byte[]>newPromise();
        var original = channel.alloc().directBuffer(VarInt.getByteSize(packetId) + length);
        boolean submitted = false;
        try {
            // The native payload is only valid during the upcall. Keep a private
            // snapshot for comparison even if the plugin edits its frame in place.
            VarInt.write(original, packetId);
            if (length > 0) original.writeBytes(data.reinterpret(length).asByteBuffer());
            if (loop.inEventLoop()) return channel.intercept(outbound, original);
            loop.execute(() -> {
                try {
                    if (request.setUncancellable()) request.setSuccess(channel.intercept(outbound, original));
                } catch (Throwable failure) {
                    request.setFailure(failure);
                } finally {
                    original.release();
                }
            });
            submitted = true;
            try {
                if (!request.await(5, TimeUnit.SECONDS)) {
                    request.cancel(false);
                    return VirtualPlayerChannel.UNCHANGED;
                }
            } catch (InterruptedException failure) {
                request.cancel(false);
                throw failure;
            }
            if (!request.isSuccess()) throw request.cause();
            return request.getNow();
        } finally {
            if (!submitted) original.release();
        }
    }

    private void warnPipelineFailure(Throwable failure) {
        long suppressed;
        synchronized (warningLock) {
            long now = System.nanoTime();
            if (initialWarnings < 5) {
                initialWarnings++;
            } else if (now - lastWarning < WARNING_INTERVAL) {
                suppressedWarnings++;
                return;
            }
            lastWarning = now;
            suppressed = suppressedWarnings;
            suppressedWarnings = 0;
        }
        String message = "Virtual packet pipeline failed";
        if (suppressed > 0) message += " (" + suppressed + " warnings suppressed)";
        LOGGER.log(Level.WARNING, message, failure);
    }

    // Call with scratchLock held through the downcall. Geometric growth keeps
    // all allocations in the shared arena bounded until the manager closes.
    private MemorySegment scratch(int size) {
        if (scratch.byteSize() < size) {
            int capacity = Math.max(4096, Integer.highestOneBit(size - 1) << 1);
            scratch = scratchArena.allocate(capacity);
        }
        return scratch.asSlice(0, size);
    }

    private boolean send(int id, ByteBuf packet) {
        int size = packet.readableBytes();
        if (size == 0 || size > MAX_PACKET) return false;
        try {
            synchronized (scratchLock) {
                if (!scratchArena.scope().isAlive()) return false;
                var bytes = scratch(size);
                packet.getBytes(packet.readerIndex(), bytes.asByteBuffer());
                return (int) send.invokeExact(id, bytes, size) == 1;
            }
        } catch (RuntimeException | Error failure) {
            throw failure;
        } catch (Throwable failure) {
            throw new IllegalStateException(failure);
        }
    }

    @Override public void close() {
        loop.shutdownGracefully(0, 5, TimeUnit.SECONDS).syncUninterruptibly();
        try {
            serverChannel.finishAndReleaseAll();
        } finally {
            synchronized (scratchLock) {
                if (scratchArena.scope().isAlive()) scratchArena.close();
            }
        }
    }
}
