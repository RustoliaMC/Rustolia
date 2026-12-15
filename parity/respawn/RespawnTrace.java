import com.google.gson.JsonArray;
import com.google.gson.JsonNull;
import com.google.gson.JsonObject;
import io.netty.buffer.Unpooled;
import java.io.BufferedWriter;
import java.io.IOException;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.LinkedHashMap;
import java.util.List;
import net.minecraft.SharedConstants;
import net.minecraft.core.BlockPos;
import net.minecraft.core.Direction;
import net.minecraft.core.GlobalPos;
import net.minecraft.core.RegistryAccess;
import net.minecraft.core.registries.Registries;
import net.minecraft.nbt.NbtOps;
import net.minecraft.nbt.Tag;
import net.minecraft.network.RegistryFriendlyByteBuf;
import net.minecraft.resources.Identifier;
import net.minecraft.resources.ResourceKey;
import net.minecraft.server.Bootstrap;
import net.minecraft.server.level.ServerLevel;
import net.minecraft.server.level.ServerPlayer;
import net.minecraft.world.attribute.EnvironmentAttributeSystem;
import net.minecraft.world.level.Level;
import net.minecraft.world.level.block.AbstractBedBlock;
import net.minecraft.world.level.block.Block;
import net.minecraft.world.level.block.Blocks;
import net.minecraft.world.level.block.RespawnAnchorBlock;
import net.minecraft.world.level.block.SlabBlock;
import net.minecraft.world.level.block.state.BlockState;
import net.minecraft.world.level.block.state.properties.BedPart;
import net.minecraft.world.level.block.state.properties.SlabType;
import net.minecraft.world.level.border.WorldBorder;
import net.minecraft.world.level.dimension.BuiltinDimensionTypes;
import net.minecraft.world.level.storage.LevelData;
import net.minecraft.world.phys.AABB;
import net.minecraft.world.phys.shapes.CollisionContext;
import net.minecraft.world.phys.shapes.VoxelShape;
import static org.mockito.Mockito.*;

/** The mock world supplies only a stone floor and sparse block overrides.
 * Keep the pinned floor, collision iterator, border and stand-up search. */
public final class RespawnTrace {
    private static final BlockPos HEAD = new BlockPos(47, 64, 47);
    private final ServerLevel level = mock(ServerLevel.class, withSettings().stubOnly());
    private final LinkedHashMap<BlockPos, BlockState> cells = new LinkedHashMap<>();
    private final RegistryAccess.Frozen access;
    private final BufferedWriter out;
    private int ground = 63;
    private int rows, resolved, failed;

    private RespawnTrace(RegistryAccess.Frozen access, BufferedWriter out) {
        this.access = access;
        this.out = out;
        when(level.dimension()).thenReturn(Level.OVERWORLD);
        // The default BED_RULE and STRAW_BED_RULE match the Overworld layers
        // specified by DimensionTypes.bootstrap, without a live biome sampler.
        when(level.environmentAttributes()).thenReturn(EnvironmentAttributeSystem.builder().build());
        when(level.getWorldBorder()).thenReturn(new WorldBorder());
        when(level.getBlockState(any(BlockPos.class))).thenAnswer(call -> {
            BlockPos pos = call.getArgument(0);
            return cells.getOrDefault(pos, (pos.getY() == ground ? Blocks.STONE : Blocks.AIR).defaultBlockState());
        });
        when(level.getChunkForCollisions(anyInt(), anyInt())).thenReturn(level);
        when(level.getBlockFloorHeight(any(VoxelShape.class), any())).thenCallRealMethod();
        when(level.getBlockCollisions(isNull(), any(AABB.class))).thenCallRealMethod();
        when(level.getBlockCollisionsFromContext(any(CollisionContext.class), any(AABB.class))).thenCallRealMethod();
    }

    private JsonArray nbt(Tag value) {
        var buf = new RegistryFriendlyByteBuf(Unpooled.buffer(), access);
        try {
            buf.writeNbt(value);
            var bytes = new JsonArray();
            while (buf.isReadable()) bytes.add(buf.readUnsignedByte());
            return bytes;
        } finally {
            buf.release();
        }
    }

    private static JsonArray xyz(BlockPos pos) {
        var location = new JsonArray();
        location.add(pos.getX());
        location.add(pos.getY());
        location.add(pos.getZ());
        return location;
    }

