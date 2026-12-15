import ca.spottedleaf.moonrise.patches.collisions.shape.CollisionVoxelShape;
import java.io.ByteArrayOutputStream;
import java.io.DataOutputStream;
import java.io.IOException;
import java.nio.file.Files;
import java.nio.file.Path;
import java.nio.file.StandardCopyOption;
import java.util.ArrayList;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.zip.CRC32;
import java.util.zip.CheckedOutputStream;
import net.minecraft.SharedConstants;
import net.minecraft.core.BlockPos;
import net.minecraft.core.Direction;
import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.server.Bootstrap;
import net.minecraft.tags.BlockTags;
import net.minecraft.world.level.EmptyBlockGetter;
import net.minecraft.world.level.block.Block;
import net.minecraft.world.level.block.IceBlock;
import net.minecraft.world.level.block.LiquidBlockContainer;
import net.minecraft.world.level.block.state.BlockState;
import net.minecraft.world.level.block.state.properties.BlockStateProperties;
import net.minecraft.world.level.material.FlowingFluid;
import net.minecraft.world.level.material.Fluid;
import net.minecraft.world.level.material.Fluids;
import net.minecraft.world.phys.AABB;
import net.minecraft.world.phys.shapes.Shapes;
import net.minecraft.world.phys.shapes.VoxelShape;

/** Context-free liquid predicates and clamped collision faces. Light
 * occlusion shapes differ, especially for partially waterlogged states. */
public class FluidDump {
    static void dump(Path path) throws IOException {
        var data = new ByteArrayOutputStream();
        var crc = new CRC32();
        try (var out = new DataOutputStream(new CheckedOutputStream(data,crc))) {
            var world = EmptyBlockGetter.INSTANCE;
            var blocks = Block.BLOCK_STATE_REGISTRY;
            var version = SharedConstants.getCurrentVersion();
            out.writeBytes("RFLD");
            out.writeInt(1);
            out.writeInt(version.protocolVersion());
            out.writeInt(version.dataVersion().version());
            out.writeInt(blocks.size());
            var faces = new ArrayList<VoxelShape>();
            var ids = new LinkedHashMap<List<AABB>,Integer>();
            var fluids = List.of(Fluids.WATER,Fluids.FLOWING_WATER,Fluids.LAVA,Fluids.FLOWING_LAVA);
            for (int i=0; i<blocks.size(); ++i) {
                BlockState state = blocks.byId(i);
                out.writeShort(BuiltInRegistries.BLOCK.getId(state.getBlock()));
                out.writeShort(Fluid.FLUID_STATE_REGISTRY.getId(state.getFluidState()));
                int flags = (FlowingFluid.canHoldAnyFluid(state) ? 1 : 0)
                    | (state.isSolid() ? 2 : 0)
                    | (state.is(BlockTags.BLOCKS_FLUID_FLOW) ? 4 : 0)
                    | (state.getBlock() instanceof IceBlock ? 8 : 0)
                    | (state.getBlock() instanceof LiquidBlockContainer ? 16 : 0);
                for (int j=0; j<fluids.size(); ++j) {
                    if (FlowingFluid.canHoldSpecificFluid(world,BlockPos.ZERO,state,fluids.get(j))) {
                        flags |= 32 << j;
                    }
                }
                out.writeShort(flags);
                var wet = BlockStateProperties.WATERLOGGED;
                var target = state.hasProperty(wet) && !state.getValue(wet) ? state.setValue(wet,true) : null;
                out.writeInt(target == null ? -1 : blocks.getId(target));
                var shape = (CollisionVoxelShape)state.getCollisionShape(world,BlockPos.ZERO);
                for (Direction dir : Direction.values()) {
                    VoxelShape face = shape.moonrise$getFaceShapeClamped(dir);
                    int id = ids.computeIfAbsent(face.toAabbs(), ignored -> {
                        faces.add(face);
                        return faces.size()-1;
                    });
                    if (id >= 65536) throw new IOException("too many collision faces");
                    out.writeShort(id);
                }
            }
            Bootstrap.realStdoutPrintln("TRACE fluid states " + blocks.size() + ", faces " + faces.size());
            out.writeInt(faces.size());
            for (var first : faces) {
                for (var second : faces) {
                    out.writeBoolean(!Shapes.faceShapeOccludes(first,second));
                }
            }
            out.writeInt((int)crc.getValue());
        }
        Files.createDirectories(path.getParent());
        var tmp = Files.createTempFile(path.getParent(),"fluids-",".tmp");
        try {
            Files.write(tmp,data.toByteArray());
            Files.move(tmp,path,StandardCopyOption.ATOMIC_MOVE,StandardCopyOption.REPLACE_EXISTING);
        } finally {
            Files.deleteIfExists(tmp);
        }
    }

    public static void main(String[] args) throws Exception {
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        var layers=RegistryDump.load();
        BlockState.canvas$initPathTypeCache();
        dump(Path.of(args[0]));
        if (args.length > 1) FluidTrace.run(Path.of(args[1]));
    }
}
