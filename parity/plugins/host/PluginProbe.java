import ca.spottedleaf.moonrise.common.util.TickThread;
import ca.spottedleaf.moonrise.patches.chunk_system.scheduling.ChunkHolderManager;
import ca.spottedleaf.moonrise.patches.chunk_system.scheduling.ChunkTaskScheduler;
import io.papermc.paper.adventure.PaperAdventure;
import io.papermc.paper.datapack.PaperDatapackManager;
import io.papermc.paper.math.Position;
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
import java.awt.image.BufferedImage;
import java.io.File;
import java.io.IOException;
import java.io.StringReader;
import java.lang.foreign.Arena;
import java.lang.invoke.MethodHandle;
import java.lang.invoke.MethodHandles;
import java.lang.invoke.MethodType;
import java.nio.charset.MalformedInputException;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.NoSuchFileException;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.AbstractMap;
import java.util.Collections;
import java.util.HashSet;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Locale;
import java.util.Map;
import java.util.Objects;
import java.util.Optional;
import java.util.UUID;
import java.util.concurrent.atomic.AtomicReference;
import java.util.Properties;
import java.util.Set;
import java.util.concurrent.ConcurrentHashMap;
import java.util.concurrent.FutureTask;
import java.util.concurrent.atomic.AtomicInteger;
import java.util.function.Consumer;
import java.util.jar.JarFile;
import java.util.logging.Logger;
import net.md_5.bungee.api.chat.BaseComponent;
import net.kyori.adventure.text.Component;
import net.kyori.adventure.text.serializer.legacy.LegacyComponentSerializer;
import net.kyori.adventure.text.serializer.plain.PlainTextComponentSerializer;
import net.minecraft.SharedConstants;
import net.minecraft.core.BlockPos;
import net.minecraft.core.RegistryAccess;
import net.minecraft.core.registries.Registries;
import net.minecraft.core.SectionPos;
import net.minecraft.server.Bootstrap;
import net.minecraft.server.ReloadableServerRegistries;
import net.minecraft.server.level.ServerLevel;
import net.minecraft.server.MinecraftServer;
import net.minecraft.server.packs.PackType;
import net.minecraft.server.packs.resources.ReloadableResourceManager;
import net.minecraft.world.level.storage.LevelResource;
import net.minecraft.world.level.storage.LevelStorageSource;
import net.minecraft.world.level.levelgen.structure.templatesystem.StructureTemplateManager;
import net.minecraft.world.level.saveddata.maps.MapId;
import net.minecraft.world.level.saveddata.maps.MapItemSavedData;
import net.minecraft.server.packs.repository.ServerPacksSource;
import net.minecraft.world.entity.EntityEquipment;
import net.minecraft.world.entity.player.Inventory;
import net.minecraft.world.inventory.CraftingContainer;
import net.minecraft.world.inventory.CraftingMenu;
import net.minecraft.world.item.crafting.RecipeManager;
import net.minecraft.world.item.crafting.RecipeType;
import net.minecraft.world.item.crafting.RepairItemRecipe;
import net.minecraft.world.level.Level;
import net.minecraft.world.level.block.Block;
import net.minecraft.world.level.block.Blocks;
import net.minecraft.world.level.block.state.BlockState;
import net.minecraft.world.level.chunk.PalettedContainer;
import net.minecraft.world.level.chunk.Strategy;
import org.bukkit.Bukkit;
import org.bukkit.GameMode;
import org.bukkit.Location;
import org.bukkit.Server;
import org.bukkit.configuration.file.YamlConfiguration;
import org.bukkit.inventory.ItemCraftResult;
import org.bukkit.inventory.ItemStack;
import org.bukkit.inventory.Recipe;
import org.bukkit.util.BoundingBox;
import org.bukkit.util.Vector;
import org.bukkit.Material;
import org.bukkit.NamespacedKey;
import org.bukkit.World;
import org.bukkit.WorldCreator;
import org.bukkit.inventory.meta.MapMeta;
import org.bukkit.map.MapCursor;
import org.bukkit.map.MapView;
import org.bukkit.block.data.BlockData;
import org.bukkit.command.CommandMap;
import org.bukkit.command.SimpleCommandMap;
import org.bukkit.permissions.Permission;
import org.bukkit.permissions.PermissibleBase;
import org.bukkit.craftbukkit.CraftChunk;
import org.bukkit.craftbukkit.map.CraftMapView;
import org.bukkit.craftbukkit.structure.CraftStructureManager;
import org.bukkit.craftbukkit.util.CraftIconCache;
import org.bukkit.craftbukkit.CraftRegistry;
import org.bukkit.craftbukkit.util.CraftChatMessage;
import org.bukkit.craftbukkit.CraftServer;
import org.bukkit.craftbukkit.CraftServerLinks;
import org.bukkit.craftbukkit.CraftWorld;
import org.bukkit.craftbukkit.command.CraftConsoleCommandSender;
import org.bukkit.craftbukkit.command.ServerCommandSender;
import org.bukkit.craftbukkit.entity.CraftPlayer;
import org.bukkit.craftbukkit.event.CraftEventFactory;
import org.bukkit.craftbukkit.inventory.CraftItemCraftResult;
import org.bukkit.craftbukkit.inventory.CraftItemStack;
import org.bukkit.craftbukkit.metadata.EntityMetadataStore;
import org.bukkit.craftbukkit.metadata.PlayerMetadataStore;
import org.bukkit.craftbukkit.metadata.WorldMetadataStore;
import org.bukkit.craftbukkit.scheduler.CraftScheduler;
import org.bukkit.craftbukkit.util.ApiVersion;
import org.bukkit.craftbukkit.util.CraftMagicNumbers;
import org.bukkit.entity.Player;
import org.bukkit.event.Event;
import org.bukkit.event.EventPriority;
import org.bukkit.event.Listener;
import org.bukkit.event.weather.LightningStrikeEvent;
import org.bukkit.permissions.Permissible;
import org.bukkit.plugin.EventExecutor;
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
    private volatile LiveHost live;
    private PaperPluginManagerImpl manager;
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
        bindField(instance.getClass(), instance, name, value);
    }

    private static void bindField(Class<?> owner, Object instance, String name, Object value)
            throws ReflectiveOperationException {
        var field = owner.getDeclaredField(name);
        field.setAccessible(true);
        field.set(instance, value);
    }

    @SuppressWarnings({"deprecation", "removal"})
    static Server.Spigot bindSpigot(CraftServer server) throws ReflectiveOperationException {
        var root = server.getWorldContainer().toPath();
        var bukkitConfig = loadServerYaml(root, "bukkit.yml");
        var spigotConfig = loadServerYaml(root, "spigot.yml");
        var paperConfig = loadServerYaml(root, "config/paper-global.yml");
        var spigot = new Server.Spigot() {
            @Override public YamlConfiguration getConfig() { return getSpigotConfig(); }
            @Override public YamlConfiguration getSpigotConfig() { return spigotConfig; }
            @Override public YamlConfiguration getBukkitConfig() { return bukkitConfig; }
            @Override public YamlConfiguration getPaperConfig() { return paperConfig; }
            @Override public void restart() { server.restart(); }

            @Override public void broadcast(BaseComponent component) {
                server.broadcast(PaperAdventure.asAdventure(CraftChatMessage.bungeeToVanilla(new BaseComponent[] { component })));
            }

            @Override public void broadcast(BaseComponent... components) {
                server.broadcast(PaperAdventure.asAdventure(CraftChatMessage.bungeeToVanilla(components)));
            }
        };
        bindField(CraftServer.class, server, "spigot", spigot);
        bindField(CraftServer.class, server, "configuration", bukkitConfig);
        doReturn(spigot).when(server).spigot();
        doCallRealMethod().when(server).restart();
        doCallRealMethod().when(server).reload();
        doCallRealMethod().when(server).reloadData();
        return spigot;
    }

    private static YamlConfiguration loadServerYaml(Path root, String name) {
        var path = root.resolve(name);
        if (!Files.isRegularFile(path)) path = Path.of(name);
        return Files.isRegularFile(path) ? YamlConfiguration.loadConfiguration(path.toFile()) : new YamlConfiguration();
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

        var dedicated = mock(net.minecraft.server.dedicated.DedicatedServer.class, withSettings().stubOnly());
        field(server, "console", dedicated);
        dedicated.server = server;
        var players = mock(net.minecraft.server.dedicated.DedicatedPlayerList.class, withSettings().stubOnly());
        doReturn(players).when(dedicated).getPlayerList();
        doAnswer(call -> server.getPlayerExact(call.getArgument(0)) instanceof CraftPlayer player
            ? player.getHandle() : null).when(players).getPlayerByName(anyString());
        doAnswer(call -> server.getPlayer((java.util.UUID) call.getArgument(0)) instanceof CraftPlayer player
            ? player.getHandle() : null).when(players).getPlayer(any(java.util.UUID.class));
        server.activeCompatibilities = Set.of();
        CraftMagicNumbers.INSTANCE.getCommodore().updateReroute(server.activeCompatibilities::contains);
        doCallRealMethod().when(server).getServer();
        doReturn(new ReloadableServerRegistries.Holder(registries)).when(dedicated).reloadableRegistries();
        doReturn(registries.freeze()).when(dedicated).registryAccess();
        doReturn(CraftMagicNumbers.INSTANCE).when(server).getUnsafe();
        field(server, "logger", Logger.getLogger("Rustolia"));
        field(server, "warningState", org.bukkit.Warning.WarningState.DEFAULT);
        field(server, "offlinePlayers", new ConcurrentHashMap<>());
        field(server, "entityMetadata", new EntityMetadataStore());
        field(server, "playerMetadata", new PlayerMetadataStore());
        field(server, "worldMetadata", new WorldMetadataStore());
        field(server, "worlds", new AbstractMap<String, World>() {
            @Override public Set<Entry<String, World>> entrySet() {
                var snapshot = new LinkedHashMap<String, World>();
                for (World level : visibleWorlds()) {
                    snapshot.put(level.getName().toLowerCase(Locale.ROOT), level);
                }
                return Collections.unmodifiableMap(snapshot).entrySet();
            }
        });
        doCallRealMethod().when(server).getLogger();
        doCallRealMethod().when(server).getWarningState();
        doCallRealMethod().when(server).getEntityMetadata();
        doCallRealMethod().when(server).getPlayerMetadata();
        doCallRealMethod().when(server).getWorldMetadata();
        bindServerDirectory(dedicated);
        bindResources(registries);
        bindWorldFactories(dedicated);
        bindRecipes(dedicated, registries);
        PluginAdmission.bindProfiles(server);
        doCallRealMethod().when(server).getPluginManager();
        doReturn(new FoliaBukkitScheduler()).when(server).getScheduler();
        doAnswer(call -> scheduler).when(server).getRegionScheduler();
        doAnswer(call -> global).when(server).getGlobalRegionScheduler();
        doReturn(mock(AsyncScheduler.class, withSettings().stubOnly())).when(server).getAsyncScheduler();
        field(server, "servicesManager", new SimpleServicesManager());
        doCallRealMethod().when(server).getServicesManager();
        doReturn(mock(Messenger.class, withSettings().stubOnly())).when(server).getMessenger();
        doAnswer(call -> {
            String name = call.getArgument(0);
            if (name.equals("fixture") && live == null) return visibleWorld();
            for (World level : visibleWorlds()) if (name.equals(level.getName())) return level;
            return null;
        }).when(server).getWorld(anyString());
        doAnswer(call -> byKey(call.getArgument(0))).when(server).getWorld(any(org.bukkit.NamespacedKey.class));
        doAnswer(call -> byKey(call.getArgument(0))).when(server).getWorld(any(net.kyori.adventure.key.Key.class));
        doAnswer(call -> visibleWorlds()).when(server).getWorlds();
        doAnswer(call -> live == null ? List.of() : live.onlinePlayers()).when(server).getOnlinePlayers();
        doAnswer(call -> live == null ? null
            : live.onlinePlayers().stream().filter(p -> p.getUniqueId().equals(call.getArgument(0))).findFirst().orElse(null)).when(server).getPlayer(any(java.util.UUID.class));
        doAnswer(call -> live == null ? null
            : live.onlinePlayers().stream().filter(p -> p.getName().equalsIgnoreCase(call.getArgument(0))).findFirst().orElse(null)).when(server).getPlayerExact(anyString());
        doCallRealMethod().when(server).getPlayer(nullable(String.class));
        doAnswer(call -> {
            if (live != null) return live.isPrimaryThread();
            if (scheduler instanceof RustScheduler rust) return rust.isGlobal() || rust.owns(0, 0) || rust.owns(96, 0);
            return TickThread.isTickThread();
        }).when(server).isPrimaryThread();
        doAnswer(call ->
            owns(call.getArgument(0), call.getArgument(1), call.getArgument(2))).when(server).isOwnedByCurrentRegion(any(World.class), anyInt(), anyInt());
        doAnswer(call -> {
            org.bukkit.Location location = call.getArgument(0);
            return owns(location.getWorld(), location.getBlockX() >> 4, location.getBlockZ() >> 4);
        }).when(server).isOwnedByCurrentRegion(any(org.bukkit.Location.class));
        doAnswer(call -> {
            Position position = call.getArgument(1);
            return owns(call.getArgument(0), position.blockX() >> 4, position.blockZ() >> 4);
        }).when(server).isOwnedByCurrentRegion(any(World.class), any(Position.class));
        doAnswer(call -> {
            Position position = call.getArgument(1);
            return ownsRadius(call.getArgument(0), position.blockX() >> 4, position.blockZ() >> 4, call.getArgument(2));
        }).when(server).isOwnedByCurrentRegion(any(World.class), any(Position.class), anyInt());
        doAnswer(call -> {
            Location position = call.getArgument(0);
            return ownsRadius(position.getWorld(), position.getBlockX() >> 4, position.getBlockZ() >> 4, call.getArgument(1));
        }).when(server).isOwnedByCurrentRegion(any(Location.class), anyInt());
        doAnswer(call ->
            ownsRadius(call.getArgument(0), call.getArgument(1), call.getArgument(2), call.getArgument(3))).when(server).isOwnedByCurrentRegion(any(World.class), anyInt(), anyInt(), anyInt());
        doAnswer(call ->
            ownsArea(call.getArgument(0), call.getArgument(1), call.getArgument(2), call.getArgument(3), call.getArgument(4))).when(server).isOwnedByCurrentRegion(any(World.class), anyInt(), anyInt(), anyInt(), anyInt());
        doAnswer(call -> {
            BoundingBox box = call.getArgument(1);
            return ownsArea(call.getArgument(0), chunk(box.getMinX()), chunk(box.getMinZ()),
                chunk(box.getMaxX()), chunk(box.getMaxZ()));
        }).when(server).isOwnedByCurrentRegion(any(World.class), any(BoundingBox.class));
        doAnswer(call -> {
            Location from = call.getArgument(0);
            Vector delta = call.getArgument(1);
            int x = from.getBlockX() >> 4, z = from.getBlockZ() >> 4, radius = call.getArgument(2);
            int endX = chunk(from.getX() + delta.getX()), endZ = chunk(from.getZ() + delta.getZ());
            return radius >= 0 && ownsArea(from.getWorld(), (long) Math.min(x, endX) - radius,
                (long) Math.min(z, endZ) - radius, (long) Math.max(x, endX) + radius, (long) Math.max(z, endZ) + radius);
        }).when(server).isOwnedByCurrentRegion(any(Location.class), any(Vector.class), anyInt());
        doCallRealMethod().when(server).isOwnedByCurrentRegion(any(org.bukkit.block.Block.class));
        doAnswer(call ->
            live != null && live.ownsEntity(call.getArgument(0))).when(server).isOwnedByCurrentRegion(any(org.bukkit.entity.Entity.class));
        doAnswer(call ->
            scheduler instanceof RustScheduler rust ? rust.isGlobal() : RegionizedServer.isGlobalTickThread()).when(server).isGlobalTickThread();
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
        bindField(MinecraftServer.class, null, "SERVER", dedicated);
    }

    @SuppressWarnings({"deprecation", "removal"})
    private void bindServerDirectory(net.minecraft.server.dedicated.DedicatedServer dedicated) throws Exception {
        var version = SharedConstants.getCurrentVersion().name();
        field(server, "serverName", "Rustolia");
        field(server, "serverVersion", "Rustolia");
        field(server, "bukkitVersion", "26.3");
        doReturn(version).when(dedicated).getServerVersion();
        doCallRealMethod().when(server).getName();
        doCallRealMethod().when(server).getVersion();
        doCallRealMethod().when(server).getBukkitVersion();
        doCallRealMethod().when(server).getMinecraftVersion();

        var dedicatedRoot = System.getenv("RUSTOLIA_PLUGIN_SERVER_ROOT");
        var root = PluginLibraries.serverRoot();
        var plugins = new File(root.toFile(), "plugins");
        field(server, "container", root.toFile());
        doReturn(root.toFile()).when(server).getWorldContainer();
        doReturn(plugins).when(server).getPluginsFolder();

        var properties = serverProperties(root);
        var configuredLevel = System.getenv("RUSTOLIA_PLUGIN_LEVEL_NAME");
        if (configuredLevel != null) properties.setProperty("level-name", configuredLevel);
        var dedicatedProperties = new net.minecraft.server.dedicated.DedicatedServerProperties(properties,
            new joptsimple.OptionParser().parse());
        doReturn(dedicatedProperties).when(dedicated).getProperties();
        doReturn(properties.getProperty("server-ip", "")).when(server).getIp();
        doReturn(Boolean.parseBoolean(
            properties.getProperty("online-mode", dedicatedRoot == null ? "false" : "true"))).when(server).getOnlineMode();
        var legacy = LegacyComponentSerializer.legacySection();
        var motd = new AtomicReference<>(legacy.deserialize(properties.getProperty("motd", "A Minecraft Server")));
        doAnswer(call -> legacy.serialize(motd.get())).when(server).getMotd();
        doAnswer(call -> motd.get()).when(server).motd();
        doAnswer(call -> {
            motd.set(legacy.deserialize(Objects.requireNonNull(call.getArgument(0))));
            return null;
        }).when(server).setMotd(nullable(String.class));
        doAnswer(call -> {
            motd.set(Objects.requireNonNull(call.getArgument(0)));
            return null;
        }).when(server).motd(nullable(Component.class));
        var legacyConfig = bindSpigot(server);
        var settings = legacyConfig.getBukkitConfig();
        doAnswer(call -> settings.getString("settings.update-folder", "update")).when(server).getUpdateFolder();
        doAnswer(call -> new File(plugins, server.getUpdateFolder())).when(server).getUpdateFolderFile();
        var commands = YamlConfiguration.loadConfiguration(root.resolve("commands.yml").toFile());
        var paper = legacyConfig.getPaperConfig();
        doReturn(flag(properties, "allow-nether", true)).when(server).getAllowNether();
        doAnswer(call -> settings.getBoolean("settings.allow-end", true)).when(server).getAllowEnd();
        doAnswer(call -> {
            var config = io.papermc.paper.configuration.GlobalConfiguration.get();
            return config == null ? Component.text("You do not have permission to use this command")
                : config.messages.noPermission;
        }).when(server).permissionMessage();
        var spigot = legacyConfig.getSpigotConfig();
        server.minimumAPI = ApiVersion.getOrCreateVersion(settings.getString("settings.minimum-api"));
        field(server, "commandsConfiguration", commands);
        settings.addDefault("settings.shutdown-message", "Server closed");
        var gameMode = new AtomicReference<>(gameMode(properties));
        var spawnRadius = new AtomicInteger(integer(properties, "spawn-protection", 16));
        var idle = new AtomicInteger(integer(properties, "player-idle-timeout", 0));
        var pause = new AtomicInteger(integer(properties, "pause-when-empty-seconds", 60));
        var respawn = new AtomicReference<World>();
        doReturn(integer(properties, "server-port", 25565)).when(server).getPort();
        doReturn(flag(properties, "hardcore", false)).when(server).isHardcore();
        doReturn(flag(properties, "allow-flight", false)).when(server).getAllowFlight();
        doAnswer(call -> gameMode.get()).when(server).getDefaultGameMode();
        doAnswer(call -> { gameMode.set(Objects.requireNonNull(call.getArgument(0))); return null; })
            .when(server).setDefaultGameMode(nullable(GameMode.class));
        doReturn(flag(properties, "force-gamemode", false)).when(server).forcesDefaultGameMode();
        doReturn(flag(properties, "generate-structures", true)).when(server).getGenerateStructures();
        doReturn(dedicatedProperties.maxWorldSize).when(server).getMaxWorldSize();
        doAnswer(call -> spawnRadius.get()).when(server).getSpawnRadius();
        doAnswer(call -> { spawnRadius.set(call.getArgument(0)); return null; }).when(server).setSpawnRadius(anyInt());
        doAnswer(call -> idle.get()).when(server).getIdleTimeout();
        doAnswer(call -> { idle.set(call.getArgument(0)); return null; }).when(server).setIdleTimeout(anyInt());
        doReturn(integer(properties, "view-distance", 10)).when(server).getViewDistance();
        doReturn(integer(properties, "simulation-distance", 10)).when(server).getSimulationDistance();
        doReturn(integer(properties, "max-chained-neighbor-updates", 1000000)).when(server).getMaxChainedNeighborUpdates();
        doAnswer(call -> pause.get()).when(server).getPauseWhenEmptyTime();
        doAnswer(call -> { pause.set(call.getArgument(0)); return null; }).when(server).setPauseWhenEmptyTime(anyInt());
        doAnswer(call -> {
            ((LiveTickManager) server.getServerTickManager()).allowPausing(call.getArgument(0), call.getArgument(1));
            return null;
        }).when(server).allowPausing(nullable(Plugin.class), anyBoolean());
        doAnswer(call -> live != null && visibleWorld() != null && !server.isStopping()).when(server).isTickingWorlds();
        doReturn(flag(properties, "accepts-transfers", false)).when(server).isAcceptingTransfers();
        doAnswer(call -> server.getOnlineMode()
            && flag(properties, "enforce-secure-profile", true)).when(server).isEnforcingSecureProfiles();
        doReturn(flag(properties, "log-ips", true)).when(server).isLoggingIPs();
        doReturn(flag(properties, "hide-online-players", false)).when(server).getHideOnlinePlayers();
        doAnswer(call -> settings.getLong("settings.connection-throttle", 4000L)).when(server).getConnectionThrottle();
        doReturn(properties.getProperty("level-type", "minecraft:normal")).when(server).getWorldType();
        doCallRealMethod().when(server).getShutdownMessage();
        doCallRealMethod().when(server).shutdownMessage();
        doReturn(root).when(server).getLevelDirectory();
        doAnswer(call -> {
            var message = server.permissionMessage();
            return message == null ? null : LegacyComponentSerializer.legacyAmpersand().serialize(message);
        }).when(server).getPermissionMessage();
        doCallRealMethod().when(server).sendPlainMessage(anyString());
        doCallRealMethod().when(server).sendRichMessage(anyString());
        doCallRealMethod().when(server).sendRichMessage(anyString(), any(net.kyori.adventure.text.minimessage.tag.resolver.TagResolver[].class));
        doAnswer(call -> {
            var console = server.getConsoleSender();
            if (console != null) console.sendMessage(call.<Component>getArgument(0));
            return null;
        }).when(server).sendMessage(any(Component.class));
        var pack = resourcePack(properties);
        doReturn(java.util.Optional.ofNullable(pack)).when(dedicated).getServerResourcePack();
        doCallRealMethod().when(server).getServerResourcePack();
        doCallRealMethod().when(server).getResourcePack();
        doCallRealMethod().when(server).getResourcePackHash();
        doCallRealMethod().when(server).getResourcePackPrompt();
        doCallRealMethod().when(server).isResourcePackRequired();
        doReturn(packList(properties, "initial-enabled-packs", "vanilla")).when(server).getInitialEnabledPacks();
        doReturn(packList(properties, "initial-disabled-packs", "")).when(server).getInitialDisabledPacks();
        var help = new org.bukkit.craftbukkit.help.SimpleHelpMap(server);
        doReturn(help).when(server).getHelpMap();
        doAnswer(call -> {
            reloadPermissions(root, settings);
            return null;
        }).when(server).reloadPermissions();
        doCallRealMethod().when(server).getCommandAliases();
        doAnswer(call -> reloadAliases(root)).when(server).reloadCommandAliases();
        doAnswer(call -> {
            var config = io.papermc.paper.configuration.GlobalConfiguration.get();
            return config == null || config.commands.suggestPlayerNamesWhenNullTabCompletions;
        }).when(server).suggestPlayerNamesWhenNullTabCompletions();
        doCallRealMethod().when(server).shouldSendChatPreviews();
        field(server, "serverLinks", new CraftServerLinks(net.minecraft.server.ServerLinks.EMPTY));
        doCallRealMethod().when(server).getServerLinks();
        doReturn(new io.papermc.paper.potion.PaperPotionBrewer(dedicated)).when(server).getPotionBrewer();
        doReturn(new com.destroystokyo.paper.entity.ai.PaperMobGoals()).when(server).getMobGoals();
        doAnswer(call -> {
            var configured = respawn.get();
            return configured != null && server.getWorlds().contains(configured) ? configured : visibleWorld();
        }).when(server).getRespawnWorld();
        doAnswer(call -> { respawn.set(Objects.requireNonNull(call.getArgument(0))); return null; })
            .when(server).setRespawnWorld(nullable(World.class));
        doAnswer(call -> {
            if (live != null) {
                if (server.isPrimaryThread()) {
                    var session = live;
                    java.util.concurrent.CompletableFuture.runAsync(() -> session.runNativeConsoleCommand("save-all"));
                } else {
                    live.runNativeConsoleCommand("save-all");
                }
            }
            return null;
        }).when(server).savePlayers();
        doReturn(new io.papermc.paper.configuration.ServerConfiguration() {
            @Override public boolean isProxyOnlineMode() {
                return server.getOnlineMode()
                    || paper.getBoolean("proxies.velocity.enabled") && paper.getBoolean("proxies.velocity.online-mode", true)
                    || spigot.getBoolean("settings.bungeecord") && paper.getBoolean("proxies.bungee-cord.online-mode", true);
            }
            @Override public boolean isProxyEnabled() {
                return paper.getBoolean("proxies.velocity.enabled") || spigot.getBoolean("settings.bungeecord");
            }
        }).when(server).getServerConfig();
        doCallRealMethod().when(server).createMerchant(nullable(Component.class));
        doCallRealMethod().when(server).createMerchant(nullable(String.class));
        doCallRealMethod().when(server).createMerchant();
        doCallRealMethod().when(server).getServerIcon();
        doCallRealMethod().when(server).loadServerIcon(nullable(File.class));
        doCallRealMethod().when(server).loadServerIcon(nullable(BufferedImage.class));
        var iconPath = root.resolve("server-icon.png");
        var icon = new CraftIconCache(null);
        if (Files.isRegularFile(iconPath)) {
            try {
                icon = server.loadServerIcon(iconPath.toFile());
            } catch (Exception invalid) {
                server.getLogger().warning("Could not load " + iconPath + ": " + invalid.getMessage());
            }
        }
        field(server, "icon", icon);
        doReturn(new LiveTickManager(server, null)).when(server).getServerTickManager();
        doAnswer(call -> ((LiveTickManager) server.getServerTickManager()).isPaused()).when(server).isPaused();
    }

    private void bindResources(RegistryAccess registries) {
        var root = server.getLevelDirectory();
        var properties = serverProperties(root);
        var level = PluginAdmission.playerWorld();
        if (level == null) level = root.resolve(properties.getProperty("level-name", "world"));
        var packs = ServerPacksSource.createPackRepository(level.resolve("datapacks"),
            LevelStorageSource.parseValidator(root.resolve("allowed_symlinks.txt")));
        var resources = new ReloadableResourceManager(PackType.SERVER_DATA);
        var storage = mock(LevelStorageSource.LevelStorageAccess.class, withSettings().stubOnly());
        doReturn(level.resolve("generated")).when(storage).getLevelPath(LevelResource.GENERATED_DIR);
        var templates = new StructureTemplateManager(resources, storage,
            net.minecraft.util.datafix.DataFixers.getDataFixer(),
            registries.lookupOrThrow(Registries.BLOCK));
        Runnable refresh = () -> {
            synchronized (packs) {
                packs.reload();
                var enabled = new java.util.LinkedHashSet<>(server.getInitialEnabledPacks());
                enabled.addAll(packs.getSelectedIds());
                enabled.removeAll(server.getInitialDisabledPacks());
                packs.setSelected(enabled, false);
                resources.createReload(Runnable::run, Runnable::run,
                    java.util.concurrent.CompletableFuture.completedFuture(net.minecraft.util.Unit.INSTANCE),
                    packs.openAllSelected()).done().join();
                templates.onResourceManagerReload(resources);
            }
        };
        refresh.run();
        doReturn(new PaperDatapackManager(packs)).when(server).getDatapackManager();
        doReturn(new CraftStructureManager(templates, registries)).when(server).getStructureManager();
        doAnswer(call -> {
            refresh.run();
            recipeStorage(RustApiBridge.ServerRecipeAction.SYNCHRONIZE_RESOURCES, "");
            return null;
        }).when(server).updateResources();
    }

    @SuppressWarnings({"deprecation", "removal"})
    private void bindWorldFactories(net.minecraft.server.dedicated.DedicatedServer dedicated) throws ReflectiveOperationException {
        var maps = new ConcurrentHashMap<Integer, MapItemSavedData>();
        var fixtureMaps = new ConcurrentHashMap<Integer, CraftMapView>();
        var nextMapId = new AtomicInteger();
        doAnswer(call -> {
            net.minecraft.resources.ResourceKey<Level> key = call.getArgument(0);
            var target = byKey(org.bukkit.craftbukkit.util.CraftNamespacedKey.fromMinecraft(key.identifier()));
            return target instanceof CraftWorld craft ? craft.getHandle() : null;
        }).when(dedicated).getLevel(any());
        doAnswer(call -> {
            WorldCreator creator = Objects.requireNonNull(call.getArgument(0), "World creator is required");
            for (World candidate : visibleWorlds()) {
                if (candidate.getName().equalsIgnoreCase(creator.name()) || candidate.getKey().equals(creator.key())) {
                    return candidate;
                }
            }
            throw new IllegalStateException("World is not mounted: " + creator.name());
        }).when(server).createWorld(nullable(WorldCreator.class));
        doCallRealMethod().when(server).createChunkData(nullable(World.class));
        var console = mock(CraftConsoleCommandSender.class, withSettings().stubOnly());
        CraftHandles.conversations(console, CraftConsoleCommandSender.class);
        doReturn("CONSOLE").when(console).getName();
        doReturn(true).when(console).isOp();
        doReturn(server).when(console).getServer();
        bindField(ServerCommandSender.class, console, "perm", mock(PermissibleBase.class, withSettings().stubOnly()));
        doReturn(console).when(server).getConsoleSender();
        doCallRealMethod().when(server).createCommandSender(nullable(Consumer.class));
        var cache = mock(io.papermc.paper.world.MapDataCache.class, withSettings().stubOnly());
        bindField(MinecraftServer.class, dedicated, "mapDataCache", cache);
        doAnswer(call -> {
            MapId id = call.getArgument(0);
            return live == null ? null : getNativeMap(maps, id.id());
        }).when(cache).get(any(MapId.class));
        doAnswer(call -> {
            if (live != null) {
                MapItemSavedData data = call.getArgument(0);
                int flags = (data.trackingPosition ? 1 : 0) | (data.unlimitedTracking ? 2 : 0) | (data.locked ? 4 : 0);
                if (!live.api.updateMapData(data.id.id(), data.centerX, data.centerZ,
                        data.scale, flags, data.dimension.identifier().toString())) {
                    throw new IllegalStateException("Could not update a saved map");
                }
            }
            return null;
        }).when(cache).markDirty(any(MapItemSavedData.class));
        doAnswer(call -> {
            if (live != null) {
                MapItemSavedData data = call.getArgument(0);
                var renderers = data.mapView.getRenderers();
                boolean custom = renderers.size() != 1
                    || renderers.getFirst().getClass() != org.bukkit.craftbukkit.map.CraftMapRenderer.class;
                live.api.trackMapRenderers(data.id.id(), custom);
            }
            return null;
        }).when(cache).markUsed(any(MapItemSavedData.class));
        doAnswer(call -> {
            int id = call.getArgument(0);
            if (live == null) return fixtureMaps.get(id);
            var data = cache.get(new MapId(id));
            return data == null ? null : data.mapView;
        }).when(server).getMap(anyInt());
        doAnswer(call -> {
            World target = Objects.requireNonNull(call.getArgument(0), "World is required");
            var center = live == null ? new Location(target, 0, 0, 0) : target.getSpawnLocation();
            return createMap(fixtureMaps, nextMapId, target, center, MapView.Scale.FAR, false, false);
        }).when(server).createMap(nullable(World.class));

        doCallRealMethod().when(server).createExplorerMap(nullable(World.class), nullable(Location.class),
            nullable(org.bukkit.StructureType.class));
        doCallRealMethod().when(server).createExplorerMap(nullable(World.class), nullable(Location.class),
            nullable(org.bukkit.generator.structure.StructureType.class), nullable(MapCursor.Type.class));
        doCallRealMethod().when(server).createExplorerMap(nullable(World.class), nullable(Location.class),
            nullable(org.bukkit.generator.structure.Structure.class), nullable(MapCursor.Type.class));
        doAnswer(call -> {
            World target = Objects.requireNonNull(call.getArgument(0), "World is required");
            Location origin = Objects.requireNonNull(call.getArgument(1), "Location is required");
            org.bukkit.StructureType type = Objects.requireNonNull(call.getArgument(2), "Structure type is required");
            var marker = Objects.requireNonNull(type.getMapIcon(), "Structure type has no map marker");
            var found = target.locateNearestStructure(origin, type, call.getArgument(3), call.getArgument(4));
            return explorerMap(fixtureMaps, nextMapId, target, origin, found, marker);
        }).when(server).createExplorerMap(nullable(World.class), nullable(Location.class),
            nullable(org.bukkit.StructureType.class), anyInt(), anyBoolean());
        doAnswer(call -> {
            World target = Objects.requireNonNull(call.getArgument(0), "World is required");
            Location origin = Objects.requireNonNull(call.getArgument(1), "Location is required");
            org.bukkit.generator.structure.StructureType type = Objects.requireNonNull(call.getArgument(2), "Structure type is required");
            var found = target.locateNearestStructure(origin, type, call.getArgument(4), call.getArgument(5));
            return explorerMap(fixtureMaps, nextMapId, target, origin, found == null ? null : found.getLocation(), call.getArgument(3));
        }).when(server).createExplorerMap(nullable(World.class), nullable(Location.class),
            nullable(org.bukkit.generator.structure.StructureType.class), nullable(MapCursor.Type.class), anyInt(), anyBoolean());
        doAnswer(call -> {
            World target = Objects.requireNonNull(call.getArgument(0), "World is required");
            Location origin = Objects.requireNonNull(call.getArgument(1), "Location is required");
            org.bukkit.generator.structure.Structure structure = Objects.requireNonNull(call.getArgument(2), "Structure is required");
            var found = target.locateNearestStructure(origin, structure, call.getArgument(4), call.getArgument(5));
            return explorerMap(fixtureMaps, nextMapId, target, origin, found == null ? null : found.getLocation(), call.getArgument(3));
        }).when(server).createExplorerMap(nullable(World.class), nullable(Location.class),
            nullable(org.bukkit.generator.structure.Structure.class), nullable(MapCursor.Type.class), anyInt(), anyBoolean());
    }

    private CraftMapView createMap(ConcurrentHashMap<Integer, CraftMapView> maps, AtomicInteger nextMapId,
                                   World target, Location center, MapView.Scale scale, boolean tracking, boolean unlimited) {
        if (live != null) {
            int flags = (tracking ? 1 : 0) | (unlimited ? 2 : 0);
            int id = live.api.createMapData(live.worlds.index(target), center.getBlockX(), center.getBlockZ(),
                scale.getValue(), flags);
            if (id < 0) throw new IllegalStateException("Could not allocate a saved map");
            return Objects.requireNonNull(server.getMap(id), "Allocated map is missing");
        }
        var dimension = net.minecraft.resources.ResourceKey.create(net.minecraft.core.registries.Registries.DIMENSION,
            org.bukkit.craftbukkit.util.CraftNamespacedKey.toMinecraft(target.getKey()));
        var data = MapItemSavedData.createFresh(center.getX(), center.getZ(), scale.getValue(), tracking, unlimited, dimension);
        int id = nextMapId.getAndUpdate(Math::incrementExact);
        data.id = new MapId(id);
        maps.put(id, data.mapView);
        if (manager != null) manager.callEvent(new org.bukkit.event.server.MapInitializeEvent(data.mapView));
        return data.mapView;
    }

    private MapItemSavedData getNativeMap(ConcurrentHashMap<Integer, MapItemSavedData> maps, int id) {
        var cached = maps.get(id);
        if (cached != null) {
            synchronized (cached) {
                byte[] bytes = live.api.mapSnapshot(id);
                if (bytes.length != 0) loadNativeMap(bytes, cached);
            }
            return cached;
        }
        byte[] bytes = live.api.mapSnapshot(id);
        if (bytes.length == 0) return null;
        var data = MapItemSavedData.createFresh(0, 0, (byte) 0, false, false, Level.OVERWORLD);
        data.id = new MapId(id);
        loadNativeMap(bytes, data);
        var existing = maps.putIfAbsent(id, data);
        if (existing != null) return existing;
        if (manager != null) manager.callEvent(new org.bukkit.event.server.MapInitializeEvent(data.mapView));
        return data;
    }

    private static void loadNativeMap(byte[] bytes, MapItemSavedData data) {
        var buffer = java.nio.ByteBuffer.wrap(bytes);
        data.centerX = buffer.getInt();
        data.centerZ = buffer.getInt();
        data.scale = buffer.get();
        int flags = Byte.toUnsignedInt(buffer.get());
        data.trackingPosition = (flags & 1) != 0;
        data.unlimitedTracking = (flags & 2) != 0;
        data.locked = (flags & 4) != 0;
        var dimension = java.nio.charset.StandardCharsets.UTF_8.decode(buffer).toString();
        var key = Objects.requireNonNull(NamespacedKey.fromString(dimension), "Invalid saved map dimension");
        data.dimension = net.minecraft.resources.ResourceKey.create(Registries.DIMENSION,
            org.bukkit.craftbukkit.util.CraftNamespacedKey.toMinecraft(key));
    }

    private ItemStack explorerMap(ConcurrentHashMap<Integer, CraftMapView> maps, AtomicInteger nextMapId,
                                  World target, Location origin, Location found, MapCursor.Type marker) {
        Objects.requireNonNull(marker, "Map marker is required");
        var map = createMap(maps, nextMapId, target, found == null ? origin : found, MapView.Scale.NORMAL, true, true);
        var item = new ItemStack(Material.FILLED_MAP);
        var meta = (MapMeta) item.getItemMeta();
        meta.setMapId(map.getId());
        item.setItemMeta(meta);
        if (found == null) return item;
        var stack = CraftItemStack.asNMSCopy(item);
        MapItemSavedData.addTargetDecoration(stack, BlockPos.containing(found.getX(), found.getY(), found.getZ()),
            "+", org.bukkit.craftbukkit.map.CraftMapCursor.CraftType.bukkitToMinecraftHolder(marker));
        return CraftItemStack.asBukkitCopy(stack);
    }

    private static GameMode gameMode(Properties properties) {
        var value = properties.getProperty("gamemode", "survival").strip();
        try {
            return GameMode.valueOf(value.toUpperCase(java.util.Locale.ROOT));
        } catch (IllegalArgumentException invalid) {
            return switch (value) {
                case "1" -> GameMode.CREATIVE;
                case "2" -> GameMode.ADVENTURE;
                case "3" -> GameMode.SPECTATOR;
                default -> GameMode.SURVIVAL;
            };
        }
    }

    private static boolean flag(Properties properties, String key, boolean fallback) {
        return Boolean.parseBoolean(properties.getProperty(key, Boolean.toString(fallback)));
    }

    private static int integer(Properties properties, String key, int fallback) {
        try {
            return Integer.parseInt(properties.getProperty(key, "").trim());
        } catch (NumberFormatException invalid) {
            return fallback;
        }
    }

    private static List<String> packList(Properties properties, String key, String fallback) {
        return java.util.Arrays.stream(properties.getProperty(key, fallback).split(","))
            .map(String::trim).filter(value -> !value.isEmpty()).toList();
    }

    private static net.minecraft.server.MinecraftServer.ServerResourcePackInfo resourcePack(Properties properties) {
        var url = properties.getProperty("resource-pack", "");
        if (url.isEmpty()) return null;
        var configured = properties.getProperty("resource-pack-id", "");
        UUID id;
        try {
            id = UUID.fromString(configured);
        } catch (IllegalArgumentException invalid) {
            id = UUID.nameUUIDFromBytes(url.getBytes(StandardCharsets.UTF_8));
        }
        var hash = properties.getProperty("resource-pack-sha1", properties.getProperty("resource-pack-hash", ""));
        var prompt = properties.getProperty("resource-pack-prompt", "");
        return new net.minecraft.server.MinecraftServer.ServerResourcePackInfo(id, url, hash,
            flag(properties, "require-resource-pack", false), prompt.isBlank() ? null
                : io.papermc.paper.adventure.PaperAdventure.asVanilla(
                    net.kyori.adventure.text.serializer.gson.GsonComponentSerializer.gson().deserialize(prompt)));
    }

    static void loadCustomPermissions(PaperPluginManagerImpl manager, Path root, YamlConfiguration settings) {
        var file = root.resolve(settings.getString("settings.permissions-file", "permissions.yml"));
        if (!Files.isRegularFile(file)) return;
        // Bukkit configuration sections split dotted names. Permission.loadPermissions
        // needs the literal keys and nested child maps that CraftServer reads.
        Map<?, ?> nodes;
        try (var input = Files.newInputStream(file)) {
            var yaml = new org.yaml.snakeyaml.Yaml(new org.yaml.snakeyaml.constructor.SafeConstructor(
                new org.yaml.snakeyaml.LoaderOptions()));
            nodes = yaml.load(input);
        } catch (IOException | RuntimeException error) {
            Bukkit.getLogger().log(java.util.logging.Level.WARNING, "Could not load permissions from " + file, error);
            return;
        }
        if (nodes == null) return;
        // Batch registration populates both default sets before Paper
        // recalculates subscribers, including non-operators with inherited grants.
        var names = new HashSet<String>();
        var permissions = Permission.loadPermissions(nodes,
            "Permission node '%s' in " + file + " is invalid", Permission.DEFAULT_PERMISSION);
        permissions.removeIf(permission -> {
            String name = permission.getName();
            if (manager.getPermission(name) == null && names.add(name.toLowerCase(Locale.ROOT))) return false;
            Bukkit.getLogger().warning("Permission '" + name + "' in " + file + " was already defined");
            return true;
        });
        manager.addPermissions(permissions);
    }

    private void reloadPermissions(Path root, YamlConfiguration settings) {
        if (manager == null) return;
        manager.clearPermissions();
        loadCustomPermissions(manager, root, settings);
        for (var plugin : manager.getPlugins()) {
            for (var permission : plugin.getPluginMeta().getPermissions()) {
                if (manager.getPermission(permission.getName()) == null) manager.addPermission(permission);
            }
        }
        org.bukkit.util.permissions.DefaultPermissions.registerCorePermissions();
        org.bukkit.craftbukkit.util.permissions.CraftDefaultPermissions.registerCorePermissions();
        for (var player : server.getOnlinePlayers()) player.recalculatePermissions();
    }

    private boolean reloadAliases(Path root) throws Exception {
        var file = root.resolve("commands.yml").toFile();
        if (!file.isFile()) return false;
        var next = new YamlConfiguration();
        try {
            next.load(file);
        } catch (IOException | org.bukkit.configuration.InvalidConfigurationException error) {
            server.getLogger().warning("Could not reload " + file + ": " + error.getMessage());
            return false;
        }
        var map = server.getCommandMap();
        if (map != null) {
            for (var key : server.getCommandAliases().keySet()) {
                var name = key.toLowerCase(java.util.Locale.ROOT);
                if (map.getKnownCommands().get(name) instanceof org.bukkit.command.FormattedCommandAlias) {
                    map.getKnownCommands().remove(name);
                }
            }
        }
        field(server, "commandsConfiguration", next);
        if (map != null) map.registerServerAliases();
        return true;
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

    private static int chunk(double coordinate) {
        return org.bukkit.Location.locToBlock(coordinate) >> 4;
    }

    private boolean ownsRadius(World target, int x, int z, int radius) {
        return radius >= 0 && ownsArea(target, (long) x - radius, (long) z - radius, (long) x + radius, (long) z + radius);
    }

    private boolean ownsArea(World target, long minX, long minZ, long maxX, long maxZ) {
        if (target == null || minX > maxX || minZ > maxZ || minX < Integer.MIN_VALUE || minZ < Integer.MIN_VALUE
            || maxX > Integer.MAX_VALUE || maxZ > Integer.MAX_VALUE) return false;
        for (long x = minX; x <= maxX; x++) {
            for (long z = minZ; z <= maxZ; z++) {
                if (!owns(target, (int) x, (int) z)) return false;
            }
        }
        return true;
    }

    private record RegisteredRecipe(Recipe bukkit,
                                    net.minecraft.world.item.crafting.RecipeHolder<?> holder,
                                    com.google.gson.JsonElement definition,
                                    List<Long> predicates) {}

    private void bindRecipes(net.minecraft.server.dedicated.DedicatedServer dedicated,
                             RegistryAccess registries) throws ReflectiveOperationException {
        var recipes = new RecipeManager(registries);
        // Reuse CraftServer's matrix consumption, remainder and overflow rules.
        var createResult = MethodHandles.privateLookupIn(CraftServer.class, MethodHandles.lookup())
            .findVirtual(CraftServer.class, "createItemCraftResult", MethodType.methodType(CraftItemCraftResult.class,
                Optional.class, ItemStack.class, CraftingContainer.class)).bindTo(server);
        var customRecipes = new LinkedHashMap<NamespacedKey, RegisteredRecipe>();
        var nativeRevision = new AtomicInteger(-1);
        var ops = net.minecraft.resources.RegistryOps.create(com.mojang.serialization.JsonOps.INSTANCE, registries);
        Runnable reset = () -> {
            recipes.recipes = dedicated.reloadableRegistries().lookup().lookup(Registries.RECIPE)
                .map(net.minecraft.world.item.crafting.RecipeMap::create)
                .orElseGet(net.minecraft.world.item.crafting.RecipeMap::createEmpty);
            if (live != null) customRecipes.values().forEach(recipe -> live.recipePredicates.keySet().removeAll(recipe.predicates()));
            customRecipes.clear();
            recipes.finalizeRecipeLoading(net.minecraft.world.flag.FeatureFlags.DEFAULT_FLAGS);
        };
        Runnable refresh = () -> {
            int revision = recipeStorage(RustApiBridge.ServerRecipeAction.REVISION, "");
            if (revision < 0 || revision == nativeRevision.get()) return;
            var snapshot = java.nio.ByteBuffer.wrap(live.api.serverRecipes());
            int snapshotRevision = snapshot.getInt();
            String json = java.nio.charset.StandardCharsets.UTF_8.decode(snapshot).toString();
            var next = net.minecraft.world.item.crafting.RecipeMap.createEmpty();
            var retained = new LinkedHashMap<NamespacedKey, RegisteredRecipe>();
            for (var encoded : com.google.gson.JsonParser.parseString(json).getAsJsonArray()) {
                var entry = encoded.getAsJsonArray();
                var key = NamespacedKey.fromString(entry.get(0).getAsString());
                var definition = entry.get(1);
                var custom = customRecipes.get(key);
                if (custom != null && definition.equals(custom.definition())) {
                    next.addRecipe(custom.holder());
                    retained.put(key, custom);
                    continue;
                }
                var id = org.bukkit.craftbukkit.util.CraftNamespacedKey.toResourceKey(Registries.RECIPE, key);
                net.minecraft.world.item.crafting.Recipe.DIRECT_CODEC.parse(ops, definition).result().ifPresent(recipe -> {
                    var holder = new net.minecraft.world.item.crafting.RecipeHolder<>(id, recipe);
                    next.byKey.put(id, holder);
                    next.byType.put(recipe.getType(), holder);
                });
            }
            recipes.recipes = next;
            customRecipes.forEach((key, recipe) -> {
                if (!retained.containsKey(key)) live.recipePredicates.keySet().removeAll(recipe.predicates());
            });
            customRecipes.clear();
            customRecipes.putAll(retained);
            recipes.finalizeRecipeLoading(net.minecraft.world.flag.FeatureFlags.DEFAULT_FLAGS);
            nativeRevision.set(snapshotRevision);
        };
        reset.run();
        doReturn(recipes).when(dedicated).getRecipeManager();
        doAnswer(call -> server.addRecipe(call.getArgument(0), false)).when(server).addRecipe(nullable(Recipe.class));
        doAnswer(call -> {
            Recipe recipe = call.getArgument(0);
            com.google.common.base.Preconditions.checkArgument(recipe != null, "recipe cannot be null");
            var craft = org.bukkit.craftbukkit.inventory.CraftRecipe.fromBukkitRecipe(recipe);
            if (craft == null) return false;
            synchronized (recipes) {
                refresh.run();
                var holder = craft.toMinecraftRecipe();
                if (recipes.byKey(holder.id()).isPresent()) return false;
                var key = org.bukkit.craftbukkit.util.CraftNamespacedKey.fromMinecraft(holder.id().identifier());
                if (nativeRevision.get() >= 0) {
                    var json = net.minecraft.world.item.crafting.Recipe.DIRECT_CODEC.encodeStart(ops, holder.value()).result();
                    if (json.isEmpty()) return false;
                    var predicates = new ArrayList<Long>();
                    boolean registered = false;
                    try {
                        if (!encodeRecipeChoices(recipe, json.get().getAsJsonObject(), ops, predicates)) return false;
                        int revision = recipeStorage(RustApiBridge.ServerRecipeAction.ADD, holder.id().identifier() + "\n" + json.get());
                        if (revision <= 0) return false;
                        customRecipes.put(key, new RegisteredRecipe(recipe, holder, json.get(), List.copyOf(predicates)));
                        registered = true;
                    } finally {
                        if (!registered) live.recipePredicates.keySet().removeAll(predicates);
                    }
                    refresh.run();
                } else {
                    recipes.recipes.addRecipe(holder.asRuntimeAddedRecipe());
                    customRecipes.put(key, new RegisteredRecipe(recipe, holder, null, List.of()));
                    recipes.finalizeRecipeLoading(net.minecraft.world.flag.FeatureFlags.DEFAULT_FLAGS);
                }
                return true;
            }
        }).when(server).addRecipe(nullable(Recipe.class), anyBoolean());
        doAnswer(call -> {
            NamespacedKey key = call.getArgument(0);
            synchronized (recipes) {
                refresh.run();
                var custom = key == null ? null : customRecipes.get(key);
                return custom == null ? call.callRealMethod() : custom.bukkit();
            }
        }).when(server).getRecipe(nullable(NamespacedKey.class));
        doAnswer(call -> { synchronized (recipes) { refresh.run(); return call.callRealMethod(); } })
            .when(server).hasRecipe(nullable(NamespacedKey.class));
        doAnswer(call -> { synchronized (recipes) { refresh.run(); return call.callRealMethod(); } })
            .when(server).getRecipesFor(nullable(ItemStack.class));
        doAnswer(call -> { synchronized (recipes) { refresh.run(); return call.callRealMethod(); } })
            .when(server).getCraftingRecipe(nullable(ItemStack[].class), nullable(World.class));
        doAnswer(call -> { synchronized (recipes) { refresh.run(); return call.callRealMethod(); } })
            .when(server).craftItemResult(nullable(ItemStack[].class), nullable(World.class));
        doAnswer(call -> {
            synchronized (recipes) { refresh.run(); }
            return craftForPlayer(recipes, createResult, call.getArgument(0), call.getArgument(1), call.getArgument(2));
        })
            .when(server).craftItemResult(nullable(ItemStack[].class), nullable(World.class), nullable(Player.class));
        doCallRealMethod().when(server).craftItem(nullable(ItemStack[].class), nullable(World.class));
        doCallRealMethod().when(server).craftItem(nullable(ItemStack[].class), nullable(World.class), nullable(Player.class));
        doAnswer(call -> {
            Iterable<Recipe> additions = Objects.requireNonNull(call.getArgument(0), "Recipes are required");
            synchronized (recipes) {
                boolean changed = false;
                for (Recipe recipe : additions) changed |= server.addRecipe(recipe, false);
                return changed;
            }
        }).when(server).addRecipes(nullable(Iterable.class));
        doAnswer(call -> {
            Iterable<NamespacedKey> keys = Objects.requireNonNull(call.getArgument(0), "Recipe keys are required");
            synchronized (recipes) {
                boolean changed = false;
                for (NamespacedKey key : keys) changed |= server.removeRecipe(key, false);
                return changed;
            }
        }).when(server).removeRecipes(nullable(Iterable.class));
        doAnswer(call -> {
            synchronized (recipes) {
                refresh.run();
                recipeStorage(RustApiBridge.ServerRecipeAction.SYNCHRONIZE, "");
                recipes.finalizeRecipeLoading(net.minecraft.world.flag.FeatureFlags.DEFAULT_FLAGS);
            }
            return null;
        }).when(server).updateRecipes();
        doAnswer(call -> {
            synchronized (recipes) {
                refresh.run();
                var snapshot = List.copyOf(recipes.getRecipes()).iterator();
                return new java.util.Iterator<Recipe>() {
                    private net.minecraft.world.item.crafting.RecipeHolder<?> current;
                    @Override public boolean hasNext() { return snapshot.hasNext(); }
                    @Override public Recipe next() {
                        current = snapshot.next();
                        return current.toBukkitRecipe();
                    }
                    @Override public void remove() {
                        if (current == null) throw new IllegalStateException();
                        server.removeRecipe(org.bukkit.craftbukkit.util.CraftNamespacedKey.fromMinecraft(current.id().identifier()));
                        current = null;
                    }
                };
            }
        }).when(server).recipeIterator();
        doAnswer(call -> server.removeRecipe(call.getArgument(0), false)).when(server).removeRecipe(nullable(NamespacedKey.class));
        doAnswer(call -> {
            NamespacedKey key = call.getArgument(0);
            com.google.common.base.Preconditions.checkArgument(key != null, "recipeKey cannot be null");
            synchronized (recipes) {
                var id = org.bukkit.craftbukkit.util.CraftNamespacedKey.toResourceKey(
                    net.minecraft.core.registries.Registries.RECIPE, key);
                refresh.run();
                if (nativeRevision.get() >= 0) {
                    int revision = recipeStorage(RustApiBridge.ServerRecipeAction.REMOVE, key.asString());
                    if (revision <= 0) return false;
                    refresh.run();
                    return true;
                }
                boolean removed = recipes.recipes.removeRecipe(id);
                if (removed) {
                    customRecipes.remove(key);
                    recipes.finalizeRecipeLoading(net.minecraft.world.flag.FeatureFlags.DEFAULT_FLAGS);
                }
                return removed;
            }
        }).when(server).removeRecipe(nullable(NamespacedKey.class), anyBoolean());
        doAnswer(call -> {
            synchronized (recipes) {
                if (recipeStorage(RustApiBridge.ServerRecipeAction.CLEAR, "") > 0) {
                    refresh.run();
                    return null;
                }
                recipes.recipes = net.minecraft.world.item.crafting.RecipeMap.createEmpty();
                if (live != null) customRecipes.values().forEach(recipe -> live.recipePredicates.keySet().removeAll(recipe.predicates()));
                customRecipes.clear();
                recipes.finalizeRecipeLoading(net.minecraft.world.flag.FeatureFlags.DEFAULT_FLAGS);
            }
            return null;
        }).when(server).clearRecipes();
        doAnswer(call -> {
            synchronized (recipes) {
                if (recipeStorage(RustApiBridge.ServerRecipeAction.RESET, "") > 0) refresh.run();
                else reset.run();
            }
            return null;
        }).when(server).resetRecipes();
    }

    private boolean encodeRecipeChoices(Recipe recipe, com.google.gson.JsonObject json,
            com.mojang.serialization.DynamicOps<com.google.gson.JsonElement> ops, List<Long> predicates) {
        json.addProperty("rustolia_runtime", true);
        if (recipe instanceof org.bukkit.inventory.ShapedRecipe shaped) {
            var keys = json.getAsJsonObject("key");
            for (var entry : shaped.getChoiceMap().entrySet()) {
                if (!encodeRecipeChoice(keys, entry.getKey().toString(), entry.getValue(), ops, predicates)) return false;
            }
        } else if (recipe instanceof org.bukkit.inventory.ShapelessRecipe shapeless) {
            var values = json.getAsJsonArray("ingredients");
            var choices = shapeless.getChoiceList();
            for (int index = 0; index < choices.size(); index++) {
                var encoded = encodeRecipeChoice(choices.get(index), ops, predicates);
                if (encoded == com.google.gson.JsonNull.INSTANCE) return false;
                if (encoded != null) values.set(index, encoded);
            }
        } else if (recipe instanceof org.bukkit.inventory.CookingRecipe<?> cooking) {
            return encodeRecipeChoice(json, "ingredient", cooking.getInputChoice(), ops, predicates);
        } else if (recipe instanceof org.bukkit.inventory.StonecuttingRecipe cutting) {
            return encodeRecipeChoice(json, "ingredient", cutting.getInputChoice(), ops, predicates);
        } else if (recipe instanceof org.bukkit.inventory.SmithingRecipe smithing) {
            var template = smithing instanceof org.bukkit.inventory.SmithingTransformRecipe transform
                ? transform.getTemplate() : ((org.bukkit.inventory.SmithingTrimRecipe) smithing).getTemplate();
            return encodeRecipeChoice(json, "template", template, ops, predicates)
                && encodeRecipeChoice(json, "base", smithing.getBase(), ops, predicates)
                && encodeRecipeChoice(json, "addition", smithing.getAddition(), ops, predicates);
        } else if (recipe instanceof org.bukkit.inventory.TransmuteRecipe transmute) {
            return encodeRecipeChoice(json, "input", transmute.getInput(), ops, predicates)
                && encodeRecipeChoice(json, "material", transmute.getMaterial(), ops, predicates);
        } else if (recipe instanceof org.bukkit.inventory.BrewingRecipe brewing) {
            return encodeRecipeChoice(json.getAsJsonObject("input"), "item", brewing.getInput(), ops, predicates)
                && encodeRecipeChoice(json.getAsJsonObject("reagent"), "item", brewing.getIngredient(), ops, predicates);
        }
        return true;
    }

    private boolean encodeRecipeChoice(com.google.gson.JsonObject parent, String field, org.bukkit.inventory.RecipeChoice choice,
            com.mojang.serialization.DynamicOps<com.google.gson.JsonElement> ops, List<Long> predicates) {
        var encoded = encodeRecipeChoice(choice, ops, predicates);
        if (encoded == com.google.gson.JsonNull.INSTANCE) return false;
        if (encoded != null) parent.add(field, encoded);
        return true;
    }

    private com.google.gson.JsonElement encodeRecipeChoice(org.bukkit.inventory.RecipeChoice choice,
            com.mojang.serialization.DynamicOps<com.google.gson.JsonElement> ops, List<Long> predicates) {
        var codec = net.minecraft.world.item.ItemStack.CODEC;
        if (choice instanceof org.bukkit.inventory.RecipeChoice.PredicateChoice predicate) {
            var example = codec.encodeStart(ops, CraftItemStack.asNMSCopy(predicate.getItemStack())).result();
            if (example.isEmpty()) return com.google.gson.JsonNull.INSTANCE;
            long id = live.nextRecipePredicate.incrementAndGet();
            live.recipePredicates.put(id, predicate);
            predicates.add(id);
            var encoded = new com.google.gson.JsonObject();
            encoded.addProperty("rustolia_predicate", id);
            encoded.add("example", example.get());
            return encoded;
        }
        if (choice instanceof org.bukkit.inventory.RecipeChoice.ExactChoice exact) {
            var stacks = new com.google.gson.JsonArray();
            for (var stack : exact.getChoices()) {
                var encoded = codec.encodeStart(ops, CraftItemStack.asNMSCopy(stack)).result();
                if (encoded.isEmpty()) return com.google.gson.JsonNull.INSTANCE;
                stacks.add(encoded.get());
            }
            var encoded = new com.google.gson.JsonObject();
            encoded.add("rustolia_exact", stacks);
            return encoded;
        }
        return null;
    }

    private int recipeStorage(RustApiBridge.ServerRecipeAction action, String input) {
        return live == null ? -1 : live.api.serverRecipeAction(action, input);
    }

    private ItemCraftResult craftForPlayer(RecipeManager recipes, MethodHandle createResult, ItemStack[] matrix,
                                          World world, Player player) throws Throwable {
        com.google.common.base.Preconditions.checkArgument(matrix != null && matrix.length == 9,
            "Crafting matrix must have nine slots");
        com.google.common.base.Preconditions.checkArgument(world instanceof CraftWorld && player instanceof CraftPlayer,
            "A world and player from this host are required");
        var craft = (CraftPlayer) player;
        var menu = new CraftingMenu(-1, new Inventory(craft.getHandle(), new EntityEquipment()));
        CraftingContainer grid = menu.craftSlots;
        for (int slot = 0; slot < matrix.length; slot++) {
            grid.setItem(slot, CraftItemStack.asNMSCopy(matrix[slot]));
        }
        var input = grid.asCraftInput();
        Optional<net.minecraft.world.item.crafting.RecipeHolder<net.minecraft.world.item.crafting.CraftingRecipe>> match;
        synchronized (recipes) {
            match = recipes.getRecipeFor(RecipeType.CRAFTING, input, ((CraftWorld) world).getHandle());
        }
        var result = net.minecraft.world.item.ItemStack.EMPTY;
        boolean repair = false;
        if (match.isPresent()) {
            var holder = match.get();
            var recipe = holder.value();
            var key = org.bukkit.craftbukkit.util.CraftNamespacedKey.fromMinecraft(holder.id().identifier());
            grid.setCurrentRecipe(holder);
            repair = recipe instanceof RepairItemRecipe;
            if (recipe.isSpecial() || !Boolean.TRUE.equals(world.getGameRuleValue(org.bukkit.GameRules.LIMITED_CRAFTING))
                    || player.hasDiscoveredRecipe(key)) {
                menu.resultSlots.setRecipeUsed(holder);
                result = recipe.assemble(input);
            }
        }
        if (manager != null) {
            result = CraftEventFactory.callPreCraftEvent(grid, menu.resultSlots, result, menu.getBukkitView(), repair);
        }
        return (CraftItemCraftResult) createResult.invokeExact(match, CraftItemStack.asBukkitCopy(result), grid);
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
        doReturn(level).when(canvasWorld).getHandle();
        doAnswer(call -> clock.get()).when(canvasWorld).getTime();
        doReturn(level).when(level).getMinecraftWorld();
        doReturn(canvasWorld).when(level).getWorld();
        doReturn(Level.OVERWORLD).when(level).dimension();
        doReturn(-64).when(canvasWorld).getMinHeight();
        doReturn(320).when(canvasWorld).getMaxHeight();
        doAnswer(call -> net.minecraft.world.level.chunk.PalettedContainerFactory.create(CraftRegistry.getMinecraftRegistry()))
            .when(level).palettedContainerFactory();
        doReturn(net.minecraft.world.flag.FeatureFlags.DEFAULT_FLAGS).when(level).enabledFeatures();
        doReturn(-64).when(level).getMinY();
        doReturn(319).when(level).getMaxY();
        doCallRealMethod().when(canvasWorld).getBlockAt(anyInt(), anyInt(), anyInt());
        doAnswer(call -> {
            if (!owns(call.getArgument(0), call.getArgument(1))) throw new IllegalStateException("Wrong owner");
            return new CraftChunk(level, call.getArgument(0), call.getArgument(1));
        }).when(canvasWorld).getChunkAt(anyInt(), anyInt());
        var sections = new ConcurrentHashMap<SectionPos, PalettedContainer<BlockState>>();
        var strategy = Strategy.createForBlockStates(Block.BLOCK_STATE_REGISTRY);
        doAnswer(call -> {
            BlockPos pos = call.getArgument(0);
            var proposed = BlockEvents.canvasPreview(pos);
            if (proposed != null) return proposed;
            var section = sections.get(SectionPos.of(pos));
            return section == null ? Blocks.AIR.defaultBlockState()
                : section.get(pos.getX() & 15, pos.getY() & 15, pos.getZ() & 15);
        }).when(level).getBlockState(any(BlockPos.class));
        doAnswer(call -> {
            BlockPos pos = call.getArgument(0);
            BlockState next = call.getArgument(1);
            if (((int) call.getArgument(2) & Block.UPDATE_NEIGHBORS) != 0) {
                throw new AssertionError("Unexpected physics update");
            }
            var section = sections.computeIfAbsent(SectionPos.of(pos),
                ignored -> new PalettedContainer<>(Blocks.AIR.defaultBlockState(), strategy, null));
            return section.getAndSet(pos.getX() & 15, pos.getY() & 15, pos.getZ() & 15, next) != next;
        }).when(level).setBlock(any(BlockPos.class), any(BlockState.class), anyInt());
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
        doReturn(chunks).when(level).moonrise$getChunkTaskScheduler();
        doReturn(4).when(level).moonrise$getRegionChunkShift();
        var taskData = new RegionizedTaskQueue.WorldRegionTaskData(level);
        field(level, "taskQueueRegionData", taskData);
        ThreadedRegionizer.RegionCallbacks<TickRegionData, TickRegionSectionData> callbacks =
            mock(ThreadedRegionizer.RegionCallbacks.class);
        doAnswer(call -> {
            var data = mock(TickRegionData.class, CALLS_REAL_METHODS);
            field(data, "world", level);
            field(data, "regionizedData", new Reference2ReferenceOpenHashMap<>());
            field(data, "taskQueueData", new RegionizedTaskQueue.RegionTaskQueueData(taskData, data));
            doNothing().when(data).setHasTasks();
            return data;
        }).when(callbacks).createNewData(any());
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
        var console = server.getConsoleSender();
        var permissions = new ConsolePermissions(console);
        bindField(ServerCommandSender.class, console, "perm", permissions);
        bindConsolePermissions(console, permissions);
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

    private <T extends LiveHost> T attach(T host) throws Exception {
        live = host;
        scheduler = host.scheduler;
        field(server, "servicesManager", host.scheduler.services);
        global = host.scheduler;
        world = host.blocks.world;
        return host;
    }

    private SimpleCommandMap commands() {
        var map = new SimpleCommandMap(server, new java.util.LinkedHashMap<>());
        doReturn(map).when(server).getCommandMap();
        doAnswer(call ->
            map.getCommand(call.getArgument(0)) instanceof org.bukkit.command.PluginCommand c ? c : null).when(server).getPluginCommand(anyString());
        return map;
    }

    private static final class ConsolePermissions extends PermissibleBase {
        private final org.bukkit.command.ConsoleCommandSender console;

        ConsolePermissions(org.bukkit.command.ConsoleCommandSender console) {
            super(console);
            this.console = console;
        }

        @Override public org.bukkit.permissions.PermissionAttachment addAttachment(Plugin plugin, int ticks) {
            return expire(super.addAttachment(plugin), ticks);
        }

        @Override public org.bukkit.permissions.PermissionAttachment addAttachment(
            Plugin plugin, String name, boolean value, int ticks
        ) {
            return expire(super.addAttachment(plugin, name, value), ticks);
        }

        private org.bukkit.permissions.PermissionAttachment expire(org.bukkit.permissions.PermissionAttachment attachment, int ticks) {
            try {
                console.getServer().getGlobalRegionScheduler().runDelayed(
                    attachment.getPlugin(), task -> attachment.remove(), Math.max(1, ticks));
                return attachment;
            } catch (RuntimeException failure) {
                attachment.remove();
                throw failure;
            }
        }
    }

    private static void bindConsolePermissions(org.bukkit.command.ConsoleCommandSender console, PermissibleBase permissions) {
        doAnswer(call -> permissions.hasPermission((String) call.getArgument(0)))
            .when(console).hasPermission(nullable(String.class));
        doAnswer(call -> permissions.hasPermission((Permission) call.getArgument(0)))
            .when(console).hasPermission(nullable(Permission.class));
        doCallRealMethod().when(console).isPermissionSet(nullable(String.class));
        doCallRealMethod().when(console).isPermissionSet(nullable(Permission.class));
        doCallRealMethod().when(console).addAttachment(nullable(Plugin.class));
        doCallRealMethod().when(console).addAttachment(nullable(Plugin.class), anyInt());
        doCallRealMethod().when(console).addAttachment(nullable(Plugin.class), nullable(String.class), anyBoolean());
        doCallRealMethod().when(console).addAttachment(nullable(Plugin.class), nullable(String.class), anyBoolean(), anyInt());
        doCallRealMethod().when(console).removeAttachment(nullable(org.bukkit.permissions.PermissionAttachment.class));
        doCallRealMethod().when(console).getEffectivePermissions();
        doCallRealMethod().when(console).recalculatePermissions();
        doCallRealMethod().when(console).setOp(anyBoolean());
    }

    private void broadcastConsole() {
        var console = server.getConsoleSender();
        doAnswer(call -> {
            server.getLogger().info(PlainTextComponentSerializer.plainText().serialize(call.getArgument(0)));
            return null;
        }).when(console).sendMessage(any(Component.class));
    }

    private final class LivePluginManager extends PaperPluginManagerImpl {
        private final CraftServer server;

        @SuppressWarnings("removal")
        LivePluginManager(CraftServer server, CommandMap map, SimplePluginManager wrapper) {
            super(server, map, wrapper);
            this.server = server;
        }

        private void syncEventMask() {
            var host = live;
            if (host != null) host.syncEventMask();
        }

        @Override public void registerEvents(Listener listener, Plugin plugin) {
            try {
                super.registerEvents(listener, plugin);
            } finally {
                syncEventMask();
            }
        }

        @Override public void registerEvent(Class<? extends Event> type, Listener listener,
                                            EventPriority priority, EventExecutor executor, Plugin plugin) {
            registerEvent(type, listener, priority, executor, plugin, false);
        }

        @Override public void registerEvent(Class<? extends Event> type, Listener listener,
                                            EventPriority priority, EventExecutor executor, Plugin plugin,
                                            boolean ignoreCancelled) {
            try {
                super.registerEvent(type, listener, priority, executor, plugin, ignoreCancelled);
            } finally {
                syncEventMask();
            }
        }

        @Override public void disablePlugin(Plugin plugin) {
            try {
                super.disablePlugin(plugin);
            } finally {
                syncEventMask();
            }
        }

        @Override public void disablePlugins() {
            try {
                super.disablePlugins();
            } finally {
                syncEventMask();
            }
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
                if (event instanceof org.bukkit.event.player.PlayerLoginEvent login) {
                    PaperExtraEvents.checkServerCapacity(this, login);
                }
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
        doReturn(true).when(probe.server).isPrimaryThread();
        doReturn("fixture").when(probe.canvasWorld).getName();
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
        doReturn(true).when(probe.server).isPrimaryThread();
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
        ServicesManager services = region instanceof RustScheduler rust ? rust.services : new SimpleServicesManager();
        field(server, "servicesManager", services);
        world = region instanceof RustScheduler rust ? rust.blocks.world : canvasWorld;
        if (world == canvasWorld) configureCanvasBlocks();
        global = region instanceof RustScheduler rust ? rust : new FoliaGlobalRegionScheduler();
        var unrelated = mock(Plugin.class);
        doReturn(true).when(unrelated).isEnabled();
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
        if (args.length == 1 && args[0].equals("--lane-a-regression")) {
            var probe = new PluginProbe();
            probe.setupManager();
            probe.global = new FoliaGlobalRegionScheduler();
            LaneARegression.run(probe.server.getConsoleSender(), () -> probe.globalTicks(2));
            return;
        }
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
