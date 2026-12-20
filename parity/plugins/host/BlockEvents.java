import io.papermc.paper.plugin.manager.PaperPluginManagerImpl;
import java.util.ArrayList;
import java.util.List;
import java.util.concurrent.CompletableFuture;
import net.minecraft.core.BlockPos;
import net.minecraft.world.item.ItemStack;
import net.minecraft.world.level.block.Block;
import net.minecraft.world.level.block.state.BlockState;
import org.bukkit.Bukkit;
import org.bukkit.Material;
import org.bukkit.World;
import org.bukkit.craftbukkit.block.CraftBlock;
import org.bukkit.craftbukkit.block.CraftBlockState;
import org.bukkit.craftbukkit.inventory.CraftItemStack;
import org.bukkit.craftbukkit.util.CraftMagicNumbers;
import org.bukkit.entity.Player;
import org.bukkit.event.EventPriority;
import org.bukkit.event.HandlerList;
import org.bukkit.event.Listener;
import org.bukkit.event.block.BlockBreakEvent;
import org.bukkit.event.block.BlockPlaceEvent;
import org.bukkit.inventory.EquipmentSlot;
import org.bukkit.permissions.PermissibleBase;
import org.bukkit.plugin.Plugin;

import static org.mockito.Mockito.*;

/**
 * The host initiates player actions on the western owner. The actual plugin
 * registers its listeners and makes the decisions. We construct the events
 * directly without a live ServerPlayer, inventory, drops or a physics tick.
 */
final class BlockEvents implements AutoCloseable {
    private static final BlockPos TARGET = new BlockPos(4, 65, 5);
    private static final int ALLOW = 0, CANCELLED = 1, NO_BUILD = 2;
    private static final ThreadLocal<BlockState> PREVIEW = new ThreadLocal<>();

    private final PaperPluginManagerImpl manager;
    private final Plugin plugin, observer;
    private final World world;
    private final RustWorld rust;
    private final Player player = mock(Player.class, EntityAdapterDefaults::mockDefault);
    private final PermissibleBase permissions;
    private final List<String> observed = new ArrayList<>();

    BlockEvents(PaperPluginManagerImpl manager, Plugin plugin, Plugin observer, World world, RustWorld rust) {
        this.manager = manager;
        this.plugin = plugin;
        this.observer = observer;
        this.world = world;
        this.rust = rust;
        // CraftServer normally loads plugin.yml permissions before enable.
        manager.addPermissions(plugin.getPluginMeta().getPermissions());
        permissions = new PermissibleBase(null);
        doAnswer(call ->
            permissions.hasPermission((String) call.getArgument(0))).when(player).hasPermission(anyString());
        doReturn(world).when(player).getWorld();
        var listener = new Listener() {};
        manager.registerEvent(BlockPlaceEvent.class, listener, EventPriority.NORMAL, (ignored, event) -> {
            var place = (BlockPlaceEvent) event;
            observed.add("place " + place.isCancelled() + " " + place.canBuild());
        }, observer);
        manager.registerEvent(BlockBreakEvent.class, listener, EventPriority.NORMAL, (ignored, event) -> {
            var destroy = (BlockBreakEvent) event;
            observed.add("break " + destroy.isCancelled() + " " + destroy.isDropItems());
        }, observer);
    }

    static BlockState canvasPreview(BlockPos pos) {
        return pos.equals(TARGET) ? PREVIEW.get() : null;
    }

    void whileEnabled() {
        checkListeners(6);
        // No player event may reach a listener from a non-owning thread.
        boolean denied = CompletableFuture.supplyAsync(() -> {
            try {
                apply(Material.GLASS);
                return false;
            } catch (IllegalStateException expected) {
                return true;
            }
        }).join();
        if (!denied || !observed.isEmpty()) throw new AssertionError("Off-owner event dispatch");
        if (rust != null) checkAbortedUpcall();
        check(Material.GLASS, CANCELLED, Material.AIR);
        var grant = permissions.addAttachment(plugin, "fixture.edit", true);
        check(Material.DIRT, NO_BUILD, Material.AIR);
        check(Material.OAK_PLANKS, ALLOW, Material.OAK_PLANKS);
        var veto = permissions.addAttachment(plugin, "fixture.break", false);
        check(Material.AIR, CANCELLED, Material.OAK_PLANKS);
        permissions.removeAttachment(veto);
        check(Material.AIR, ALLOW, Material.AIR);
        permissions.removeAttachment(grant);
        if (permissions.hasPermission("fixture.place") || permissions.hasPermission("fixture.break")) {
            throw new AssertionError("Parent permission still active");
        }
    }

