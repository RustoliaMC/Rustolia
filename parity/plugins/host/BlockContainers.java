import io.netty.buffer.Unpooled;
import java.io.ByteArrayOutputStream;
import java.util.HashMap;
import java.util.Objects;
import net.minecraft.nbt.CompoundTag;
import net.minecraft.network.RegistryFriendlyByteBuf;
import net.minecraft.world.SimpleContainer;
import net.minecraft.world.level.block.state.BlockState;
import org.bukkit.Location;
import org.bukkit.Material;
import org.bukkit.block.Block;
import org.bukkit.block.Container;
import org.bukkit.craftbukkit.CraftRegistry;
import org.bukkit.craftbukkit.inventory.CraftInventory;
import org.bukkit.craftbukkit.inventory.CraftItemStack;
import org.bukkit.event.inventory.InventoryType;
import org.bukkit.inventory.Inventory;
import org.bukkit.inventory.InventoryHolder;
import org.bukkit.inventory.ItemStack;

/** Live and captured views of a placed storage block. */
final class BlockContainers {
    private static final int ALL_SLOTS = -1;
    private static final int INVENTORY_EDIT = -1;

    private final RustApiBridge api;
    private final int dimension, stateId, size;
    private final Block block;
    private final InventoryType type;
    private final SimpleContainer snapshot;
    private final BlockTileData tile;
    private final InventoryStackMirror[] mirrors;

    BlockContainers(RustApiBridge api, int dimension, Block block, BlockState initial, boolean detached) {
        this.api = api;
        this.dimension = dimension;
        this.block = block;
        stateId = net.minecraft.world.level.block.Block.getId(initial);
        type = switch (initial.getBukkitMaterial()) {
            case BARREL -> InventoryType.BARREL;
            case HOPPER -> InventoryType.HOPPER;
            case DISPENSER -> InventoryType.DISPENSER;
            case DROPPER -> InventoryType.DROPPER;
            case CHEST, TRAPPED_CHEST -> InventoryType.CHEST;
            default -> throw new IllegalArgumentException("Unsupported storage block");
        };
        size = type.getDefaultSize();
        mirrors = new InventoryStackMirror[size];
        snapshot = detached ? read() : null;
        tile = new BlockTileData(api, dimension, block, stateId, detached);
    }

    LivePersistentData persistentData() {
        return tile.persistentData;
    }

    static Class<? extends Container> stateType(Material type) {
        return switch (type) {
            case CHEST, TRAPPED_CHEST -> org.bukkit.block.Chest.class;
            case BARREL -> org.bukkit.block.Barrel.class;
            case HOPPER -> org.bukkit.block.Hopper.class;
            case DISPENSER -> org.bukkit.block.Dispenser.class;
            case DROPPER -> org.bukkit.block.Dropper.class;
            default -> null;
        };
    }

    static boolean supports(Material type) {
        return stateType(type) != null;
    }

    Inventory inventory(Container holder, boolean useSnapshot) {
        if (useSnapshot && snapshot != null) return new View(snapshot, holder, false);
        return new View(new SimpleContainer(size), holder, true);
    }

    boolean update(boolean force, int targetState) {
        if (snapshot == null) {
            var contents = payload(new CraftInventory(read()).getContents());
            return api.writeContainer(dimension, block.getX(), block.getY(), block.getZ(),
                targetState, ALL_SLOTS, force ? 1 : 0, contents);
        }
        var fields = new CompoundTag();
        fields.putByteArray("inventory", payload(new CraftInventory(snapshot).getContents()));
        return tile.update(force, true, fields, targetState);
    }

