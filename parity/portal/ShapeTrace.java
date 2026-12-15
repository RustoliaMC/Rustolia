import ca.spottedleaf.moonrise.patches.collisions.CollisionUtil;
import com.google.gson.Gson;
import java.io.PrintWriter;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import net.minecraft.SharedConstants;
import net.minecraft.core.BlockPos;
import net.minecraft.core.Direction.Axis;
import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.server.Bootstrap;
import net.minecraft.server.level.ServerLevel;
import net.minecraft.util.BlockUtil;
import net.minecraft.world.entity.Entity;
import net.minecraft.world.entity.EntityDimensions;
import net.minecraft.world.entity.ExperienceOrb;
import net.minecraft.world.entity.PositionMoveRotation;
import net.minecraft.world.level.block.Blocks;
import net.minecraft.world.level.block.NetherPortalBlock;
import net.minecraft.world.level.block.state.BlockState;
import net.minecraft.world.level.portal.PortalShape;
import net.minecraft.world.level.portal.TeleportTransition;
import net.minecraft.world.phys.Vec3;
import net.minecraft.world.phys.shapes.Shapes;
import net.minecraft.world.phys.shapes.VoxelShape;
import org.bukkit.craftbukkit.util.BlockStateListPopulator;
import static org.mockito.Mockito.*;

/** Geometry with vanilla tags. The Bukkit snapshot collector is inert
 * and collisions use supplied shapes. No portal events, chunk loading or transfers. */
public final class ShapeTrace {
    private final ServerLevel level = mock(ServerLevel.class, withSettings().stubOnly());
    private final Map<BlockPos, BlockState> cells = new LinkedHashMap<>();
    private final Gson json = new Gson();
    private final PrintWriter out;

    private record Rect(int[] min, Axis axis, int width, int height) {}
    private record Cell(int[] pos, String block, Axis axis) {}
    private record Scan(int[] at, Axis preferred, int low, int high,
                        List<Cell> cells, Rect empty, boolean complete, Rect area) {}
    private record Travel(Rect entry, Rect exit, double[] position, float[] size,
                          long[] relative, long[] destination, float yaw,
                          float[] rotation, long[] velocity, float[] absolute, long[] rotated) {}

    private ShapeTrace(PrintWriter out) {
        this.out = out;
        when(level.getMinecraftWorld()).thenReturn(level);
        when(level.getBlockState(any())).thenAnswer(call -> cells.getOrDefault(
            (BlockPos) call.getArgument(0), Blocks.AIR.defaultBlockState()));
    }

    private static int[] pos(BlockPos p) {
        return new int[]{p.getX(), p.getY(), p.getZ()};
    }

    private static long[] bits(Vec3 p) {
        return new long[]{Double.doubleToLongBits(p.x), Double.doubleToLongBits(p.y), Double.doubleToLongBits(p.z)};
    }

    private static BlockState portal(Axis axis) {
        return Blocks.NETHER_PORTAL.defaultBlockState().setValue(NetherPortalBlock.AXIS, axis);
    }

    private static Object field(PortalShape shape, String key) throws Exception {
        var field = PortalShape.class.getDeclaredField(key);
        field.setAccessible(true);
        return field.get(shape);
    }

    private static Rect bounds(PortalShape shape) throws Exception {
        if (shape == null) return null;
        var axis = (Axis) field(shape, "axis");
        var origin = (BlockPos) field(shape, "bottomLeft");
        int width = (int) field(shape, "width");
        var min = axis == Axis.X ? origin.west(width - 1) : origin;
        return new Rect(pos(min), axis, width, (int) field(shape, "height"));
    }

    private void scan(BlockPos at, Axis preferred, int low, int high) throws Exception {
        when(level.getMinY()).thenReturn(low);
        when(level.getMaxY()).thenReturn(high - 1);
        var empty = PortalShape.findEmptyPortalShape(level, at, preferred);
        boolean complete = PortalShape.findAnyShape(level, at, preferred).isComplete();
        var block = level.getBlockState(at);
        Rect area = null;
        if (block.is(Blocks.NETHER_PORTAL)) {
            Axis axis = block.getValue(NetherPortalBlock.AXIS);
            var found = BlockUtil.getLargestRectangleAround(at, axis, 21, Axis.Y, 21, p -> level.getBlockState(p) == block);
            area = new Rect(pos(found.minCorner), axis, found.axis1Size, found.axis2Size);
        }
        var rows = cells.entrySet().stream().map(e -> new Cell(pos(e.getKey()),
            BuiltInRegistries.BLOCK.getKey(e.getValue().getBlock()).toString(),
            e.getValue().getOptionalValue(NetherPortalBlock.AXIS).orElse(null))).toList();
        out.println(json.toJson(Map.of("scan", new Scan(pos(at), preferred, low, high, rows,
            bounds(empty.orElse(null)), complete, area))));
    }

