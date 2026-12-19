import ca.spottedleaf.moonrise.common.util.TickThread;
import ca.spottedleaf.moonrise.patches.chunk_system.scheduling.ChunkHolderManager;
import ca.spottedleaf.moonrise.patches.chunk_system.scheduling.ChunkTaskScheduler;
import io.papermc.paper.datapack.PaperDatapackManager;
import io.papermc.paper.plugin.manager.PaperPluginManagerImpl;
import io.papermc.paper.plugin.provider.type.spigot.SpigotPluginProvider;
import io.papermc.paper.threadedregions.RegionizedServer;
import io.papermc.paper.threadedregions.RegionizedTaskQueue;
import io.papermc.paper.threadedregions.RegionizedWorldData;
import io.papermc.paper.threadedregions.ThreadedRegionizer;
import io.papermc.paper.threadedregions.TickRegionScheduler.TickThreadRunner;
import io.papermc.paper.threadedregions.TickRegions.TickRegionData;
import io.papermc.paper.threadedregions.TickRegions.TickRegionSectionData;
import io.papermc.paper.threadedregions.scheduler.AsyncScheduler;
import io.papermc.paper.threadedregions.scheduler.FoliaGlobalRegionScheduler;
import io.papermc.paper.threadedregions.scheduler.FoliaRegionScheduler;
import io.papermc.paper.threadedregions.scheduler.RegionScheduler;
import it.unimi.dsi.fastutil.objects.Reference2ReferenceOpenHashMap;
import java.io.File;
import java.io.IOException;
import java.io.StringReader;
import java.lang.foreign.Arena;
import java.nio.charset.MalformedInputException;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.NoSuchFileException;
import java.nio.file.Path;
import java.util.HashSet;
import java.util.List;
import java.util.Properties;
import java.util.Set;
import java.util.concurrent.ConcurrentHashMap;
import java.util.concurrent.FutureTask;
import java.util.concurrent.atomic.AtomicInteger;
import java.util.function.Consumer;
import java.util.jar.JarFile;
import java.util.logging.Logger;
import net.kyori.adventure.text.Component;
import net.kyori.adventure.text.serializer.legacy.LegacyComponentSerializer;
import net.kyori.adventure.text.serializer.plain.PlainTextComponentSerializer;
import net.minecraft.SharedConstants;
import net.minecraft.core.BlockPos;
import net.minecraft.core.SectionPos;
import net.minecraft.server.Bootstrap;
import net.minecraft.server.ReloadableServerRegistries;
import net.minecraft.server.level.ServerLevel;
import net.minecraft.server.packs.repository.ServerPacksSource;
import net.minecraft.world.level.Level;
import net.minecraft.world.level.block.Block;
import net.minecraft.world.level.block.Blocks;
import net.minecraft.world.level.block.state.BlockState;
import net.minecraft.world.level.chunk.PalettedContainer;
import net.minecraft.world.level.chunk.Strategy;
import org.bukkit.Bukkit;
import org.bukkit.Material;
import org.bukkit.NamespacedKey;
import org.bukkit.UnsafeValues;
import org.bukkit.World;
import org.bukkit.block.data.BlockData;
import org.bukkit.command.CommandMap;
import org.bukkit.command.SimpleCommandMap;
import org.bukkit.permissions.PermissibleBase;
import org.bukkit.craftbukkit.CraftChunk;
import org.bukkit.craftbukkit.CraftRegistry;
import org.bukkit.craftbukkit.CraftServer;
import org.bukkit.craftbukkit.CraftWorld;
import org.bukkit.craftbukkit.scheduler.CraftScheduler;
import org.bukkit.craftbukkit.util.CraftMagicNumbers;
import org.bukkit.entity.Player;
import org.bukkit.event.Event;
import org.bukkit.event.weather.LightningStrikeEvent;
import org.bukkit.permissions.Permissible;
import org.bukkit.plugin.Plugin;
import org.bukkit.plugin.ServicesManager;
import org.bukkit.plugin.SimplePluginManager;
import org.bukkit.plugin.SimpleServicesManager;
import org.bukkit.plugin.UnknownDependencyException;
import org.bukkit.plugin.java.JavaPlugin;
import org.bukkit.plugin.java.PluginClassLoader;
import org.bukkit.plugin.messaging.Messenger;
import org.mockito.ArgumentMatchers;
import static org.mockito.Mockito.*;

