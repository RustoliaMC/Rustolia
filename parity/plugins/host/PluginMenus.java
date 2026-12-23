import com.google.common.base.Preconditions;
import io.netty.buffer.Unpooled;
import io.papermc.paper.adventure.PaperAdventure;
import java.lang.foreign.MemorySegment;
import java.nio.charset.StandardCharsets;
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
import org.bukkit.Location;
import org.bukkit.Material;
import org.bukkit.entity.Player;
import org.bukkit.entity.Villager;
import org.bukkit.event.inventory.ClickType;
import org.bukkit.event.inventory.InventoryAction;
import org.bukkit.event.inventory.InventoryClickEvent;
import org.bukkit.event.inventory.InventoryCloseEvent;
import org.bukkit.event.inventory.InventoryCloseEvent.Reason;
import org.bukkit.event.inventory.InventoryCreativeEvent;
import org.bukkit.event.inventory.InventoryDragEvent;
import org.bukkit.event.inventory.InventoryOpenEvent;
import org.bukkit.event.inventory.InventoryType;
import org.bukkit.inventory.Inventory;
import org.bukkit.inventory.InventoryView;
import org.bukkit.inventory.MenuType;
import org.bukkit.inventory.Merchant;
import org.bukkit.inventory.MerchantInventory;
import org.bukkit.inventory.MerchantRecipe;
import org.bukkit.inventory.view.MerchantView;
import org.bukkit.craftbukkit.CraftRegistry;
import org.bukkit.craftbukkit.inventory.CraftAbstractInventoryView;
import org.bukkit.craftbukkit.inventory.CraftInventory;
import org.bukkit.craftbukkit.inventory.CraftInventoryCustom;
import org.bukkit.craftbukkit.inventory.CraftItemStack;

import static org.mockito.ArgumentMatchers.nullable;
import static org.mockito.ArgumentMatchers.anyBoolean;
import static org.mockito.Mockito.doAnswer;
import static org.mockito.Mockito.doCallRealMethod;

/** Couples a Bukkit custom inventory and its view to a connection's native menu token. */
final class PluginMenus {
    static final int LIMIT = 256 * 1024;
    private static final int PULL = 3000, CLICK = 3001, COMMIT = 3002, CLOSE = 3003, DRAG = 3004;
    private static final int NATIVE_CLICK = 3005, NATIVE_DRAG = 3006, CREATIVE_SLOT = 3007;
    private static final int PLUGIN_CLOSED = 1;
    private static final byte[] EMPTY = {}, ALLOW = {1}, DENY = {0};
    private final LiveHost host;
    private final MemorySegment callback;
    private final AtomicInteger tokens = new AtomicInteger();
    private final ConcurrentHashMap<Integer, View> active = new ConcurrentHashMap<>();

    private final ConcurrentHashMap<Integer, NativeView> personal = new ConcurrentHashMap<>();
    private final ConcurrentHashMap<Integer, NativeView> external = new ConcurrentHashMap<>();
    private final ThreadLocal<View> dispatchView = new ThreadLocal<>();
    private record PreClick(int slot, ItemStack item) {}
    private final ThreadLocal<PreClick> preClick = new ThreadLocal<>();

    PluginMenus(LiveHost host, MemorySegment callback) {
        this.host = host;
        this.callback = callback;
    }

    static boolean isCallback(int action) {
        return action >= PULL && action <= CREATIVE_SLOT;
    }

    static class View extends CraftAbstractInventoryView {
        final int token;
        final Player player;
        final Inventory top;
        final Component title;
        final MenuType utilityType;
        volatile ItemStack cursor = ItemStack.EMPTY;
        byte[] published;
        boolean closing;
        PluginMenus menus;
        int cursorWrites;

        View(int token, Player player, Inventory top, Component title) {
            this(token, player, top, title, null);
        }

        View(int token, Player player, Inventory top, Component title, MenuType utilityType) {
            this.token = token;
            this.player = player;
            this.top = top;
            this.title = title;
            this.utilityType = utilityType;
        }

