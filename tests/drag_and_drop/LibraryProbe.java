package fixture;

import io.papermc.paper.plugin.loader.PluginClasspathBuilder;
import io.papermc.paper.plugin.loader.PluginLoader;
import io.papermc.paper.plugin.loader.library.impl.JarLibrary;
import org.bukkit.plugin.java.JavaPlugin;

public final class LibraryProbe extends JavaPlugin {
    public static final class Loader implements PluginLoader {
        @Override public void classloader(PluginClasspathBuilder builder) {
            var folder = builder.getContext().getDataDirectory().getParent();
            builder.addLibrary(new JarLibrary(folder.resolve("libs/local.jar")));
        }
    }

    public static final class Local {
        public static String value() { return "local"; }
    }

    public static final class Manifest {
        public static String value() { return "manifest"; }
    }

    public static final class Combined {
        public static String value() { return "combined"; }
    }

    public static final class Cached {
        public static String value() { return "cached"; }
    }

    @Override public void onEnable() {
        String result = switch (getName()) {
            case "PaperLibraries" -> Local.value();
            case "ManifestLibraries" -> Manifest.value();
            case "SpigotLibraries" -> Local.value() + " " + Cached.value() + " " + Combined.value();
            default -> throw new AssertionError(getName());
        };
        getLogger().info(getName() + " enabled with " + result);
    }
}