/** Test only the fixture built from source, without booting a Minecraft server. */
public final class PluginProbe {
    private final CraftServer server;
    private final CraftWorld canvasWorld;
    private final ServerLevel level;
    private final ThreadLocal<Long> clock = ThreadLocal.withInitial(() -> 0L);
    private volatile World world;
    private LiveHost live;
    private PaperPluginManagerImpl manager;
    private ServicesManager services = new SimpleServicesManager();
    private RegionScheduler scheduler;
    private FoliaGlobalRegionScheduler global;
    private ClassLoader previous;
    private record Traces(List<String> scheduling, List<String> services) {}
    private volatile Traces result;

    private static final class FoliaBukkitScheduler extends CraftScheduler {
        FoliaBukkitScheduler() {
            // There is no legacy async queue to service.
            super(true);
        }

        @Override public void cancelTask(int taskId) {}

        @Override public void cancelTasks(Plugin plugin) {
            if (plugin == null) throw new IllegalArgumentException("Cannot cancel tasks of null plugin");
        }
    }

    static void field(Object instance, String name, Object value) throws Exception {
        var field = instance.getClass().getDeclaredField(name);
        field.setAccessible(true);
        field.set(instance, value);
    }

    @SuppressWarnings({"deprecation", "removal"})
    private PluginProbe() throws Exception {
        // Tag constants resolve through Bukkit on first use, including damage types
        // from the data-pack registry. Load and bind the vanilla tags first.
        var registries = CraftRegistry.getMinecraftRegistry();
        if (registries == null) {
            registries = RegistryDump.load().compositeAccess();
            CraftRegistry.setMinecraftRegistry(registries);
        }
        server = mock(CraftServer.class, withSettings().stubOnly());
        canvasWorld = mock(CraftWorld.class, withSettings().stubOnly());
        level = mock(ServerLevel.class, withSettings().stubOnly());

        var unsafe = mock(UnsafeValues.class, withSettings().stubOnly());
        var dedicated = mock(net.minecraft.server.dedicated.DedicatedServer.class, withSettings().stubOnly());
        var packs = ServerPacksSource.createVanillaTrustedRepository();
        packs.reload();
        packs.setSelected(List.of("vanilla"), false);
        when(server.getServer()).thenReturn(dedicated);
        when(server.getDatapackManager()).thenReturn(new PaperDatapackManager(packs));
        when(dedicated.reloadableRegistries()).thenReturn(new ReloadableServerRegistries.Holder(registries));
        when(unsafe.processClass(any(), anyString(), any())).thenAnswer(call -> call.getArgument(2));
        when(unsafe.getDataVersion()).thenAnswer(call -> CraftMagicNumbers.INSTANCE.getDataVersion());
        when(unsafe.getProtocolVersion()).thenAnswer(call -> CraftMagicNumbers.INSTANCE.getProtocolVersion());
        when(unsafe.getMaterial(nullable(String.class), anyInt())).thenAnswer(call ->
            CraftMagicNumbers.INSTANCE.getMaterial(call.getArgument(0), call.getArgument(1)));
        when(unsafe.getInternalPotionData(nullable(NamespacedKey.class))).thenAnswer(call ->
            CraftMagicNumbers.INSTANCE.getInternalPotionData(call.getArgument(0)));
        when(server.getUnsafe()).thenReturn(unsafe);
        when(server.getLogger()).thenReturn(Logger.getLogger("Rustolia"));
        when(server.getWarningState()).thenReturn(org.bukkit.Warning.WarningState.DEFAULT);
        bindServerDirectory();
        when(server.getPluginManager()).thenCallRealMethod();
        when(server.getScheduler()).thenReturn(new FoliaBukkitScheduler());
        when(server.getRegionScheduler()).thenAnswer(call -> scheduler);
        when(server.getGlobalRegionScheduler()).thenAnswer(call -> global);
        when(server.getAsyncScheduler()).thenReturn(mock(AsyncScheduler.class, withSettings().stubOnly()));
        when(server.getServicesManager()).thenAnswer(call -> services);
        when(server.getMessenger()).thenReturn(mock(Messenger.class, withSettings().stubOnly()));
        when(server.getWorld(anyString())).thenAnswer(call -> {
            String name = call.getArgument(0);
            if (name.equals("fixture") && live == null) return visibleWorld();
            for (World level : visibleWorlds()) if (name.equals(level.getName())) return level;
            return null;
        });
        when(server.getWorld(any(org.bukkit.NamespacedKey.class))).thenAnswer(call -> byKey(call.getArgument(0)));
        when(server.getWorld(any(net.kyori.adventure.key.Key.class))).thenAnswer(call -> byKey(call.getArgument(0)));
        when(server.getWorlds()).thenAnswer(call -> visibleWorlds());
        when(server.getOnlinePlayers()).thenAnswer(call -> live == null ? List.of() : live.onlinePlayers());
        when(server.getPlayer(any(java.util.UUID.class))).thenAnswer(call -> live == null ? null
            : live.onlinePlayers().stream().filter(p -> p.getUniqueId().equals(call.getArgument(0))).findFirst().orElse(null));
        when(server.getPlayerExact(anyString())).thenAnswer(call -> live == null ? null
            : live.onlinePlayers().stream().filter(p -> p.getName().equalsIgnoreCase(call.getArgument(0))).findFirst().orElse(null));
        when(server.getPlayer(nullable(String.class))).thenCallRealMethod();
        when(server.isPrimaryThread()).thenAnswer(call -> {
            if (live != null) return live.isPrimaryThread();
            if (scheduler instanceof RustScheduler rust) return rust.isGlobal() || rust.owns(0, 0) || rust.owns(96, 0);
            return TickThread.isTickThread();
        });
        when(server.isOwnedByCurrentRegion(any(World.class), anyInt(), anyInt())).thenAnswer(call ->
            owns(call.getArgument(0), call.getArgument(1), call.getArgument(2)));
        when(server.isOwnedByCurrentRegion(any(org.bukkit.Location.class))).thenAnswer(call -> {
            org.bukkit.Location location = call.getArgument(0);
            return owns(location.getWorld(), location.getBlockX() >> 4, location.getBlockZ() >> 4);
        });
        when(server.isOwnedByCurrentRegion(any(org.bukkit.block.Block.class))).thenCallRealMethod();
        when(server.isOwnedByCurrentRegion(any(org.bukkit.entity.Entity.class))).thenAnswer(call ->
            live != null && live.ownsEntity(call.getArgument(0)));
        when(server.isGlobalTickThread()).thenAnswer(call ->
            scheduler instanceof RustScheduler rust ? rust.isGlobal() : RegionizedServer.isGlobalTickThread());
        doCallRealMethod().when(server).getTag(nullable(String.class), nullable(NamespacedKey.class), any());
        doCallRealMethod().when(server).getTags(nullable(String.class), any());
        doCallRealMethod().when(server).getRegistry(any());
        doCallRealMethod().when(server).getLootTable(nullable(NamespacedKey.class));
        doCallRealMethod().when(server).getItemFactory();
        doCallRealMethod().when(server).getEntityFactory();
        doCallRealMethod().when(server).createBlockData(nullable(Material.class));
        doCallRealMethod().when(server).createBlockData(nullable(String.class));
        doCallRealMethod().when(server).createBlockData(nullable(Material.class), nullable(String.class));
        doCallRealMethod().when(server).createBlockData(nullable(Material.class), ArgumentMatchers.<Consumer<BlockData>>any());
        Bukkit.setServer(server);
    }

