import com.google.common.base.Preconditions;
import io.netty.buffer.Unpooled;
import io.papermc.paper.adventure.PaperAdventure;
import java.lang.foreign.MemorySegment;
import java.util.Arrays;
import java.util.HashMap;
import java.util.Objects;
import java.util.concurrent.ConcurrentHashMap;
import java.util.concurrent.atomic.AtomicInteger;
import net.kyori.adventure.text.Component;
import net.kyori.adventure.text.serializer.legacy.LegacyComponentSerializer;
import net.minecraft.core.component.DataComponentType;
import net.minecraft.core.component.DataComponents;
import net.minecraft.network.RegistryFriendlyByteBuf;
import net.minecraft.network.chat.ComponentSerialization;
import net.minecraft.network.codec.ByteBufCodecs;
import net.minecraft.world.item.Item;
import net.minecraft.world.item.ItemStack;
import net.minecraft.world.item.component.BundleContents;
import org.bukkit.GameMode;
import org.bukkit.entity.Player;
import org.bukkit.event.inventory.ClickType;
import org.bukkit.event.inventory.InventoryAction;
import org.bukkit.event.inventory.InventoryClickEvent;
import org.bukkit.event.inventory.InventoryCloseEvent;
import org.bukkit.event.inventory.InventoryCloseEvent.Reason;
import org.bukkit.event.inventory.InventoryDragEvent;
import org.bukkit.event.inventory.InventoryOpenEvent;
import org.bukkit.event.inventory.InventoryType;
import org.bukkit.inventory.Inventory;
import org.bukkit.inventory.InventoryView;
import org.bukkit.inventory.MenuType;
import org.bukkit.craftbukkit.CraftRegistry;
import org.bukkit.craftbukkit.inventory.CraftAbstractInventoryView;
import org.bukkit.craftbukkit.inventory.CraftInventory;
import org.bukkit.craftbukkit.inventory.CraftInventoryCustom;
import org.bukkit.craftbukkit.inventory.CraftItemStack;

import static org.mockito.ArgumentMatchers.nullable;
import static org.mockito.Mockito.doAnswer;
import static org.mockito.Mockito.when;

/** Couples a Bukkit custom inventory and its view to a connection's native menu token. */
final class PluginMenus {
    static final int LIMIT = 256 * 1024;
    private static final int PULL = 3000, CLICK = 3001, COMMIT = 3002, CLOSE = 3003, DRAG = 3004;
    private static final byte[] EMPTY = {}, ALLOW = {1}, DENY = {0};
    private final LiveHost host;
    private final MemorySegment callback;
    private final AtomicInteger tokens = new AtomicInteger();
    private final ConcurrentHashMap<Integer, View> active = new ConcurrentHashMap<>();

    PluginMenus(LiveHost host, MemorySegment callback) {
        this.host = host;
        this.callback = callback;
    }

    static boolean isCallback(int action) {
        return action >= PULL && action <= DRAG;
    }

    private static final class View extends CraftAbstractInventoryView {
        final int token;
        final Player player;
        final Inventory top;
        final Component title;
        volatile ItemStack cursor = ItemStack.EMPTY;
        byte[] published;
        boolean closing;

        View(int token, Player player, Inventory top, Component title) {
            this.token = token;
            this.player = player;
            this.top = top;
            this.title = title;
        }

        @Override public Player getPlayer() { return player; }
        @Override public Inventory getTopInventory() { return top; }
        @Override public Inventory getBottomInventory() { return player.getInventory(); }
        @Override public InventoryType getType() { return top.getType(); }
        @Override public Component title() { return title; }
        @Override public String getTitle() { return LegacyComponentSerializer.legacySection().serialize(title); }
        @Override public String getOriginalTitle() { return getTitle(); }
        @Override public MenuType getMenuType() {
            if (token == 0) return null;
            if (getType() == InventoryType.HOPPER) return MenuType.HOPPER;
            if (getType() == InventoryType.DISPENSER || getType() == InventoryType.DROPPER) return MenuType.GENERIC_3X3;
            return switch (top.getSize() / 9) {
                case 1 -> MenuType.GENERIC_9X1;
                case 2 -> MenuType.GENERIC_9X2;
                case 3 -> MenuType.GENERIC_9X3;
                case 4 -> MenuType.GENERIC_9X4;
                case 5 -> MenuType.GENERIC_9X5;
                case 6 -> MenuType.GENERIC_9X6;
                default -> throw new AssertionError(top.getSize());
            };
        }
        @Override public void setTitle(String title) { throw new UnsupportedOperationException("Live menu title edit"); }
        @Override public org.bukkit.inventory.ItemStack getCursor() { return CraftItemStack.asBukkitCopy(cursor); }
        @Override public void setCursor(org.bukkit.inventory.ItemStack item) {
            throw new UnsupportedOperationException("Live menu cursor edit");
        }
        @Override public boolean setProperty(Property property, int value) { return false; }
    }

