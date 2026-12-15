import ca.spottedleaf.moonrise.common.util.TickThread;
import com.google.gson.JsonArray;
import com.google.gson.JsonObject;
import java.io.BufferedWriter;
import java.io.IOException;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.Arrays;
import java.util.HashSet;
import java.util.List;
import net.minecraft.SharedConstants;
import net.minecraft.core.BlockPos;
import net.minecraft.server.Bootstrap;
import net.minecraft.server.level.ServerLevel;
import net.minecraft.server.level.ServerPlayer;
import net.minecraft.world.entity.EquipmentSlot;
import net.minecraft.world.entity.player.Player;
import net.minecraft.world.item.ItemStack;
import net.minecraft.world.item.Items;
import net.minecraft.world.item.MapItem;
import net.minecraft.world.level.ChunkPos;
import net.minecraft.world.level.Level;
import net.minecraft.world.level.block.Block;
import net.minecraft.world.level.block.Blocks;
import net.minecraft.world.level.block.LiquidBlock;
import net.minecraft.world.level.block.SlabBlock;
import net.minecraft.world.level.block.state.BlockState;
import net.minecraft.world.level.block.state.properties.SlabType;
import net.minecraft.world.level.chunk.LevelChunk;
import net.minecraft.world.level.dimension.DimensionType;
import net.minecraft.world.level.levelgen.Heightmap;
import net.minecraft.world.level.saveddata.maps.MapItemSavedData;
import static org.mockito.Mockito.*;

/** Feed pinned MapItem.update a frozen view. Emit the actual input columns
 * separately so the replay never reconstructs the synthetic terrain by guess. */
public final class MapPaint {
    private static final double X = -3.5, Z = -4.25;
    private final Column[][] columns = new Column[80][80];
    private final LevelChunk[][] chunks = new LevelChunk[5][5];
    private final ServerLevel level = mock(ServerLevel.class, withSettings().stubOnly());
    private final ServerPlayer player = mock(ServerPlayer.class);
    private boolean ownsOrigin;
    private int changed;

    private record Column(int top, BlockState... states) {
        BlockState at(int y) {
            int index = top - y;
            return index < 0 || index >= states.length ? Blocks.AIR.defaultBlockState() : states[index];
        }
    }

    private static Column terrain(int x, int z) {
        var water = Blocks.WATER.defaultBlockState();
        var glass = Blocks.GLASS.defaultBlockState();
        var stone = Blocks.STONE.defaultBlockState();
        var grass = Blocks.GRASS_BLOCK.defaultBlockState();
        // No lower sections in chunk (-1,-1). Depth includes the terminating
        // non-fluid, even when that block lives in an absent section.
        if (z == -4) {
            if (x == -4) return new Column(65, glass);
            if (x == -5) return new Column(65, water, water);
            if (x == -6) return new Column(67, water, water, water, water);
            // Missing the final block changes the shade at these two depths.
            if (x == -7) return new Column(66, water, water, water);
            if (x == -8) return new Column(68, water, water, water, water, water);
        }
        if (x == -42) {
            if (z == -44) return new Column(-65);
            if (z == -43) return new Column(-64, water);
            if (z == -42) return new Column(-60, water, water, water, water, water);
            if (z == -41) return new Column(319, stone);
        }
        if (x < -32) return new Column(64, grass);
        if (x < -16) {
            int depth = 1 + Math.floorMod(z, 10);
            var blocks = new BlockState[depth + 1];
            Arrays.fill(blocks, water);
            if ((x & 1) != 0) blocks[0] = water.setValue(LiquidBlock.LEVEL, 3);
            blocks[depth] = stone;
            return new Column(64, blocks);
        }
        if (x < 0) {
            int top = 64 + Math.floorMod(z, 7);
            return (x & 1) == 0 ? new Column(top + 2, glass, Blocks.AIR.defaultBlockState(), stone)
                : new Column(top, stone);
        }
        if (x < 16) {
            var slab = Blocks.OAK_SLAB.defaultBlockState().setValue(SlabBlock.WATERLOGGED, true)
                .setValue(SlabBlock.TYPE, (z & 1) == 0 ? SlabType.TOP : SlabType.BOTTOM);
            return new Column(64, slab, water, stone);
        }
        // Tied colors in every aligned 2x2 (or larger) area.
        return new Column(64, ((x ^ z) & 1) == 0 ? grass : stone);
    }

