import io.papermc.paper.raytracing.BlockCollisionMode;
import io.papermc.paper.raytracing.RayTraceTarget;
import io.papermc.paper.world.MoonPhase;
import java.io.ByteArrayOutputStream;
import java.io.DataOutputStream;
import java.lang.foreign.Arena;
import java.lang.foreign.FunctionDescriptor;
import java.lang.foreign.Linker;
import java.lang.invoke.MethodHandles;
import java.lang.invoke.MethodType;
import java.nio.ByteBuffer;
import java.nio.charset.StandardCharsets;
import java.util.List;
import java.util.Optional;
import net.minecraft.SharedConstants;
import net.minecraft.nbt.CompoundTag;
import net.minecraft.nbt.IntArrayTag;
import net.minecraft.nbt.ListTag;
import net.minecraft.nbt.NbtIo;
import net.minecraft.server.Bootstrap;
import net.minecraft.world.level.block.Block;
import net.minecraft.world.level.block.Blocks;
import org.bukkit.Bukkit;
import org.bukkit.FeatureFlag;
import org.bukkit.FluidCollisionMode;
import org.bukkit.Location;
import org.bukkit.World;
import org.bukkit.block.Biome;
import org.bukkit.craftbukkit.CraftRegistry;
import org.bukkit.craftbukkit.CraftServer;
import org.bukkit.entity.Player;
import org.bukkit.util.BoundingBox;
import org.bukkit.util.Vector;

import static java.lang.foreign.ValueLayout.JAVA_INT;
import static org.mockito.Mockito.*;

/** Standalone regression for the spatial and introspection methods on the CraftWorld adapter. */
public final class WorldQueriesProbe {
    private static int blockState(int dimension, int x, int y, int z) {
        if (x >= 16) return -2;
        var block = switch (x) {
            case 4 -> Blocks.WATER;
            case 5 -> Blocks.GLASS;
            case 6 -> Blocks.STONE;
            default -> Blocks.AIR;
        };
        return Block.getId(block.defaultBlockState());
    }

    private static void check(boolean condition, String message) {
        if (!condition) throw new AssertionError(message);
    }

    private static void spatial(World world, CraftServer server, RustApiBridge bridge) {
        var start = new Location(world, 2.5, 70.25, 2.5);
        var east = new Vector(1, 0, 0);
        var player = mock(Player.class);
        when(player.getEntityId()).thenReturn(1);
        when(player.getWorld()).thenReturn(world);
        when(player.getBoundingBox()).thenReturn(new BoundingBox(2, 70, 2, 3, 72, 3));
        doReturn(List.of(player)).when(server).getOnlinePlayers();
        when(bridge.nearbyPlayers(eq(0), anyDouble(), anyDouble(), anyDouble(), anyDouble()))
            .thenReturn(new int[] {1});

        check(world.getNearbyPlayers(start, 3).contains(player), "Single-radius nearby players");
        check(world.getNearbyPlayers(start, 3, 2).contains(player), "XZ-radius nearby players");
        check(world.getNearbyPlayers(start, 3, 2, 1).contains(player), "Three-radius nearby players");
        check(world.getNearbyPlayers(start, 3, p -> false).isEmpty(), "Single-radius predicate");
        check(world.getNearbyPlayers(start, 3, 2, p -> p == player).contains(player), "XZ-radius predicate");
        check(world.getNearbyPlayers(start, 3, 2, 1, p -> false).isEmpty(), "Three-radius predicate");

        var fluid = world.rayTrace(ray -> ray.start(start).direction(east).maxDistance(8)
            .targets(RayTraceTarget.BLOCK).fluidCollisionMode(FluidCollisionMode.ALWAYS));
        check(fluid.getHitBlock().getX() == 4 && world.getFluidData(fluid.getHitBlock().getLocation()).isSource(),
            "Builder fluid collision and FluidData");
        var outline = world.rayTrace(ray -> ray.start(start).direction(east).maxDistance(8)
            .targets(RayTraceTarget.BLOCK).fluidCollisionMode(FluidCollisionMode.ALWAYS)
            .blockFilter(block -> block.getX() != 4));
        check(outline.getHitBlock().getX() == 5, "Block predicate excludes the source fluid");
        var visual = world.rayTrace(ray -> ray.start(start).direction(east).maxDistance(8)
            .targets(RayTraceTarget.BLOCK).blockCollisionMode(BlockCollisionMode.VISUAL));
        check(visual.getHitBlock().getX() == 6, "Visual collision mode ignores glass");
        var entity = world.rayTrace(ray -> ray.start(start.clone().add(-1, 0, 0)).direction(east).maxDistance(8)
            .targets(RayTraceTarget.ENTITY, RayTraceTarget.BLOCK)
            .entityFilter(candidate -> candidate == player));
        check(entity.getHitEntity() == player, "Combined trace chooses nearer entity");
        check(world.lineOfSightExists(start, start.clone().add(2, 0, 0)), "Water does not occlude line of sight");
        check(!world.lineOfSightExists(start, start.clone().add(6, 0, 0)), "Wall occludes line of sight");
        check(!world.lineOfSightExists(new Location(world, 15, 70, 2), new Location(world, 17, 70, 2)),
            "Line of sight stops at an unowned column");
        check(world.hasCollisionsIn(new BoundingBox(6.2, 70, 2, 6.7, 70.5, 3)), "Block shape collision");
        check(!world.hasCollisionsIn(new BoundingBox(4.2, 70, 2, 4.7, 70.5, 3)), "Fluid is not a block collision");
    }