    private void frame(Axis axis, int width, int height, int y, int low, int high) throws Exception {
        cells.clear();
        var min = new BlockPos(-17, y, 15);
        var stone = Blocks.OBSIDIAN.defaultBlockState();
        for (int i = 0; i < width; i++) {
            cells.put(min.relative(axis, i).below(), stone);
            cells.put(min.relative(axis, i).above(height), stone);
        }
        for (int j = 0; j < height; j++) {
            cells.put(min.above(j).relative(axis, -1), stone);
            cells.put(min.above(j).relative(axis, width), stone);
        }
        var at = min.relative(axis, width / 2).above(height / 2);
        scan(at, axis, low, high);
        if (width < 2 || height < 3 || width > 21 || height > 21) return;
        Axis other = axis == Axis.X ? Axis.Z : Axis.X;
        cells.put(min, Blocks.FIRE.defaultBlockState());
        cells.put(at, Blocks.SOUL_FIRE.defaultBlockState());
        scan(at, other, low, high);
        cells.put(min.below(), Blocks.CRYING_OBSIDIAN.defaultBlockState());
        scan(at, axis, low, high);
        cells.put(min.below(), stone);
        cells.remove(min.above(height));
        scan(at, axis, low, high);
        cells.put(min.above(height), stone);
        cells.put(min, Blocks.STONE.defaultBlockState());
        scan(at, axis, low, high);
        cells.put(min, portal(axis));
        scan(at, axis, low, high);
        for (int i = 0; i < width; i++)
            for (int j = 0; j < height; j++) cells.put(min.relative(axis, i).above(j), portal(axis));
        scan(at, axis, low, high);
        // Shape completeness counts both axes, but BlockUtil tests exact identity.
        cells.put(min, portal(other));
        scan(at, axis, low, high);
        cells.remove(at.above());
        cells.remove(at.relative(axis, -1).below());
        scan(at, axis, low, high);
    }

    private void travel(Axis in, Axis to) {
        cells.clear();
        var source = new BlockPos(-17, 64, 15);
        var dest = new BlockPos(31, 77, -8);
        var entry = new BlockUtil.FoundRectangle(source, 2, 3);
        var exit = new BlockUtil.FoundRectangle(dest, 5, 6);
        cells.put(dest, portal(to));
        var entity = mock(Entity.class);
        for (float[] size : List.of(new float[]{0.6F, 1.8F}, new float[]{0.6F, 1.5F}, new float[]{2, 3}, new float[]{5, 7})) {
            var dimensions = EntityDimensions.scalable(size[0], size[1]);
            when(entity.getDimensions(any())).thenReturn(dimensions);
            float[][] rotations = {{0, 0}, {173.25F, -48.5F}, {-92.5F, 94F}, {33554432F, -90F}};
            int index = 0;
            for (double t : new double[]{-0.5, 0.5, 1.25, 3.5}) {
                Vec3 point = new Vec3(-17 + t, 64 + t, 15.25 + t);
                var fraction = PortalShape.getRelativePosition(entry, in, point, dimensions);
                var transition = NetherPortalBlock.createDimensionTransition(
                    level, exit, in, fraction, entity, TeleportTransition.DO_NOTHING);
                var rotation = rotations[index++];
                var velocity = new Vec3(t * 0.5, t - 0.5, -0.375);
                var current = new PositionMoveRotation(point, velocity, rotation[0], rotation[1]);
                var absolute = PositionMoveRotation.calculateAbsolute(current,
                    PositionMoveRotation.of(transition), transition.relatives());
                out.println(json.toJson(Map.of("travel", new Travel(new Rect(pos(source), in, 2, 3),
                    new Rect(pos(dest), to, 5, 6), new double[]{point.x, point.y, point.z},
                    size, bits(fraction), bits(transition.position()), transition.yRot(), rotation, bits(velocity),
                    new float[]{absolute.yRot(), absolute.xRot()}, bits(absolute.deltaMovement())))));
            }
        }
    }

    private record Obstacle(int[] pos, double[] min, double[] max) {
        Obstacle(int x, int y, int z, double h) {
            this(new int[]{x, y, z}, new double[]{0, 0, 0}, new double[]{1, h, 1});
        }
        VoxelShape shape() {
            return Shapes.box(min[0], min[1], min[2], max[0], max[1], max[2]).move(pos[0], pos[1], pos[2]);
        }
    }

    private record Fit(boolean orb, long[] position, float[] size, Obstacle[] cells, long[] expected) {}