    @SuppressWarnings("deprecation")
    private void bindServerDirectory() {
        var version = SharedConstants.getCurrentVersion().name();
        when(server.getName()).thenReturn("Rustolia");
        when(server.getVersion()).thenReturn("Rustolia (MC: " + version + ")");
        when(server.getBukkitVersion()).thenReturn("26.3");
        when(server.getMinecraftVersion()).thenReturn(version);

        var dedicatedRoot = System.getenv("RUSTOLIA_PLUGIN_SERVER_ROOT");
        var root = PluginLibraries.serverRoot();
        var plugins = new File(root.toFile(), "plugins");
        when(server.getWorldContainer()).thenReturn(root.toFile());
        when(server.getPluginsFolder()).thenReturn(plugins);
        when(server.getUpdateFolder()).thenReturn("update");
        when(server.getUpdateFolderFile()).thenReturn(new File(plugins, "update"));

        var properties = dedicatedRoot == null ? new Properties() : serverProperties(root);
        when(server.getIp()).thenReturn(properties.getProperty("server-ip", ""));
        when(server.getOnlineMode()).thenReturn(Boolean.parseBoolean(
            properties.getProperty("online-mode", dedicatedRoot == null ? "false" : "true")));
        when(server.getAllowNether()).thenReturn(true);
        when(server.getAllowEnd()).thenReturn(true);
        var legacy = LegacyComponentSerializer.legacySection();
        var motd = legacy.deserialize(properties.getProperty("motd", "A Minecraft Server"));
        when(server.getMotd()).thenReturn(legacy.serialize(motd));
        when(server.motd()).thenReturn(motd);
    }

