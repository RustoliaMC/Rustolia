import io.canvasmc.canvas.GlobalConfiguration;
import io.netty.buffer.Unpooled;
import java.io.DataOutputStream;
import java.lang.reflect.Array;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.*;
import net.minecraft.SharedConstants;
import net.minecraft.network.RegistryFriendlyByteBuf;
import net.minecraft.network.protocol.game.*;
import net.minecraft.server.Bootstrap;
import net.minecraft.server.RegistryLayer;
import net.minecraft.server.level.ServerPlayer;
import net.minecraft.server.network.ServerGamePacketListenerImpl;
import net.minecraft.server.players.PlayerList;
import io.papermc.paper.threadedregions.RegionizedServer;
import org.bukkit.craftbukkit.entity.CraftPlayer;
import static org.mockito.Mockito.*;

public final class PlayerListTrace {
    private static final int INTERVAL = 7;
    private static final UUID[] IDS = {
        new UUID(-1L, 2L),
        new UUID(0x8000000000000000L, 0L),
        new UUID(0, 9L),
        new UUID(0, 16L)
    };

    private record Delivery(int target, ClientboundPlayerInfoUpdatePacket packet) {}
    private final List<Delivery> deliveries = new ArrayList<>();
    private final List<ServerPlayer> online = new ArrayList<>();
    private int tick;

    private static void set(Class<?> type, Object object, String name, Object value) throws Exception {
        var field = type.getDeclaredField(name);
        field.setAccessible(true);
        field.set(object, value);
    }

    private ServerPlayer viewer(int index) throws Exception {
        var player = mock(ServerPlayer.class);
        var bukkit = mock(CraftPlayer.class);
        when(player.getBukkitEntity()).thenReturn(bukkit);
        when(bukkit.canSee(any(CraftPlayer.class))).thenReturn(true);
        var uuid = IDS[index];
        when(player.getUUID()).thenReturn(uuid);
        set(ServerPlayer.class, player, "canvas$infoBucketIndex", Math.floorMod(uuid.hashCode(), INTERVAL));
        player.connection = mock(ServerGamePacketListenerImpl.class);
        when(player.connection.latency()).thenAnswer(c -> tick + 128 * index);
        doAnswer(c -> {
            deliveries.add(new Delivery(index, c.getArgument(0)));
            return null;
        }).when(player.connection).send(any(ClientboundPlayerInfoUpdatePacket.class));
        return player;
    }

    private void run(boolean alternative, DataOutputStream output) throws Exception {
        GlobalConfiguration.getInstance().networking.alternativePlayerListTick = alternative;
        if (PlayerList.SEND_PLAYER_INFO_INTERVAL != INTERVAL) throw new AssertionError(PlayerList.SEND_PLAYER_INFO_INTERVAL);
        var list = mock(PlayerList.class, CALLS_REAL_METHODS);
        set(PlayerList.class, list, "players", online);
        var bucket = Class.forName("net.minecraft.server.players.PlayerList$PlayerListBucket");
        set(PlayerList.class, list, "canvas$infoBuckets", Array.newInstance(bucket, INTERVAL));
        var protocol = GameProtocols.CLIENTBOUND_TEMPLATE.bind(
            RegistryFriendlyByteBuf.decorator(RegistryLayer.createRegistryAccess().compositeAccess()));
        ServerPlayer[] peers = new ServerPlayer[IDS.length];
        for (int i = 0; i < IDS.length; i++) peers[i] = viewer(i);
        try (var owner = mockStatic(RegionizedServer.class)) {
            owner.when(RegionizedServer::isGlobalTickThread).thenReturn(true);
            for (tick = 1; tick <= (alternative ? 49 : 1203); ++tick) {
                if (tick == 1) {
                    for (var p : peers) {
                        online.add(p);
                        list.canvas$pushToBuckets(p);
                    }
                }
                if (tick == 11 || tick == 617) {
                    var p = peers[tick == 11 ? 0 : 2];
                    online.remove(p);
                    list.canvas$removeFromBuckets(p);
                }
                if (alternative && (tick == 25 || tick == 30 || tick == 35)) {
                    var p = peers[(tick - 20) / 5];
                    online.remove(p);
                    list.canvas$removeFromBuckets(p);
                }
                if (tick == 40) {
                    online.add(peers[0]);
                    list.canvas$pushToBuckets(peers[0]);
                }
                list.tick();
                output.writeInt(deliveries.size());
                for (var delivery : deliveries) {
                    output.writeInt(delivery.target);
                    var buf = Unpooled.buffer();
                    try {
                        protocol.codec().encode(buf, delivery.packet);
                        output.writeInt(buf.readableBytes());
                        buf.getBytes(buf.readerIndex(), output, buf.readableBytes());
                    } finally {
                        buf.release();
                    }
                }
                deliveries.clear();
            }
        }
    }

    public static void main(String[] args) throws Exception {
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        GlobalConfiguration.getInstance().networking.playerInfoSendInterval = INTERVAL;
        try (var output = new DataOutputStream(Files.newOutputStream(Path.of(args[0])))) {
            new PlayerListTrace().run(false, output);
            new PlayerListTrace().run(true, output);
        }
    }
}
