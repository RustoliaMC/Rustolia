import io.netty.buffer.Unpooled;
import io.papermc.paper.antixray.ChunkPacketBlockController;
import java.nio.file.Files;
import java.nio.file.Path;
import net.minecraft.SharedConstants;
import net.minecraft.core.registries.Registries;
import net.minecraft.network.RegistryFriendlyByteBuf;
import net.minecraft.network.protocol.game.*;
import net.minecraft.server.Bootstrap;
import net.minecraft.server.MinecraftServer;
import net.minecraft.server.level.ServerLevel;
import net.minecraft.world.level.ChunkPos;
import net.minecraft.world.level.Level;
import net.minecraft.world.level.biome.Biomes;
import net.minecraft.world.level.chunk.EmptyLevelChunk;
import net.minecraft.world.level.lighting.LayerLightEventListener;
import net.minecraft.world.level.lighting.LevelLightEngine;
import static org.mockito.Mockito.*;

// PlayerList.placeNewPlayer sends this packet when a dead player logs back
// in. There is no loaded light data at the sampled position in this fixture.
public class DeadJoinTrace {
    public static void main(String[] args) throws Exception {
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        var access = RegistryDump.load().compositeAccess();
        var plains = access.lookupOrThrow(Registries.BIOME).getOrThrow(Biomes.PLAINS);
        var server = mock(MinecraftServer.class);
        when(server.registryAccess()).thenReturn(access);
        var level = mock(ServerLevel.class);
        when(level.getMinY()).thenReturn(-64);
        when(level.getHeight()).thenReturn(384);
        when(level.getMinSectionY()).thenReturn(-4);
        when(level.getMaxSectionY()).thenReturn(19);
        when(level.getSectionsCount()).thenReturn(24);
        when(level.registryAccess()).thenReturn(access);
        var field = Level.class.getField("chunkPacketBlockController");
        field.setAccessible(true);
        field.set(level, ChunkPacketBlockController.NO_OPERATION_INSTANCE);
        var lights = mock(LevelLightEngine.class);
        when(lights.getMinLightSection()).thenReturn(-5);
        when(lights.getLightSectionCount()).thenReturn(26);
        when(lights.getLayerListener(any())).thenReturn(mock(LayerLightEventListener.class));
        var client = GameProtocols.CLIENTBOUND_TEMPLATE.bind(RegistryFriendlyByteBuf.decorator(access));
        try (var facade = mockStatic(MinecraftServer.class);
             var out = Files.newOutputStream(Path.of(args[0]))) {
            facade.when(MinecraftServer::getServer).thenReturn(server);
            var empty = new EmptyLevelChunk(level, new ChunkPos(-102, 98), plains);
            var packet = new ClientboundLevelChunkWithLightPacket(empty, lights, null, null, true);
            var buf = Unpooled.buffer();
            try {
                client.codec().encode(buf, packet);
                buf.readBytes(out, buf.readableBytes());
            } finally {
                buf.release();
            }
        }
    }
}
