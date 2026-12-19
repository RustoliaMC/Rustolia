import com.destroystokyo.paper.utils.PaperPluginLogger;
import com.google.common.io.Closer;
import io.papermc.paper.datapack.PaperDatapackManager;
import io.papermc.paper.plugin.bootstrap.BootstrapContext;
import io.papermc.paper.plugin.bootstrap.PluginBootstrapContextImpl;
import io.papermc.paper.plugin.bootstrap.PluginProviderContextImpl;
import io.papermc.paper.plugin.configuration.PluginMeta;
import io.papermc.paper.plugin.entrypoint.classloader.PaperSimplePluginClassLoader;
import io.papermc.paper.plugin.entrypoint.classloader.group.PaperPluginClassLoaderStorage;
import io.papermc.paper.plugin.entrypoint.dependency.BootstrapMetaDependencyTree;
import io.papermc.paper.plugin.entrypoint.dependency.DependencyContextHolder;
import io.papermc.paper.plugin.entrypoint.dependency.SimpleMetaDependencyTree;
import io.papermc.paper.plugin.lifecycle.event.registrar.ReloadableRegistrarEvent;
import io.papermc.paper.plugin.loader.PaperClasspathBuilder;
import io.papermc.paper.plugin.loader.PluginLoader;
import io.papermc.paper.plugin.loader.library.impl.JarLibrary;
import io.papermc.paper.plugin.manager.PaperPluginManagerImpl;
import io.papermc.paper.plugin.provider.PluginProvider;
import io.papermc.paper.plugin.provider.classloader.ConfiguredPluginClassLoader;
import io.papermc.paper.plugin.provider.classloader.PaperClassLoaderStorage;
import io.papermc.paper.plugin.provider.configuration.PaperPluginMeta;
import io.papermc.paper.plugin.provider.type.paper.PaperPluginParent;
import io.papermc.paper.plugin.provider.type.spigot.ManifestSpigotProvider;
import io.papermc.paper.plugin.provider.type.spigot.SpigotPluginProvider;
import io.papermc.paper.plugin.provider.util.ProviderUtil;
import java.io.IOException;
import java.net.URLClassLoader;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.*;
import java.util.jar.JarFile;
import net.kyori.adventure.text.logger.slf4j.ComponentLogger;
import net.minecraft.core.Registry;
import net.minecraft.server.packs.PackType;
import net.minecraft.server.packs.repository.PackRepository;
import net.minecraft.server.packs.resources.MultiPackResourceManager;
import net.minecraft.tags.TagLoader;
import org.bukkit.Bukkit;
import org.bukkit.craftbukkit.CraftRegistry;
import org.bukkit.craftbukkit.CraftServer;
import org.bukkit.craftbukkit.util.ApiVersion;
import org.bukkit.plugin.PluginDescriptionFile;
import org.bukkit.plugin.PluginLoadOrder;
import org.bukkit.plugin.java.JavaPlugin;
import org.bukkit.plugin.java.LibraryLoader;

/** Explicit local JARs. Validate the whole batch before creating plugin classes. */
final class PluginSet implements AutoCloseable {
    // Match the native preflight limits before retaining decompressed JAR entries.
    private static final int MAX_DESCRIPTOR_BYTES = 256 * 1024;
    private static final int MAX_BATCH_BYTES = MAX_DESCRIPTOR_BYTES * 16;
    private static final int MAX_PLUGINS = 4096;

    private record Candidate(Path path, JarFile jar, PluginMeta meta, List<Path> companions,
                             RustApiBridge.Descriptor descriptor) {}

    private final RustApiBridge api;
    private final Closer resources = Closer.create();
    private List<Candidate> order = List.of();
    private List<Candidate> bootstraps = List.of();
    private final List<JavaPlugin> loaded = new ArrayList<>();
    private final Set<JavaPlugin> failed = new HashSet<>();
    private final Set<JavaPlugin> enabled = new HashSet<>();

    PluginSet(RustApiBridge api) {
        this.api = api;
    }

    private static String key(String name) {
        return name.toLowerCase(Locale.ROOT);
    }

