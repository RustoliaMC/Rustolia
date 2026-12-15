import io.canvasmc.canvas.GlobalConfiguration;
import java.nio.file.Files;
import java.nio.file.Path;
import net.minecraft.SharedConstants;
import net.minecraft.core.BlockPos;
import net.minecraft.core.Direction;
import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.data.registries.VanillaRegistries;
import net.minecraft.nbt.NbtIo;
import net.minecraft.server.Bootstrap;
import net.minecraft.world.entity.player.Player;
import net.minecraft.world.item.ItemStack;
import net.minecraft.world.item.Items;
import net.minecraft.world.item.context.BlockPlaceContext;
import net.minecraft.world.level.block.BarrelBlock;
import net.minecraft.world.level.block.Blocks;
import net.minecraft.world.level.block.entity.BarrelBlockEntity;
import net.minecraft.world.level.block.entity.BlockEntity;
import net.minecraft.world.level.block.entity.EnderChestBlockEntity;
import static org.mockito.Mockito.*;

public class BarrelTrace {
    public static void main(String[] args) throws Exception {
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        var lookup = VanillaRegistries.createWorldLookup();
        BuiltInRegistries.DATA_COMPONENT_INITIALIZERS.build(lookup).forEach(entry -> entry.apply());
        var dir = Path.of(args[0]);
        var pos = new BlockPos(-17,65,33);
        for (int rows = 1; rows <= 6; ++rows) {
            GlobalConfiguration.getInstance().purpurContainers.barrelRows = rows;
            var saved = NbtIo.read(dir.resolve("rust-" + rows + ".nbt"));
            var barrel = (BarrelBlockEntity)BlockEntity.loadStatic(pos, Blocks.BARREL.defaultBlockState(), saved, lookup);
            if (barrel == null || barrel.getContainerSize() != rows*9 ||
                !barrel.getItem(0).is(Items.STONE) || barrel.getItem(0).getCount() != 42 ||
                !barrel.getItem(rows*9-1).is(Items.DIAMOND_PICKAXE) ||
                barrel.getItem(rows*9-1).getDamageValue() != 131) {
                throw new AssertionError("Rust barrel with " + rows + " rows");
            }
            barrel.setItem(0, ItemStack.EMPTY);
            barrel.setItem(1, new ItemStack(Items.DIRT, 17));
            var metadata = barrel.saveWithFullMetadata(lookup);
            metadata.putBoolean("keepPacked", false);
            NbtIo.write(metadata, dir.resolve("java-" + rows + ".nbt"));
        }
        var ender = BlockEntity.loadStatic(pos, Blocks.ENDER_CHEST.defaultBlockState(),
            NbtIo.read(dir.resolve("rust-ender.nbt")), lookup);
        if (!(ender instanceof EnderChestBlockEntity)) throw new AssertionError("Rust ender chest");
        var metadata = ender.saveWithFullMetadata(lookup);
        metadata.putBoolean("keepPacked",false);
        NbtIo.write(metadata,dir.resolve("java-ender.nbt"));
        var player = mock(Player.class);
        var context = mock(BlockPlaceContext.class);
        var rotation = new float[2];
        when(player.getViewYRot(1.0F)).thenAnswer(call -> rotation[0]);
        when(player.getViewXRot(1.0F)).thenAnswer(call -> rotation[1]);
        when(context.getNearestLookingDirection()).thenAnswer(call -> Direction.orderedByNearest(player)[0]);
        try (var out = Files.newBufferedWriter(dir.resolve("directions"))) {
            for (float yaw = -360; yaw <= 360; yaw += 7.5F) {
                for (float pitch : new float[]{-90,-60,-45.01F,-45,-44.99F,-36,-30,0,30,36,44.99F,45,45.01F,60,90}) {
                    rotation[0] = yaw;
                    rotation[1] = pitch;
                    var state = Blocks.BARREL.getStateForPlacement(context);
                    out.write(yaw + " " + pitch + " " + state.getValue(BarrelBlock.FACING).getName() + "\n");
                }
            }
        }
    }
}
