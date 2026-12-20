import io.papermc.paper.configuration.GlobalConfiguration;
import java.nio.file.Path;
import net.minecraft.SharedConstants;
import net.minecraft.server.Bootstrap;
import org.bukkit.command.SimpleCommandMap;
import org.bukkit.configuration.file.YamlConfiguration;
import org.bukkit.craftbukkit.CraftServer;
import org.bukkit.craftbukkit.command.CraftCommandMap;
import org.bukkit.craftbukkit.entity.CraftHumanEntity;
import org.bukkit.craftbukkit.entity.CraftPlayer;
import org.bukkit.craftbukkit.help.SimpleHelpMap;
import org.bukkit.event.server.ServerLoadEvent;
import org.bukkit.event.world.WorldInitEvent;
import org.bukkit.event.world.WorldLoadEvent;
import org.bukkit.permissions.PermissibleBase;
import org.bukkit.plugin.PluginLoadOrder;
import static org.mockito.Mockito.*;

/** A fresh JVM runs the assembled CraftServer enable passes and the actual
 * CraftHumanEntity permission methods. Supply a single world in the order
 * used by DedicatedServer and MinecraftServer, without booting a listener. */
public final class PermissionReference {
    private static CraftPlayer player() throws Exception {
        var player = mock(CraftPlayer.class, withSettings().stubOnly().defaultAnswer(call ->
            switch (call.getMethod().getName()) {
                case "addAttachment", "removeAttachment", "recalculatePermissions", "getEffectivePermissions",
                     "hasPermission", "isPermissionSet" -> call.callRealMethod();
                default -> EntityAdapterDefaults.mockDefault(call);
            }));
        var perm = CraftHumanEntity.class.getDeclaredField("perm");
        perm.setAccessible(true);
        perm.set(player, new PermissibleBase(player));
        doAnswer(call -> {
            Bootstrap.realStdoutPrintln("PERMISSION " + (String) call.getArgument(0));
            return null;
        }).when(player).sendMessage(anyString());
        return player;
    }

    static void run(CraftServer server, SimpleCommandMap map, Runnable publish) throws Exception {
        var config = new YamlConfiguration();
        config.set("settings.permissions-file", "permissions.yml");
        PluginProbe.field(server, "configuration", config);
        PluginProbe.field(server, "helpMap", mock(SimpleHelpMap.class));
        PluginProbe.field(server, "commandMap", mock(CraftCommandMap.class));
        doCallRealMethod().when(server).enablePlugins(any(PluginLoadOrder.class));
        var global = new GlobalConfiguration();
        global.misc = global.new Misc();
        try (var configuration = mockStatic(GlobalConfiguration.class)) {
            configuration.when(GlobalConfiguration::get).thenReturn(global);
            server.enablePlugins(PluginLoadOrder.STARTUP);
            publish.run();
            var world = server.getWorld("fixture");
            server.getPluginManager().callEvent(new WorldInitEvent(world));
            new WorldLoadEvent(world).callEvent();
            server.enablePlugins(PluginLoadOrder.POSTWORLD);
            server.getPluginManager().callEvent(new ServerLoadEvent(ServerLoadEvent.LoadType.STARTUP));
        }
        if (!map.dispatch(player(), "grants")) throw new AssertionError("Missing grants command");
    }

    public static void main(String[] args) throws Exception {
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        PluginProbe.permissionReference(Path.of(args[0]), Path.of(args[1]));
    }
}
