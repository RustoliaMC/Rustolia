import io.netty.buffer.Unpooled;
import io.netty.handler.codec.DecoderException;
import net.minecraft.core.registries.Registries;
import net.minecraft.network.RegistryFriendlyByteBuf;
import net.minecraft.world.item.ItemStack;
import org.bukkit.Location;
import org.bukkit.Material;
import org.bukkit.block.Block;
import org.bukkit.block.Campfire;
import org.bukkit.craftbukkit.CraftRegistry;
import org.bukkit.craftbukkit.inventory.CraftItemStack;
import org.bukkit.craftbukkit.util.CraftNamespacedKey;
import org.bukkit.event.block.BlockCookEvent;
import org.bukkit.event.block.CampfireStartEvent;
import org.bukkit.inventory.CampfireRecipe;

/** Cooking timers and items in this view are detached from the owner. */
final class CampfireEvents {
    private static final ThreadLocal<Campfire> active = new ThreadLocal<>();

    static boolean matches(Block block) {
        return block.getType() == Material.CAMPFIRE || block.getType() == Material.SOUL_CAMPFIRE;
    }

    static Campfire snapshot(Block block) {
        var state = active.get();
        if (state == null) return InteractEvents.campfire(block);
        return state.getWorld() == block.getWorld() && state.getX() == block.getX()
            && state.getY() == block.getY() && state.getZ() == block.getZ() ? state : null;
    }

    static Campfire read(Block block, RegistryFriendlyByteBuf bytes) {
        int[] progress = new int[4], total = new int[4];
        boolean[] stopped = new boolean[4];
        var slots = new ItemStack[4];
        for (int i = 0; i < 4; i++) {
            progress[i] = bytes.readInt();
            total[i] = bytes.readInt();
            stopped[i] = bytes.readBoolean();
        }
        for (int i = 0; i < 4; i++) slots[i] = ItemStack.OPTIONAL_STREAM_CODEC.decode(bytes);
        return view(block, progress, total, stopped, slots, false);
    }

    static Campfire detached(Block block, Campfire source) {
        var slots = new ItemStack[source.getSize()];
        int[] progress = new int[slots.length], total = new int[slots.length];
        boolean[] stopped = new boolean[slots.length];
        for (int i = 0; i < slots.length; i++) {
            slots[i] = CraftItemStack.asNMSCopy(source.getItem(i));
            progress[i] = source.getCookTime(i);
            total[i] = source.getCookTimeTotal(i);
            stopped[i] = source.isCookingDisabled(i);
        }
        return view(block, progress, total, stopped, slots, true);
    }

    private static Campfire view(Block block, int[] progress, int[] total, boolean[] stopped,
            ItemStack[] slots, boolean detached) {
        return RustWorld.adapter(Campfire.class, (proxy, method, args) -> switch (method.getName()) {
            case "getBlock" -> block;
            case "getType" -> block.getType();
            case "isPlaced" -> true;
            case "getBlockData" -> block.getBlockData();
            case "getWorld" -> block.getWorld();
            case "getChunk" -> block.getChunk();
            case "getX" -> block.getX();
            case "getY" -> block.getY();
            case "getZ" -> block.getZ();
            case "getLocation" -> args == null ? block.getLocation() : block.getLocation((Location) args[0]);
            case "getSize" -> slots.length;
            case "getItem" -> {
                var item = slots[(int) args[0]];
                yield item.isEmpty() ? null : detached ? CraftItemStack.asBukkitCopy(item) : CraftItemStack.asBukkitMirror(item);
            }
            case "setItem" -> {
                slots[(int) args[0]] = CraftItemStack.asNMSCopy((org.bukkit.inventory.ItemStack) args[1]);
                yield null;
            }
            case "getCookTime" -> progress[(int) args[0]];
            case "getCookTimeTotal" -> total[(int) args[0]];
            case "setCookTime" -> { progress[(int) args[0]] = (int) args[1]; yield null; }
            case "setCookTimeTotal" -> { total[(int) args[0]] = (int) args[1]; yield null; }
            case "isCookingDisabled" -> stopped[(int) args[0]];
            case "stopCooking", "startCooking" -> {
                boolean next = method.getName().equals("stopCooking");
                if (args == null) {
                    java.util.Arrays.fill(stopped, next);
                    yield null;
                }
                int index = (int) args[0];
                if (index < 0 || index >= 4) throw new IllegalArgumentException("Invalid slot");
                boolean previous = stopped[index];
                stopped[index] = next;
                yield previous;
            }
            default -> throw new UnsupportedOperationException(method.toString());
        });
    }

    static String dispatch(LiveHost host, byte[] bytes, int length) {
        if (active.get() != null) return "cancel";
        var input = new RegistryFriendlyByteBuf(Unpooled.wrappedBuffer(bytes, 0, length),
            CraftRegistry.getMinecraftRegistry());
        try {
            int x = input.readInt(), y = input.readInt(), z = input.readInt();
            var world = LiveHost.captured(host).world;
            if (!host.owns(world, x >> 4, z >> 4) || y < world.getMinHeight() || y >= world.getMaxHeight())
                return "cancel";
            var block = world.getBlockAt(x, y, z);
            int slot = input.readUnsignedByte();
            boolean start = input.readBoolean();
            int key = input.readInt();
            if (!matches(block) || slot > 3) return "cancel";
            CampfireRecipe recipe = null;
            if (key != -1) {
                var holder = CraftRegistry.getMinecraftRegistry(Registries.RECIPE).get(key).orElse(null);
                if (holder == null || !(holder.value().toBukkitRecipe(CraftNamespacedKey.fromMinecraft(
                        holder.key().identifier())) instanceof CampfireRecipe cooked)) return "cancel";
                recipe = cooked;
            }
            var state = read(block, input);
            var source = CraftItemStack.asBukkitMirror(ItemStack.STREAM_CODEC.decode(input));
            var result = ItemStack.STREAM_CODEC.decode(input);
            if (input.isReadable()) return "cancel";
            active.set(state);
            if (start) {
                if (recipe == null || state.getItem(slot) != null) return "cancel";
                var event = new CampfireStartEvent(block, source, recipe);
                host.manager.callEvent(event);
                return "ticks " + event.getTotalCookTime();
            }
            var event = new BlockCookEvent(block, source, CraftItemStack.asBukkitCopy(result), recipe);
            host.manager.callEvent(event);
            if (event.isCancelled()) return "cancel";
            String changed = ItemChanges.consume(result, event.getResult());
            return changed == null || changed.length() > 8185 ? "cancel" : "result " + changed;
        } catch (IndexOutOfBoundsException | IllegalArgumentException | DecoderException malformed) {
            return "cancel";
        } finally {
            active.remove();
            input.release();
        }
    }
}
