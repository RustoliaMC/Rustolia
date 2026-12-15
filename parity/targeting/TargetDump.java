import java.io.*;
import java.nio.file.*;
import java.util.*;
import java.util.zip.*;
import net.minecraft.SharedConstants;
import net.minecraft.core.BlockPos;
import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.server.Bootstrap;
import net.minecraft.world.entity.Entity;
import net.minecraft.world.level.*;
import net.minecraft.world.level.block.*;
import net.minecraft.world.level.block.entity.BlockEntity;
import net.minecraft.world.level.block.state.BlockState;
import net.minecraft.world.level.block.state.properties.BlockStateProperties;
import net.minecraft.world.level.material.*;
import net.minecraft.world.phys.*;
import net.minecraft.world.phys.shapes.CollisionContext;

/** Outline, interaction override and source shapes in the pinned block state order.
 * The ray oracle below calls the actual patched BlockGetter.clip implementation. */
public final class TargetDump implements BlockGetter {
    private final Map<BlockPos, BlockState> blocks = new LinkedHashMap<>();
    public BlockState getBlockState(BlockPos pos) { return blocks.getOrDefault(pos, Blocks.AIR.defaultBlockState()); }
    public BlockState getBlockStateIfLoaded(BlockPos pos) { return getBlockState(pos); }
    public FluidState getFluidState(BlockPos pos) { return getBlockState(pos).getFluidState(); }
    public FluidState getFluidIfLoaded(BlockPos pos) { return getFluidState(pos); }
    public BlockEntity getBlockEntity(BlockPos pos) { return null; }
    public int getMinY() { return -64; }
    public int getHeight() { return 384; }

    private static void dump(Path path) throws IOException {
        var bytes = new ByteArrayOutputStream();
        var crc = new CRC32();
        var shapes = new LinkedHashMap<List<AABB>, Integer>();
        var states = Block.BLOCK_STATE_REGISTRY;
        var world = EmptyBlockGetter.INSTANCE;
        var pos = BlockPos.ZERO;
        try (var out = new DataOutputStream(new CheckedOutputStream(bytes, crc))) {
            out.writeBytes("RTGT");
            out.writeInt(1);
            out.writeInt(SharedConstants.getCurrentVersion().protocolVersion());
            out.writeInt(SharedConstants.getCurrentVersion().dataVersion().version());
            out.writeInt(states.size());
            for (int i = 0; i < states.size(); i++) {
                var state = states.byId(i);
                var block = state.getBlock();
                var fluid = state.getFluidState();
                int flags = (state.canBeReplaced(Fluids.WATER) ? 1 : 0)
                    | (state.canBeReplaced(Fluids.LAVA) ? 2 : 0)
                    | (block instanceof LiquidBlockContainer ? 4 : 0)
                    | (block instanceof LiquidBlockContainer c && c.canPlaceLiquid(null, world, pos, state, Fluids.WATER) ? 8 : 0)
                    | (block instanceof SimpleWaterloggedBlock ? 16 : 0)
                    | (block instanceof BucketPickup ? 32 : 0)
                    | (state.liquid() ? 64 : 0);
                out.writeShort(BuiltInRegistries.BLOCK.getId(block));
                out.writeByte(flags);
                var outline = state.getShape(world, pos);
                var offset = state.getOffset(pos);
                // Some plants shift their outline according to the column seed.
                boolean shifted = state.hasOffsetFunction()
                    && !outline.toAabbs().equals(state.getShape(world, new BlockPos(7, 1, -9)).toAabbs());
                out.writeFloat(shifted ? (float)-offset.x : 0f);
                out.writeFloat(shifted ? (float)-offset.y : 0f);
                if (shifted) outline = outline.move(-offset.x, -offset.y, -offset.z);
                for (var shape : List.of(outline.toAabbs(), state.getInteractionShape(world, pos).toAabbs(),
                        fluid.isSource() ? fluid.getShape(world, pos).toAabbs() : List.<AABB>of())) {
                    int id = shapes.computeIfAbsent(shape, ignored -> shapes.size());
                    if (id > 65535) throw new IOException("too many shapes");
                    out.writeShort(id);
                }
            }
            out.writeInt(shapes.size());
            for (var shape : shapes.keySet()) {
                out.writeInt(shape.size());
                for (AABB box : shape) {
                    for (double v : new double[]{box.minX, box.minY, box.minZ, box.maxX, box.maxY, box.maxZ})
                        out.writeDouble(v);
                }
            }
            out.writeInt((int)crc.getValue());
        }
        Files.createDirectories(path.getParent());
        Path tmp = Files.createTempFile(path.getParent(), "targets-", ".tmp");
        try {
            Files.write(tmp, bytes.toByteArray());
            Files.move(tmp, path, StandardCopyOption.ATOMIC_MOVE, StandardCopyOption.REPLACE_EXISTING);
        } finally {
            Files.deleteIfExists(tmp);
        }
        Bootstrap.realStdoutPrintln("TRACE targeting " + states.size() + " states, " + shapes.size() + " shapes");
    }