    void attach(Player player) {
        var crafting = new View(0, player, new CraftInventoryCustom(player, InventoryType.CRAFTING),
            InventoryType.CRAFTING.defaultTitle());
        when(player.getOpenInventory()).thenAnswer(call -> {
            var plugin = active.get(player.getEntityId());
            if (plugin != null) return plugin;
            var eventView = RecipeEvents.view(player);
            return eventView == null ? crafting : eventView;
        });
        when(player.getItemOnCursor()).thenAnswer(call -> {
            var view = active.get(player.getEntityId());
            return (view == null ? crafting : view).getCursor();
        });
        when(player.openInventory(nullable(Inventory.class))).thenAnswer(call -> open(player, call.getArgument(0)));
        doAnswer(call -> { close(player, Reason.PLUGIN); return null; }).when(player).closeInventory();
        doAnswer(call -> { close(player, call.getArgument(0)); return null; })
            .when(player).closeInventory(nullable(Reason.class));
    }

    private void requireOwner(Player player) {
        if (!host.ownsEntity(player)) throw new IllegalStateException("Not on player owner");
    }

    private InventoryView open(Player player, Inventory inventory) {
        Preconditions.checkArgument(inventory != null, "Inventory cannot be null");
        requireOwner(player);
        int size = inventory.getSize();
        int kind = switch (inventory.getType()) {
            case CHEST -> size >= 9 && size <= 54 && size % 9 == 0 ? 0 : -1;
            case HOPPER -> size == 5 ? 1 : -1;
            case DISPENSER, DROPPER -> size == 9 ? 2 : -1;
            default -> -1;
        };
        if (kind < 0) throw new UnsupportedOperationException("Unsupported live custom inventory layout");
        int id = player.getEntityId();
        var previous = active.get(id);
        var title = inventory.getType().defaultTitle();
        if (inventory instanceof CraftInventoryCustom custom) {
            title = custom.title();
        } else if (inventory instanceof CraftInventory craft && craft.getInventory() instanceof net.minecraft.world.Nameable named) {
            title = PaperAdventure.asAdventure(named.getDisplayName());
        }
        int token = tokens.updateAndGet(value -> value == Integer.MAX_VALUE ? 1 : value + 1);
        var view = new View(token, player, inventory, title);
        var event = new InventoryOpenEvent(view);
        host.manager.callEvent(event);
        if (event.isCancelled() || active.get(id) != previous) return null;

        var output = buffer();
        try {
            var windowTitle = event.titleOverride() == null ? title : event.titleOverride();
            ComponentSerialization.TRUSTED_STREAM_CODEC.encode(output, PaperAdventure.asVanilla(windowTitle));
            view.published = contents(inventory);
            output.writeBytes(view.published);
            if (host.api.openMenu(id, token, kind, size, bytes(output), callback) != 1) {
                throw new IllegalStateException("Live custom menu open was rejected");
            }
        } finally {
            output.release();
        }
        if (previous != null) fireClose(previous, Reason.OPEN_NEW);
        if (previous != null && active.replace(id, previous, view) || active.putIfAbsent(id, view) == null) {
            if (inventory instanceof CraftInventory craft && player instanceof org.bukkit.craftbukkit.entity.CraftHumanEntity viewer) {
                synchronized (craft.getInventory()) {
                    craft.getInventory().onOpen(viewer);
                }
            }
            return view;
        }
        host.api.closeMenu(id, token);
        return null;
    }

    private void close(Player player, Reason reason) {
        requireOwner(player);
        Objects.requireNonNull(reason, "reason");
        var view = active.get(player.getEntityId());
        if (view == null || view.closing) return;
        if (host.api.closeMenu(player.getEntityId(), view.token) != 1) {
            throw new IllegalStateException("Live custom menu close was rejected");
        }
        fireClose(view, reason);
    }

