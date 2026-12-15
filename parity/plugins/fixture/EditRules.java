package fixture;

import java.util.List;
import org.bukkit.Bukkit;
import org.bukkit.Material;
import org.bukkit.event.EventHandler;
import org.bukkit.event.EventPriority;
import org.bukkit.event.Listener;
import org.bukkit.event.block.BlockBreakEvent;
import org.bukkit.event.block.BlockPlaceEvent;

/** Permissions and decisions live in the child-loaded plugin on both paths. */
public final class EditRules implements Listener {
    private final List<String> events;

    EditRules(List<String> events) {
        this.events = events;
    }

    @EventHandler(priority = EventPriority.LOWEST)
    public void checkPlace(BlockPlaceEvent event) {
        var block = event.getBlockPlaced();
        boolean granted = event.getPlayer().hasPermission("fixture.place");
        events.add("place low " + event.getBlockReplacedState().getType() + " "
            + event.getBlockAgainst().getType() + " " + block.getType() + " "
            + event.getItemInHand().getType() + " " + event.getHand() + " " + granted);
        if (!granted) event.setCancelled(true);
    }

    @EventHandler(priority = EventPriority.HIGH, ignoreCancelled = true)
    public void restrictMaterials(BlockPlaceEvent event) {
        var block = event.getBlockPlaced();
        var world = block.getWorld();
        var proposed = world.getBlockAt(block.getX(), block.getY(), block.getZ()).getType();
        events.add("place high " + proposed + " "
            + Bukkit.isOwnedByCurrentRegion(world, block.getX() >> 4, block.getZ() >> 4));
        if (proposed == Material.DIRT) event.setBuild(false);
    }

    @EventHandler(priority = EventPriority.MONITOR)
    public void observePlace(BlockPlaceEvent event) {
        events.add("place monitor " + event.isCancelled() + " " + event.canBuild());
    }

    @EventHandler(priority = EventPriority.LOWEST)
    public void checkBreak(BlockBreakEvent event) {
        boolean granted = event.getPlayer().hasPermission("fixture.break");
        events.add("break low " + event.getBlock().getType() + " " + granted);
        if (!granted) event.setCancelled(true);
    }

    @EventHandler(priority = EventPriority.HIGH, ignoreCancelled = true)
    public void changeDrops(BlockBreakEvent event) {
        events.add("break high");
        event.setDropItems(false);
        event.setExpToDrop(3);
    }

    @EventHandler(priority = EventPriority.MONITOR)
    public void observeBreak(BlockBreakEvent event) {
        events.add("break monitor " + event.isCancelled() + " " + event.isDropItems()
            + " " + event.getExpToDrop());
    }
}