        @Override public Player getPlayer() { return player; }
        @Override public Inventory getTopInventory() { return top; }
        @Override public Inventory getBottomInventory() { return player.getInventory(); }
        @Override public InventoryType getType() { return top.getType(); }
        @Override public Component title() { return title; }
        @Override public String getTitle() { return LegacyComponentSerializer.legacySection().serialize(title); }
        @Override public String getOriginalTitle() { return getTitle(); }
        @Override public MenuType getMenuType() {
            if (utilityType != null) return utilityType;
            if (token == 0) return null;
            return layout(top).menu();
        }
        private int visibleTopSize() {
            return getType() == InventoryType.PLAYER && token > 0 ? 36 : top.getSize();
        }
        @Override public int countSlots() {
            if (token <= 0) return super.countSlots();
            return switch (getType()) {
                case LECTERN -> 1;
                case CRAFTER -> 46;
                default -> visibleTopSize() + 36;
            };
        }
        @Override public Inventory mapValidSlotToInventory(int slot) {
            if (token > 0 && getType() == InventoryType.CRAFTER && slot == 45) return null;
            return slot < visibleTopSize() ? top : getBottomInventory();
        }
        @Override public int convertSlot(int slot) {
            if (getType() != InventoryType.PLAYER || token <= 0) return super.convertSlot(slot);
            int relative = slot - visibleTopSize();
            return relative < 0 ? slot : relative < 27 ? relative + 9 : relative - 27;
        }
        @Override public void setTitle(String title) { throw new UnsupportedOperationException("Live menu title edit"); }
        @Override public org.bukkit.inventory.ItemStack getCursor() { return CraftItemStack.asBukkitCopy(cursor); }
        @Override public void setCursor(org.bukkit.inventory.ItemStack item) {
            var next = CraftItemStack.asNMSCopy(item);
            if (menus != null && (token != 0 || this instanceof NativeView) && !menus.writeCursor(this, next)) return;
            cursor = next;
            cursorWrites++;
        }
        @Override public void close() {
            if (menus == null) super.close();
            else menus.closeView(this, Reason.PLUGIN);
        }
        @SuppressWarnings("removal")
        @Override public boolean setProperty(Property property, int value) { return false; }
    }

    private record Snapshot(int token, int window, int flags, String kind, String title,
                            ItemStack cursor, ItemStack[] slots) {}

    private Snapshot snapshot(Player player, boolean opening) {
        var bytes = host.api.menuSnapshot(player.getEntityId(), opening);
        if (bytes == null) return null;
        var input = new RegistryFriendlyByteBuf(Unpooled.wrappedBuffer(bytes), CraftRegistry.getMinecraftRegistry());
        try {
            int token = input.readInt(), window = input.readUnsignedByte(), flags = input.readUnsignedByte();
            var kind = input.readCharSequence(input.readUnsignedShort(), StandardCharsets.UTF_8).toString();
            var title = input.readCharSequence(input.readUnsignedShort(), StandardCharsets.UTF_8).toString();
            var slots = new ItemStack[input.readUnsignedByte()];
            var cursor = ItemStack.OPTIONAL_STREAM_CODEC.decode(input);
            for (int i = 0; i < slots.length; ++i) slots[i] = ItemStack.OPTIONAL_STREAM_CODEC.decode(input);
            if (input.isReadable()) throw new IllegalStateException("Trailing menu bytes");
            return new Snapshot(token, window, flags, kind, title, cursor, slots);
        } finally {
            input.release();
        }
    }

    private class NativeTop extends CraftInventoryCustom {
        final InventoryType type;
        NativeView view;

        NativeTop(Player player, InventoryType type, int size) {
            super(player, size, type.defaultTitle());
            this.type = type;
        }

        @Override public InventoryType getType() { return type; }
        @Override public int close() { return closeView(view, Reason.PLUGIN) ? 1 : 0; }
        @Override public java.util.List<org.bukkit.entity.HumanEntity> getViewers() {
            return current(view.player) == view ? java.util.List.of(view.player) : java.util.List.of();
        }
    }

    private final class NativeLoomTop extends NativeTop implements org.bukkit.inventory.LoomInventory {
        NativeLoomTop(Player player, int size) {
            super(player, InventoryType.LOOM, size);
        }
    }

    private final class NativeView extends View {
        final int window;
        int generation;

