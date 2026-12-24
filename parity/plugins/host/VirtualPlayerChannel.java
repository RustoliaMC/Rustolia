// SPDX-License-Identifier: GPL-3.0-only
// Virtual channel design adapted from PatchBukkit (https://github.com/Pumpkin-MC/PatchBukkit).

import io.netty.buffer.ByteBuf;
import io.netty.buffer.ByteBufUtil;
import io.netty.channel.ChannelHandlerContext;
import io.netty.channel.ChannelOutboundHandlerAdapter;
import io.netty.channel.DefaultChannelPromise;
import io.netty.handler.codec.DecoderException;
import io.netty.util.ReferenceCountUtil;
import io.netty.util.concurrent.Promise;
import java.util.List;
import java.util.concurrent.TimeUnit;
import net.minecraft.network.PacketDecoder;
import net.minecraft.network.ProtocolInfo;
import net.minecraft.network.protocol.Packet;
import net.minecraft.network.protocol.game.ClientGamePacketListener;
import net.minecraft.network.protocol.game.ServerGamePacketListener;
import java.util.Set;
import java.util.function.Consumer;
import net.minecraft.network.HandlerNames;
import io.netty.channel.AbstractChannel;
import io.netty.channel.Channel;
import io.netty.channel.ChannelConfig;
import io.netty.channel.ChannelMetadata;
import io.netty.channel.ChannelOutboundBuffer;
import io.netty.channel.ChannelPromise;
import io.netty.channel.DefaultChannelConfig;
import io.netty.channel.EventLoop;
import java.io.IOException;
import java.net.SocketAddress;
import java.util.function.Predicate;

/** Netty transport for one Rust-owned login. Reads enter through the pipeline. */
final class VirtualPlayerChannel extends AbstractChannel {
    static final byte[] UNCHANGED = new byte[0];
    static final int MAX_FRAME = 8 * 1024 * 1024;
    private static final ChannelMetadata METADATA = new ChannelMetadata(false);
    private final ChannelConfig config = new DefaultChannelConfig(this);
    private final SocketAddress remote;
    private final Predicate<ByteBuf> send;
    private volatile boolean open = true;

    VirtualPlayerChannel(Channel parent, SocketAddress remote, Predicate<ByteBuf> send) {
        super(parent);
        this.remote = remote;
        this.send = send;
    }

    private static final String OUTBOUND_CAPTURE = "rustolia_wire_outbound";
    private static final Set<String> BUILTIN_HANDLERS = Set.of(
        OUTBOUND_CAPTURE, "rustolia_login_sink",
        HandlerNames.SPLITTER, HandlerNames.PREPENDER, HandlerNames.DECODER, HandlerNames.ENCODER,
        HandlerNames.INBOUND_CONFIG, HandlerNames.OUTBOUND_CONFIG, HandlerNames.PACKET_HANDLER,
        HandlerNames.UNBUNDLER, HandlerNames.BUNDLER, HandlerNames.COMPRESS, HandlerNames.DECOMPRESS,
        HandlerNames.ENCRYPT, HandlerNames.DECRYPT, HandlerNames.TIMEOUT, HandlerNames.LEGACY_QUERY,
        HandlerNames.LATENCY, "FlowControlHandler#0", "hackfix");
    private Set<String> baselineNames = Set.of();
    private volatile boolean suppressOutbound;
    private volatile boolean intercepting;
    private ProtocolInfo<ServerGamePacketListener> serverbound;
    private ProtocolInfo<ClientGamePacketListener> clientbound;
    private Capture inbound;

    void monitor(Consumer<Boolean> enabled) {
        pipeline().addFirst(OUTBOUND_CAPTURE, new ChannelOutboundHandlerAdapter() {
            @Override public void write(ChannelHandlerContext ctx, Object message, ChannelPromise promise) {
                if (promise instanceof Capture capture) {
                    try {
                        if (message instanceof ByteBuf data && capture.original != null) {
                            capture.bytes = capture(data, capture.original);
                        }
                        promise.trySuccess();
                    } finally {
                        ReferenceCountUtil.release(message);
                    }
                    return;
                }
                if (suppressOutbound) {
                    ReferenceCountUtil.release(message);
                    promise.trySuccess();
                    return;
                }
                ctx.write(message, promise);
            }
        });
        baselineNames = Set.copyOf(pipeline().names());
        closeFuture().addListener(ignored -> {
            if (inbound != null) inbound.trySuccess();
            if (intercepting) enabled.accept(false);
        });
    }

    void setSuppressOutbound(boolean suppress) { this.suppressOutbound = suppress; }

    boolean hasCustomHandlers() {
        for (String name : pipeline().names()) {
            if (!BUILTIN_HANDLERS.contains(name) && !baselineNames.contains(name)) return true;
        }
        return false;
    }

    void refresh(Consumer<Boolean> enabled) {
        boolean custom = hasCustomHandlers();
        if (custom != intercepting) {
            intercepting = custom;
            enabled.accept(custom);
        }
    }