    private void fireClose(View view, Reason reason) {
        if (view.closing) return;
        view.closing = true;
        try {
            host.manager.callEvent(new InventoryCloseEvent(view, reason));
        } finally {
            if (view.getTopInventory() instanceof CraftInventory craft
                && view.player instanceof org.bukkit.craftbukkit.entity.CraftHumanEntity viewer) {
                synchronized (craft.getInventory()) {
                    craft.getInventory().onClose(viewer);
                }
            }
            active.remove(view.player.getEntityId(), view);
        }
    }

    void disconnect(Player player) {
        var view = active.get(player.getEntityId());
        if (view != null) fireClose(view, Reason.DISCONNECT);
    }

    private static RegistryFriendlyByteBuf buffer() {
        return new RegistryFriendlyByteBuf(Unpooled.buffer(128, LIMIT), CraftRegistry.getMinecraftRegistry());
    }

    private static byte[] bytes(RegistryFriendlyByteBuf buffer) {
        byte[] bytes = new byte[buffer.writerIndex()];
        buffer.getBytes(0, bytes);
        return bytes;
    }

    private static byte[] contents(Inventory inventory) {
        var payload = buffer();
        var stack = buffer();
        try {
            synchronized (inventory) {
                for (var item : inventory.getContents()) {
                    writeDelimitedStack(payload, stack, item);
                }
            }
            return bytes(payload);
        } finally {
            stack.release();
            payload.release();
        }
    }

    static void writeDelimitedStack(RegistryFriendlyByteBuf output, RegistryFriendlyByteBuf scratch,
                                    org.bukkit.inventory.ItemStack item) {
        scratch.clear();
        writeStack(scratch, CraftItemStack.asNMSCopy(item));
        output.writeVarInt(scratch.readableBytes());
        output.writeBytes(scratch);
    }

    private static void writeStack(RegistryFriendlyByteBuf output, ItemStack stack) {
        output.writeVarInt(stack.getCount());
        if (stack.isEmpty()) return;
        Item.STREAM_CODEC.encode(output, stack.typeHolder());
        // The packet encoder initializes Paper's per-server item obfuscation.
        // This payload carries the original, delimited component patch.
        var patch = stack.getComponentsPatch().split();
        output.writeVarInt(patch.added().size());
        output.writeVarInt(patch.removed().size());
        for (var type : patch.added().keySet()) writeComponent(output, stack, type);
        for (var type : patch.removed()) DataComponentType.STREAM_CODEC.encode(output, type);
    }

    private static <T> void writeComponent(RegistryFriendlyByteBuf output, ItemStack stack, DataComponentType<T> type) {
        DataComponentType.STREAM_CODEC.encode(output, type);
        net.minecraft.network.codec.StreamCodec<RegistryFriendlyByteBuf, T> codec = type.streamCodec().cast();
        codec.apply(ByteBufCodecs.registryFriendlyLengthPrefixed(LIMIT)).encode(output, stack.get(type));
    }

    byte[] dispatch(Player player, int action, byte[] data, int length) {
        var input = new RegistryFriendlyByteBuf(Unpooled.wrappedBuffer(data, 0, length),
            CraftRegistry.getMinecraftRegistry());
        try {
            var view = active.get(player.getEntityId());
            int token = input.readInt();
            if (view == null || view.token != token) return null;
            return switch (action) {
                case PULL -> {
                    var contents = contents(view.top);
                    byte limit = (byte) Math.clamp(view.top.getMaxStackSize(), 0, 99);
                    if (contents.length >= LIMIT || Arrays.equals(view.published, contents)) yield new byte[] {limit};
                    view.published = contents;
                    byte[] reply = new byte[contents.length + 1];
                    reply[0] = limit;
                    System.arraycopy(contents, 0, reply, 1, contents.length);
                    yield reply;
                }
                case CLICK -> click(view, input);
                case DRAG -> drag(view, input);
                case COMMIT -> commit(view, input);
                case CLOSE -> {
                    var reason = switch (input.readUnsignedByte()) {
                        case 0 -> Reason.PLAYER;
                        case 1 -> Reason.OPEN_NEW;
                        case 2 -> Reason.DISCONNECT;
                        case 3 -> Reason.DEATH;
                        default -> throw new IllegalArgumentException("Unknown live menu close reason");
                    };
                    fireClose(view, reason);
                    yield EMPTY;
                }
                default -> throw new IllegalArgumentException("Unknown live menu callback");
            };
        } finally {
            input.release();
        }
    }