    private static void unloading(World world, RustApiBridge bridge) {
        when(bridge.worldChunkSync(0, 0, 0, RustApiBridge.SyncChunk.UNLOAD_REQUEST)).thenReturn(true);
        when(bridge.worldChunkSync(0, 0, 0, RustApiBridge.SyncChunk.UNLOAD_SAVE)).thenReturn(true);
        var chunk = world.getChunkAt(0, 0, false);
        check(world.unloadChunkRequest(0, 0), "World unload request");
        check(chunk.unload(), "Chunk unload defaults to saving");
        check(!chunk.unload(false), "Chunk unload reports native residency");
        verify(bridge).worldChunkSync(0, 0, 0, RustApiBridge.SyncChunk.UNLOAD_DISCARD);
    }

    private static void introspection(World overworld, World end, RustApiBridge bridge) throws java.io.IOException {
        var properties = ByteBuffer.allocate(64).put((byte) 0).put((byte) 1)
            .put("minecraft:vanilla\nminecraft:trade_rebalance".getBytes(StandardCharsets.UTF_8)).flip();
        when(bridge.worldOperation(eq(0), eq(RustApiBridge.WorldOperation.GENERATION_PROPERTIES),
            eq(0), eq(0), eq(0), eq(0), any(byte[].class)))
            .thenAnswer(call -> new RustApiBridge.WorldResult(true, properties.duplicate()));
        check(!overworld.canGenerateStructures() && overworld.hasBonusChest(), "Saved generation flags");
        check(overworld.getFeatureFlags().contains(FeatureFlag.TRADE_REBALANCE), "Enabled experimental feature");
        when(bridge.worldOperation(eq(0), eq(RustApiBridge.WorldOperation.SOURCE_BIOMES),
            anyInt(), anyInt(), anyInt(), anyInt(), any(byte[].class)))
            .thenAnswer(call -> {
                String biomes = call.<Integer>getArgument(5) == 1
                    ? "minecraft:desert" : "minecraft:plains\nminecraft:desert";
                return new RustApiBridge.WorldResult(true, ByteBuffer.wrap(biomes.getBytes(StandardCharsets.UTF_8)));
            });
        var provider = overworld.vanillaBiomeProvider();
        check(provider.getBiome(overworld, 12, 70, 4) == Biome.DESERT
            && provider.getBiomes(overworld).equals(List.of(Biome.PLAINS, Biome.DESERT)), "Generator biome source");

        var pieces = new ListTag();
        pieces.add(new IntArrayTag(new int[] {3, 60, 4, 7, 64, 8}));
        var start = new CompoundTag();
        start.putString("id", "minecraft:monument");
        start.put("pieces", pieces);
        var marker = new CompoundTag();
        marker.putInt("test:marker", 42);
        start.put("StructureBukkitValues", marker);
        var starts = new ListTag();
        starts.add(start);
        var bytes = new ByteArrayOutputStream();
        NbtIo.writeAnyTag(starts, new DataOutputStream(bytes));
        when(bridge.worldOperation(eq(0), eq(RustApiBridge.WorldOperation.GENERATED_STRUCTURES),
            eq(0), eq(0), eq(0), eq(0), any(byte[].class)))
            .thenAnswer(call -> new RustApiBridge.WorldResult(true, ByteBuffer.wrap(bytes.toByteArray())));
        var chunk = overworld.getChunkAt(0, 0, false);
        var monument = chunk.getStructures().iterator().next();
        check(monument.getPieces().size() == 1 && overworld.getStructures(0, 0, monument.getStructure()).size() == 1,
            "Chunk and world structure collections");
        check(Integer.valueOf(42).equals(monument.getPersistentDataContainer().get(
            new org.bukkit.NamespacedKey("test", "marker"), org.bukkit.persistence.PersistentDataType.INTEGER)),
            "Saved structure plugin data");
        check(overworld.hasStructureAt(new Location(overworld, 7, 64, 8), monument.getStructure())
            && !overworld.hasStructureAt(new Location(overworld, 7, 65, 8), monument.getStructure()),
            "Inclusive structure piece boundaries");

        var state = new CompoundTag();
        state.putBoolean("previously_killed", true);
        state.putInt("gateway_count", 4);
        state.putIntArray("portal", new int[] {0, 64, 0});
        when(bridge.worldOperation(eq(2), eq(RustApiBridge.WorldOperation.DRAGON_BATTLE),
            eq(0), eq(0), eq(0), eq(0), any(byte[].class)))
            .thenReturn(new RustApiBridge.WorldResult(true, ByteBuffer.wrap(LivePersistentData.encode(state))));
        var battle = end.getEnderDragonBattle();
        check(overworld.getEnderDragonBattle() == null && battle != null, "End-only dragon battle");
        check(battle.hasBeenPreviouslyKilled() && battle.getGatewayCount() == 4
            && battle.getEndPortalLocation().equals(new Location(end, 0, 64, 0)), "Current dragon battle state");
    }