    boolean isIntercepting() { return intercepting; }

    private final class Capture extends DefaultChannelPromise {
        ByteBuf original;
        byte[] bytes;

        Capture(ByteBuf original, Promise<byte[]> result) {
            super(VirtualPlayerChannel.this);
            this.original = original;
            addListener(done -> {
                if (done.isSuccess()) result.trySuccess(bytes);
                else result.tryFailure(done.cause());
            });
            result.addListener(done -> {
                if (inbound == this) inbound = null;
                this.original = null;
            });
        }
    }

    private static byte[] capture(ByteBuf data, ByteBuf original) {
        int length = data.readableBytes();
        if (length == 0 || length > MAX_FRAME) return null;
        if (ByteBufUtil.equals(data, original)) return UNCHANGED;
        var bytes = new byte[length];
        data.getBytes(data.readerIndex(), bytes);
        return bytes;
    }

    void playProtocols(ProtocolInfo<ServerGamePacketListener> serverbound,
                       ProtocolInfo<ClientGamePacketListener> clientbound) {
        this.serverbound = serverbound;
        this.clientbound = clientbound;
        // Keep the NMS decoder and its protocol transitions. Unknown wire
        // frames still belong to the raw handlers and the native reader.
        var decoder = pipeline().get(HandlerNames.DECODER);
        if (decoder != null && decoder.getClass() == PacketDecoder.class) {
            pipeline().replace(HandlerNames.DECODER, HandlerNames.DECODER, new PacketDecoder<>(serverbound) {
                @Override protected void decode(ChannelHandlerContext ctx, ByteBuf input, List<Object> out)
                        throws Exception {
                    int start = input.readerIndex();
                    try {
                        super.decode(ctx, input, out);
                    } catch (DecoderException | IOException invalid) {
                        var pending = inbound;
                        if (pending == null) throw invalid;
                        input.readerIndex(start);
                        pending.bytes = capture(input, pending.original);
                        input.skipBytes(input.readableBytes());
                        pending.trySuccess();
                    }
                }
            });
        }
    }

    // Called by the connection at packet_handler, after all decoded handlers.
    @SuppressWarnings("unchecked")
    void receive(Packet<?> packet) {
        var pending = inbound;
        if (pending == null) return;
        var encoded = alloc().buffer();
        try {
            serverbound.codec().encode(encoded, (Packet<? super ServerGamePacketListener>) packet);
            pending.bytes = capture(encoded, pending.original);
            pending.trySuccess();
        } catch (RuntimeException failure) {
            pending.tryFailure(failure);
        } finally {
            encoded.release();
        }
    }

    private Object outboundMessage(ByteBuf original) {
        var input = original.duplicate();
        try {
            var packet = clientbound.codec().decode(input);
            if (!input.isReadable()) return packet;
            ReferenceCountUtil.release(packet);
        } catch (DecoderException invalid) {
            // Opaque frames can still be edited or dropped by raw handlers.
        }
        return original.copy();
    }

    void intercept(boolean outbound, ByteBuf original, Promise<byte[]> result) {
        var pending = new Capture(original, result);
        if (outbound) {
            writeAndFlush(outboundMessage(original), pending);
        } else {
            if (inbound != null || pipeline().context(HandlerNames.DECODER) == null) {
                pending.trySuccess();
                return;
            }
            inbound = pending;
            pipeline().fireChannelRead(original.copy()).fireChannelReadComplete();
        }
        // An inbound handler can swallow a read without signalling a drop.
        // Allow deferred forwarding without blocking the shared event loop.
        if (!pending.isDone()) {
            eventLoop().schedule(() -> pending.trySuccess(), 250, TimeUnit.MILLISECONDS);
        }
    }

    @Override public ChannelMetadata metadata() { return METADATA; }
    @Override public ChannelConfig config() { return config; }
    @Override public boolean isOpen() { return open; }
    @Override public boolean isActive() { return open && isRegistered(); }
    @Override protected boolean isCompatible(EventLoop loop) { return true; }
    @Override protected SocketAddress localAddress0() { return parent().localAddress(); }
    @Override protected SocketAddress remoteAddress0() { return remote; }
    @Override protected void doBeginRead() {}
    @Override protected void doBind(SocketAddress address) { throw new UnsupportedOperationException(); }
    @Override protected void doDisconnect() { doClose(); }
    @Override protected void doClose() { open = false; }

    @Override protected AbstractUnsafe newUnsafe() {
        return new AbstractUnsafe() {
            @Override public void connect(SocketAddress remote, SocketAddress local,
                                          ChannelPromise promise) {
                promise.setFailure(new UnsupportedOperationException());
            }
        };
    }

    @Override protected void doWrite(ChannelOutboundBuffer outbound) {
        while (outbound.current() != null) {
            if (outbound.current() instanceof ByteBuf packet && send.test(packet)) {
                outbound.remove();
            } else {
                outbound.remove(new IOException("Rust play connection rejected virtual packet"));
            }
        }
    }
}