    private SimpleContainer read() {
        var bytes = api.containerContents(dimension, block.getX(), block.getY(), block.getZ(), stateId);
        var buffer = new RegistryFriendlyByteBuf(Unpooled.wrappedBuffer(bytes), CraftRegistry.getMinecraftRegistry());
        try {
            var contents = new SimpleContainer(size);
            for (int i = 0; i < size; i++) {
                contents.getContents().set(i, net.minecraft.world.item.ItemStack.OPTIONAL_STREAM_CODEC.decode(buffer));
            }
            if (buffer.isReadable()) throw new IllegalStateException("Extra block inventory bytes");
            return contents;
        } finally {
            buffer.release();
        }
    }

    private boolean write(int slot, int update, byte[] payload) {
        return api.writeContainer(dimension, block.getX(), block.getY(), block.getZ(), stateId, slot, update, payload);
    }

    private static byte[] stack(ItemStack item) {
        return PlayerInventoryView.stackPayload(CraftItemStack.asNMSCopy(item));
    }

    private byte[] payload(ItemStack[] items) {
        Objects.requireNonNull(items, "items");
        if (items.length > size) throw new IllegalArgumentException("Expected at most " + size + " slots");
        var bytes = new ByteArrayOutputStream();
        for (int i = 0; i < size; i++) bytes.writeBytes(stack(i < items.length ? items[i] : null));
        return bytes.toByteArray();
    }

    private ItemStack mirror(int slot, ItemStack stack) {
        InventoryStackMirror.Commit commit = (expected, replacement) -> {
            if (!net.minecraft.world.item.ItemStack.matches(expected, read().getItem(slot))) return false;
            if (!write(slot, INVENTORY_EDIT, PlayerInventoryView.stackPayload(replacement))) {
                throw new IllegalStateException("Block inventory edit was rejected");
            }
            return true;
        };
        var level = RustWorld.liveLevel(block.getWorld());
        var host = level == null ? null : level.host();
        if (host != null && host.owns(block.getWorld(), block.getX() >> 4, block.getZ() >> 4)) {
            return InventoryStackMirror.bind(mirrors, slot, stack, commit);
        }
        return stack == null ? null : new InventoryStackMirror(stack, commit);
    }

    private final class View extends CraftInventory {
        private final Container holder;
        private final boolean live;

        View(SimpleContainer contents, Container holder, boolean live) {
            super(contents);
            this.holder = holder;
            this.live = live;
        }

        @Override
        public InventoryType getType() {
            return type;
        }

        @Override
        public InventoryHolder getHolder() {
            return holder;
        }

        @Override
        public Location getLocation() {
            return block.getLocation();
        }

        @Override
        public ItemStack getItem(int slot) {
            Objects.checkIndex(slot, size);
            return live ? mirror(slot, new CraftInventory(read()).getItem(slot)) : super.getItem(slot);
        }

        @Override
        public void setItem(int slot, ItemStack item) {
            Objects.checkIndex(slot, size);
            if (!live) super.setItem(slot, item);
            else if (write(slot, INVENTORY_EDIT, stack(item))) InventoryStackMirror.invalidate(mirrors, slot);
        }

        @Override
        public ItemStack[] getContents() {
            if (!live) return super.getContents();
            var contents = new CraftInventory(read()).getContents();
            for (int slot = 0; slot < size; slot++) contents[slot] = mirror(slot, contents[slot]);
            return contents;
        }

        @Override
        public void setContents(ItemStack[] items) {
            if (!live) super.setContents(items);
            else if (write(ALL_SLOTS, INVENTORY_EDIT, payload(items))) {
                for (int slot = 0; slot < size; slot++) InventoryStackMirror.invalidate(mirrors, slot);
            }
        }

        @Override
        public HashMap<Integer, ItemStack> addItem(ItemStack... items) {
            if (!live) return super.addItem(items);
            var contents = new CraftInventory(read());
            contents.setMaxStackSize(getMaxStackSize());
            var leftover = contents.addItem(items);
            setContents(contents.getContents());
            return leftover;
        }

        @Override
        public void clear() {
            setContents(new ItemStack[0]);
        }

        @Override
        public boolean isEmpty() {
            return live ? read().isEmpty() : super.isEmpty();
        }
    }
}