    private void record(String name, LevelData.RespawnData data, boolean forced, boolean geometry) throws IOException {
        var config = new ServerPlayer.RespawnConfig(data, forced);
        var spawnTag = LevelData.RespawnData.CODEC.encodeStart(NbtOps.INSTANCE, data).getOrThrow();
        var playerTag = ServerPlayer.RespawnConfig.CODEC.encodeStart(NbtOps.INSTANCE, config).getOrThrow();
        var decoded = ServerPlayer.RespawnConfig.CODEC.parse(NbtOps.INSTANCE, playerTag).getOrThrow();
        if (!config.equals(decoded) || !data.equals(LevelData.RespawnData.CODEC.parse(NbtOps.INSTANCE, spawnTag).getOrThrow()))
            throw new AssertionError("Respawn codec " + name);
        var row = new JsonObject();
        row.addProperty("name", name);
        row.addProperty("dimension", data.dimension().identifier().toString());
        row.add("pos", xyz(data.pos()));
        var rotation = new JsonArray();
        rotation.add(data.yaw());
        rotation.add(data.pitch());
        row.add("rotation", rotation);
        row.addProperty("forced", forced);
        row.add("respawn", nbt(spawnTag));
        row.add("config", nbt(playerTag));
        if (geometry) {
            row.addProperty("ground", ground);
            var blocks = new JsonArray();
            cells.forEach((pos, state) -> {
                var cell = xyz(pos);
                cell.add(Block.getId(state));
                blocks.add(cell);
            });
            row.add("blocks", blocks);
            var result = ServerPlayer.findRespawnAndUseSpawnBlock(level, decoded, true);
            if (result.isPresent()) {
                var target = result.get();
                if (name.startsWith("anchor_") && (!target.isAnchorSpawn() || target.isBedSpawn()
                        || (target.consumeAnchorCharge() == null) != forced)) {
                    throw new AssertionError("Anchor flags " + name);
                }
                var pose = new JsonArray();
                pose.add(target.position().x);
                pose.add(target.position().y);
                pose.add(target.position().z);
                pose.add(target.yaw());
                pose.add(target.pitch());
                row.add("pose", pose);
                ++resolved;
            } else {
                row.add("pose", JsonNull.INSTANCE);
                ++failed;
            }
        }
        out.write(row.toString());
        out.newLine();
        ++rows;
    }

    private void bed(Block block, BlockPos pos, Direction direction) {
        var state = block.defaultBlockState().setValue(AbstractBedBlock.FACING, direction);
        cells.put(pos, state.setValue(AbstractBedBlock.PART, BedPart.HEAD));
        cells.put(pos.relative(direction.getOpposite()), state.setValue(AbstractBedBlock.PART, BedPart.FOOT));
    }

    private void sample(String name, int yaw) throws IOException {
        // Direct construction retains +180 as accepted by the saved codec.
        var data = new LevelData.RespawnData(GlobalPos.of(Level.OVERWORLD, HEAD), yaw, 17.5F);
        record(name, data, false, true);
    }

    private void surround() {
        for (int x = -1; x <= 1; ++x)
            for (int z = -1; z <= 2; ++z)
                if (x != 0 || z < 0 || z > 1) cells.put(HEAD.offset(x, 0, z), Blocks.STONE.defaultBlockState());
    }

    private void beds() throws IOException {
        for (var facing : List.of(Direction.NORTH, Direction.EAST, Direction.SOUTH, Direction.WEST)) {
            cells.clear();
            bed(Blocks.BED.red(), HEAD, facing);
            for (int yaw = -180; yaw <= 180; yaw += 45) sample(facing.getSerializedName() + "_" + yaw, yaw);
        }
        cells.clear();
        bed(Blocks.BED.blue(), HEAD, Direction.NORTH);
        var first = HEAD.east();
        for (var obstacle : List.of(Blocks.STONE, Blocks.OAK_SLAB, Blocks.FIRE, Blocks.CACTUS, Blocks.WATER,
                Blocks.END_PORTAL, Blocks.END_GATEWAY, Blocks.SWEET_BERRY_BUSH, Blocks.POWDER_SNOW)) {
            cells.put(first, obstacle.defaultBlockState());
            sample("side_" + obstacle.getDescriptionId(), 0);
        }
        cells.remove(first);
        var slab = Blocks.OAK_SLAB.defaultBlockState();
        cells.put(first.below(), slab);
        sample("below_slab", 0);
        cells.put(first.below(), slab.setValue(SlabBlock.TYPE, SlabType.TOP));
        sample("below_top_slab", 0);
        cells.put(first.below(), Blocks.MAGMA_BLOCK.defaultBlockState());
        sample("below_magma", 0);
        cells.remove(first.below());
        cells.put(first.above(), Blocks.STONE.defaultBlockState());
        sample("headroom", 0);
        cells.remove(first.above());

        surround();
        sample("stand_on_head", 0);
        cells.put(HEAD.above(), Blocks.STONE.defaultBlockState());
        sample("stand_on_foot", 0);
        cells.put(HEAD.south().above(), Blocks.STONE.defaultBlockState());
        sample("blocked", 0);
        cells.put(first, Blocks.FIRE.defaultBlockState());
        sample("danger_fallback", 0);

        cells.clear();
        ground = 62;
        bed(Blocks.BED.blue(), HEAD, Direction.NORTH);
        bed(Blocks.BED.red(), HEAD.below(), Direction.NORTH);
        sample("bunk_lower", 0);
        cells.put(first.below(), Blocks.STONE.defaultBlockState());
        sample("bunk_upper", 0);
        surround();
        sample("bunk_above", 0);
        cells.put(HEAD.above(), Blocks.STONE.defaultBlockState());
        cells.put(HEAD.south().above(), Blocks.STONE.defaultBlockState());
        sample("bunk_blocked", 0);

        cells.clear();
        ground = 63;
        bed(Blocks.STRAW_BED, HEAD, Direction.NORTH);
        sample("straw", 0);
    }

