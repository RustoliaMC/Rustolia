import java.io.IOException;
import net.minecraft.core.BlockPos;
import net.minecraft.server.level.ServerLevel;
import net.minecraft.world.entity.boss.enderdragon.EndCrystal;
import net.minecraft.world.flag.FeatureFlags;
import net.minecraft.world.level.LevelAccessor;
import net.minecraft.world.level.block.state.BlockState;
import org.bukkit.craftbukkit.util.BlockStateListPopulator;
import org.mockito.MockedConstruction;
import static org.mockito.Mockito.*;

// Use the actual End feature implementations, intercepting the two objects
// that would otherwise require a running Bukkit world and an entity tracker.
public final class EndFeatureDump {
    private static MockedConstruction<EndCrystal> crystals;
    private static MockedConstruction<BlockStateListPopulator> batches;
    private static ServerLevel server;

    private static ServerLevel level() {
        if (server != null) return server;
        server = mock(ServerLevel.class);
        when(server.enabledFeatures()).thenReturn(FeatureFlags.DEFAULT_FLAGS);
        crystals = mockConstruction(EndCrystal.class, (entity, context) -> {
            doAnswer(call -> {
                double x = call.getArgument(0), y = call.getArgument(1), z = call.getArgument(2);
                float yaw = call.getArgument(3);
                when(entity.blockPosition()).thenReturn(BlockPos.containing(x, y, z));
                when(entity.getYRot()).thenReturn(yaw);
                return null;
            }).when(entity).snapTo(anyDouble(), anyDouble(), anyDouble(), anyFloat(), anyFloat());
        });
        batches = mockConstruction(BlockStateListPopulator.class, (batch, context) -> {
            var world = (LevelAccessor)context.arguments().getFirst();
            when(batch.getBlockState(any())).thenAnswer(call -> world.getBlockState(call.getArgument(0)));
            // The platform visits each block once and does not request a Bukkit event.
            when(batch.setBlock(any(), any(), anyInt())).thenAnswer(call ->
                world.setBlock((BlockPos)call.getArgument(0), (BlockState)call.getArgument(1), (int)call.getArgument(2)));
        });
        return server;
    }

    public static void main(String[] args) throws IOException {
        OreDump.levelFactory = generator -> level();
        try {
            OreDump.main(args);
        } finally {
            if (batches != null) batches.close();
            if (crystals != null) crystals.close();
        }
    }
}