    private byte[] click(View view, RegistryFriendlyByteBuf input) {
        int slot = input.readShort(), button = input.readByte(), mode = input.readUnsignedByte();
        boolean dragging = input.readBoolean();
        view.cursor = ItemStack.OPTIONAL_STREAM_CODEC.decode(input);
        var current = CraftItemStack.asNMSCopy(view.getItem(slot));
        var details = describe(view, slot, button, mode, current);
        var action = dragging ? InventoryAction.NOTHING : details.action();
        var type = view.getSlotType(slot);
        var event = details.click() == ClickType.NUMBER_KEY
            ? new InventoryClickEvent(view, type, slot, details.click(), action, button)
            : new InventoryClickEvent(view, type, slot, details.click(), action);
        event.setCancelled(view.player.getGameMode() == GameMode.SPECTATOR);
        host.manager.callEvent(event);
        return !event.isCancelled() && active.get(view.player.getEntityId()) == view ? ALLOW : DENY;
    }

    private byte[] drag(View view, RegistryFriendlyByteBuf input) {
        int mode = input.readUnsignedByte();
        if (mode > 1) return DENY;
        var oldCursor = ItemStack.OPTIONAL_STREAM_CODEC.decode(input);
        var cursor = ItemStack.OPTIONAL_STREAM_CODEC.decode(input);
        int size = input.readUnsignedByte();
        int bound = view.top.getSize() + 36;
        if (oldCursor.isEmpty() || size > bound) return DENY;
        var items = new HashMap<Integer, org.bukkit.inventory.ItemStack>();
        for (int i = 0; i < size; i++) {
            int slot = input.readUnsignedByte();
            if (slot >= bound || items.containsKey(slot)) return DENY;
            items.put(slot, CraftItemStack.asBukkitCopy(ItemStack.OPTIONAL_STREAM_CODEC.decode(input)));
        }
        if (input.isReadable()) return DENY;
        var event = new InventoryDragEvent(view, CraftItemStack.asBukkitCopy(cursor),
            CraftItemStack.asBukkitCopy(oldCursor), mode == 1, items);
        // CraftBukkit exposes the proposed carried stack through the view during dispatch.
        view.cursor = cursor;
        try {
            host.manager.callEvent(event);
            if (event.isCancelled() || active.get(view.player.getEntityId()) != view) return DENY;
            var stack = PlayerInventoryView.stackPayload(CraftItemStack.asNMSCopy(event.getCursor()));
            var reply = new byte[stack.length + 1];
            reply[0] = 1;
            System.arraycopy(stack, 0, reply, 1, stack.length);
            return reply;
        } finally {
            view.cursor = oldCursor;
        }
    }

    private record SlotChange(int slot, ItemStack before, ItemStack after) {}

    private byte[] commit(View view, RegistryFriendlyByteBuf input) {
        var cursor = ItemStack.OPTIONAL_STREAM_CODEC.decode(input);
        var edits = new SlotChange[input.readUnsignedByte()];
        for (int i = 0; i < edits.length; i++) {
            edits[i] = new SlotChange(input.readUnsignedByte(), ItemStack.OPTIONAL_STREAM_CODEC.decode(input),
                ItemStack.OPTIONAL_STREAM_CODEC.decode(input));
        }
        synchronized (view.top) {
            for (var edit : edits) {
                if (!ItemStack.matches(edit.before(), CraftItemStack.asNMSCopy(view.top.getItem(edit.slot())))) {
                    return DENY;
                }
            }
            for (var edit : edits) view.top.setItem(edit.slot(), CraftItemStack.asBukkitCopy(edit.after()));
        }
        view.cursor = cursor;
        return ALLOW;
    }

    private record ClickDetails(ClickType click, InventoryAction action) {}
    private static final ClickDetails UNKNOWN = new ClickDetails(ClickType.UNKNOWN, InventoryAction.UNKNOWN);