        NativeView(Player player, int token, int window, NativeTop top, Component title) {
            super(token, player, top, title);
            this.window = window;
            this.generation = token;
            this.menus = PluginMenus.this;
            top.view = this;
        }

        void refresh(Snapshot state) {
            generation = state.token;
            cursor = state.cursor;
            for (int i = 0; i < state.slots.length; i++) {
                ((CraftInventory) top).getInventory().setItem(i, state.slots[i]);
            }
        }

        @Override public InventoryType getType() {
            return window == 0 && player.getGameMode() == GameMode.CREATIVE ? InventoryType.CREATIVE : top.getType();
        }
        @Override public MenuType getMenuType() {
            return switch (top.getType()) {
                case CHEST, ENDER_CHEST, BARREL -> super.getMenuType();
                default -> top.getType().getMenuType();
            };
        }
        @Override public String getTitle() { return window == 0 ? "Crafting" : super.getTitle(); }
        @Override public void setTitle(String title) {
            Preconditions.checkArgument(window != 0, "Only creatable inventories can have their title changed");
            super.setTitle(title);
        }
        @Override public int countSlots() {
            return switch (top.getType()) {
                case CRAFTING, CRAFTER -> 46;
                case LECTERN -> 1;
                default -> top.getSize() + 36;
            };
        }
        @Override public org.bukkit.inventory.ItemStack getItem(int slot) {
            var click = preClick.get();
            if (dispatchView.get() == this && click != null && click.slot == slot) {
                return CraftItemStack.asBukkitCopy(click.item);
            }
            var stack = super.getItem(slot);
            return window == 0 && slot >= 0 && slot <= 45 && stack == null
                ? org.bukkit.inventory.ItemStack.empty() : stack;
        }
        @Override public void setItem(int slot, org.bukkit.inventory.ItemStack item) {
            super.setItem(slot, item);
            var click = preClick.get();
            if (dispatchView.get() == this && click != null && click.slot == slot) preClick.remove();
        }
        @Override public org.bukkit.inventory.ItemStack getCursor() {
            if (dispatchView.get() == this) return super.getCursor();
            var state = snapshot(player, false);
            return state != null && state.token == generation && (state.flags & PLUGIN_CLOSED) == 0
                ? CraftItemStack.asBukkitCopy(state.cursor) : org.bukkit.inventory.ItemStack.empty();
        }
    }

    private NativeView nativeView(Player player, Snapshot state) {
        int id = player.getEntityId();
        var crafting = personal.get(id);
        if (state == null || state.token > 0 || (state.flags & PLUGIN_CLOSED) != 0) return crafting;
        if (state.window == 0) {
            external.remove(id);
            crafting.refresh(state);
            return crafting;
        }
        return external.compute(id, (key, view) -> {
            if (view == null || view.token != state.token) {
                var type = InventoryType.valueOf(state.kind);
                var top = type == InventoryType.LOOM ? new NativeLoomTop(player, state.slots.length)
                    : new NativeTop(player, type, state.slots.length);
                view = new NativeView(player, state.token, state.window,
                    top, Component.text(state.title));
            }
            view.refresh(state);
            return view;
        });
    }

    private View current(Player player) {
        var scoped = dispatchView.get();
        if (scoped != null && scoped.player == player) return scoped;
        var custom = active.get(player.getEntityId());
        return custom != null ? custom : nativeView(player, snapshot(player, false));
    }

    private boolean writeCursor(View view, ItemStack next) {
        requireOwner(view.player);
        var custom = active.get(view.player.getEntityId());
        if (view.closing || (view instanceof NativeView ? custom != null : custom != view)) return false;
        int token = view instanceof NativeView nativeView ? nativeView.generation : view.token;
        if (token == 0) return false;
        int result = host.api.setMenuCursor(view.player.getEntityId(), token, PlayerInventoryView.stackPayload(next));
        if (result < 0) throw new IllegalStateException("Rejected live cursor edit");
        return result == 1;
    }

