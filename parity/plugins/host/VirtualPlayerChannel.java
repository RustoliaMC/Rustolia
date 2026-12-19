// SPDX-License-Identifier: GPL-3.0-only
// Virtual channel design adapted from PatchBukkit (https://github.com/Pumpkin-MC/PatchBukkit).

import io.netty.buffer.ByteBuf;
import io.netty.buffer.ByteBufUtil;
import io.netty.channel.ChannelHandlerContext;
import io.netty.channel.ChannelInboundHandlerAdapter;
import io.netty.channel.ChannelOutboundHandlerAdapter;
import io.netty.channel.DefaultChannelPromise;
import io.netty.util.ReferenceCountUtil;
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

    private static final String INBOUND_CAPTURE = "rustolia_wire_inbound";
    private static final String OUTBOUND_CAPTURE = "rustolia_wire_outbound";
    private static final Set<String> BUILTIN_HANDLERS = Set.of(
        OUTBOUND_CAPTURE, INBOUND_CAPTURE, "rustolia_virtual_inbound", "rustolia_login_sink",
        HandlerNames.SPLITTER, HandlerNames.PREPENDER, HandlerNames.DECODER, HandlerNames.ENCODER,
        HandlerNames.INBOUND_CONFIG, HandlerNames.OUTBOUND_CONFIG, HandlerNames.PACKET_HANDLER,
        HandlerNames.UNBUNDLER, HandlerNames.BUNDLER, HandlerNames.COMPRESS, HandlerNames.DECOMPRESS,
        HandlerNames.ENCRYPT, HandlerNames.DECRYPT, HandlerNames.TIMEOUT, HandlerNames.LEGACY_QUERY,
        HandlerNames.LATENCY, "FlowControlHandler#0", "hackfix");
    private Set<String> baselineNames = Set.of();
    private volatile boolean suppressOutbound;
    private volatile boolean intercepting;
    private boolean capturingInbound;
    private byte[] inbound;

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
            if (intercepting) enabled.accept(false);
        });
    }

    void setSuppressOutbound(boolean suppress) { this.suppressOutbound = suppress; }

    boolean hasCustomHandlers() {
        return pipeline().toMap().keySet().stream()
            .anyMatch(name -> !BUILTIN_HANDLERS.contains(name) && !baselineNames.contains(name));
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

        Capture(ByteBuf original) {
            super(VirtualPlayerChannel.this);
            this.original = original;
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

    byte[] intercept(boolean outbound, ByteBuf original) {
        if (outbound) {
            var capture = new Capture(original);
            try {
                // PacketEncoder passes already encoded ByteBufs through unchanged.
                writeAndFlush(original.copy(), capture);
                if (capture.cause() != null) throw new IllegalStateException("Virtual outbound write failed", capture.cause());
                return capture.bytes;
            } finally {
                // A handler may forward the write after synchronous interception has ended.
                capture.original = null;
            }
        }
        var pipeline = pipeline();
        if (pipeline.context(HandlerNames.DECODER) == null) return null;
        // Insert at the point where the native decoder would see the final bytes.
        pipeline.addBefore(HandlerNames.DECODER, INBOUND_CAPTURE, new ChannelInboundHandlerAdapter() {
            @Override public void channelRead(ChannelHandlerContext ctx, Object message) {
                if (message instanceof ByteBuf data && capturingInbound) inbound = capture(data, original);
                ReferenceCountUtil.release(message);
            }
        });
        capturingInbound = true;
        try {
            pipeline.fireChannelRead(original.copy()).fireChannelReadComplete();
            return inbound;
        } finally {
            capturingInbound = false;
            inbound = null;
            if (pipeline.context(INBOUND_CAPTURE) != null) pipeline.remove(INBOUND_CAPTURE);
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
