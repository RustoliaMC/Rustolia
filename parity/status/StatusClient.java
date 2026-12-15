import io.netty.buffer.ByteBuf;
import io.netty.buffer.Unpooled;
import java.net.InetSocketAddress;
import java.net.Socket;
import net.minecraft.SharedConstants;
import net.minecraft.network.PacketListener;
import net.minecraft.network.ProtocolInfo;
import net.minecraft.network.VarInt;
import net.minecraft.network.protocol.Packet;
import net.minecraft.network.protocol.handshake.ClientIntent;
import net.minecraft.network.protocol.handshake.ClientIntentionPacket;
import net.minecraft.network.protocol.handshake.HandshakeProtocols;
import net.minecraft.network.protocol.ping.ClientboundPongResponsePacket;
import net.minecraft.network.protocol.ping.ServerboundPingRequestPacket;
import net.minecraft.network.protocol.status.ClientboundStatusResponsePacket;
import net.minecraft.network.protocol.status.ServerboundStatusRequestPacket;
import net.minecraft.network.protocol.status.StatusProtocols;
import net.minecraft.server.Bootstrap;

/** Exchange real Canvas protocol packets with the loopback Rust status listener. */
public class StatusClient {
    static <T extends PacketListener> void send(ByteBuf wire, ProtocolInfo<T> protocol, Packet<? super T> packet) {
        ByteBuf body = Unpooled.buffer();
        protocol.codec().encode(body, packet);
        VarInt.write(wire, body.readableBytes());
        wire.writeBytes(body);
        body.release();
    }

    static Packet<?> receive(ByteBuf wire) {
        ByteBuf body = wire.readSlice(VarInt.read(wire));
        var packet = StatusProtocols.CLIENTBOUND.codec().decode(body);
        if (body.isReadable()) throw new AssertionError("Trailing packet bytes");
        return packet;
    }

    public static void main(String[] args) throws Exception {
        // The JSON component codec needs the built-in registries.
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        int port = Integer.parseInt(args[0]);
        int version = SharedConstants.getCurrentVersion().protocolVersion();
        long time = -1234567890123456789L;
        ByteBuf requests = Unpooled.buffer();
        send(requests, HandshakeProtocols.SERVERBOUND,
            new ClientIntentionPacket(version, "localhost", port, ClientIntent.STATUS));
        send(requests, StatusProtocols.SERVERBOUND, ServerboundStatusRequestPacket.INSTANCE);
        send(requests, StatusProtocols.SERVERBOUND, new ServerboundPingRequestPacket(time));
        try (Socket socket = new Socket()) {
            socket.connect(new InetSocketAddress("127.0.0.1", port), 3000);
            socket.setSoTimeout(5000);
            requests.readBytes(socket.getOutputStream(), requests.readableBytes());
            requests.release();
            ByteBuf replies = Unpooled.wrappedBuffer(socket.getInputStream().readNBytes(4096));
            var status = ((ClientboundStatusResponsePacket) receive(replies)).status();
            var pong = (ClientboundPongResponsePacket) receive(replies);
            var reported = status.version().orElseThrow();
            var players = status.players().orElseThrow();
            if (reported.protocol() != version || !reported.name().equals("Rustolia 26.3")
                || players.online() != 0 || players.max() != 0
                || !status.description().getString().contains("status only")
                || pong.time() != time || replies.isReadable()) {
                throw new AssertionError("Unexpected responses: " + status + " / " + pong);
            }
            replies.release();
            Bootstrap.realStdoutPrintln("Canvas decoded Rustolia status and pong");
        }
    }
}
