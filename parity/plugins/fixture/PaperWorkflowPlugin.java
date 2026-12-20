package fixture;

import io.papermc.paper.threadedregions.scheduler.ScheduledTask;
import java.util.ArrayList;
import java.util.List;
import org.bukkit.Bukkit;
import org.bukkit.Difficulty;
import org.bukkit.GameMode;
import org.bukkit.Material;
import org.bukkit.block.Block;
import org.bukkit.command.Command;
import org.bukkit.command.CommandSender;
import org.bukkit.command.PluginIdentifiableCommand;
import org.bukkit.entity.EntityType;
import org.bukkit.entity.Player;
import org.bukkit.event.EventHandler;
import org.bukkit.event.Listener;
import org.bukkit.event.player.PlayerJoinEvent;
import org.bukkit.inventory.ItemStack;
import org.bukkit.plugin.Plugin;
import org.bukkit.plugin.java.JavaPlugin;

public final class PaperWorkflowPlugin extends JavaPlugin implements Listener {
    private final Command command = new WorkflowCommand();
    private ScheduledTask shutdownTask;

    @Override public void onEnable() {
        Bukkit.getPluginManager().registerEvents(this, this);
        Bukkit.getCommandMap().register("paperworkflow", command);
        shutdownTask = Bukkit.getGlobalRegionScheduler().runDelayed(this, task -> {
            throw new AssertionError("Workflow shutdown task ran");
        }, 12_000);
    }

    @EventHandler public void onJoin(PlayerJoinEvent event) {
        var player = event.getPlayer();
        check(Bukkit.isOwnedByCurrentRegion(player.getLocation()), "Join region");
        var inventory = player.getInventory();
        int limit = inventory.getMaxStackSize();
        try {
            inventory.setMaxStackSize(-1);
            throw new AssertionError("Accepted negative player inventory stack limit");
        } catch (IllegalArgumentException expected) {
            check(inventory.getMaxStackSize() == limit, "Rejected stack limit changed the inventory");
        } finally {
            if (inventory.getMaxStackSize() != limit) inventory.setMaxStackSize(limit);
        }
        player.sendMessage("Workflow joined");
    }

    private final class WorkflowCommand extends Command implements PluginIdentifiableCommand {
        WorkflowCommand() {
            super("workflow");
            setPermission("workflow.run");
        }

        @Override public Plugin getPlugin() {
            return PaperWorkflowPlugin.this;
        }

        @Override public boolean execute(CommandSender sender, String label, String[] args) {
            if (!(sender instanceof Player player) || !testPermission(sender)) return false;
            if (args.length == 1 && args[0].equals("kit")) {
                check(Bukkit.isOwnedByCurrentRegion(player), "Kit player region");
                var inventory = player.getInventory();
                var kit = inventory.getContents();
                for (var item : kit) {
                    if (item != null) {
                        player.sendMessage("Kit test requires an empty inventory");
                        return true;
                    }
                }
                kit[0] = ItemStack.of(Material.STICK, 1);
                try {
                    inventory.setContents(kit);
                    var first = inventory.getItem(0);
                    check(first != null && first.getType() == Material.STICK && first.getAmount() == 1,
                        "Kit first slot");
                } finally {
                    inventory.setItem(0, null);
                }
                player.sendMessage("Workflow kit verified");
                return true;
            }
            runWorkflow(player);
            return true;
        }
    }

    private static void checkBlockWrites(Block target) {
        var rejected = new ArrayList<String>();
        for (var material : List.of(Material.STONE, Material.ENDER_CHEST)) {
            checkWrite(target, material, "false", () -> target.setType(material, false), rejected);
            checkWrite(target, material, "default", () -> target.setType(material), rejected);
            checkWrite(target, material, "true", () -> target.setType(material, true), rejected);
        }
        check(rejected.isEmpty(), "Unsupported Block.setType calls " + rejected);
    }

    private static void checkWrite(Block target, Material material, String physics, Runnable write,
                                   List<String> rejected) {
        check(target.getType() == Material.AIR, "Expected air above the workflow surface");
        try {
            write.run();
        } catch (UnsupportedOperationException failure) {
            rejected.add(material + " (" + physics + ")");
            return;
        }
        check(target.getType() == material, "Wrong type after setting " + material + " (" + physics + ")");
        target.setType(Material.AIR, false);
        check(target.getType() == Material.AIR, "Could not clear " + material);
    }

