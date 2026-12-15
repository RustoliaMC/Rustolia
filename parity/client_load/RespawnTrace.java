import io.canvasmc.canvas.threadedregions.ScheduledHandleTickState;
import io.netty.buffer.Unpooled;
import io.papermc.paper.threadedregions.RegionizedWorldData;
import io.papermc.paper.threadedregions.TickRegions;
import java.io.DataOutputStream;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.Map;
import net.minecraft.SharedConstants;
import net.minecraft.core.BlockPos;
import net.minecraft.network.RegistryFriendlyByteBuf;
import net.minecraft.network.protocol.Packet;
import net.minecraft.network.protocol.game.*;
import net.minecraft.server.Bootstrap;
import net.minecraft.server.RegistryLayer;
import net.minecraft.server.level.ServerLevel;
import net.minecraft.server.level.ServerPlayer;
import net.minecraft.server.network.ServerGamePacketListenerImpl;
import net.minecraft.server.players.PlayerList;
import net.minecraft.world.Difficulty;
import net.minecraft.world.level.Level;
import net.minecraft.world.level.border.WorldBorder;
import net.minecraft.world.level.storage.LevelData;
import static org.mockito.Mockito.*;

public class RespawnTrace {
    public static void main(String[] args) throws Exception {
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        var protocol = GameProtocols.CLIENTBOUND_TEMPLATE.bind(
            RegistryFriendlyByteBuf.decorator(RegistryLayer.createRegistryAccess().compositeAccess()));
        var player = mock(ServerPlayer.class);
        player.connection = mock(ServerGamePacketListenerImpl.class);
        doCallRealMethod().when(player).setPlayerWeather(any(), anyBoolean());
        doCallRealMethod().when(player).updateWeather(anyFloat(), anyFloat(), anyFloat(), anyFloat());
        var level = mock(ServerLevel.class, RETURNS_DEEP_STUBS);
        var region = mock(TickRegions.TickRegionData.class, RETURNS_DEEP_STUBS);
        var field = RegionizedWorldData.class.getField("regionData");
        field.setAccessible(true);
        field.set(level.getCurrentWorldData(), region);
        when(region.getRegionSchedulingHandle().getTickManager()).thenReturn(new ScheduledHandleTickState(null));
        var spawn = LevelData.RespawnData.of(Level.OVERWORLD, new BlockPos(-33, -12, 736), -71.75F, 10.5F);
        when(level.getRespawnData()).thenReturn(spawn);
        var border = new WorldBorder();
        border.applyInitialSettings(0L);
        when(level.getWorldBorder()).thenReturn(border);
        when(level.clockManager().createFullSyncPacket(player)).thenReturn(new ClientboundSetTimePacket(53, Map.of()));
        var list = mock(PlayerList.class, CALLS_REAL_METHODS);
        try (var out = new DataOutputStream(Files.newOutputStream(Path.of(args[0])))) {
            doAnswer(call -> {
                Packet<? super ClientGamePacketListener> packet = call.getArgument(0);
                var buf = Unpooled.buffer();
                try {
                    protocol.codec().encode(buf, packet);
                    out.writeInt(buf.readableBytes());
                    buf.readBytes(out, buf.readableBytes());
                } finally {
                    buf.release();
                }
                return null;
            }).when(player.connection).send(any(Packet.class));
            // ServerPlayer's pre-add packets followed by real PlayerList logic.
            player.connection.send(new ClientboundSetDefaultSpawnPositionPacket(spawn));
            player.connection.send(new ClientboundChangeDifficultyPacket(Difficulty.HARD, true));
            player.connection.send(new ClientboundSetExperiencePacket(0.25F, 334, 7));
            list.sendLevelInfo(player, level);
            when(level.isRaining()).thenReturn(true);
            level.rainLevel = 1.0F;
            list.sendLevelInfo(player, level);
            level.thunderLevel = 1.0F;
            list.sendLevelInfo(player, level);
        }
    }
}