    public static void main(String[] args) throws Exception {
        var stderr = System.err;
        Thread.currentThread().setUncaughtExceptionHandler((thread, failure) -> failure.printStackTrace(stderr));
        CraftAliases.install();
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        CraftRegistry.setMinecraftRegistry(RegistryDump.load().compositeAccess());
        var server = mock(CraftServer.class);
        when(server.getLogger()).thenReturn(java.util.logging.Logger.getLogger(WorldQueriesProbe.class.getName()));
        Bukkit.setServer(server);

        try (var arena = Arena.ofConfined()) {
            var state = MethodHandles.lookup().findStatic(WorldQueriesProbe.class, "blockState",
                MethodType.methodType(int.class, int.class, int.class, int.class, int.class));
            var entry = Linker.nativeLinker().upcallStub(state,
                FunctionDescriptor.of(JAVA_INT, JAVA_INT, JAVA_INT, JAVA_INT, JAVA_INT), arena);
            var bridge = mock(RustApiBridge.class);
            when(bridge.worldChunkLoaded(eq(0), intThat(x -> x <= 0), anyInt())).thenReturn(true);
            var overworld = RustWorld.live(name -> Optional.of(entry), bridge, 0).world;
            var end = RustWorld.live(name -> Optional.of(entry), bridge, 2).world;
            var clock = ThreadLocal.withInitial(() -> 96_000L);
            var timed = new RustWorld(name -> Optional.of(entry), clock).world;
            check(timed.getMoonPhase() == MoonPhase.NEW_MOON, "Overworld clock drives the moon phase");
            check(end.getMoonPhase() == MoonPhase.FULL_MOON, "End uses the default moon phase");
            spatial(overworld, server, bridge);
            unloading(overworld, bridge);
            introspection(overworld, end, bridge);
        }
        Bootstrap.realStdoutPrintln("WorldQueriesProbe passed");
    }
}