    private void checkAbortedUpcall() {
        int x = TARGET.getX(), y = TARGET.getY(), z = TARGET.getZ();
        int id = Block.getId(CraftMagicNumbers.getBlock(Material.GLASS).defaultBlockState());
        var failure = new IllegalArgumentException("Injected dispatch failure");
        try {
            rust.edit(x, y, z, id, old -> {
                if (!Block.stateById(old).isAir() || world.getBlockAt(x, y, z).getType() != Material.GLASS) {
                    throw new AssertionError("Missing tentative placement");
                }
                throw failure;
            });
            throw new AssertionError("Swallowed dispatch exception");
        } catch (AssertionError ex) {
            if (ex.getCause() != failure) throw ex;
        }
        if (world.getBlockAt(x, y, z).getType() != Material.AIR) {
            throw new AssertionError("Aborted edit left a placement");
        }
    }

    void afterDisable() {
        checkListeners(0);
        // The disabled plugin's LOWEST listener would deny these. The
        // independent NORMAL listener must remain registered and active.
        check(Material.GLASS, ALLOW, Material.GLASS);
        check(Material.AIR, ALLOW, Material.AIR);
        var expected = List.of("place true true", "place false true", "place false true",
            "break true true", "break false true", "place false true", "break false true");
        if (!observed.equals(expected)) throw new AssertionError("NORMAL observer " + observed);
    }

    private void checkListeners(int active) {
        if (HandlerList.getRegisteredListeners(plugin).size() != active
            || HandlerList.getRegisteredListeners(observer).size() != 2) {
            throw new AssertionError("Unexpected plugin listener registrations");
        }
    }

    private void check(Material proposed, int decision, Material after) {
        int actual = apply(proposed);
        var state = world.getBlockAt(TARGET.getX(), TARGET.getY(), TARGET.getZ()).getType();
        if (actual != decision || state != after) {
            throw new AssertionError(proposed + " returned " + actual + ", stored " + state);
        }
    }

    private int apply(Material material) {
        var next = CraftMagicNumbers.getBlock(material).defaultBlockState();
        int x = TARGET.getX(), y = TARGET.getY(), z = TARGET.getZ();
        if (rust != null) {
            int id = material == Material.AIR ? -1 : Block.getId(next);
            return rust.edit(x, y, z, id, old -> dispatch(Block.stateById(old), next));
        }
        if (!Bukkit.isOwnedByCurrentRegion(world, x >> 4, z >> 4)) {
            throw new IllegalStateException("Wrong action owner");
        }
        var target = (CraftBlock) world.getBlockAt(x, y, z);
        var old = target.getBlockState();
        int result;
        if (material != Material.AIR) PREVIEW.set(next);
        try {
            result = dispatch(old, next);
        } finally {
            PREVIEW.remove();
        }
        if (result == ALLOW) target.setBlockData(next.asBlockData(), false);
        return result;
    }

    private int dispatch(BlockState old, BlockState next) {
        var held = next.isAir() ? null : new ItemStack(next.getBlock().asItem());
        return dispatch(manager, world, player, TARGET, old, TARGET.below(), held, EquipmentSlot.HAND);
    }

    static int dispatch(PaperPluginManagerImpl manager, World world, Player player, BlockPos pos,
                        BlockState old, BlockPos against, ItemStack held, EquipmentSlot hand) {
        var target = world.getBlockAt(pos.getX(), pos.getY(), pos.getZ());
        if (held == null) {
            var event = new BlockBreakEvent(target, player);
            manager.callEvent(event);
            return event.isCancelled() ? CANCELLED : ALLOW;
        }
        // The fixture only reads the type of this detached previous state.
        var previous = new CraftBlockState(null, pos, old) {};
        var support = world.getBlockAt(against.getX(), against.getY(), against.getZ());
        var event = new BlockPlaceEvent(target, previous, support,
            CraftItemStack.asBukkitMirror(held), player, true, hand);
        manager.callEvent(event);
        return (event.isCancelled() ? CANCELLED : ALLOW) | (event.canBuild() ? ALLOW : NO_BUILD);
    }

    @Override public void close() {
        HandlerList.unregisterAll(observer);
        permissions.clearPermissions();
    }
}