    byte[] openNative(Player player) {
        var state = snapshot(player, true);
        if (state == null || state.window == 0 || state.token >= 0) return new byte[]{0};
        var view = nativeView(player, state);
        boolean accepted = false;
        try {
            var event = callOpen(view);
            if (event == null) return new byte[]{0};
            accepted = true;
            if (event.titleOverride() == null) return new byte[]{1};
            var output = buffer();
            try {
                output.writeByte(1);
                ComponentSerialization.TRUSTED_STREAM_CODEC.encode(output, PaperAdventure.asVanilla(event.titleOverride()));
                return bytes(output);
            } finally {
                output.release();
            }
        } finally {
            if (!accepted) external.remove(player.getEntityId(), view);
        }
    }

    String closeNative(Player player, java.util.function.Supplier<String> callback) {
        var state = snapshot(player, false);
        if (state == null) return "allow";
        var view = nativeView(player, state);
        var before = dispatchView.get();
        dispatchView.set(view);
        view.closing = true;
        try {
            return callback.get();
        } finally {
            dispatchView.set(before);
            external.remove(player.getEntityId(), view);
        }
    }

    private InventoryOpenEvent callOpen(View view) {
        var before = dispatchView.get();
        dispatchView.set(view);
        try {
            var event = new InventoryOpenEvent(view);
            return event.callEvent() && !active.containsKey(view.player.getEntityId()) ? event : null;
        } finally {
            dispatchView.set(before);
        }
    }

    private boolean closePrevious(Player player) {
        var previous = current(player);
        return previous == null || previous instanceof NativeView nativeView && nativeView.window == 0
            || closeView(previous, Reason.OPEN_NEW);
    }

    // EnderInventory owns the live storage proxy. Closing that inventory
    // should only dismiss a window actually displaying this player's chest.
    Inventory enderChest(Player player, Inventory storage) {
        var handler = java.lang.reflect.Proxy.getInvocationHandler(storage);
        return RustWorld.adapter(Inventory.class, (proxy, method, args) -> {
            if (method.getName().equals("close")) {
                var view = current(player);
                return view instanceof NativeView && view.top.getType() == InventoryType.ENDER_CHEST
                    && closeView(view, Reason.PLUGIN) ? 1 : 0;
            }
            return handler.invoke(storage, method, args);
        });
    }

    void attach(Player player) {
        personal.put(player.getEntityId(), new NativeView(player, 0, 0,
            new NativeTop(player, InventoryType.CRAFTING, 5), Component.translatable("container.crafting")));
        doAnswer(call -> {
            var eventView = RecipeEvents.view(player);
            if (eventView instanceof EventMenu || (eventView != null
                && !active.containsKey(player.getEntityId()) && dispatchView.get() == null)) return eventView;
            return current(player);
        }).when(player).getOpenInventory();
        doAnswer(call -> {
            var scoped = RecipeEvents.view(player);
            return scoped instanceof EventMenu event ? event.getCursor() : current(player).getCursor();
        }).when(player).getItemOnCursor();
        doAnswer(call -> {
            var scoped = RecipeEvents.view(player);
            var view = scoped instanceof EventMenu event ? event : current(player);
            view.setCursor(call.getArgument(0));
            return null;
        }).when(player).setItemOnCursor(nullable(org.bukkit.inventory.ItemStack.class));
        doAnswer(call -> open(player, call.getArgument(0))).when(player).openInventory(nullable(Inventory.class));
        doAnswer(call -> {
            if (call.getArgument(0) instanceof NativeView view && view.window == 0) {
                throw new IllegalArgumentException("Can not open player's InventoryView");
            }
            return null;
        }).when(player).openInventory(nullable(InventoryView.class));
        doAnswer(call -> { close(player, Reason.PLUGIN); return null; }).when(player).closeInventory();
        doAnswer(call -> { close(player, call.getArgument(0)); return null; })
            .when(player).closeInventory(nullable(Reason.class));
        attachUtilities(player);
    }

