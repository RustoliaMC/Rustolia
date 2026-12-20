import ca.spottedleaf.moonrise.common.util.TickThread;
import com.destroystokyo.paper.event.player.PlayerPostRespawnEvent;
import io.canvasmc.canvas.event.PlayerPostRespawnAsyncEvent;
import io.canvasmc.canvas.event.PlayerRespawnAsyncEvent;
import io.papermc.paper.event.player.AbstractRespawnEvent;
import io.papermc.paper.plugin.manager.PaperPluginManagerImpl;
import io.papermc.paper.threadedregions.RegionizedWorldData;
import io.papermc.paper.threadedregions.ThreadedRegionizer;
import io.papermc.paper.threadedregions.TickRegionScheduler.TickThreadRunner;
import io.papermc.paper.threadedregions.TickRegions.TickRegionData;
import io.papermc.paper.threadedregions.TickRegions.TickRegionSectionData;
import java.nio.ByteBuffer;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.List;
import java.util.concurrent.FutureTask;
import java.util.function.Consumer;
import net.minecraft.SharedConstants;
import net.minecraft.core.BlockPos;
import net.minecraft.core.GlobalPos;
import net.minecraft.server.Bootstrap;
import net.minecraft.server.MinecraftServer;
import net.minecraft.server.level.ServerLevel;
import net.minecraft.server.level.ServerPlayer;
import net.minecraft.server.network.ServerGamePacketListenerImpl;
import net.minecraft.world.entity.Entity;
import net.minecraft.world.level.Level;
import net.minecraft.world.level.chunk.ChunkAccess;
import net.minecraft.world.level.dimension.DimensionType;
import net.minecraft.world.level.storage.LevelData;
import net.minecraft.world.level.storage.ServerLevelData;
import net.minecraft.world.phys.AABB;
import org.bukkit.Bukkit;
import org.bukkit.Location;
import org.bukkit.craftbukkit.CraftRegistry;
import org.bukkit.craftbukkit.CraftServer;
import org.bukkit.craftbukkit.CraftWorld;
import org.bukkit.craftbukkit.entity.CraftPlayer;
import org.bukkit.event.EventHandler;
import org.bukkit.event.Listener;
import org.bukkit.event.player.PlayerRespawnEvent;
import org.bukkit.plugin.java.JavaPlugin;
import org.mockito.Answers;
import org.mockito.ArgumentCaptor;
import org.mockito.invocation.InvocationOnMock;
import static org.mockito.Mockito.*;

/** Run the pinned ServerPlayer.respawn method and its actual event callbacks.
 * Use separate controlled owner threads. Chunk loading, player reset, movement,
 * connection storage and final placement are fixture boundaries. */
public final class RespawnReference implements Listener {
    private final ServerLevel level;
    private final CraftWorld world;
    private final CraftPlayer view = mock(CraftPlayer.class, EntityAdapterDefaults::mockDefault);
    private final ServerPlayer player;
    private final Location position;
    private final ThreadedRegionizer<TickRegionData, TickRegionSectionData> grid;
    private final List<String> events = new ArrayList<>();
    private boolean placed;
    private boolean redirect;

    private static void field(Object object, Class<?> type, String key, Object value) throws Exception {
        var field = type.getDeclaredField(key);
        field.setAccessible(true);
        field.set(object, value);
    }

    private static void require(boolean value, String why) {
        if (!value) throw new AssertionError(why);
    }

    private void owner(int chunk, Runnable action) {
        var region = grid.getRegionAtSynchronised(chunk, 2);
        var data = mock(RegionizedWorldData.class);
        when(data.hasEntity(player)).thenAnswer(call -> placed);
        var job = new FutureTask<Void>(() -> {
            require(region.tryMarkTicking(() -> false), "Owner busy");
            try {
                action.run();
            } finally {
                region.markNotTicking();
            }
            return null;
        });
        var thread = new TickThreadRunner(Thread.currentThread().getThreadGroup(), job, "Fixture owner " + chunk);
        thread.currentTickingRegion = region;
        thread.currentTickingWorldRegionizedData = data;
        thread.start();
        try {
            job.get();
            thread.join();
        } catch (Exception ex) {
            throw new AssertionError("Owner failure", ex);
        }
    }

    private Object playerCall(InvocationOnMock call) throws Throwable {
        switch (call.getMethod().getName()) {
            case "reset" -> {
                placed = false;
                events.add("reset");
            }
            case "setPosRaw" -> {
                position.setX(call.getArgument(0));
                position.setY(call.getArgument(1));
                position.setZ(call.getArgument(2));
            }
            case "setYRot" -> position.setYaw(call.getArgument(0));
            case "setXRot" -> position.setPitch(call.getArgument(0));
            case "placeInAsync" -> {
                require(call.getArguments().length == 6 && call.<Boolean>getArgument(5), "Missing respawn flag");
                require(call.getArgument(1) == level && TickThread.isTickThreadFor(level, position.getBlockX() >> 4, 2),
                    "Placement owner");
                placed = true;
                events.add("placed");
                call.<Consumer<Entity>>getArgument(4).accept(player);
            }
        }
        return Answers.RETURNS_DEFAULTS.answer(call);
    }