    static Properties serverProperties(Path root) {
        var file = root.resolve("server.properties");
        var properties = new Properties();
        try {
            String contents;
            try {
                contents = Files.readString(file);
            } catch (MalformedInputException ignored) {
                contents = Files.readString(file, StandardCharsets.ISO_8859_1);
            }
            properties.load(new StringReader(contents));
        } catch (NoSuchFileException ignored) {
            // Use server defaults when there is no properties file.
        } catch (IOException error) {
            throw new IllegalStateException("Could not read server.properties in " + root, error);
        }
        return properties;
    }

    private boolean owns(World target, int x, int z) {
        return live == null ? target == world && owns(x, z) : live.owns(target, x, z);
    }

    private List<World> visibleWorlds() {
        var primary = visibleWorld();
        return live == null || primary == null ? PortalEvents.worlds(primary) : live.worlds.list();
    }

    private World byKey(net.kyori.adventure.key.Key key) {
        for (World level : visibleWorlds()) if (key.equals(level.getKey())) return level;
        return null;
    }

    private World visibleWorld() {
        return live instanceof PluginLauncher launcher && !launcher.worldVisible() ? null : world;
    }

    // Exercise the real CraftWorld.getBlockAt, CraftChunk, CraftBlock and
    // TickThread checks. Only the ServerLevel boundary below the Bukkit
    // methods is substituted with a sparse grid of Canvas block palettes.
    private void configureCanvasBlocks() throws Exception {
        field(canvasWorld, "world", level);
        when(canvasWorld.getHandle()).thenReturn(level);
        when(canvasWorld.getTime()).thenAnswer(call -> clock.get());
        when(level.getMinecraftWorld()).thenReturn(level);
        when(level.getWorld()).thenReturn(canvasWorld);
        when(level.dimension()).thenReturn(Level.OVERWORLD);
        when(level.getMinY()).thenReturn(-64);
        when(level.getMaxY()).thenReturn(319);
        when(canvasWorld.getBlockAt(anyInt(), anyInt(), anyInt())).thenCallRealMethod();
        when(canvasWorld.getChunkAt(anyInt(), anyInt())).thenAnswer(call -> {
            if (!owns(call.getArgument(0), call.getArgument(1))) throw new IllegalStateException("Wrong owner");
            return new CraftChunk(level, call.getArgument(0), call.getArgument(1));
        });
        var sections = new ConcurrentHashMap<SectionPos, PalettedContainer<BlockState>>();
        var strategy = Strategy.createForBlockStates(Block.BLOCK_STATE_REGISTRY);
        when(level.getBlockState(any(BlockPos.class))).thenAnswer(call -> {
            BlockPos pos = call.getArgument(0);
            var proposed = BlockEvents.canvasPreview(pos);
            if (proposed != null) return proposed;
            var section = sections.get(SectionPos.of(pos));
            return section == null ? Blocks.AIR.defaultBlockState()
                : section.get(pos.getX() & 15, pos.getY() & 15, pos.getZ() & 15);
        });
        when(level.setBlock(any(BlockPos.class), any(BlockState.class), anyInt())).thenAnswer(call -> {
            BlockPos pos = call.getArgument(0);
            BlockState next = call.getArgument(1);
            if (((int) call.getArgument(2) & Block.UPDATE_NEIGHBORS) != 0) {
                throw new AssertionError("Unexpected physics update");
            }
            var section = sections.computeIfAbsent(SectionPos.of(pos),
                ignored -> new PalettedContainer<>(Blocks.AIR.defaultBlockState(), strategy, null));
            return section.getAndSet(pos.getX() & 15, pos.getY() & 15, pos.getZ() & 15, next) != next;
        });
    }

    private boolean owns(int x, int z) {
        if (scheduler instanceof RustScheduler rust) return rust.owns(x, z);
        return TickThread.isTickThreadFor(level, x, z);
    }

    private static SpigotPluginProvider provider(Path path, JarFile jar) throws Exception {
        var factory = SpigotPluginProvider.FACTORY;
        var meta = factory.create(jar, jar.getJarEntry("plugin.yml"));
        return factory.build(jar, meta, path);
    }

    private void descriptors(Path canvas, Path unsupported, Path missing) throws Exception {
        try (var jar = new JarFile(canvas.toFile())) {
            if (!provider(canvas, jar).getMeta().isFoliaSupported()) throw new AssertionError("Canvas flag ignored");
        }
        try (var jar = new JarFile(unsupported.toFile())) {
            provider(unsupported, jar);
            throw new AssertionError("Unmarked plugin accepted");
        } catch (RuntimeException ex) {
            if (!ex.getMessage().contains("not marked as supporting Folia")) throw ex;
        }
        try (var jar = new JarFile(missing.toFile())) {
            var provider = provider(missing, jar);
            provider.setContext(new PaperPluginManagerImpl(server, mock(CommandMap.class), null));
            provider.createInstance();
            throw new AssertionError("Missing hard dependency accepted");
        } catch (UnknownDependencyException expected) {
            if (!expected.getMessage().contains("MissingDependency")) throw expected;
        }
    }