    private void attachUtilities(Player player) {
        doAnswer(call -> utility(player, Utility.WORKBENCH, call.getArgument(0), call.getArgument(1)))
            .when(player).openWorkbench(nullable(Location.class), anyBoolean());
        doAnswer(call -> utility(player, Utility.ANVIL, call.getArgument(0), call.getArgument(1)))
            .when(player).openAnvil(nullable(Location.class), anyBoolean());
        doAnswer(call -> utility(player, Utility.ENCHANTING, call.getArgument(0), call.getArgument(1)))
            .when(player).openEnchanting(nullable(Location.class), anyBoolean());
        doAnswer(call -> utility(player, Utility.GRINDSTONE, call.getArgument(0), call.getArgument(1)))
            .when(player).openGrindstone(nullable(Location.class), anyBoolean());
        doAnswer(call -> utility(player, Utility.LOOM, call.getArgument(0), call.getArgument(1)))
            .when(player).openLoom(nullable(Location.class), anyBoolean());
        doAnswer(call -> utility(player, Utility.CARTOGRAPHY, call.getArgument(0), call.getArgument(1)))
            .when(player).openCartographyTable(nullable(Location.class), anyBoolean());
        doAnswer(call -> utility(player, Utility.SMITHING, call.getArgument(0), call.getArgument(1)))
            .when(player).openSmithingTable(nullable(Location.class), anyBoolean());
        doAnswer(call -> utility(player, Utility.STONECUTTER, call.getArgument(0), call.getArgument(1)))
            .when(player).openStonecutter(nullable(Location.class), anyBoolean());
        doAnswer(call -> merchant(player, call.getArgument(0), call.getArgument(1)))
            .when(player).openMerchant(nullable(Merchant.class), anyBoolean());
        doCallRealMethod().when(player).openMerchant(nullable(Villager.class), anyBoolean());
    }

    private enum Utility {
        WORKBENCH(InventoryType.WORKBENCH, MenuType.CRAFTING, Material.CRAFTING_TABLE),
        ANVIL(InventoryType.ANVIL, MenuType.ANVIL, Material.ANVIL),
        ENCHANTING(InventoryType.ENCHANTING, MenuType.ENCHANTMENT, Material.ENCHANTING_TABLE),
        GRINDSTONE(InventoryType.GRINDSTONE, MenuType.GRINDSTONE, Material.GRINDSTONE),
        LOOM(InventoryType.LOOM, MenuType.LOOM, Material.LOOM),
        CARTOGRAPHY(InventoryType.CARTOGRAPHY, MenuType.CARTOGRAPHY_TABLE, Material.CARTOGRAPHY_TABLE),
        SMITHING(InventoryType.SMITHING, MenuType.SMITHING, Material.SMITHING_TABLE),
        STONECUTTER(InventoryType.STONECUTTER, MenuType.STONECUTTER, Material.STONECUTTER);

        final InventoryType type;
        final MenuType menuType;
        final Material block;

        Utility(InventoryType type, MenuType menuType, Material block) {
            this.type = type;
            this.menuType = menuType;
            this.block = block;
        }

        boolean matches(Material material) {
            return material == block || this == ANVIL
                && (material == Material.CHIPPED_ANVIL || material == Material.DAMAGED_ANVIL);
        }
    }

    private InventoryView utility(Player player, Utility utility, Location location, boolean force) {
        if (!force) {
            var at = location == null ? player.getLocation() : location;
            if (at == null || at.getWorld() == null || !utility.matches(at.getBlock().getType())) return null;
        }
        var inventory = new CraftInventoryCustom(player, utility.type);
        return openUtility(new View(0, player, inventory, utility.type.defaultTitle(), utility.menuType));
    }

    private static final class MerchantTop extends CraftInventoryCustom implements MerchantInventory {
        private final Merchant merchant;

        MerchantTop(Player player, Merchant merchant) {
            super(player, InventoryType.MERCHANT);
            this.merchant = merchant;
        }

        @Override public Merchant getMerchant() { return merchant; }
        @Override public int getSelectedRecipeIndex() { return -1; }
        @Override public MerchantRecipe getSelectedRecipe() { return null; }
    }

    private static final class TradeView extends View implements MerchantView {
        TradeView(Player player, Merchant merchant) {
            super(0, player, new MerchantTop(player, merchant), InventoryType.MERCHANT.defaultTitle(), MenuType.MERCHANT);
        }

        @Override public MerchantInventory getTopInventory() { return (MerchantInventory) top; }
        @Override public Merchant getMerchant() { return getTopInventory().getMerchant(); }
        @Override public void updateRecipes() {}
    }

