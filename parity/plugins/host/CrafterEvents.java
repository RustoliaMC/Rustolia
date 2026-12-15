import io.netty.buffer.Unpooled;
import io.netty.handler.codec.DecoderException;
import net.minecraft.core.registries.Registries;
import net.minecraft.network.RegistryFriendlyByteBuf;
import net.minecraft.world.item.ItemStack;
import org.bukkit.Material;
import org.bukkit.block.Block;
import org.bukkit.block.Crafter;
import org.bukkit.craftbukkit.CraftRegistry;
import org.bukkit.craftbukkit.inventory.CraftItemStack;
import org.bukkit.craftbukkit.util.CraftNamespacedKey;
import org.bukkit.event.block.CrafterCraftEvent;
import org.bukkit.inventory.CraftingRecipe;

/** The grid belongs to this recipe evaluation, before any ingredient shrinks. */
final class CrafterEvents {
    private static final ThreadLocal<Crafter> active = new ThreadLocal<>();

    static Crafter snapshot(Block block) {
        var state = active.get();
        if (state == null) return InteractEvents.crafter(block);
        var at = state.getBlock();
        return at.getWorld() == block.getWorld() && at.getX() == block.getX()
            && at.getY() == block.getY() && at.getZ() == block.getZ() ? state : null;
    }

    static String dispatch(LiveHost host, byte[] data, int length) {
        if (active.get() != null) return "cancel";
        var input = new RegistryFriendlyByteBuf(Unpooled.wrappedBuffer(data, 0, length),
            CraftRegistry.getMinecraftRegistry());
        try {
            int x = input.readInt(), y = input.readInt(), z = input.readInt();
            var world = LiveHost.captured(host).world;
            if (y < world.getMinHeight() || y >= world.getMaxHeight()
                || !host.owns(world, x >> 4, z >> 4)) return "cancel";
            var block = world.getBlockAt(x, y, z);
            if (block.getType() != Material.CRAFTER) return "cancel";
            var registry = CraftRegistry.getMinecraftRegistry(Registries.RECIPE);
            var holder = registry.get(input.readInt()).orElse(null);
            if (holder == null) return "cancel";
            var key = CraftNamespacedKey.fromMinecraft(holder.key().identifier());
            if (!(holder.value().toBukkitRecipe(key) instanceof CraftingRecipe recipe)) return "cancel";
            var grid = HopperEvents.crafter(block, input);
            if (grid == null) return "cancel";
            var result = ItemStack.STREAM_CODEC.decode(input);
            if (input.isReadable()) return "cancel";
            active.set(grid);
            var event = new CrafterCraftEvent(block, recipe, CraftItemStack.asBukkitCopy(result));
            host.manager.callEvent(event);
            return event.isCancelled() ? "cancel" : "result " + ItemChanges.encode(result, event.getResult());
        } catch (IndexOutOfBoundsException | IllegalArgumentException | DecoderException malformed) {
            return "cancel";
        } finally {
            active.remove();
            input.release();
        }
    }
}