    private void load(Path root) throws Exception {
        try (var out = Files.newBufferedWriter(root.resolve("columns.jsonl"))) {
            for (int x = -48; x < 32; ++x) {
                for (int z = -48; z < 32; ++z) {
                    var column = terrain(x, z);
                    columns[x + 48][z + 48] = column;
                    var row = new JsonArray();
                    row.add(x);
                    row.add(z);
                    row.add(column.top);
                    var blocks = new JsonArray();
                    for (var state : column.states) blocks.add(Block.getId(state));
                    row.add(blocks);
                    out.write(row.toString());
                    out.newLine();
                }
            }
        }
        for (int cx = -3; cx <= 1; ++cx) {
            for (int cz = -3; cz <= 1; ++cz) {
                var chunk = mock(LevelChunk.class, withSettings().stubOnly());
                chunks[cx + 3][cz + 3] = chunk;
                when(chunk.getPos()).thenReturn(new ChunkPos(cx, cz));
                when(chunk.getHeight(eq(Heightmap.Types.WORLD_SURFACE), anyInt(), anyInt())).thenAnswer(call -> {
                    int x = call.getArgument(1), z = call.getArgument(2);
                    if (!ownsOrigin && (x >> 4) == 0 && (z >> 4) == 0)
                        throw new AssertionError("Read column outside owner");
                    return columns[x + 48][z + 48].top;
                });
                when(chunk.getBlockState(any(BlockPos.class))).thenAnswer(call -> {
                    BlockPos pos = call.getArgument(0);
                    return columns[pos.getX() + 48][pos.getZ() + 48].at(pos.getY());
                });
            }
        }
        when(level.getChunkIfLoaded(anyInt(), anyInt())).thenAnswer(call -> {
            int x = call.getArgument(0), z = call.getArgument(1);
            return x < -3 || x > 1 || z < -3 || z > 1 ? null : chunks[x + 3][z + 3];
        });
        var overworld = mock(DimensionType.class);
        when(level.dimensionType()).thenReturn(overworld);
        when(level.dimension()).thenReturn(Level.OVERWORLD);
        when(level.getMinY()).thenReturn(-64);
        for (String name : List.of("inventoryMaps", "subscribedMaps")) {
            var field = Player.class.getField(name);
            field.setAccessible(true);
            field.set(player, new HashSet<MapItemSavedData>());
        }
        when(player.getX()).thenReturn(X);
        when(player.getZ()).thenReturn(Z);
        when(player.getPlainTextName()).thenReturn("Mira");
        when(player.level()).thenReturn(level);
        when(player.getItemBySlot(any(EquipmentSlot.class))).thenReturn(ItemStack.EMPTY);
    }

    private void sample(BufferedWriter out, byte scale) throws IOException {
        var map = MapItemSavedData.createFresh(X, Z, scale, true, false, Level.OVERWORLD);
        map.tickCarriedBy(player, new ItemStack(Items.FILLED_MAP));
        var holder = map.carriedByPlayers.get(player);
        for (int step : new int[]{1, 2, 4, 8, 12, 15, 16}) {
            ownsOrigin = step != 1;
            holder.step = step - 1;
            var previous = map.colors.clone();
            ((MapItem)Items.FILLED_MAP).update(level, player, map);
            if (holder.step != step) throw new AssertionError("Missing holder update");
            var row = new JsonObject();
            row.addProperty("scale", scale);
            row.addProperty("x", map.centerX);
            row.addProperty("z", map.centerZ);
            var pose = new JsonArray();
            pose.add(X);
            pose.add(Z);
            row.add("pose", pose);
            row.addProperty("step", step);
            row.addProperty("owned", ownsOrigin);
            var changes = new JsonArray();
            for (int i = 0; i < map.colors.length; ++i) {
                if (map.colors[i] == previous[i]) continue;
                var change = new JsonArray();
                change.add(i);
                change.add(Byte.toUnsignedInt(map.colors[i]));
                changes.add(change);
            }
            changed += changes.size();
            row.add("changes", changes);
            out.write(row.toString());
            out.newLine();
        }
    }

    public static void main(String[] args) throws Exception {
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        RegistryDump.load();
        var root = Files.createDirectories(Path.of(args[0]));
        var trace = new MapPaint();
        trace.load(root);
        try (var thread = mockStatic(TickThread.class);
             var out = Files.newBufferedWriter(root.resolve("trace.jsonl"))) {
            thread.when(() -> TickThread.isTickThreadFor(same(trace.level), any(ChunkPos.class))).thenAnswer(call ->
                trace.ownsOrigin || !ChunkPos.ZERO.equals(call.getArgument(1)));
            for (byte scale = 0; scale <= 4; ++scale) trace.sample(out, scale);
        }
        Bootstrap.realStdoutPrintln("TRACE map paint " + trace.changed + " changed pixels");
    }
}
