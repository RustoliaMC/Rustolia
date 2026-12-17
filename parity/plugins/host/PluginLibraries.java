import io.papermc.paper.plugin.PluginInitializerManager;
import java.io.File;
import java.io.IOException;
import java.net.URI;
import java.nio.file.Files;
import java.nio.file.LinkOption;
import java.nio.file.Path;
import java.util.*;
import java.util.jar.Attributes;
import java.util.jar.JarFile;
import joptsimple.OptionParser;

final class PluginLibraries {
    private PluginLibraries() {}

    static Path serverRoot() {
        var root = System.getenv("RUSTOLIA_PLUGIN_SERVER_ROOT");
        if (root == null) root = System.getenv("RUSTOLIA_PLUGIN_CONFIG");
        return Path.of(root == null ? "." : root).toAbsolutePath().normalize();
    }

    static void initialize(Path root, boolean spigotLoader) throws Exception {
        // Both Canvas resolvers hard-code LocalRepository("libraries"). The
        // launcher gives each JVM a private working directory.
        var cache = Files.createDirectories(root.resolve("libraries"));
        if (!cache.toRealPath().equals(root.toRealPath().resolve("libraries"))) {
            throw new IOException("Server libraries directory escapes " + root);
        }
        var local = Path.of("libraries");
        if (!Files.exists(local)) Files.createSymbolicLink(local, cache.toAbsolutePath());
        if (!Files.isSameFile(local, cache)) {
            throw new IOException("Session libraries directory does not point to " + cache);
        }
        if (spigotLoader && PluginInitializerManager.instance() == null) {
            // PluginProviderContextImpl.create reads this directory from the initializer.
            var options = new OptionParser();
            options.accepts("plugins").withRequiredArg().ofType(File.class)
                .defaultsTo(root.resolve("plugins").toFile());
            options.accepts("bukkit-settings").withRequiredArg().ofType(File.class)
                .defaultsTo(root.resolve("bukkit.yml").toFile());
            PluginInitializerManager.init(options.parse());
        }
    }

    static List<Path> manifestPaths(Path source, JarFile jar) throws IOException {
        var entries = classPath(jar);
        if (entries == null || entries.isBlank()) return List.of();
        var root = serverRoot().toRealPath();
        var paths = checkEntries(root, source, entries);
        // URLClassLoader follows nested manifests itself. Validate them without
        // promoting their entries ahead of other direct dependencies.
        var pending = new ArrayDeque<>(paths);
        var seen = new HashSet<Path>();
        while (!pending.isEmpty()) {
            var path = pending.remove();
            if (!seen.add(path)) continue;
            try (var companion = new JarFile(path.toFile())) {
                var nested = classPath(companion);
                if (nested != null && !nested.isBlank()) {
                    pending.addAll(checkEntries(root, path, nested));
                }
            } catch (IOException error) {
                throw new IllegalArgumentException("Invalid Class-Path JAR " + path, error);
            }
        }
        return List.copyOf(paths);
    }

    private static String classPath(JarFile jar) throws IOException {
        var manifest = jar.getManifest();
        return manifest == null ? null : manifest.getMainAttributes().getValue(Attributes.Name.CLASS_PATH);
    }

    private static Set<Path> checkEntries(Path root, Path source, String entries) {
        var paths = new LinkedHashSet<Path>();
        var pluginsDir = root.resolve("plugins");
        var librariesDir = root.resolve("libraries");
        for (var entry : entries.strip().split("\\s+")) {
            if (entry.isEmpty()) continue;
            try {
                var uri = URI.create(entry);
                if (uri.isAbsolute() || uri.getRawAuthority() != null || uri.getQuery() != null
                    || uri.getFragment() != null || uri.getPath().startsWith("/") || uri.getPath().contains("\\")) {
                    throw new IllegalArgumentException("Expected a relative JAR reference");
                }
                var path = Path.of(source.toUri().resolve(uri));
                if (!path.equals(path.normalize()) || !path.toString().toLowerCase(Locale.ROOT).endsWith(".jar")) {
                    throw new IllegalArgumentException("Expected a relative JAR path");
                }
                if (!Files.exists(path, LinkOption.NOFOLLOW_LINKS)) {
                    var ancestor = path.getParent();
                    while (ancestor != null && !Files.exists(ancestor, LinkOption.NOFOLLOW_LINKS)) {
                        ancestor = ancestor.getParent();
                    }
                    var projected = ancestor == null
                        ? null
                        : ancestor.toRealPath().resolve(ancestor.relativize(path)).normalize();
                    if (projected == null
                        || (!projected.startsWith(pluginsDir) && !projected.startsWith(librariesDir))) {
                        throw new IllegalArgumentException("Expected a JAR under plugins/ or libraries/");
                    }
                    // Match Java URLClassLoader / Paper behavior: optional or shaded
                    // manifest Class-Path entries that are absent on disk are skipped.
                    continue;
                }
                var real = path.toRealPath();
                if ((!real.startsWith(pluginsDir) && !real.startsWith(librariesDir))
                    || !Files.isRegularFile(real) || !real.getFileName().toString().toLowerCase(Locale.ROOT).endsWith(".jar")) {
                    throw new IllegalArgumentException("Expected a JAR under plugins/ or libraries/");
                }
                // A URL loader resolves nested entries against the spelling of
                // the link, whereas JarLibrary uses the canonical parent.
                if (!path.getParent().equals(real.getParent())) {
                    try (var linked = new JarFile(real.toFile())) {
                        var nested = classPath(linked);
                        if (nested != null && !nested.isBlank()) {
                            throw new IllegalArgumentException("Ambiguous linked JAR Class-Path");
                        }
                    }
                }
                paths.add(real);
            } catch (IOException | IllegalArgumentException error) {
                throw new IllegalArgumentException("Invalid Class-Path entry '" + entry + "' in " + source, error);
            }
        }
        return paths;
    }
}