    @SuppressWarnings("unchecked")
    private RespawnReference(CraftServer server, ServerLevel level) throws Exception {
        this.level = level;
        world = (CraftWorld) Bukkit.getWorld("fixture");
        position = new Location(world, 1576.5, 64, 40.5);
        player = mock(ServerPlayer.class, this::playerCall);
        var minecraft = mock(MinecraftServer.class);
        field(player, ServerPlayer.class, "server", minecraft);
        when(minecraft.overworld()).thenReturn(level);
        when(minecraft.getLevel(Level.OVERWORLD)).thenReturn(level);
        when(world.getHandle()).thenReturn(level);
        when(level.getWorld()).thenReturn(world);
        when(level.getCurrentWorldData()).thenReturn(mock(RegionizedWorldData.class));
        when(level.dimensionType()).thenReturn(mock(DimensionType.class));
        var storage = mock(ServerLevelData.class);
        when(storage.getRespawnData()).thenReturn(new LevelData.RespawnData(
            GlobalPos.of(Level.OVERWORLD, new BlockPos(40, 64, 40)), 0, 0));
        when(level.getLevelData()).thenReturn(storage);
        when(level.getMinY()).thenReturn(-64);
        when(level.getMaxY()).thenReturn(319);
        when(level.noCollision(isNull(), any(AABB.class), eq(true)))
            .thenAnswer(call -> call.<AABB>getArgument(1).minY >= 64);
        when(player.level()).thenReturn(level);
        when(player.getBukkitEntity()).thenReturn(view);
        when(view.getUniqueId()).thenReturn(new java.util.UUID(0, 1));
        when(view.getLocation()).thenAnswer(call -> position.clone());
        when(view.getWorld()).thenReturn(world);
        when(view.getHandle()).thenReturn(player);
        player.connection = mock(ServerGamePacketListenerImpl.class);
        doCallRealMethod().when(player.connection).restartClientLoadTimerAfterRespawn();
        doCallRealMethod().when(player.connection).hasClientLoaded();
        doCallRealMethod().when(player).respawn(any(), any());
        doAnswer(call -> TickThread.isTickThreadFor(player)).when(server).isOwnedByCurrentRegion(view);
        doAnswer(call -> TickThread.isTickThreadFor(level, (int) call.getArgument(1), (int) call.getArgument(2)))
            .when(server).isOwnedByCurrentRegion(eq(world), anyInt(), anyInt());
        ThreadedRegionizer.RegionCallbacks<TickRegionData, TickRegionSectionData> callbacks =
            mock(ThreadedRegionizer.RegionCallbacks.class);
        when(callbacks.createNewData(any())).thenAnswer(call -> mock(TickRegionData.class));
        grid = new ThreadedRegionizer<>(8, 1.0 / 6.0, 1, 1, 4, level, callbacks);
        field(level, ServerLevel.class, "regioniser", grid);
        for (int x : new int[]{2, 98, 194}) grid.addChunk(x, 2);
        doAnswer(call -> {
            var after = call.<Consumer<List<ChunkAccess>>>getArgument(2);
            owner(2, () -> after.accept(List.of()));
            return null;
        }).when(level).loadChunksForMoveAsync(any(), any(), any());
        doAnswer(call -> {
            int target = call.<BlockPos>getArgument(0).getX() >> 4;
            var next = call.<Runnable>getArgument(3);
            if (TickThread.isTickThreadFor(level, target, 2)) next.run();
            else owner(target, next);
            return null;
        }).when(level).canvas$loadOrRunAtChunksAsync(any(BlockPos.class), eq(16), any(), any());
    }

    private void inspect(AbstractRespawnEvent event, boolean post) {
        require(event.getPlayer() == view && !event.isAsynchronous() && TickThread.isTickThread()
            && Bukkit.isPrimaryThread(), "Event identity");
        require(!event.isAnchorSpawn() && !event.isBedSpawn() && !event.isMissingRespawnBlock()
            && event.getRespawnReason() == PlayerRespawnEvent.RespawnReason.DEATH, "Respawn flags");
        require(Bukkit.isOwnedByCurrentRegion(view) == post, "Player ownership");
        require(Bukkit.isOwnedByCurrentRegion(world, post && redirect ? 194 : 2, 2), "Chunk ownership");
        var location = event.getRespawnLocation();
        require(location.equals(new Location(world, 40.5, 64, 40.5)), "Expected original spawn on both events");
        location.setX(777);
        require(event.getRespawnLocation().getX() == 40.5, "Mutable getter exposed event state");
    }

