package fixture;

import java.util.List;
import java.util.Locale;
import org.bukkit.Bukkit;
import org.bukkit.World;
import org.bukkit.command.Command;
import org.bukkit.command.CommandSender;
import org.bukkit.entity.Player;
import org.bukkit.event.EventHandler;
import org.bukkit.event.Listener;
import org.bukkit.event.server.PluginEnableEvent;
import org.bukkit.event.server.ServerLoadEvent;
import org.bukkit.event.world.WorldInitEvent;
import org.bukkit.event.world.WorldLoadEvent;
import org.bukkit.permissions.PermissionAttachment;
import org.bukkit.plugin.java.JavaPlugin;

/** Deliberately has no Rustolia dependency or special entry points. */
public final class Foundation extends JavaPlugin implements Listener {
    private volatile boolean started;

    private void phase(String event) {
        var manager = getServer().getPluginManager();
        getLogger().info("Startup trace " + event + " " + Bukkit.isPrimaryThread() + " " + Bukkit.getWorlds().size()
            + " " + (Bukkit.getWorld("fixture") != null)
            + " " + (manager.getPermission("foundation.shared") != null)
            + " " + (manager.getPermission("garden.view") != null)
            + " " + (manager.getPermission("minecraft.command.me") != null));
    }

    @Override public void onLoad() {
        getLogger().info("Foundation loaded");
        phase("load");
    }

    @Override public void onEnable() {
        getServer().getPluginManager().registerEvents(this, this);
        getLogger().info("Foundation enabled");
        phase("enable");
        Bukkit.getGlobalRegionScheduler().execute(this, () -> {
            if (!started || Bukkit.getWorld("fixture") == null) throw new AssertionError("Task before server load");
            getLogger().info("Foundation first tick " + Bukkit.isGlobalTickThread());
        });
    }

    @EventHandler public void enabled(PluginEnableEvent event) {
        phase(event.getPlugin().getName());
    }

    @EventHandler public void init(WorldInitEvent event) {
        if (!Bukkit.getWorlds().contains(event.getWorld())) throw new AssertionError("Unknown initializing world");
        phase("init");
    }

    @EventHandler public void loaded(WorldLoadEvent event) {
        var world = event.getWorld();
        var levels = Bukkit.getWorlds();
        if (!levels.contains(world)) throw new AssertionError("Unknown loaded world");
        phase("world");
        if (levels.size() == 1) return;
        if (Bukkit.getWorld(world.getName()) != world || Bukkit.getWorld(world.getKey()) != world)
            throw new AssertionError("Inconsistent world identity");
        var scheduler = Bukkit.getRegionScheduler();
        scheduler.execute(this, world, 2, 2, () -> checkOwner(world, levels, "execute"));
        scheduler.runDelayed(this, world, 2, 2, task -> checkOwner(world, levels, "delay"), 2);
        scheduler.runAtFixedRate(this, world, 2, 2, task -> {
            if (task.cancel() != io.papermc.paper.threadedregions.scheduler.ScheduledTask.CancelledState.NEXT_RUNS_CANCELLED)
                throw new AssertionError("World repeater cancellation");
            checkOwner(world, levels, "cancel");
        }, 1, 1);
    }

    private void checkOwner(World world, List<World> levels, String phase) {
        if (!started || !Bukkit.isPrimaryThread() || Bukkit.isGlobalTickThread())
            throw new AssertionError("Invalid region callback context");
        for (var other : levels) {
            if (Bukkit.isOwnedByCurrentRegion(other, 2, 2) != (other == world))
                throw new AssertionError("Wrong owner for " + world.getName() + " at 2,2");
        }
        getLogger().info("Foundation region " + world.getName() + " " + phase);
    }

    @EventHandler public void started(ServerLoadEvent event) {
        phase(event.getType().name());
        started = true;
    }

    private void inspect(Player player, String stage, PermissionAttachment expected) {
        var manager = getServer().getPluginManager();
        var effective = player.getEffectivePermissions();
        if (!manager.getDefaultPermSubscriptions(false).contains(player)
            || effective.stream().anyMatch(info -> info.getPermissible() != player)) {
            throw new AssertionError("Permissions must belong to the player");
        }
        var report = new StringBuilder(stage);
        for (String key : List.of("minecraft.command.me", "minecraft.command.give", "minecraft.command.stopwatch", "minecraft.command.difficulty",
                "bukkit.broadcast.user", "bukkit.command.plugins", "foundation.shared", "garden.view", "foundation.hidden")) {
            var permission = manager.getPermission(key);
            boolean allowed = player.hasPermission(key.toUpperCase(Locale.ROOT));
            boolean set = player.isPermissionSet(key);
            var info = effective.stream().filter(p -> p.getPermission().equals(key)).findFirst().orElse(null);
            boolean child = key.equals("garden.view") || key.equals("foundation.hidden");
            if (permission == null || player.hasPermission(permission) != allowed
                || player.isPermissionSet(permission) != set || set != (info != null)
                || manager.getPermissionSubscriptions(key).contains(player) != set
                || (set && (info.getValue() != allowed || info.getAttachment() != (child ? expected : null)))) {
                throw new AssertionError("Inconsistent permissions for " + key);
            }
            if ((key.equals("minecraft.command.stopwatch") || key.equals("minecraft.command.difficulty"))
                && (permission.getDefault() != org.bukkit.permissions.PermissionDefault.OP || allowed)) {
                throw new AssertionError("Unexpected non-operator permission for " + key);
            }
            report.append(" ").append(key).append("=").append(allowed).append("/").append(set);
        }
        player.sendMessage(report.toString());
    }

    @Override public boolean onCommand(CommandSender sender, Command command, String label, String[] args) {
        if (!(sender instanceof Player player)) return false;
        inspect(player, "default", null);
        var removed = new java.util.ArrayList<PermissionAttachment>();
        var attachment = player.addAttachment(this, "foundation.group", true);
        attachment.setRemovalCallback(removed::add);
        try {
            if (attachment.getPermissible() != player) throw new AssertionError("Wrong attachment owner");
            inspect(player, "grant", attachment);
            attachment.setPermission("foundation.group", false);
            inspect(player, "invert", attachment);
        } finally {
            if (!attachment.remove() || attachment.remove() || !removed.equals(List.of(attachment))) {
                throw new AssertionError("Attachment removal");
            }
        }
        inspect(player, "removed", null);
        return true;
    }

    @Override public void onDisable() {
        getLogger().info("Foundation disabled");
    }
}