    private void trace(Path path) throws IOException {
        var random = new Random(42);
        var pool = List.of(Blocks.STONE, Blocks.WATER, Blocks.LAVA, Blocks.STONE_SLAB, Blocks.OAK_STAIRS,
            Blocks.OAK_FENCE, Blocks.GLASS_PANE, Blocks.CAULDRON, Blocks.DANDELION, Blocks.SHORT_GRASS,
            Blocks.CAMPFIRE, Blocks.LANTERN, Blocks.SNOW, Blocks.BELL, Blocks.CHEST, Blocks.SEA_PICKLE);
        try (var out = new PrintWriter(Files.newBufferedWriter(path))) {
            for (int x = -4; x <= 4; x++) for (int z = -4; z <= 4; z++) {
                blocks.put(new BlockPos(x, -1, z), Blocks.STONE.defaultBlockState());
                var state = pool.get(random.nextInt(pool.size())).defaultBlockState();
                if (state.hasProperty(BlockStateProperties.WATERLOGGED) && random.nextBoolean())
                    state = state.setValue(BlockStateProperties.WATERLOGGED, true);
                if (state.getBlock() instanceof LiquidBlock && random.nextBoolean())
                    state = state.setValue(BlockStateProperties.LEVEL, 4);
                blocks.put(new BlockPos(x, 0, z), state);
            }
            for (var entry : blocks.entrySet()) {
                BlockPos p = entry.getKey();
                out.println("b " + p.getX()+" "+p.getY()+" "+p.getZ()+" "+Block.getId(entry.getValue()));
            }
            for (int i = 0; i < 8192; i++) {
                var eye = i < 128 ? new Vec3(0, 2, 0)
                    : new Vec3(random.nextDouble()*6-3, random.nextDouble()*3, random.nextDouble()*6-3);
                float yaw = i < 128 ? (i%8-4)*45 : random.nextFloat()*360-180;
                float pitch = i < 128 ? (i/8-5)*9 : random.nextFloat()*120-30;
                double reach = (i & 2) != 0 ? 5.0 : 4.5;
                var end = eye.add(Entity.calculateViewVector(pitch, yaw).scale(reach));
                boolean empty = (i & 1) == 1;
                var hit = clip(new ClipContext(eye, end, ClipContext.Block.OUTLINE,
                    empty ? ClipContext.Fluid.SOURCE_ONLY : ClipContext.Fluid.NONE, CollisionContext.empty()));
                var solid = clip(new ClipContext(eye, end, ClipContext.Block.COLLIDER,
                    ClipContext.Fluid.NONE, CollisionContext.empty()));
                out.println("c "+eye.x+" "+eye.y+" "+eye.z+" "+end.x+" "+end.y+" "+end.z+" "
                    +(solid.getType() == HitResult.Type.MISS));
                var p = hit.getBlockPos();
                var at = hit.getLocation();
                out.println("r "+eye.x+" "+eye.y+" "+eye.z+" "+yaw+" "+pitch+" "+reach+" "+empty+" "
                    +(hit.getType() == HitResult.Type.MISS ? "-" : p.getX()+" "+p.getY()+" "+p.getZ()+" "
                    +hit.getDirection().get3DDataValue()+" "+hit.isInside()+" "+at.x+" "+at.y+" "+at.z));
            }
            if (out.checkError()) throw new IOException("target trace write failed");
        }
    }

    public static void main(String[] args) throws Exception {
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        RegistryDump.load();
        BlockState.canvas$initPathTypeCache();
        dump(Path.of(args[0]));
        if (args.length > 1) new TargetDump().trace(Path.of(args[1]));
    }
}
