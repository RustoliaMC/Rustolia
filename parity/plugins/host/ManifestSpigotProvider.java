package io.papermc.paper.plugin.provider.type.spigot;

import java.nio.file.Path;
import java.util.List;

/** Supply paths after factory validation when no paper-plugin-loader supplied a list. */
public final class ManifestSpigotProvider {
    private ManifestSpigotProvider() {}

    public static SpigotPluginProvider withLibraries(SpigotPluginProvider provider, List<Path> paths) {
        return new SpigotPluginProvider(provider.getSource(), provider.file(), provider.getMeta(), paths);
    }
}
