import io.netty.buffer.Unpooled;
import java.lang.foreign.Arena;
import java.lang.foreign.FunctionDescriptor;
import java.lang.foreign.Linker;
import java.lang.foreign.MemorySegment;
import java.lang.foreign.SymbolLookup;
import java.lang.invoke.MethodHandle;
import java.lang.invoke.MethodHandles;
import java.lang.reflect.InvocationTargetException;
import java.lang.reflect.Proxy;
import java.nio.ByteBuffer;
import java.util.List;
import java.util.concurrent.atomic.AtomicInteger;
import net.minecraft.network.RegistryFriendlyByteBuf;
import net.minecraft.world.Container;
import net.minecraft.world.SimpleContainer;
import net.minecraft.world.item.ItemStack;
import org.bukkit.Location;
import org.bukkit.craftbukkit.CraftRegistry;
import org.bukkit.craftbukkit.inventory.CraftInventory;
import org.bukkit.entity.Player;
import org.bukkit.event.inventory.InventoryType;
import org.bukkit.inventory.Inventory;
import static java.lang.foreign.ValueLayout.*;

/** Each call uses a visible snapshot of this login's ender inventory.
 * A mutator runs CraftInventory against a private SimpleContainer. The
 * owner accepts all changed slots together or rejects the stale edit. */
final class EnderInventory {
    private final MethodHandle get, read, word, edit;
    private final MemorySegment callback;
    private final ThreadLocal<long[]> changes = new ThreadLocal<>();

    EnderInventory(SymbolLookup symbols, Arena arena) throws ReflectiveOperationException {
        var linker = Linker.nativeLinker();
        get = linker.downcallHandle(symbols.findOrThrow("rustolia_live_ender_get"),
            FunctionDescriptor.of(JAVA_INT, JAVA_INT));
        read = linker.downcallHandle(symbols.find("rustolia_live_ender_read")
            .orElseGet(() -> symbols.findOrThrow("rustolia_live_ender_get")),
            FunctionDescriptor.of(JAVA_INT, JAVA_INT));
        word = linker.downcallHandle(symbols.findOrThrow("rustolia_live_inventory_word"),
            FunctionDescriptor.of(JAVA_LONG, JAVA_INT));
        edit = linker.downcallHandle(symbols.findOrThrow("rustolia_live_ender_edit"),
            FunctionDescriptor.of(JAVA_INT, JAVA_INT, JAVA_LONG, JAVA_INT, ADDRESS));
        var signature = FunctionDescriptor.of(JAVA_LONG, JAVA_INT);
        var method = MethodHandles.lookup().findVirtual(EnderInventory.class, "change", signature.toMethodType());
        callback = linker.upcallStub(method.bindTo(this), signature, arena);
    }

    private long change(int index) {
        try {
            return changes.get()[index];
        } catch (Throwable error) {
            return -1;
        }
    }

    private record View(long revision, Location location, ItemStack[] original, CraftInventory items) {}

    private View fetch(int id, Player player, boolean mutate) throws Throwable {
        var lookup = mutate ? get : read;
        int length = (int) lookup.invokeExact(id);
        if (length < 19 || length > 256 * 1024) {
            throw new IllegalStateException(mutate ? "Ender Chest requires the player owner" : "Ender Chest is unavailable");
        }
        var bytes = ByteBuffer.allocate((length + 7) & ~7);
        for (int i = 0; i < length; i += 8) bytes.putLong((long) word.invokeExact(i));
        var buffer = new RegistryFriendlyByteBuf(Unpooled.wrappedBuffer(bytes.array(), 0, length),
            CraftRegistry.getMinecraftRegistry());
        try {
            long revision = buffer.readLong();
            int size = buffer.readUnsignedByte();
            if (size < 9 || size > 54 || size % 9 != 0) throw new IllegalStateException("Invalid row count");
            var position = buffer.readBoolean()
                ? new Location(player.getWorld(), buffer.readInt(), buffer.readInt(), buffer.readInt()) : null;
            var original = new ItemStack[size];
            var items = new SimpleContainer(size);
            for (int i = 0; i < size; ++i) {
                original[i] = ItemStack.OPTIONAL_STREAM_CODEC.decode(buffer);
                items.setItem(i, original[i].copy());
            }
            if (buffer.isReadable()) throw new IllegalStateException("Extra ender inventory bytes");
            return new View(revision, position, original, new CraftInventory(items));
        } finally {
            buffer.release();
        }
    }

    private void apply(int id, View snapshot) throws Throwable {
        long[] edits = new long[snapshot.original.length];
        boolean changed = false;
        for (int i = 0; i < edits.length; ++i) {
            edits[i] = ItemChanges.encode(snapshot.original[i], snapshot.items.getItem(i));
            if (edits[i] < 0) throw new UnsupportedOperationException("Unsupported ender stack at " + i);
            changed |= edits[i] != 0;
        }
        if (!changed) return;
        if (changes.get() != null) throw new IllegalStateException("Nested ender edit");
        changes.set(edits);
        try {
            if ((int) edit.invokeExact(id, snapshot.revision, edits.length, callback) != 0) {
                throw new IllegalStateException("Rejected ender inventory edit");
            }
        } finally {
            changes.remove();
        }
    }

    Inventory view(Player player, int id) {
        var maxStackSize = new AtomicInteger(Container.MAX_STACK);
        return (Inventory) Proxy.newProxyInstance(Inventory.class.getClassLoader(), new Class<?>[]{Inventory.class},
            (proxy, method, args) -> {
                switch (method.getName()) {
                    case "hashCode": return System.identityHashCode(proxy);
                    case "equals": return proxy == args[0];
                    case "toString": return "EnderChest[" + id + "]";
                    case "getHolder": return player;
                    case "getType": return InventoryType.ENDER_CHEST;
                }
                boolean mutate = switch (method.getName()) {
                    case "getLocation", "getViewers", "getItem", "getSize", "getContents", "getStorageContents",
                         "getMaxStackSize", "all", "contains", "containsAtLeast", "first", "firstEmpty",
                         "isEmpty", "iterator", "forEach", "spliterator" -> false;
                    case "setItem", "setContents", "setStorageContents", "clear", "addItem",
                         "remove", "removeItem", "removeItemAnySlot", "setMaxStackSize" -> true;
                    default -> throw new UnsupportedOperationException(method.toString());
                };
                var snapshot = fetch(id, player, mutate);
                switch (method.getName()) {
                    case "getLocation": return snapshot.location;
                    case "getViewers": return snapshot.location == null ? List.of() : List.of(player);
                }
                snapshot.items.setMaxStackSize(maxStackSize.get());
                try {
                    var result = method.invoke(snapshot.items, args);
                    if (method.getName().equals("setMaxStackSize")) {
                        maxStackSize.set(snapshot.items.getMaxStackSize());
                    } else if (mutate) {
                        apply(id, snapshot);
                    }
                    return result;
                } catch (InvocationTargetException error) {
                    throw error.getCause();
                }
            });
    }
}