    private InventoryView merchant(Player player, Merchant merchant, boolean force) {
        Objects.requireNonNull(merchant, "merchant");
        for (var view : active.values()) {
            if (!(view instanceof TradeView trade) || trade.getMerchant() != merchant || view.player == player) continue;
            if (!force || !host.ownsEntity(view.player)) return null;
            close(view.player, Reason.OPEN_NEW);
        }
        return openUtility(new TradeView(player, merchant));
    }

    private InventoryView openUtility(View view) {
        requireOwner(view.player);
        int id = view.player.getEntityId();
        if (!closePrevious(view.player) || callOpen(view) == null) return null;
        if (active.putIfAbsent(id, view) != null) return null;
        view.menus = this;
        if (view.player instanceof org.bukkit.craftbukkit.entity.CraftHumanEntity viewer) {
            var inventory = ((CraftInventory) view.top).getInventory();
            synchronized (inventory) {
                inventory.onOpen(viewer);
            }
        }
        return view;
    }

    private void requireOwner(Player player) {
        if (!host.ownsEntity(player)) throw new IllegalStateException("Not on player owner");
    }

    record Layout(int kind, int size, MenuType menu) {}

    static Layout layout(Inventory inventory) {
        var type = inventory.getType();
        int size = inventory.getSize();
        if (type == InventoryType.CHEST || type == InventoryType.BARREL || type == InventoryType.ENDER_CHEST) {
            var menu = switch (size) {
                case 9 -> MenuType.GENERIC_9X1;
                case 18 -> MenuType.GENERIC_9X2;
                case 27 -> MenuType.GENERIC_9X3;
                case 36 -> MenuType.GENERIC_9X4;
                case 45 -> MenuType.GENERIC_9X5;
                case 54 -> MenuType.GENERIC_9X6;
                default -> throw new IllegalArgumentException("Unsupported custom inventory size " + size);
            };
            return new Layout(0, size, menu);
        }
        int kind = switch (type) {
            case HOPPER -> 1;
            case DISPENSER, DROPPER -> 2;
            case FURNACE -> 3;
            case BLAST_FURNACE -> 4;
            case SMOKER -> 5;
            case WORKBENCH -> 6;
            case BREWING -> 7;
            case ENCHANTING -> 8;
            case ANVIL -> 9;
            case GRINDSTONE -> 10;
            case LOOM -> 11;
            case STONECUTTER -> 12;
            case CARTOGRAPHY -> 13;
            case SMITHING, SMITHING_NEW -> 14;
            case BEACON -> 15;
            case MERCHANT -> 16;
            case LECTERN -> 17;
            case SHULKER_BOX -> 18;
            case CRAFTER -> 19;
            case PLAYER -> 20;
            default -> throw new IllegalArgumentException("Unsupported custom inventory type " + type);
        };
        int expectedSize = switch (kind) {
            case 1, 7 -> 5;
            case 2, 19 -> 9;
            case 3, 4, 5, 9, 10, 13, 16 -> 3;
            case 6 -> 10;
            case 8, 12 -> 2;
            case 11, 14 -> 4;
            case 15, 17 -> 1;
            case 18 -> 27;
            case 20 -> 43;
            default -> throw new AssertionError(kind);
        };
        if (size != expectedSize) throw new IllegalArgumentException("Unsupported custom inventory size " + size);
        return new Layout(kind, kind == 20 ? 36 : size, type.getMenuType());
    }