    private void runWorkflow(Player player) {
        var inventory = player.getInventory();
        check(inventory.getItem(0) == null, "Workflow empty first slot");
        var leftovers = inventory.addItem(ItemStack.of(Material.STICK));
        var inserted = inventory.getItem(0);
        check(leftovers.isEmpty() && inserted != null && inserted.getType() == Material.STICK
            && inserted.getAmount() == 1, "Workflow player inventory insertion");
        inventory.setItem(0, null);

        var world = player.getWorld();
        var location = player.getLocation();
        int x = location.getBlockX() + 2;
        int z = location.getBlockZ();
        int y = world.getHighestBlockYAt(x, z);
        var edit = world.getBlockAt(x, y, z);
        check(Bukkit.isOwnedByCurrentRegion(edit.getLocation()) && edit.getType() == Material.GRASS_BLOCK,
            "Workflow surface");
        checkBlockWrites(edit.getRelative(0, 1, 0));
        edit.setType(Material.OAK_LOG, false);
        check(edit.getType() == Material.OAK_LOG, "Workflow setType");
        var birch = Material.BIRCH_LOG.createBlockData("[axis=x]");
        world.getBlockAt(edit.getLocation()).setBlockData(birch, false);
        check(edit.getBlockData().equals(birch), "Workflow setBlockData");

        var spawn = edit.getLocation().add(0.5, 1, 0.5);
        var sheep = world.spawnEntity(spawn, EntityType.SHEEP);
        check(world.getNearbyPlayers(spawn, 8, 8, 8).contains(player), "Workflow nearby player");
        var dropped = world.dropItem(spawn, new ItemStack(Material.EMERALD, 2));
        var stack = dropped.getItemStack();
        check(sheep.getEntityId() > 0 && dropped.getEntityId() > 0
            && sheep.getLocation().equals(spawn) && dropped.getLocation().equals(spawn)
            && stack.getType() == Material.EMERALD && stack.getAmount() == 2, "Workflow spawned entities");

        check(player.hasPermission("workflow.run") && !player.hasPermission("workflow.denied"),
            "Workflow permissions");
        player.sendMessage("Workflow spawned " + sheep.getEntityId() + " " + dropped.getEntityId());
        player.setGameMode(GameMode.ADVENTURE);
        check(player.getGameMode() == GameMode.ADVENTURE, "Workflow game mode immediately after setGameMode");
        player.getInventory().setItemInOffHand(new ItemStack(Material.DIAMOND, 3));
        player.setHealth(14.0);
        player.setFoodLevel(12);
        player.setSaturation(3.5f);

        var difficulty = Bukkit.getGlobalRegionScheduler().run(this, task -> {
            check(Bukkit.isGlobalTickThread() && !Bukkit.isOwnedByCurrentRegion(location), "Workflow global owner");
            world.setDifficulty(Difficulty.HARD);
            check(world.getDifficulty() == Difficulty.HARD, "Workflow difficulty");
        });
        check(player.getScheduler().runDelayed(this, task -> {
            check(Bukkit.isOwnedByCurrentRegion(location), "Workflow delayed owner");
            var offhand = player.getInventory().getItemInOffHand();
            check(player.getGameMode() == GameMode.ADVENTURE && offhand.getType() == Material.DIAMOND
                && offhand.getAmount() == 3 && player.getHealth() == 14.0 && player.getFoodLevel() == 12
                && player.getSaturation() == 3.5f, "Workflow player state");
            sheep.remove();
            check(sheep.isDead() && !sheep.isValid(), "Workflow removed sheep");
            player.sendMessage("Workflow removed " + sheep.getEntityId());
        }, null, 20) != null, "Workflow entity scheduling");
        check(difficulty.getOwningPlugin() == this, "Workflow global scheduling");
    }

    @Override public void onDisable() {
        var map = Bukkit.getCommandMap();
        map.getKnownCommands().values().removeIf(registered -> registered == command);
        command.unregister(map);
        shutdownTask.cancel();
        check(shutdownTask.isCancelled(), "Workflow shutdown cancellation");
        getLogger().info("Workflow disabled with shutdown task cancelled");
    }

    private static void check(boolean condition, String message) {
        if (!condition) throw new AssertionError(message);
    }
}
