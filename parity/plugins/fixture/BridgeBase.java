package fixture;

import org.bukkit.plugin.java.JavaPlugin;

public final class BridgeBase extends JavaPlugin {
    public static String service() {
        return "Bukkit dependency";
    }
}