    // Supply the immutable block shapes only. Both callers use the real
    // Level.findFreePosition and its VoxelShape Boolean operations.
    private void fit(boolean orb, Vec3 feet, float w, float h, Obstacle... blocks) throws Exception {
        var world = mock(ServerLevel.class, withSettings().stubOnly());
        var shapes = java.util.Arrays.stream(blocks).map(Obstacle::shape).toList();
        when(world.findFreePosition(any(), any(), any(), anyDouble(), anyDouble(), anyDouble())).thenCallRealMethod();
        Vec3 result;
        try (var mockQuery = mockStatic(CollisionUtil.class, call -> {
            if (!"getCollisionsForBlocksOrWorldBorder".equals(call.getMethod().getName())) {
                return call.callRealMethod();
            }
            List<VoxelShape> results = call.getArgument(3);
            results.addAll(shapes);
            return !results.isEmpty();
        })) {
            if (orb) {
                var xp = mock(ExperienceOrb.class, call -> "unstuckIfPossible".equals(call.getMethod().getName())
                    ? call.callRealMethod() : RETURNS_DEFAULTS.answer(call));
                when(xp.level()).thenReturn(world);
                when(xp.position()).thenReturn(feet);
                when(xp.getBbWidth()).thenReturn(w);
                when(xp.getBbHeight()).thenReturn(h);
                Vec3[] moved = {feet};
                doAnswer(call -> { moved[0] = call.getArgument(0); return null; }).when(xp).setPos(any(Vec3.class));
                var unstuck = ExperienceOrb.class.getDeclaredMethod("unstuckIfPossible", double.class);
                unstuck.setAccessible(true);
                unstuck.invoke(xp, (double) w);
                result = moved[0];
            } else {
                result = PortalShape.findCollisionFreePosition(feet, world, mock(Entity.class), EntityDimensions.scalable(w, h));
            }
        }
        out.println(json.toJson(Map.of("fit", new Fit(orb, bits(feet),
            new float[]{w, h}, blocks, bits(result)))));
    }

    private void collisions() throws Exception {
        var cube = new Obstacle(0, 0, 0, 1);
        var slab = new Obstacle(0, 0, 0, 0.5);
        var roof = new Obstacle(0, 2, 0, 1);
        var floor = new Vec3(0.5, 0, 0.5);
        fit(false, floor, 0.6F, 1.8F);
        fit(false, floor, 0.6F, 1.8F, cube);
        fit(false, floor, 0.6F, 1.8F, slab);
        fit(false, floor, 0.6F, 1.8F, slab, roof);
        fit(false, floor, 0.6F, 1.5F, slab, roof);
        fit(false, floor, 0.6F, 4.01F, cube);
        fit(false, floor, 4.01F, 1.8F, slab);
        fit(false, new Vec3(0, 0, 0.5), 0.6F, 1.8F, cube);
        fit(false, new Vec3(-0.125, 0, -0.125), 0.6F, 1.8F, cube);
        fit(false, new Vec3(-0.125, 0, -0.125), 0.6F, 1.8F, cube,
            new Obstacle(-1, 0, 0, 1), new Obstacle(0, 0, -1, 1));
        fit(false, new Vec3(29999981.5, -61.875, -16.5), 0.6F, 1.8F, new Obstacle(29999981, -62, -17, 0.5));
        for (double y : new double[]{0.75, 0.750000001, 0.751, 0.9375}) {
            fit(true, new Vec3(0.5, y, 0.5), 0.5F, 0.5F, cube);
        }
        fit(true, new Vec3(-0.125, 0.25, -0.125), 0.5F, 0.5F, cube);
        fit(true, new Vec3(1.125, 0.875, 1.125), 0.5F, 0.5F, cube);
        fit(true, new Vec3(0.5, 0.375, 0.5), 0.5F, 0.5F, slab);
        fit(true, new Vec3(-0.125, 0.25, -0.125), 0.5F, 0.5F, cube,
            new Obstacle(-1, 0, 0, 1), new Obstacle(0, 0, -1, 1));
    }

    public static void main(String[] args) throws Exception {
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        var access = RegistryDump.load().compositeAccess();
        try (var out = new PrintWriter(Files.newBufferedWriter(Path.of(args[0])))) {
            CreateTrace.dump(out);
            PodiumTrace.dump(out, access);
            try (var collector = mockConstruction(BlockStateListPopulator.class)) {
                scans(out);
            }
        }
    }

    private static void scans(PrintWriter out) throws Exception {
        var trace = new ShapeTrace(out);
        for (Axis axis : List.of(Axis.X, Axis.Z)) {
            trace.frame(axis, 2, 3, -63, -64, 320);
            trace.frame(axis, 4, 5, 250, 0, 256);
            trace.frame(axis, 21, 21, 80, -64, 320);
            trace.frame(axis, 1, 3, 70, -64, 320);
            trace.frame(axis, 2, 2, 70, -64, 320);
            trace.frame(axis, 22, 3, 70, -64, 320);
            trace.frame(axis, 2, 22, 70, -64, 320);
            trace.travel(axis, Axis.X);
            trace.travel(axis, Axis.Z);
        }
        trace.collisions();
        LookupTrace.dump(out);
    }
}