    @SuppressWarnings("unchecked")
    private void driveCanvas(FoliaRegionScheduler canvas, Runnable enable, Runnable finish) throws Exception {
        var chunks = mock(ChunkTaskScheduler.class);
        field(chunks, "chunkHolderManager", mock(ChunkHolderManager.class));
        when(level.moonrise$getChunkTaskScheduler()).thenReturn(chunks);
        when(level.moonrise$getRegionChunkShift()).thenReturn(4);
        var taskData = new RegionizedTaskQueue.WorldRegionTaskData(level);
        field(level, "taskQueueRegionData", taskData);
        ThreadedRegionizer.RegionCallbacks<TickRegionData, TickRegionSectionData> callbacks =
            mock(ThreadedRegionizer.RegionCallbacks.class);
        when(callbacks.createNewData(any())).thenAnswer(call -> {
            var data = mock(TickRegionData.class, CALLS_REAL_METHODS);
            field(data, "world", level);
            field(data, "regionizedData", new Reference2ReferenceOpenHashMap<>());
            field(data, "taskQueueData", new RegionizedTaskQueue.RegionTaskQueueData(taskData, data));
            doNothing().when(data).setHasTasks();
            return data;
        });
        var grid = new ThreadedRegionizer<>(8, 1.0 / 6.0, 1, 1, 4, level, callbacks);
        field(level, "regioniser", grid);
        grid.addChunk(0, 0);
        grid.addChunk(7, 0);
        grid.addChunk(96, 0);
        var west = grid.getRegionAtSynchronised(0, 0);
        var east = grid.getRegionAtSynchronised(96, 0);
        if (west == east) throw new AssertionError("Expected two Canvas regions");
        onOwner(west, () -> {
            clock.set(1L);
            enable.run();
            onOwner(east, () -> {
                east.getData().getTaskQueueData().drainTasks();
                canvas.tick();
                return null;
            });
            globalTicks(2);
            for (long tick = 2; tick <= 7; ++tick) {
                west.getData().getTaskQueueData().drainTasks();
                clock.set(tick);
                canvas.tick();
            }
            globalTicks(4);
            finish.run();
            return null;
        });
    }

    private void globalTicks(int count) throws Exception {
        var job = new FutureTask<Void>(() -> {
            for (int i = 0; i < count; ++i) global.tick();
            return null;
        });
        var owner = new TickThreadRunner(Thread.currentThread().getThreadGroup(), job, "Canvas global fixture");
        owner.currentTickingTask = RegionizedServer.getGlobalTickData();
        owner.start();
        job.get();
        owner.join();
    }

    private void onOwner(ThreadedRegionizer.ThreadedRegion<TickRegionData, TickRegionSectionData> region,
                         java.util.concurrent.Callable<Void> action) throws Exception {
        var data = mock(RegionizedWorldData.class);
        field(data, "world", level);
        var job = new FutureTask<Void>(() -> {
            if (!region.tryMarkTicking(() -> false)) throw new AssertionError("Region busy");
            try {
                return action.call();
            } finally {
                region.markNotTicking();
            }
        });
        var owner = new TickThreadRunner(Thread.currentThread().getThreadGroup(), job, "Canvas fixture");
        owner.currentTickingRegion = region;
        owner.currentTickingWorldRegionizedData = data;
        owner.start();
        job.get();
        owner.join();
    }

    @SuppressWarnings("removal")
    private void setupManager(SimpleCommandMap map, boolean live) throws Exception {
        var wrapper = new SimplePluginManager(server, map);
        manager = live ? new LivePluginManager(server, map, wrapper)
            : new PaperPluginManagerImpl(server, map, wrapper);
        wrapper.paperPluginManager = manager;
        field(server, "pluginManager", wrapper);
        field(server, "paperPluginManager", manager);
    }

    private void setupManager() throws Exception {
        setupManager(mock(SimpleCommandMap.class), false);
    }

