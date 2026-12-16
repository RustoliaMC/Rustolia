package fixture;

import io.papermc.paper.plugin.bootstrap.BootstrapContext;
import io.papermc.paper.plugin.bootstrap.PluginBootstrap;
import io.papermc.paper.plugin.bootstrap.PluginProviderContext;
import org.bukkit.plugin.java.JavaPlugin;

public final class WorkflowBootstrap implements PluginBootstrap {
    private boolean bootstrapped;

    @Override
    public void bootstrap(BootstrapContext context) {
        if (Runtime.version().feature() != 25) {
            throw new AssertionError("Expected Java 25");
        }
        bootstrapped = true;
        context.getLogger().info("Workflow bootstrapped on Java 25");
    }

    @Override
    public JavaPlugin createPlugin(PluginProviderContext context) {
        if (!bootstrapped) throw new AssertionError("Paper bootstrap was skipped");
        return PluginBootstrap.super.createPlugin(context);
    }
}