    private InventoryView open(Player player, Inventory inventory) {
        Preconditions.checkArgument(inventory != null, "Inventory cannot be null");
        requireOwner(player);
        var layout = layout(inventory);
        int id = player.getEntityId();
        if (!closePrevious(player)) return null;
        var title = inventory.getType().defaultTitle();
        if (inventory instanceof CraftInventoryCustom custom) {
            title = custom.title();
        } else if (inventory instanceof CraftInventory craft && craft.getInventory() instanceof net.minecraft.world.Nameable named) {
            title = PaperAdventure.asAdventure(named.getDisplayName());
        }
        int token = tokens.updateAndGet(value -> value == Integer.MAX_VALUE ? 1 : value + 1);
        var view = new View(token, player, inventory, title, layout.menu());
        view.menus = this;
        var event = callOpen(view);
        if (event == null) return null;

        var output = buffer();
        try {
            var windowTitle = event.titleOverride() == null ? title : event.titleOverride();
            ComponentSerialization.TRUSTED_STREAM_CODEC.encode(output, PaperAdventure.asVanilla(windowTitle));
            view.published = contents(inventory, layout.size());
            output.writeBytes(view.published);
            if (host.api.openMenu(id, token, layout.kind(), layout.size(), bytes(output), callback) != 1) {
                throw new IllegalStateException("Live custom menu open was rejected");
            }
        } finally {
            output.release();
        }
        if (active.putIfAbsent(id, view) == null) {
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
        closeView(current(player), reason);
    }

    private boolean closeView(View view, Reason reason) {
        requireOwner(view.player);
        int id = view.player.getEntityId();
        if (view.closing || view.token == 0 && view instanceof NativeView) return false;
        if (view instanceof NativeView nativeView) {
            if (active.containsKey(id)) return false;
            var state = snapshot(view.player, false);
            if (state == null || state.token != view.token || state.window != nativeView.window) return false;
            nativeView.refresh(state);
        } else if (active.get(id) != view) return false;
        if (view.token != 0 && host.api.closeMenu(id, view.token) != 1) return false;
        fireClose(view, reason);
        return true;
    }

    private void fireClose(View view, Reason reason) {
        if (view.closing) return;
        view.closing = true;
        var before = dispatchView.get();
        dispatchView.set(view);
        try {
            new InventoryCloseEvent(view, reason).callEvent();
        } finally {
            dispatchView.set(before);
            if (view instanceof NativeView) external.remove(view.player.getEntityId(), view);
            else if (view.getTopInventory() instanceof CraftInventory craft
                && view.player instanceof org.bukkit.craftbukkit.entity.CraftHumanEntity viewer) {
                synchronized (craft.getInventory()) {
                    craft.getInventory().onClose(viewer);
                }
            }
            active.remove(view.player.getEntityId(), view);
        }
    }

    InventoryView disconnect(Player player) {
        var state = snapshot(player, false);
        var view = active.get(player.getEntityId());
        if (view != null) fireClose(view, Reason.DISCONNECT);
        return state != null && state.window == 0 ? nativeView(player, state) : null;
    }

    void detach(Player player) {
        personal.remove(player.getEntityId());
        external.remove(player.getEntityId());
        active.remove(player.getEntityId());
    }

    private static RegistryFriendlyByteBuf buffer() {
        return new RegistryFriendlyByteBuf(Unpooled.buffer(128, LIMIT), CraftRegistry.getMinecraftRegistry());
    }

    private static byte[] bytes(RegistryFriendlyByteBuf buffer) {
        byte[] bytes = new byte[buffer.writerIndex()];
        buffer.getBytes(0, bytes);
        return bytes;
    }

    private static byte[] contents(Inventory inventory, int size) {
        var payload = buffer();
        var stack = buffer();
        try {
            synchronized (inventory) {
                var items = inventory.getContents();
                for (int slot = 0; slot < size; slot++) {
                    writeDelimitedStack(payload, stack, items[slot]);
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
            if (action >= NATIVE_CLICK) return nativeAction(player, action, input);
            var view = active.get(player.getEntityId());
            int token = input.readInt();
            if (view == null || view.token != token) return null;
            return switch (action) {
                case PULL -> {
                    var contents = contents(view.top, view.visibleTopSize());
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
        return callClick(view, slot, button, mode, current, dragging);
    }

    private byte[] nativeAction(Player player, int action, RegistryFriendlyByteBuf input) {
        int id = player.getEntityId();
        var state = snapshot(player, false);
        if (state == null) return DENY;
        NativeView view;
        if (action == CREATIVE_SLOT) {
            // Creative assignments always target inventoryMenu, even with a container open.
            view = personal.get(id);
            if (state.window == 0) view.refresh(state);
        } else {
            long window = action == NATIVE_CLICK ? input.readLong() : input.readInt();
            if (state.window != window || state.token >= 0 || (state.flags & PLUGIN_CLOSED) != 0
                || active.containsKey(id)) return DENY;
            view = nativeView(player, state);
        }
        var before = dispatchView.get();
        var previous = preClick.get();
        dispatchView.set(view);
        preClick.remove();
        try {
            if (action == NATIVE_DRAG) return drag(view, input);
            int slot = input.readInt();
            if (slot != InventoryView.OUTSIDE && (slot < -1 || slot >= view.countSlots())) return DENY;
            if (action == CREATIVE_SLOT) {
                if (slot != InventoryView.OUTSIDE && slot < 1) return DENY;
                var current = ItemStack.OPTIONAL_STREAM_CODEC.decode(input);
                var next = ItemStack.OPTIONAL_STREAM_CODEC.decode(input);
                if (input.isReadable()) return DENY;
                preClick.set(new PreClick(slot, current));
                var type = slot < 0 ? InventoryType.SlotType.OUTSIDE
                    : slot >= 36 ? InventoryType.SlotType.QUICKBAR
                    : slot >= 5 && slot < 9 ? InventoryType.SlotType.ARMOR : InventoryType.SlotType.CONTAINER;
                var event = new InventoryCreativeEvent(view, type, slot, CraftItemStack.asBukkitCopy(next));
                host.manager.callEvent(event);
                return event.isCancelled() ? DENY : stackReply(event.getCursor());
            }
            int button = input.readByte(), mode = input.readUnsignedByte();
            var current = ItemStack.OPTIONAL_STREAM_CODEC.decode(input);
            view.cursor = ItemStack.OPTIONAL_STREAM_CODEC.decode(input);
            if (input.isReadable() || mode == 5) return DENY;
            // CraftItemEvent is dispatched separately with the resolved recipe.
            if (slot == 0 && !current.isEmpty() && (view.window == 0 || view.getType() == InventoryType.WORKBENCH)) return ALLOW;
            preClick.set(new PreClick(slot, current));
            return callClick(view, slot, button, mode, current, false);
        } finally {
            preClick.set(previous);
            dispatchView.set(before);
        }
    }

    private static byte[] stackReply(org.bukkit.inventory.ItemStack item) {
        var stack = PlayerInventoryView.stackPayload(CraftItemStack.asNMSCopy(item));
        var reply = new byte[stack.length + 1];
        reply[0] = 1;
        System.arraycopy(stack, 0, reply, 1, stack.length);
        return reply;
    }

    private boolean stillOpen(View view) {
        var custom = active.get(view.player.getEntityId());
        return !view.closing && (view instanceof NativeView ? custom == null : custom == view);
    }

    private byte[] callClick(View view, int slot, int button, int mode, ItemStack current, boolean dragging) {
        int writes = view.cursorWrites;
        var details = describe(view, slot, button, mode, current);
        var action = dragging ? InventoryAction.NOTHING : details.action();
        var type = view.getSlotType(slot);
        var event = details.click() == ClickType.NUMBER_KEY
            ? new InventoryClickEvent(view, type, slot, details.click(), action, button)
            : new InventoryClickEvent(view, type, slot, details.click(), action);
        event.setCancelled(view.player.getGameMode() == GameMode.SPECTATOR);
        host.manager.callEvent(event);
        return !event.isCancelled() && view.cursorWrites == writes && stillOpen(view) ? ALLOW : DENY;
    }

    private byte[] drag(View view, RegistryFriendlyByteBuf input) {
        int mode = input.readUnsignedByte();
        if (mode > 1) return DENY;
        var oldCursor = ItemStack.OPTIONAL_STREAM_CODEC.decode(input);
        var cursor = ItemStack.OPTIONAL_STREAM_CODEC.decode(input);
        int size = input.readUnsignedByte();
        int bound = view.countSlots();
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
        int writes = view.cursorWrites;
        try {
            host.manager.callEvent(event);
            if (view.cursorWrites != writes || event.isCancelled() || !stillOpen(view)) return DENY;
            return stackReply(event.getCursor());
        } finally {
            if (view.cursorWrites == writes) view.cursor = oldCursor;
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