    private JavaPlugin load(Path path, JarFile jar) throws Exception {
        var provider = provider(path, jar);
        provider.setContext(manager);
        JavaPlugin plugin = provider.createInstance();
        var loader = plugin.getClass().getClassLoader();
        if (!(loader instanceof PluginClassLoader) || loader == previous
            || JavaPlugin.getProvidingPlugin(plugin.getClass()) != plugin) {
            throw new AssertionError("Expected an isolated plugin class loader");
        }
        previous = loader;
        try (var resource = plugin.getResource("plugin.yml")) {
            if (resource == null) throw new AssertionError("Missing plugin resource");
        }
        manager.loadPlugin(plugin);
        plugin.onLoad();
        return plugin;
    }

    private <T extends LiveHost> T attach(T host) {
        live = host;
        scheduler = host.scheduler;
        services = host.scheduler.services;
        global = host.scheduler;
        world = host.blocks.world;
        return host;
    }

    private SimpleCommandMap commands() {
        var map = new SimpleCommandMap(server, new java.util.LinkedHashMap<>());
        var console = mock(org.bukkit.command.ConsoleCommandSender.class, withSettings().stubOnly());
        when(console.getName()).thenReturn("CONSOLE");
        when(console.isOp()).thenReturn(true);
        when(server.getConsoleSender()).thenReturn(console);
        when(server.getCommandMap()).thenReturn(map);
        when(server.getPluginCommand(anyString())).thenAnswer(call ->
            map.getCommand(call.getArgument(0)) instanceof org.bukkit.command.PluginCommand c ? c : null);
        when(server.permissionMessage()).thenReturn(
            net.kyori.adventure.text.Component.text("You do not have permission to use this command"));
        return map;
    }

    private void broadcastConsole() {
        var console = server.getConsoleSender();
        var permissions = new PermissibleBase(console);
        when(console.hasPermission(anyString())).thenAnswer(call -> permissions.hasPermission((String) call.getArgument(0)));
        doAnswer(call -> {
            permissions.recalculatePermissions();
            return null;
        }).when(console).recalculatePermissions();
        doAnswer(call -> {
            server.getLogger().info(PlainTextComponentSerializer.plainText().serialize(call.getArgument(0)));
            return null;
        }).when(console).sendMessage(any(Component.class));
    }

    private static final class LivePluginManager extends PaperPluginManagerImpl {
        private final CraftServer server;

        @SuppressWarnings("removal")
        LivePluginManager(CraftServer server, CommandMap map, SimplePluginManager wrapper) {
            super(server, map, wrapper);
            this.server = server;
        }

        @Override public Set<Permissible> getPermissionSubscriptions(String permission) {
            var subscribers = new HashSet<>(super.getPermissionSubscriptions(permission));
            subscribers.removeIf(subscriber -> subscriber instanceof Player player && !player.isOnline());
            var registered = getPermission(permission);
            if (registered != null) {
                for (var player : server.getOnlinePlayers()) {
                    if (player.isOnline() && registered.getDefault().getValue(player.isOp())) {
                        subscribers.add(player);
                    }
                }
            }
            return Set.copyOf(subscribers);
        }

        @Override public void callEvent(Event event) {
            if (event instanceof LightningStrikeEvent lightning) {
                var dispatched = RustWorld.pluginLightningEvent(lightning);
                super.callEvent(dispatched);
                lightning.setCancelled(dispatched.isCancelled());
            } else {
                super.callEvent(event);
            }
        }
    }

    static PluginLauncher launcher(Arena arena, Path library) throws Exception {
        var probe = new PluginProbe();
        var map = probe.commands();
        probe.setupManager(map, true);
        probe.broadcastConsole();
        return probe.attach(new PluginLauncher(arena, library, probe.manager, map));
    }

    static void permissionReference(Path foundation, Path garden) throws Exception {
        var probe = new PluginProbe();
        var map = probe.commands();
        probe.setupManager(map, false);
        probe.global = new FoliaGlobalRegionScheduler();
        when(probe.server.isPrimaryThread()).thenReturn(true);
        when(probe.canvasWorld.getName()).thenReturn("fixture");
        try (var dependency = new JarFile(foundation.toFile()); var fixture = new JarFile(garden.toFile())) {
            probe.load(foundation, dependency);
            var guard = probe.load(garden, fixture);
            try {
                PermissionReference.run(probe.server, map, () -> probe.world = probe.canvasWorld);
                // GardenGuard's unrelated game-rule task needs a running
                // world. Drive only the task submitted by the STARTUP plugin.
                probe.global.cancelTasks(guard);
                probe.globalTicks(1);
            } finally {
                probe.manager.disablePlugins();
            }
        }
    }

    // This comparison runs in a fresh JVM without the native library.
    // Foundation owns the registrations so the GardenGuard listener can
    // run without also starting its scheduled live-world tasks.
    static void foodReference(Path foundation, Path garden) throws Exception {
        reference(foundation, garden, (server, level, listener) -> LifeReference.run(server, level));
    }