    private Candidate inspect(Path path, int budget) throws Exception {
        if (!Files.isRegularFile(path)) throw new IllegalArgumentException("No plugin file " + path);
        var jar = resources.register(new JarFile(path.toFile()));
        var paperEntry = jar.getJarEntry("paper-plugin.yml");
        var bukkitEntry = jar.getJarEntry("plugin.yml");
        if (paperEntry == null && bukkitEntry == null) {
            var rejected = new IllegalArgumentException("Expected a Bukkit plugin.yml JAR: " + path);
            try {
                preflight(List.of(new Candidate(path, jar, null, null, new RustApiBridge.Descriptor(null, null))),
                    PluginLoadOrder.POSTWORLD);
            } catch (RuntimeException failure) {
                rejected.addSuppressed(failure);
            }
            throw rejected;
        }

        var paper = readDescriptor(jar, "paper-plugin.yml", budget);
        var bukkit = readDescriptor(jar, "plugin.yml", budget - (paper == null ? 0 : paper.length));
        var descriptor = new RustApiBridge.Descriptor(paper, bukkit);
        var companions = PluginLibraries.manifestPaths(path, jar);
        var spigotFactory = SpigotPluginProvider.FACTORY;
        var bukkitMeta = bukkitEntry == null ? null : spigotFactory.create(jar, bukkitEntry);
        var paperMeta = paperEntry == null ? null : PaperPluginParent.FACTORY.create(jar, paperEntry);
        PluginMeta meta = paperMeta == null ? bukkitMeta : paperMeta;
        var version = ApiVersion.getOrCreateVersion(meta.getAPIVersion());
        if (version.isNewerThan(ApiVersion.CURRENT) || version.isOlderThan(ApiVersion.FLATTENING)) {
            throw new IllegalArgumentException("Unsupported plugin API version: " + meta.getAPIVersion());
        }
        if (meta.getName().equals(".") || meta.getName().equals("..")) {
            throw new IllegalArgumentException("Invalid plugin name: " + meta.getName());
        }
        if (paperMeta == null ? !bukkitMeta.isFoliaSupported() : !paperMeta.isFoliaSupported()) {
            throw new IllegalArgumentException("Could not load plugin '" + meta.getDisplayName()
                + "' as it is not marked as supporting Folia!");
        }
        return new Candidate(path, jar, meta, companions, descriptor);
    }

    private static byte[] readDescriptor(JarFile jar, String name, int budget) throws IOException {
        var entry = jar.getJarEntry(name);
        if (entry == null) return null;
        int limit = Math.min(MAX_DESCRIPTOR_BYTES, budget);
        try (var stream = jar.getInputStream(entry)) {
            var bytes = stream.readNBytes(limit + 1);
            if (bytes.length > limit) {
                throw new IllegalArgumentException("Plugin preflight size limit exceeded: " + jar.getName() + " " + name);
            }
            return bytes;
        }
    }

    private List<Candidate> preflight(List<Candidate> candidates, PluginLoadOrder phase) {
        var result = api.preflight(candidates.stream().map(Candidate::descriptor).toList(), phase);
        if (result.status() != 0) {
            throw new IllegalArgumentException("Rust plugin preflight rejected "
                + candidates.stream().map(Candidate::jar).toList() + " (status " + result.status() + ")");
        }
        return result.order().stream().map(candidates::get).toList();
    }

    void prepare(List<Path> paths) throws Exception {
        if (paths.isEmpty()) throw new IllegalArgumentException("Specify at least one local plugin JAR");
        if (paths.size() > MAX_PLUGINS) throw new IllegalArgumentException("Too many plugin JARs for Rust preflight");
        var candidates = new ArrayList<Candidate>(paths.size());
        var aliases = new HashMap<String, Candidate>();
        int budget = MAX_BATCH_BYTES;
        for (var path : paths) {
            var candidate = inspect(path.toRealPath(), budget);
            candidates.add(candidate);
            var descriptor = candidate.descriptor();
            if (descriptor.paper() != null) budget -= descriptor.paper().length;
            if (descriptor.bukkit() != null) budget -= descriptor.bukkit().length;
            var names = new ArrayList<>(candidate.meta().getProvidedPlugins());
            names.add(candidate.meta().getName());
            for (var name : names) {
                if (aliases.putIfAbsent(key(name), candidate) != null) {
                    throw new IllegalArgumentException("Duplicate plugin name or alias: " + name);
                }
            }
        }
        if (candidates.stream().allMatch(candidate -> candidate.meta() instanceof PluginDescriptionFile)) {
            order = legacyOrder(candidates, aliases);
            preflight(candidates, PluginLoadOrder.POSTWORLD);
        } else {
            order = preflight(candidates, PluginLoadOrder.POSTWORLD);
            var bootstrapCandidates = candidates.stream()
                .filter(candidate -> candidate.meta() instanceof PaperPluginMeta meta && meta.getBootstrapper() != null)
                .toList();
            bootstraps = preflight(bootstrapCandidates, PluginLoadOrder.STARTUP);
        }
    }

