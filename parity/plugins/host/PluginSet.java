import io.papermc.paper.plugin.manager.PaperPluginManagerImpl;
import io.papermc.paper.plugin.provider.classloader.ConfiguredPluginClassLoader;
import io.papermc.paper.plugin.provider.classloader.PaperClassLoaderStorage;
import io.papermc.paper.plugin.provider.type.spigot.SpigotPluginProvider;
import java.io.IOException;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.*;
import java.util.jar.Attributes;
import java.util.jar.JarFile;
import org.bukkit.craftbukkit.util.ApiVersion;
import org.bukkit.plugin.PluginLoadOrder;
import org.bukkit.plugin.java.JavaPlugin;

/** Explicit plugin.yml JARs only. Complete descriptor validation before
 * attempting to create any plugin classes, even for the first JAR. */
final class PluginSet implements AutoCloseable {
    // Match the native preflight limits before retaining decompressed JAR entries.
    private static final int MAX_DESCRIPTOR_BYTES = 256 * 1024;
    private static final int MAX_BATCH_BYTES = MAX_DESCRIPTOR_BYTES * 16;
    private static final int MAX_PLUGINS = 4096;

    private final RustApiBridge api;
    private final List<JarFile> files = new ArrayList<>();
    private final List<SpigotPluginProvider> order = new ArrayList<>();
    private final List<JavaPlugin> loaded = new ArrayList<>();
    private final Set<JavaPlugin> enabled = new HashSet<>();

    PluginSet() {
        this(null);
    }

    PluginSet(RustApiBridge api) {
        this.api = api;
    }

    private static String key(String name) {
        return name.toLowerCase(Locale.ROOT);
    }

    private SpigotPluginProvider inspect(Path path) throws Exception {
        if (!Files.isRegularFile(path)) throw new IllegalArgumentException("No plugin file " + path);
        var jar = new JarFile(path.toFile());
        files.add(jar);
        var yaml = jar.getJarEntry("plugin.yml");
        if (yaml == null || jar.getJarEntry("paper-plugin.yml") != null) {
            var rejected = new IllegalArgumentException("Expected a Bukkit plugin.yml JAR: " + path);
            // Check the raw descriptors while preserving the launcher's JAR format diagnostic.
            try {
                preflight(List.of(jar));
            } catch (IOException | RuntimeException failure) {
                rejected.addSuppressed(failure);
            }
            throw rejected;
        }
        var factory = SpigotPluginProvider.FACTORY;
        var meta = factory.create(jar, yaml);
        var manifest = jar.getManifest();
        if (meta.getPaperPluginLoader() != null || !meta.getLibraries().isEmpty()
            || (manifest != null && manifest.getMainAttributes().containsKey(Attributes.Name.CLASS_PATH))) {
            throw new IllegalArgumentException("External plugin classpaths and library loaders unsupported: " + path);
        }
        var api = ApiVersion.getOrCreateVersion(meta.getAPIVersion());
        if (api.isNewerThan(ApiVersion.CURRENT) || api.isOlderThan(ApiVersion.FLATTENING)) {
            throw new IllegalArgumentException("Unsupported plugin API version: " + meta.getAPIVersion());
        }
        if (meta.getName().equals(".") || meta.getName().equals("..")) {
            throw new IllegalArgumentException("Invalid plugin name: " + meta.getName());
        }
        // The actual Canvas provider checks reserved names and the Folia flag.
        return factory.build(jar, meta, path);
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

    private void preflight(List<JarFile> jars) throws IOException {
        if (api == null) return;
        if (jars.size() > MAX_PLUGINS) throw new IllegalArgumentException("Too many plugin JARs for Rust preflight");
        var descriptors = new ArrayList<RustApiBridge.Descriptor>(jars.size());
        int budget = MAX_BATCH_BYTES;
        for (var jar : jars) {
            var paper = readDescriptor(jar, "paper-plugin.yml", budget);
            if (paper != null) budget -= paper.length;
            var bukkit = readDescriptor(jar, "plugin.yml", budget);
            if (bukkit != null) budget -= bukkit.length;
            descriptors.add(new RustApiBridge.Descriptor(paper, bukkit));
        }
        // Use the server graph for the whole batch, including Bukkit STARTUP plugins.
        var result = api.preflight(descriptors, PluginLoadOrder.POSTWORLD);
        if (result.status() != 0) {
            throw new IllegalArgumentException("Rust plugin preflight rejected " + jars + " (status " + result.status() + ")");
        }
    }

    void prepare(List<Path> paths) throws Exception {
        if (paths.isEmpty()) throw new IllegalArgumentException("Specify at least one local plugin JAR");
        int firstFile = files.size();
        var plugins = new LinkedHashSet<SpigotPluginProvider>();
        var aliases = new HashMap<String, SpigotPluginProvider>();
        for (var path : paths) {
            var provider = inspect(path.toRealPath());
            plugins.add(provider);
            var names = new ArrayList<>(provider.getMeta().getProvidedPlugins());
            names.add(provider.getMeta().getName());
            for (var name : names) {
                if (aliases.putIfAbsent(key(name), provider) != null) {
                    throw new IllegalArgumentException("Duplicate plugin name or alias: " + name);
                }
            }
        }
        var hard = new HashMap<SpigotPluginProvider, Set<SpigotPluginProvider>>();
        var preferred = new HashMap<SpigotPluginProvider, Set<SpigotPluginProvider>>();
        for (var plugin : plugins) {
            hard.put(plugin, new HashSet<>());
            preferred.put(plugin, new HashSet<>());
        }
        for (var plugin : plugins) {
            var meta = plugin.getMeta();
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
                + plugins.stream().map(p -> p.getMeta().getName()).toList());
            var next = ready.stream().filter(p -> Collections.disjoint(preferred.get(p), plugins))
                .findFirst().orElse(ready.getFirst());
            order.add(next);
            plugins.remove(next);
        }
        preflight(files.subList(firstFile, files.size()));
    }

    void load(PaperPluginManagerImpl manager) {
        for (var provider : order) {
            provider.setContext(manager);
            var plugin = provider.createInstance();
            loaded.add(plugin);
            manager.loadPlugin(plugin);
            plugin.onLoad();
        }
    }

    void enable(PaperPluginManagerImpl manager, PluginLoadOrder phase) {
        for (var plugin : loaded) {
            if (plugin.getDescription().getLoad() != phase) continue;
            if (plugin.isEnabled()) {
                enabled.add(plugin);
                continue;
            }
            // CraftServer registers a descriptor's permissions immediately
            // before enabling its plugin. Earlier declarations win conflicts.
            var permissions = plugin.getDescription().getPermissions().stream().filter(permission -> {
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
                && plugin.getClass().getClassLoader() instanceof ConfiguredPluginClassLoader loader) {
                loader.close();
                PaperClassLoaderStorage.instance().unregisterClassloader(loader);
            }
        }
        for (var jar : files.reversed()) jar.close();
    }
}
