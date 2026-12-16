package fixture;

import io.papermc.paper.plugin.bootstrap.BootstrapContext;
import io.papermc.paper.plugin.bootstrap.PluginBootstrap;
import org.bukkit.plugin.java.JavaPlugin;

public final class BridgePaper extends JavaPlugin {
    private static boolean bootstrapped;

    public static final class Bootstrap implements PluginBootstrap {
        @Override public void bootstrap(BootstrapContext context) {
            bootstrapped = true;
        }
    }

    @Override public void onLoad() {
        if (!bootstrapped || !BridgeBase.service().equals("Bukkit dependency")
            || getServer().getPluginManager().getPlugin("BridgeBase") == null) {
            throw new AssertionError("Bukkit dependency unavailable during Paper onLoad");
        }
    }

    @Override public void onEnable() {
        if (!getServer().getPluginManager().isPluginEnabled("BridgeBase")
            || getServer().getPluginManager().getPermission("bridge.paper") == null) {
            throw new AssertionError("Paper dependency or permission unavailable during onEnable");
        }
        getLogger().info("Mixed Paper and Bukkit lifecycle verified");
    }
}