    private static List<Candidate> legacyOrder(List<Candidate> candidates, Map<String, Candidate> aliases) {
        var plugins = new LinkedHashSet<>(candidates);
        var order = new ArrayList<Candidate>(candidates.size());
        var hard = new HashMap<Candidate, Set<Candidate>>();
        var preferred = new HashMap<Candidate, Set<Candidate>>();
        for (var plugin : plugins) {
            hard.put(plugin, new HashSet<>());
            preferred.put(plugin, new HashSet<>());
        }
        for (var plugin : plugins) {
            var meta = (PluginDescriptionFile) plugin.meta();
            for (var dep : meta.getDepend()) {
                var target = aliases.get(key(dep));
                if (target == null) throw new IllegalArgumentException(meta.getName() + " requires " + dep);
                hard.get(plugin).add(target);
            }
            for (var dep : meta.getSoftDepend()) {
                var target = aliases.get(key(dep));
                if (target != null) preferred.get(plugin).add(target);
            }
            for (var dep : meta.getLoadBefore()) {
                var target = aliases.get(key(dep));
                if (target != null) preferred.get(target).add(plugin);
            }
        }
        // Stable hard topological order. An optional cycle cannot prevent
        // startup, and ties preserve command-line order.
        while (!plugins.isEmpty()) {
            var ready = plugins.stream().filter(p -> Collections.disjoint(hard.get(p), plugins)).toList();
            if (ready.isEmpty()) throw new IllegalArgumentException("Cyclic plugin dependencies: "
                + plugins.stream().map(p -> p.meta().getName()).toList());
            var next = ready.stream().filter(p -> Collections.disjoint(preferred.get(p), plugins))
                .findFirst().orElse(ready.getFirst());
            order.add(next);
            plugins.remove(next);
        }
        return order;
    }

    void verifyActivePreflight() {
        preflight(order, PluginLoadOrder.POSTWORLD);
    }

    private SpigotPluginProvider spigotProvider(Candidate candidate) {
        var meta = (PluginDescriptionFile) candidate.meta();
        try {
            var provider = SpigotPluginProvider.FACTORY.build(candidate.jar(), meta, candidate.path());
            if (meta.getPaperPluginLoader() == null && !candidate.companions().isEmpty()) {
                return ManifestSpigotProvider.withLibraries(provider, candidate.companions());
            }
            return provider;
        } catch (Exception error) {
            throw new IllegalArgumentException("Cannot build provider for " + candidate.path(), error);
        }
    }

    private JavaPlugin createSpigot(Candidate candidate, PluginProvider<JavaPlugin> provider) {
        // Canvas closes the plugin JAR but leaves the separate library loader open.
        var previous = LibraryLoader.LIBRARY_LOADER_FACTORY;
        LibraryLoader.LIBRARY_LOADER_FACTORY = (urls, parent) -> {
            if (((PluginDescriptionFile) candidate.meta()).getPaperPluginLoader() != null
                && !candidate.companions().isEmpty()) {
                var expanded = new ArrayList<>(Arrays.asList(urls));
                for (var path : candidate.companions()) {
                    try {
                        expanded.add(path.toUri().toURL());
                    } catch (IOException error) {
                        throw new IllegalArgumentException("Invalid library " + path, error);
                    }
                }
                urls = expanded.toArray(java.net.URL[]::new);
            }
            var loader = previous == null ? new URLClassLoader(urls, parent) : previous.apply(urls, parent);
            return resources.register(loader);
        };
        try {
            var plugin = provider.createInstance();
            own((ConfiguredPluginClassLoader) plugin.getClass().getClassLoader());
            return plugin;
        } catch (Throwable failure) {
            // PluginClassLoader registers before invoking the plugin constructor.
            var storage = (PaperPluginClassLoaderStorage) PaperClassLoaderStorage.instance();
            for (var loader : List.copyOf(storage.getGlobalGroup().getClassLoaders())) {
                if (loader.getConfiguration() == candidate.meta()) own(loader);
            }
            throw failure;
        } finally {
            LibraryLoader.LIBRARY_LOADER_FACTORY = previous;
        }
    }

