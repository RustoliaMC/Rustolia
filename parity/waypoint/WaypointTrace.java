import com.google.gson.Gson;
import io.netty.buffer.ByteBufUtil;
import io.netty.buffer.Unpooled;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.Optional;
import java.util.UUID;
import net.minecraft.SharedConstants;
import net.minecraft.core.BlockPos;
import net.minecraft.network.RegistryFriendlyByteBuf;
import net.minecraft.network.protocol.Packet;
import net.minecraft.network.protocol.game.ClientGamePacketListener;
import net.minecraft.network.protocol.game.GameProtocols;
import net.minecraft.server.Bootstrap;
import net.minecraft.server.RegistryLayer;
import net.minecraft.server.level.ServerPlayer;
import net.minecraft.server.network.ServerGamePacketListenerImpl;
import net.minecraft.world.level.ChunkPos;
import net.minecraft.world.phys.Vec3;
import net.minecraft.world.scores.PlayerTeam;
import net.minecraft.world.scores.TeamColor;
import net.minecraft.world.waypoints.Waypoint;
import net.minecraft.world.waypoints.WaypointTransmitter;
import static org.mockito.Mockito.*;

/** Direct connection operations after selection. Substitute the players'
 * positions, team and network sink. The connections decide when to send. */
public final class WaypointTrace {
    record Row(String operation, String kind, Integer color, double[] point, String packet) {}

    public static void main(String[] args) throws Exception {
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        var protocol = GameProtocols.CLIENTBOUND_TEMPLATE.bind(
            RegistryFriendlyByteBuf.decorator(RegistryLayer.createRegistryAccess().compositeAccess()));
        var source = mock(ServerPlayer.class);
        var receiver = mock(ServerPlayer.class);
        receiver.connection = mock(ServerGamePacketListenerImpl.class);
        when(source.getUUID()).thenReturn(UUID.fromString("00112233-4455-6677-8899-aabbccddeeff"));
        when(source.position()).thenReturn(Vec3.ZERO);
        var rows = new ArrayList<String>();
        var json = new Gson();
        class Capture {
            String wire;
            void send(Packet<? super ClientGamePacketListener> packet) {
                if (wire != null) throw new AssertionError("unexpected second packet");
                var buf = Unpooled.buffer();
                try {
                    protocol.codec().encode(buf, packet);
                    wire = ByteBufUtil.hexDump(buf);
                } finally {
                    buf.release();
                }
            }
            void run(String kind, TeamColor teamColor, Integer custom, double[][] points) {
                var team = mock(PlayerTeam.class);
                when(team.getColor()).thenReturn(Optional.ofNullable(teamColor));
                when(source.getTeam()).thenReturn(team);
                var original = new Waypoint.Icon();
                original.color = Optional.ofNullable(custom);
                var icon = original.cloneAndAssignStyle(source);
                WaypointTransmitter.Connection connection = null;
                for (double[] p : points) {
                    when(source.blockPosition()).thenReturn(new BlockPos((int)p[0], (int)p[1], (int)p[2]));
                    when(source.chunkPosition()).thenReturn(new ChunkPos((int)p[0], (int)p[2]));
                    when(receiver.position()).thenReturn(new Vec3(p[0], p[1], p[2]));
                    boolean first = connection == null;
                    wire = null;
                    if (first) {
                        connection = switch (kind) {
                            case "block" -> new WaypointTransmitter.EntityBlockConnection(source, icon, receiver);
                            case "chunk" -> new WaypointTransmitter.EntityChunkConnection(source, icon, receiver);
                            case "angle" -> new WaypointTransmitter.EntityAzimuthConnection(source, icon, receiver);
                            default -> throw new AssertionError(kind);
                        };
                        connection.connect();
                    } else {
                        connection.update();
                    }
                    rows.add(json.toJson(new Row(first ? "track" : "update", kind, icon.color.orElse(null), p, wire)));
                }
                wire = null;
                connection.disconnect();
                rows.add(json.toJson(new Row("remove", kind, null, null, wire)));
            }
        }
        var capture = new Capture();
        doAnswer(call -> {
            capture.send(call.getArgument(0));
            return null;
        }).when(receiver.connection).send(any(Packet.class));
        capture.run("block", null, null, new double[][] {
            {-17, -64, 29999999}, {-17, -64, 29999999}, {-16, -64, 29999999}});
        capture.run("block", TeamColor.BLACK, null, new double[][] {
            {0, 127, -1}, {0, 128, -1}, {0, 128, -1}});
        capture.run("chunk", TeamColor.DARK_AQUA, null, new double[][] {
            {-128, 0, 127}, {-127, 0, 128}, {-127, 0, 128}});
        capture.run("chunk", TeamColor.BLACK, 0, new double[][] {
            {0, 0, 0}, {-1, 0, -1}});
        capture.run("angle", TeamColor.GOLD, 0x5623ab, new double[][] {
            {0, 1, -1000}, {8.72, 1, -1000}, {8.74, 1, -1000}, {17.44, 1, -1000},
            {1000, 10, 0}, {0, 2, 1000}, {-0.01, 2, 1000}, {-1234.25, 0, 567.875},
            {-1000, 10, 0}, {-400, 0, -400}, {527.25, 0, -1387}});
        Files.write(Path.of(args[0]), rows);
    }
}
