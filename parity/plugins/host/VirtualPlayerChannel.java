// SPDX-License-Identifier: GPL-3.0-only
// Virtual channel design adapted from PatchBukkit (https://github.com/Pumpkin-MC/PatchBukkit).

import io.netty.buffer.ByteBuf;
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