    interface Reference {
        void compare(CraftServer server, ServerLevel level, JavaPlugin listener) throws Exception;
    }

    static void reference(Path foundation, Path garden, Reference test) throws Exception {
        var probe = new PluginProbe();
        probe.setupManager();
        probe.world = probe.canvasWorld;
        probe.global = new FoliaGlobalRegionScheduler();
        when(probe.server.isPrimaryThread()).thenReturn(true);
        try (var dependency = new JarFile(foundation.toFile()); var fixture = new JarFile(garden.toFile())) {
            var owner = probe.load(foundation, dependency);
            probe.manager.enablePlugin(owner);
            var listener = probe.load(garden, fixture);
            try (var loader = (PluginClassLoader) listener.getClass().getClassLoader()) {
                try {
                    probe.manager.registerEvents((org.bukkit.event.Listener) listener, owner);
                    test.compare(probe.server, probe.level, listener);
                } finally {
                    probe.manager.disablePlugin(owner);
                }
            }
        }
    }

    private void runLive(Path library, Path path) throws Throwable {
        setupManager();
        try (var arena = Arena.ofShared(); var jar = new JarFile(path.toFile())) {
            var live = attach(new LiveGame(arena, library, manager));
            var plugin = load(path, jar);
            manager.addPermissions(plugin.getPluginMeta().getPermissions());
            live.exercise(plugin);
            live.verifyRetired(plugin);
        }
    }

    @SuppressWarnings("unchecked")
    private static List<String> snapshot(Plugin plugin) {
        try {
            return (List<String>) plugin.getClass().getMethod("snapshot").invoke(plugin);
        } catch (ReflectiveOperationException error) {
            throw new AssertionError(error);
        }
    }

    private Traces run(Path path, List<Path> serviceJars, RegionScheduler region, RustApiBridge api) throws Throwable {
        result = null;
        setupManager();
        scheduler = region;
        services = region instanceof RustScheduler rust ? rust.services : new SimpleServicesManager();
        world = region instanceof RustScheduler rust ? rust.blocks.world : canvasWorld;
        if (world == canvasWorld) configureCanvasBlocks();
        global = region instanceof RustScheduler rust ? rust : new FoliaGlobalRegionScheduler();
        var unrelated = mock(Plugin.class);
        when(unrelated.isEnabled()).thenReturn(true);
        var ran = new AtomicInteger();
        try (var jar = new JarFile(path.toFile()); var providers = new PluginSet(api)) {
            providers.prepare(serviceJars);
            var plugin = load(path, jar);
            var edits = new BlockEvents(manager, plugin, unrelated, world,
                region instanceof RustScheduler rust ? rust.blocks : null);
            Runnable enable = () -> {
                global.runDelayed(unrelated, task -> ran.incrementAndGet(), 4);
                manager.enablePlugin(plugin);
                edits.whileEnabled();
                providers.load(manager);
                providers.enable(manager, org.bukkit.plugin.PluginLoadOrder.STARTUP);
                providers.enable(manager, org.bukkit.plugin.PluginLoadOrder.POSTWORLD);
            };
            Runnable finish = () -> {
                if (plugin.isEnabled()) throw new AssertionError("Self-disable failed");
                if (plugin.getResource("plugin.yml") != null) throw new AssertionError("Loader still open after disable");
                if (ran.get() != 1) throw new AssertionError("Unrelated plugin's task was cancelled");
                edits.afterDisable();
                var client = manager.getPlugin("ServiceClient");
                var base = manager.getPlugin("ServiceBase");
                if (client.isEnabled() || !base.isEnabled() || !services.getRegistrations(client).isEmpty()
                    || services.getRegistrations(base).size() != 1 || services.getKnownServices().size() != 1) {
                    throw new AssertionError("Provider cleanup after self-disable failed");
                }
                manager.disablePlugin(base);
                if (!services.getKnownServices().isEmpty() || !services.getRegistrations(base).isEmpty()
                    || !org.bukkit.event.HandlerList.getRegisteredListeners(base).isEmpty()) {
                    throw new AssertionError("Service survived plugin manager shutdown");
                }
                result = new Traces(snapshot(plugin), snapshot(base));
            };
            try (edits) {
                if (region instanceof RustScheduler rust) rust.drive(clock, enable, finish, 1 + serviceJars.size());
                else driveCanvas((FoliaRegionScheduler) region, enable, finish);
            }
            if (result == null) throw new AssertionError("Missing plugin trace");
            return result;
        }
    }

