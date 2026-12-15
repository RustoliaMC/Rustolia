import java.io.PrintWriter;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.HashMap;
import net.minecraft.SharedConstants;
import net.minecraft.core.BlockPos;
import net.minecraft.core.Direction;
import net.minecraft.server.Bootstrap;
import net.minecraft.util.RandomSource;
import net.minecraft.world.item.ItemStack;
import net.minecraft.world.item.Items;
import net.minecraft.world.item.context.BlockPlaceContext;
import net.minecraft.world.level.Level;
import net.minecraft.world.level.block.Blocks;
import net.minecraft.world.level.block.ChestBlock;
import net.minecraft.world.level.block.entity.ChestBlockEntity;
import net.minecraft.world.level.block.state.BlockState;
import net.minecraft.world.level.block.state.properties.ChestType;
import net.minecraft.world.level.material.Fluids;
import static org.mockito.Mockito.*;

public class ChestPairTrace {
    static final BlockPos POS = new BlockPos(-1,65,511);
    static final Direction[] DIR = {Direction.NORTH,Direction.EAST,Direction.SOUTH,Direction.WEST};

    public static void main(String[] args) throws Exception {
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        var lookup=net.minecraft.data.registries.VanillaRegistries.createWorldLookup();
        net.minecraft.core.registries.BuiltInRegistries.DATA_COMPONENT_INITIALIZERS.build(lookup).forEach(entry -> entry.apply());
        var level = mock(Level.class);
        var ctx = mock(BlockPlaceContext.class);
        var states = new HashMap<BlockPos,BlockState>();
        var entities = new HashMap<BlockPos,ChestBlockEntity>();
        when(ctx.getLevel()).thenReturn(level);
        when(ctx.getClickedPos()).thenReturn(POS);
        when(level.getBlockState(any())).thenAnswer(c -> states.getOrDefault(c.getArgument(0),Blocks.AIR.defaultBlockState()));
        when(level.getBlockStateIfLoaded(any())).thenAnswer(c -> states.get(c.getArgument(0)));
        when(level.getBlockEntity(any())).thenAnswer(c -> entities.get(c.getArgument(0)));
        var chest=(ChestBlock) Blocks.CHEST;
        var rng = RandomSource.create(42);
        try (var out = new PrintWriter(Files.newBufferedWriter(Path.of(args[0])))) {
            for (int heading=0;heading<4;heading++) {
                when(ctx.getHorizontalDirection()).thenReturn(DIR[heading].getOpposite());
                for (var face: Direction.values()) {
                    when(ctx.getClickedFace()).thenReturn(face);
                    for (boolean shift: new boolean[]{false,true}) {
                        when(ctx.isSecondaryUseActive()).thenReturn(shift);
                        for (boolean wet: new boolean[]{false,true}) {
                            when(level.getFluidState(POS)).thenReturn(wet?Fluids.WATER.defaultFluidState():Fluids.EMPTY.defaultFluidState());
                            for (int pattern=0;pattern<24;pattern++) {
                                states.clear();
                                entities.clear();
                                var single = Blocks.CHEST.defaultBlockState().setValue(ChestBlock.FACING,DIR[pattern%4]);
                                if (pattern<20) {
                                    if (pattern>=16) single=single.setValue(ChestBlock.TYPE,ChestType.RIGHT);
                                    states.put(POS.relative(DIR[(pattern/4)%4]),single);
                                } else {
                                    for (var dir: DIR) states.put(POS.relative(dir),single);
                                }
                                var placed=chest.getStateForPlacement(ctx);
                                var type=placed.getValue(ChestBlock.TYPE);
                                states.put(POS,placed);
                                out.print(heading+" "+face.getStepX()+" "+face.getStepY()+" "+face.getStepZ()+" "+shift+" "+wet+" "+pattern
                                    +" "+placed.getValue(ChestBlock.FACING).getName()+" "+type.getSerializedName()+" "+placed.getValue(ChestBlock.WATERLOGGED));
                                if (type!=ChestType.SINGLE) {
                                    var other=ChestBlock.getConnectedBlockPos(POS,placed);
                                    var dir=ChestBlock.getConnectedDirection(placed).getOpposite();
                                    var joined=states.get(other).updateShape(level,null,other,dir,POS,placed,rng);
                                    var split=joined.updateShape(level,null,other,dir,POS,Blocks.AIR.defaultBlockState(),rng);
                                    states.put(other,joined);
                                    var a = new ChestBlockEntity(POS,placed);
                                    var b = new ChestBlockEntity(other,joined);
                                    a.setItem(0,new ItemStack(Items.STONE,11));
                                    b.setItem(0,new ItemStack(Items.DIRT,17));
                                    entities.put(POS,a);
                                    entities.put(other,b);
                                    for (var start:new BlockPos[]{POS,other}) {
                                        var menu=ChestBlock.getContainer(chest,states.get(start),level,start,true);
                                        if (menu==null || menu.getContainerSize()!=54 || menu.getItem(0).getCount()+menu.getItem(27).getCount()!=28)
                                            throw new AssertionError("combined contents");
                                        out.print(" "+menu.getItem(0).getCount());
                                    }
                                    out.print(" "+other.getX()+" "+other.getZ()+" "+joined.getValue(ChestBlock.TYPE).getSerializedName()
                                        +" "+split.getValue(ChestBlock.TYPE).getSerializedName());
                                }
                                out.println();
                            }
                        }
                    }
                }
            }
        }
    }
}