    private void anchors() throws IOException {
        var charged = Blocks.RESPAWN_ANCHOR.defaultBlockState().setValue(RespawnAnchorBlock.CHARGE, 2);
        cells.clear();
        cells.put(HEAD, charged);
        record("anchor_wrong_world", LevelData.RespawnData.of(Level.OVERWORLD, HEAD, 0, 0), false, true);

        var nether = access.lookupOrThrow(Registries.DIMENSION_TYPE).getOrThrow(BuiltinDimensionTypes.NETHER).value();
        when(level.dimension()).thenReturn(Level.NETHER);
        when(level.environmentAttributes()).thenReturn(EnvironmentAttributeSystem.builder()
            .addConstantLayer(nether.attributes()).build());
        var data = LevelData.RespawnData.of(Level.NETHER, HEAD, 30, 15);
        cells.put(HEAD, Blocks.RESPAWN_ANCHOR.defaultBlockState());
        record("anchor_empty", data, false, true);
        record("anchor_forced", data, true, true);

        // Obstruct each previous result so every horizontal offset is selected
        // in turn, including both adjacent layers and the final top center.
        var ring = List.of(HEAD.north(), HEAD.west(), HEAD.south(), HEAD.east(),
            HEAD.north().west(), HEAD.north().east(), HEAD.south().west(), HEAD.south().east());
        var stone = Blocks.STONE.defaultBlockState();
        for (int dy : new int[] {0, -1, 1}) {
            cells.clear();
            cells.put(HEAD, charged);
            ground = 63 + dy;
            for (int i = 0; i < ring.size(); ++i) {
                record("anchor_" + dy + "_" + i, data, false, true);
                cells.put(ring.get(i).above(Math.max(0, dy)), stone);
            }
        }
        record("anchor_top", data, false, true);
        cells.put(HEAD.above(), stone);
        record("anchor_blocked", data, false, true);
        ground = 63;
        cells.remove(HEAD.north().above());
        cells.put(HEAD.north(), Blocks.FIRE.defaultBlockState());
        record("anchor_danger", data, false, true);
        cells.remove(HEAD.west().above());
        record("anchor_safe_first", data, false, true);
    }

    private void cases() throws IOException {
        record("default", LevelData.RespawnData.DEFAULT, false, false);
        record("nether", LevelData.RespawnData.of(Level.NETHER, new BlockPos(-65, 91, -14), 270, -60), true, false);
        record("end", LevelData.RespawnData.of(Level.END, new BlockPos(128, 52, 0), -540, 91), false, false);
        var plugin = ResourceKey.create(Registries.DIMENSION, Identifier.parse("plugin:arena/test"));
        record("plugin", LevelData.RespawnData.of(plugin, new BlockPos(-512, -6, 31), 36.25F, -90), true, false);
        beds();

        cells.clear();
        var pos = new BlockPos(-17, 64, -33);
        var data = LevelData.RespawnData.of(Level.OVERWORLD, pos, -77.5F, 33.25F);
        record("absent", data, false, true);
        record("forced_air", data, true, true);
        for (var block : List.of(Blocks.WATER, Blocks.STONE, Blocks.SHORT_GRASS, Blocks.OAK_SLAB, Blocks.FIRE)) {
            cells.put(pos, block.defaultBlockState());
            record("forced_" + block.getDescriptionId(), data, true, true);
        }
        cells.clear();
        cells.put(pos.above(), Blocks.STONE.defaultBlockState());
        record("forced_ceiling", data, true, true);
        anchors();
    }

    public static void main(String[] args) throws Exception {
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        var access = RegistryDump.load().compositeAccess();
        var root = Files.createDirectories(Path.of(args[0]));
        try (var out = Files.newBufferedWriter(root.resolve("trace.jsonl"))) {
            var trace = new RespawnTrace(access, out);
            trace.cases();
            Bootstrap.realStdoutPrintln("TRACE respawn " + trace.rows + " codec rows, "
                + trace.resolved + " resolved, " + trace.failed + " rejected");
        }
    }
}