    public static void main(String[] args) throws Throwable {
        CraftAliases.install();
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        if (args.length == 3 && args[0].equals("--live")) {
            new PluginProbe().runLive(Path.of(args[1]), Path.of(args[2]));
            Bootstrap.realStdoutPrintln("TRACE LiveEdits verified 5 network actions, 2 visits, 75 chunks, 25 forgotten");
            return;
        }
        var probe = new PluginProbe();
        probe.descriptors(Path.of(args[2]), Path.of(args[3]), Path.of(args[4]));
        var jar = Path.of(args[1]);
        // Supply the dependent JAR first to exercise actual host ordering.
        var serviceJars = List.of(Path.of(args[5]), Path.of(args[6]));
        System.out.println("The Java fixture intentionally triggers three Canvas TickThread ownership violations.");
        var library = Path.of(args[0]);
        Traces baseline;
        try (var arena = Arena.ofConfined()) {
            var api = new RustApiBridge(java.lang.foreign.SymbolLookup.libraryLookup(library, arena));
            baseline = probe.run(jar, serviceJars, new FoliaRegionScheduler(), api);
        }
        System.out.println("Canvas plugin trace " + baseline.scheduling());
        Bootstrap.realStdoutPrintln("Canvas service trace " + baseline.services());
        var expected = List.of(
            "load false true", "disabled listeners rejected", "global before enable rejected", "enable true true", "west AIR STONE true",
            "invalid delay rejected", "invalid period rejected", "global delay rejected", "global period rejected",
            "place low AIR STONE GLASS GLASS HAND false", "place monitor true true",
            "place low AIR STONE DIRT DIRT HAND true", "place high DIRT true", "place monitor false false",
            "place low AIR STONE OAK_PLANKS OAK_PLANKS HAND true", "place high OAK_PLANKS true", "place monitor false true",
            "break low OAK_PLANKS false", "break monitor true true 0",
            "break low OAK_PLANKS true", "break high", "break monitor false false 3",
            "global execute true false", "global run RUNNING true RUNNING", "global write rejected true", "global repeat 1 true",
            "global delayed true", "global nested RUNNING", "global repeat 2 true",
            "global cancel NEXT_RUNS_CANCELLED NEXT_RUNS_CANCELLED_ALREADY",
            "immediate true", "east true false false 96 RUNNING AIR GOLD_BLOCK true", "once 2 RUNNING true", "owned true false", "read 7",
            "bottom 127 -64 15 DIAMOND_BLOCK", "west next STONE", "copy Y",
            "wrong thread rejected true", "async write rejected true", "repeat 1 2 true", "log OAK_LOG X",
            "repeat 2 3 true", "log OAK_LOG X",
            "cancel NEXT_RUNS_CANCELLED NEXT_RUNS_CANCELLED_ALREADY", "disable requested 4",
            "disable false CANCELLED_BY_CALLER", "disabled listeners rejected", "disabled registration rejected",
            "manager cancelled true true", "global after disable rejected",
            "FINISHED", "CANCELLED_RUNNING", "CANCELLED", "CANCELLED", "CANCELLED",
            "FINISHED", "FINISHED", "FINISHED", "CANCELLED");
        if (!baseline.scheduling().equals(expected)) throw new AssertionError("Unexpected Canvas trace " + baseline);
        if (baseline.services().size() != 39 || !baseline.services().containsAll(List.of(
            "nested returned fallback", "order winner,h,b,d,c,a,l,fallback",
            "identity winner,h,b,second,d,c,a,l,fallback first",
            "-Greeting second Normal ServiceClient true winner 7", "-Other first Lowest ServiceClient true winner 7",
            "snapshot winner,h,b,d,c,a,l,fallback 7 1", "global true active", "disabling true 2",
            "client disable false active 2", "-Greeting active High ServiceClient false fallback 0",
            "-Greeting late Low ServiceClient false fallback 0", "disabled 0 fallback", "base disable fallback"))) {
            throw new AssertionError("Unexpected Canvas service trace " + baseline.services());
        }
        try (var arena = Arena.ofShared()) {
            var api = new RustApiBridge(java.lang.foreign.SymbolLookup.libraryLookup(library, arena));
            var rust = probe.run(jar, serviceJars, new RustScheduler(arena, library, probe.clock), api);
            if (!rust.equals(baseline)) throw new AssertionError("Rust plugin trace " + rust);
        }
        Bootstrap.realStdoutPrintln("Plugin class loading, native global callbacks, owner-checked block I/O, events, "
            + baseline.services().size() + " service observations and self-disable passed.");
    }
}
