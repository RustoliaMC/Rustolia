import com.destroystokyo.paper.utils.PaperPluginLogger;
import io.papermc.paper.plugin.bootstrap.PluginBootstrapContextImpl;
import io.papermc.paper.plugin.bootstrap.PluginProviderContextImpl;
import io.papermc.paper.plugin.configuration.PluginMeta;
import io.papermc.paper.plugin.entrypoint.dependency.BootstrapMetaDependencyTree;
import io.papermc.paper.plugin.entrypoint.dependency.DependencyContextHolder;
import io.papermc.paper.plugin.entrypoint.dependency.SimpleMetaDependencyTree;
import io.papermc.paper.plugin.loader.PaperClasspathBuilder;
import io.papermc.paper.plugin.manager.PaperPluginManagerImpl;
import io.papermc.paper.plugin.provider.PluginProvider;
import io.papermc.paper.plugin.provider.configuration.PaperPluginMeta;
import io.papermc.paper.plugin.provider.type.paper.PaperPluginParent;
import io.papermc.paper.plugin.provider.classloader.ConfiguredPluginClassLoader;
import io.papermc.paper.plugin.provider.classloader.PaperClassLoaderStorage;
import io.papermc.paper.plugin.provider.type.spigot.SpigotPluginProvider;
import java.io.IOException;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.*;
import java.util.jar.Attributes;
import java.util.jar.JarFile;
import net.kyori.adventure.text.logger.slf4j.ComponentLogger;
import org.bukkit.Bukkit;
import org.bukkit.craftbukkit.util.ApiVersion;
import org.bukkit.plugin.PluginLoadOrder;
import org.bukkit.plugin.java.JavaPlugin;

/** Explicit local JARs. Validate the whole batch before creating plugin classes. */
final class PluginSet implements AutoCloseable {
    // Match the native preflight limits before retaining decompressed JAR entries.
    private static final int MAX_DESCRIPTOR_BYTES = 256 * 1024;
    private static final int MAX_BATCH_BYTES = MAX_DESCRIPTOR_BYTES * 16;
    private static final int MAX_PLUGINS = 4096;

    private record Candidate(Path path, JarFile jar, PluginMeta meta, SpigotPluginProvider spigot,
                             RustApiBridge.Descriptor descriptor) {}

    private final RustApiBridge api;
    private final List<JarFile> files = new ArrayList<>();
    private List<Candidate> order = List.of();
    private List<Candidate> bootstraps = List.of();
    private final SequencedMap<Candidate, ConfiguredPluginClassLoader> paperLoaders = new LinkedHashMap<>();
    private final List<JavaPlugin> loaded = new ArrayList<>();
    private final Set<JavaPlugin> enabled = new HashSet<>();

    PluginSet(RustApiBridge api) {
        this.api = api;
    }

    private static String key(String name) {
        return name.toLowerCase(Locale.ROOT);
    }

    private Candidate inspect(Path path, int budget) throws Exception {
        if (!Files.isRegularFile(path)) throw new IllegalArgumentException("No plugin file " + path);
        var jar = new JarFile(path.toFile());
        files.add(jar);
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
        var manifest = jar.getManifest();
        var spigotFactory = SpigotPluginProvider.FACTORY;
        var bukkitMeta = bukkitEntry == null ? null : spigotFactory.create(jar, bukkitEntry);
        var paperMeta = paperEntry == null ? null : PaperPluginParent.FACTORY.create(jar, paperEntry);
        if ((bukkitMeta != null && (bukkitMeta.getPaperPluginLoader() != null || !bukkitMeta.getLibraries().isEmpty()))
            || (paperMeta != null && paperMeta.getLoader() != null)
            || (manifest != null && manifest.getMainAttributes().containsKey(Attributes.Name.CLASS_PATH))) {
            throw new IllegalArgumentException("External plugin classpaths and library loaders unsupported: " + path);
        }
        PluginMeta meta = paperMeta == null ? bukkitMeta : paperMeta;
        var version = ApiVersion.getOrCreateVersion(meta.getAPIVersion());
        if (version.isNewerThan(ApiVersion.CURRENT) || version.isOlderThan(ApiVersion.FLATTENING)) {
            throw new IllegalArgumentException("Unsupported plugin API version: " + meta.getAPIVersion());
        }
        if (meta.getName().equals(".") || meta.getName().equals("..")) {
            throw new IllegalArgumentException("Invalid plugin name: " + meta.getName());
        }
        // Spigot validates its reserved names and support flag during provider construction.
        if (paperMeta == null) return new Candidate(path, jar, meta, spigotFactory.build(jar, bukkitMeta, path), descriptor);
        if (!paperMeta.isFoliaSupported()) {
            throw new IllegalArgumentException("Could not load plugin '" + meta.getDisplayName()
                + "' as it is not marked as supporting Folia!");
        }
        return new Candidate(path, jar, meta, null, descriptor);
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
        if (candidates.stream().allMatch(candidate -> candidate.spigot() != null)) {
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
            var meta = plugin.spigot().getMeta();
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

    void load(PaperPluginManagerImpl manager) {
        if (order.isEmpty()) return;
        // Both providers pass this root's per-plugin folder to JavaPlugin.init,
        // which uses it for getConfig(), reloadConfig() and saveDefaultConfig().
        var pluginsFolder = Bukkit.getPluginsFolder().toPath();
        try {
            Files.createDirectories(pluginsFolder);
        } catch (IOException error) {
            throw new IllegalStateException("Could not create plugin directory " + pluginsFolder, error);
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
                // Use Canvas's Paper classloader with an empty library set and retain
                // ownership even if bootstrap or plugin construction throws.
                var loader = new PaperClasspathBuilder(context)
                    .buildClassLoader(logger, candidate.path(), candidate.jar(), meta);
                paperLoaders.put(candidate, loader);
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
        for (var candidate : order) {
            var parent = parents.get(candidate);
            PluginProvider<JavaPlugin> provider = parent == null ? candidate.spigot()
                : parent.createPluginProvider(bootstrapProviders.get(candidate));
            ((DependencyContextHolder) provider).setContext(parents.isEmpty() ? manager : serverContext);
            var plugin = provider.createInstance();
            loaded.add(plugin);
            manager.loadPlugin(plugin);
            plugin.onLoad();
        }
    }

    void enable(PaperPluginManagerImpl manager, PluginLoadOrder phase) {
        for (var plugin : loaded) {
            if (plugin.getPluginMeta().getLoadOrder() != phase) continue;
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
            manager.enablePlugin(plugin);
            if (!plugin.isEnabled()) throw new IllegalStateException("Plugin failed to enable: " + plugin.getName());
            enabled.add(plugin);
        }
    }

    @Override public void close() throws IOException {
        // Paper closes enabled plugin loaders during disable. Also release
        // classes that were loaded but never enabled if startup failed.
        for (var plugin : loaded.reversed()) {
            if (!enabled.contains(plugin)
                && plugin.getClass().getClassLoader() instanceof ConfiguredPluginClassLoader loader
                && !paperLoaders.containsValue(loader)) {
                loader.close();
                PaperClassLoaderStorage.instance().unregisterClassloader(loader);
            }
        }
        for (var loader : paperLoaders.sequencedValues().reversed()) {
            if (!enabled.contains(loader.getPlugin())) {
                PaperClassLoaderStorage.instance().unregisterClassloader(loader);
                loader.close();
            }
        }
        for (var jar : files.reversed()) jar.close();
    }
}