    private static ClickDetails describe(View view, int slot, int button, int mode, ItemStack current) {
        var cursor = view.cursor;
        boolean occupied = !current.isEmpty();
        var left = button == 1 ? ClickType.RIGHT : ClickType.LEFT;
        return switch (mode) {
            case 0 -> button == 0 || button == 1
                ? new ClickDetails(left, pickup(view, slot, button == 1, current, cursor)) : UNKNOWN;
            case 1 -> button == 0 || button == 1
                ? new ClickDetails(button == 0 ? ClickType.SHIFT_LEFT : ClickType.SHIFT_RIGHT,
                    occupied ? InventoryAction.MOVE_TO_OTHER_INVENTORY : InventoryAction.NOTHING) : UNKNOWN;
            case 2 -> {
                if (button != 40 && (button < 0 || button > 8)) yield UNKNOWN;
                if (slot < 0) yield new ClickDetails(ClickType.UNKNOWN, InventoryAction.NOTHING);
                var other = CraftItemStack.asNMSCopy(view.getBottomInventory().getItem(button));
                yield new ClickDetails(button == 40 ? ClickType.SWAP_OFFHAND : ClickType.NUMBER_KEY,
                    occupied || !other.isEmpty() ? InventoryAction.HOTBAR_SWAP : InventoryAction.NOTHING);
            }
            case 3 -> button == 0 || button == 2
                ? new ClickDetails(ClickType.MIDDLE, occupied && cursor.isEmpty() && view.player.getGameMode() == GameMode.CREATIVE
                    ? InventoryAction.CLONE_STACK : InventoryAction.NOTHING) : UNKNOWN;
            case 4 -> {
                if (slot < 0) yield new ClickDetails(left, InventoryAction.NOTHING);
                yield switch (button) {
                    case 0 -> new ClickDetails(ClickType.DROP, occupied ? InventoryAction.DROP_ONE_SLOT : InventoryAction.NOTHING);
                    case 1 -> new ClickDetails(ClickType.CONTROL_DROP, occupied ? InventoryAction.DROP_ALL_SLOT : InventoryAction.NOTHING);
                    default -> UNKNOWN;
                };
            }
            case 6 -> {
                var material = CraftItemStack.asBukkitCopy(cursor).getType();
                yield new ClickDetails(ClickType.DOUBLE_CLICK, slot >= 0 && !cursor.isEmpty()
                    && (view.top.contains(material) || view.getBottomInventory().contains(material))
                        ? InventoryAction.COLLECT_TO_CURSOR : InventoryAction.NOTHING);
            }
            default -> UNKNOWN;
        };
    }

    private static InventoryAction pickup(View view, int slot, boolean right, ItemStack current, ItemStack cursor) {
        if (slot == InventoryView.OUTSIDE && !cursor.isEmpty()) {
            return right ? InventoryAction.DROP_ONE_CURSOR : InventoryAction.DROP_ALL_CURSOR;
        }
        if (slot < 0) return InventoryAction.NOTHING;
        BundleContents fromCursor = cursor.get(DataComponents.BUNDLE_CONTENTS);
        BundleContents fromSlot = current.get(DataComponents.BUNDLE_CONTENTS);
        if (current.isEmpty()) {
            if (cursor.isEmpty()) return InventoryAction.NOTHING;
            if (right && fromCursor != null) {
                return fromCursor.isEmpty() ? InventoryAction.NOTHING : InventoryAction.PLACE_FROM_BUNDLE;
            }
            return right ? InventoryAction.PLACE_ONE : InventoryAction.PLACE_ALL;
        }
        if (cursor.isEmpty()) {
            if (right && fromSlot != null) {
                return fromSlot.isEmpty() ? InventoryAction.NOTHING : InventoryAction.PICKUP_FROM_BUNDLE;
            }
            return right ? InventoryAction.PICKUP_HALF : InventoryAction.PICKUP_ALL;
        }
        int max = view.getInventory(slot).getMaxStackSize();
        if (ItemStack.isSameItemSameComponents(current, cursor)) {
            int place = Math.min(right ? 1 : cursor.getCount(), Math.min(max, current.getMaxStackSize()) - current.getCount());
            if (place == 1) return InventoryAction.PLACE_ONE;
            if (place == cursor.getCount()) return InventoryAction.PLACE_ALL;
            if (place == -1) return InventoryAction.PICKUP_ONE;
            if (place < 0) return InventoryAction.PICKUP_SOME;
            return place == 0 ? InventoryAction.NOTHING : InventoryAction.PLACE_SOME;
        }
        if (cursor.getCount() > max) return InventoryAction.NOTHING;
        if (!right && fromCursor != null) {
            int count = fromCursor.getMaxAmountToAdd(current);
            if (count == 0) return InventoryAction.NOTHING;
            return count >= current.getCount() ? InventoryAction.PICKUP_ALL_INTO_BUNDLE : InventoryAction.PICKUP_SOME_INTO_BUNDLE;
        }
        if (!right && fromSlot != null) {
            int count = fromSlot.getMaxAmountToAdd(cursor);
            if (count == 0) return InventoryAction.NOTHING;
            return count >= cursor.getCount() ? InventoryAction.PLACE_ALL_INTO_BUNDLE : InventoryAction.PLACE_SOME_INTO_BUNDLE;
        }
        return InventoryAction.SWAP_WITH_CURSOR;
    }
}