    void load(PaperPluginManagerImpl manager) {
        load(manager, null);
    }

    void load(PaperPluginManagerImpl manager, PaperBrigadierCommands commands) {
        if (order.isEmpty()) return;
        // Both providers pass this root's per-plugin folder to JavaPlugin.init,
        // which uses it for getConfig(), reloadConfig() and saveDefaultConfig().
        var pluginsFolder = Bukkit.getPluginsFolder().toPath();
        try {
            Files.createDirectories(pluginsFolder);
            boolean spigotLoader = order.stream().anyMatch(c -> c.meta() instanceof PluginDescriptionFile meta
                && meta.getPaperPluginLoader() != null);
            if (spigotLoader || order.stream().anyMatch(c -> c.meta() instanceof PaperPluginMeta paper
                ? paper.getLoader() != null : !((PluginDescriptionFile) c.meta()).getLibraries().isEmpty())) {
                PluginLibraries.initialize(Bukkit.getWorldContainer().toPath(), spigotLoader);
            }
        } catch (Exception error) {
            throw new IllegalStateException("Could not initialize plugin directories for " + pluginsFolder, error);
        }
        var parents = new HashMap<Candidate, PaperPluginParent>();
        var serverContext = new SimpleMetaDependencyTree();
        for (var plugin : manager.getPlugins()) serverContext.add(plugin.getPluginMeta());
        for (var candidate : order) {
            serverContext.add(candidate.meta());
            if (candidate.meta() instanceof PaperPluginMeta meta) {
                var logger = PaperPluginLogger.getLogger(meta);
                var dataFolder = pluginsFolder.resolve(meta.getName());
                var context = new PluginProviderContextImpl(meta, dataFolder,
                    ComponentLogger.logger(logger.getName()), candidate.path());
                var builder = new PaperClasspathBuilder(context);
                if (meta.getLoader() != null) {
                    try (var isolated = new PaperSimplePluginClassLoader(candidate.path(), candidate.jar(), meta,
                            PluginSet.class.getClassLoader())) {
                        ProviderUtil.loadClass(meta.getLoader(), PluginLoader.class, isolated).classloader(builder);
                    } catch (IOException error) {
                        throw new IllegalStateException("Cannot load " + meta.getLoader(), error);
                    }
                }
                for (var path : candidate.companions()) builder.addLibrary(new JarLibrary(path));
                var loader = builder.buildClassLoader(logger, candidate.path(), candidate.jar(), meta);
                own(loader);
                parents.put(candidate, new PaperPluginParent(candidate.path(), candidate.jar(), meta, loader, context));
            }
        }
        var bootstrapContext = new BootstrapMetaDependencyTree();
        for (var candidate : bootstraps) bootstrapContext.add(candidate.meta());
        var bootstrapProviders = new HashMap<Candidate, PaperPluginParent.PaperBootstrapProvider>();
        for (var candidate : bootstraps) {
            var provider = parents.get(candidate).createBootstrapProvider();
            provider.setContext(bootstrapContext);
            var context = PluginBootstrapContextImpl.create(provider, pluginsFolder);
            provider.createInstance().bootstrap(context);
            context.lockLifecycleEventRegistration();
            bootstrapProviders.put(candidate, provider);
        }
        if (!bootstrapProviders.isEmpty()) {
            loadBootstrapData((CraftServer) Bukkit.getServer());
            if (commands != null) commands.fire(BootstrapContext.class);
        }
        for (var candidate : order) {
            try {
                var parent = parents.get(candidate);
                PluginProvider<JavaPlugin> provider = parent == null ? spigotProvider(candidate)
                    : parent.createPluginProvider(bootstrapProviders.get(candidate));
                ((DependencyContextHolder) provider).setContext(parents.isEmpty() ? manager : serverContext);
                var plugin = parent == null ? createSpigot(candidate, provider) : provider.createInstance();
                loaded.add(plugin);
                manager.loadPlugin(plugin);
                try {
                    plugin.onLoad();
                } catch (Throwable error) {
                    failed.add(plugin);
                    Bukkit.getLogger().log(java.util.logging.Level.SEVERE,
                        "Error initializing " + plugin.getDescription().getFullName() + " (Is it up to date?)", error);
                }
            } catch (Throwable error) {
                Bukkit.getLogger().log(java.util.logging.Level.SEVERE,
                    "Error loading plugin " + candidate.meta().getDisplayName() + " from " + candidate.path(), error);
            }
        }
    }