    @EventHandler public void pre(PlayerRespawnAsyncEvent event) {
        inspect(event, false);
        for (var bad : new Location[]{null, new Location(null, 0, 0, 0)}) {
            try {
                event.setRespawnLocation(bad);
                throw new AssertionError("Invalid world accepted");
            } catch (IllegalArgumentException expected) {}
        }
        if (redirect) {
            var location = new Location(world, 3112.5, 64, 40.5, 31.5f, -14);
            event.setRespawnLocation(location);
            location.setX(0);
            require(event.getRespawnLocation().getX() == 3112.5, "Mutable setter input retained");
        }
        events.add("pre " + event.getRespawnLocation().getX());
    }

    @EventHandler public void post(PlayerPostRespawnAsyncEvent event) {
        inspect(event, true);
        require(!player.connection.hasClientLoaded(), "Load timer not restarted");
        var at = event.getPlayer().getLocation();
        require(at.equals(redirect ? new Location(world, 3112.5, 64, 40.5, 31.5f, -14)
            : new Location(world, 40.5, 64, 40.5)), "Wrong placement " + at);
        events.add("post " + event.getRespawnLocation().getX() + " " + at.getX() + " " + at.getYaw() + " " + at.getPitch());
    }

    @EventHandler public void ordinary(PlayerRespawnEvent event) { events.add("unexpected Bukkit respawn"); }
    @EventHandler public void ordinaryPost(PlayerPostRespawnEvent event) { events.add("unexpected Paper post"); }

    private void run(boolean redirect) {
        this.redirect = redirect;
        placed = true;
        events.clear();
        position.setX(1576.5);
        owner(98, () -> player.respawn(ignored -> events.add("complete"), PlayerRespawnEvent.RespawnReason.DEATH));
        var expected = List.of("reset", "pre " + (redirect ? "3112.5" : "40.5"), "placed", "complete",
            redirect ? "post 40.5 3112.5 31.5 -14.0" : "post 40.5 40.5 0.0 0.0");
        require(events.equals(expected), "Canvas trace " + events);
        Bootstrap.realStdoutPrintln("RESPAWN " + events);
        for (String entry : events) {
            if (entry.startsWith("pre ") || entry.startsWith("post ")) {
                Bootstrap.realStdoutPrintln("RESPAWN EVENT " + entry);
            }
        }
    }

    // Exercise the adapter separately from the pinned ServerPlayer trace.
    private void checkBridgeFlags() throws Exception {
        var host = mock(LiveHost.class);
        var manager = mock(PaperPluginManagerImpl.class);
        field(host, LiveHost.class, "manager", manager);
        var worlds = mock(MountedWorlds.class);
        var other = mock(org.bukkit.World.class);
        field(host, LiveHost.class, "worlds", worlds);
        when(worlds.world(0)).thenReturn(world);
        when(worlds.world(1)).thenReturn(other);
        when(host.owns(any(), eq(2), eq(2))).thenReturn(true);
        for (int source = 0; source <= 3; source++) for (boolean alive : new boolean[]{false, true}) {
            for (boolean post : new boolean[]{false, true}) {
                int flags = source | (alive ? 0x80 : 0) | (!post && alive ? 4 : 0);
                var payload = ByteBuffer.allocate(33).putDouble(40.5).putDouble(64).putDouble(40.5)
                    .putFloat(90).putFloat(0).put((byte) flags).array();
                when(host.ownsEntity(view)).thenReturn(post);
                require("allow".equals(PlayerLocations.respawn(host, view, post, payload)), "Unexpected redirect");
                var call = ArgumentCaptor.forClass(AbstractRespawnEvent.class);
                verify(manager).callEvent(call.capture());
                var event = call.getValue();
                require((event instanceof PlayerPostRespawnAsyncEvent) == post
                    && event.getRespawnReason() == (alive ? PlayerRespawnEvent.RespawnReason.END_PORTAL
                        : PlayerRespawnEvent.RespawnReason.DEATH)
                    && event.getRespawnLocation().getWorld() == (!post && alive ? other : world)
                    && event.isBedSpawn() == (source == 1) && event.isMissingRespawnBlock() == (source == 2)
                    && event.isAnchorSpawn() == (source == 3) && event.getRespawnLocation().getYaw() == 90, "Bridge respawn flags");
                clearInvocations(manager);
            }
        }
    }

    private static void compare(CraftServer server, ServerLevel level, JavaPlugin listener) throws Exception {
        var test = new RespawnReference(server, level);
        var manager = server.getPluginManager();
        manager.registerEvents(test, manager.getPlugin("Foundation"));
        test.run(false);
        test.run(true);
        test.checkBridgeFlags();
    }

    public static void main(String[] args) throws Exception {
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        CraftRegistry.setMinecraftRegistry(RegistryDump.load().compositeAccess());
        PluginProbe.reference(Path.of(args[0]), Path.of(args[1]), RespawnReference::compare);
    }
}