    private static void loadBootstrapData(CraftServer server) {
        var registries = CraftRegistry.getMinecraftRegistry();
        var packs = bootstrapPackRepository(server);
        synchronized (packs) {
            // Paper's repository fires DATAPACK_DISCOVERY with its real registrar.
            packs.reload(true);
            var selected = new LinkedHashSet<>(packs.getSelectedIds());
            selected.addAll(server.getInitialEnabledPacks());
            selected.removeAll(server.getInitialDisabledPacks());
            packs.setSelected(selected, false);
            // The Rust runtime already owns the registry ids by this phase. Paper's tag
            // loader can still run both TAGS callbacks against the existing holders.
            // Registry compose and entry-add events belong to registry construction, before freeze.
            try (var resources = new MultiPackResourceManager(PackType.SERVER_DATA, packs.openAllSelected())) {
                var tags = TagLoader.loadTagsForExistingRegistries(resources, registries,
                    ReloadableRegistrarEvent.Cause.INITIAL);
                tags.forEach(Registry.PendingTags::apply);
            }
        }
    }

    private static PackRepository bootstrapPackRepository(CraftServer server) {
        var repository = server.getServer().getPackRepository();
        if (repository != null) return repository;
        // The host binds the repository to Paper's Bukkit manager on its mocked server.
        try {
            var field = PaperDatapackManager.class.getDeclaredField("repository");
            field.setAccessible(true);
            return (PackRepository) field.get(server.getDatapackManager());
        } catch (ReflectiveOperationException error) {
            throw new IllegalStateException("Could not access Paper's datapack repository", error);
        }
    }

    void enable(PaperPluginManagerImpl manager, PluginLoadOrder phase) {
        for (var plugin : loaded) {
            if (plugin.getPluginMeta().getLoadOrder() != phase) continue;
            if (failed.contains(plugin)) continue;
            if (plugin.isEnabled()) {
                enabled.add(plugin);
                continue;
            }
            // CraftServer registers a descriptor's permissions immediately
            // before enabling its plugin. Earlier declarations win conflicts.
            var permissions = plugin.getPluginMeta().getPermissions().stream().filter(permission -> {
                if (manager.getPermission(permission.getName()) == null) return true;
                plugin.getServer().getLogger().warning("Plugin " + plugin.getDescription().getFullName()
                    + " tried to register permission '" + permission.getName() + "' but it's already registered");
                return false;
            }).toList();
            manager.addPermissions(permissions);
            try {
                // PaperPluginInstanceManager fires PluginEnableEvent after onEnable and
                // PluginDisableEvent before onDisable, while listeners are still registered.
                manager.enablePlugin(plugin);
            } catch (Throwable error) {
                Bukkit.getLogger().log(java.util.logging.Level.SEVERE,
                    "Error occurred while enabling " + plugin.getDescription().getFullName() + " (Is it up to date?)", error);
            }
            if (plugin.isEnabled()) {
                enabled.add(plugin);
            } else {
                Bukkit.getLogger().warning("Plugin did not remain enabled after enable phase: " + plugin.getName());
            }
        }
    }

    private void own(ConfiguredPluginClassLoader loader) {
        // Canvas disables and closes enabled plugins. Retain ownership until then,
        // including when bootstrap, construction, or onLoad fails.
        resources.register(() -> {
            if (!enabled.contains(loader.getPlugin())) {
                try (loader) {
                    PaperClassLoaderStorage.instance().unregisterClassloader(loader);
                }
            }
        });
    }

    @Override public void close() throws IOException {
        resources.close();
    }
}
