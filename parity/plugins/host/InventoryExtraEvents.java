import java.nio.ByteBuffer;
import java.nio.charset.StandardCharsets;
import java.util.ArrayList;
import java.util.HashMap;
import java.util.List;
import java.util.Map;
import io.netty.buffer.Unpooled;
import net.minecraft.core.registries.Registries;
import net.minecraft.network.RegistryFriendlyByteBuf;
import net.minecraft.world.SimpleContainer;
import net.minecraft.world.inventory.AbstractContainerMenu;
import net.minecraft.world.inventory.MerchantContainer;
import net.minecraft.world.inventory.ResultContainer;
import net.minecraft.world.inventory.TransientCraftingContainer;
import org.bukkit.Bukkit;
import org.bukkit.NamespacedKey;
import org.bukkit.craftbukkit.CraftRegistry;
import org.bukkit.craftbukkit.enchantments.CraftEnchantment;
import org.bukkit.enchantments.Enchantment;
import org.bukkit.World;
import org.bukkit.block.Block;
import org.bukkit.craftbukkit.inventory.*;
import org.bukkit.enchantments.EnchantmentOffer;
import org.bukkit.entity.Player;
import org.bukkit.event.Event;
import org.bukkit.event.HandlerList;
import org.bukkit.event.block.CampfireStartEvent;
import org.bukkit.event.block.BrewingStartEvent;
import io.papermc.paper.event.inventory.ItemCraftedEvent;
import com.destroystokyo.paper.event.inventory.PrepareResultEvent;
import org.bukkit.event.enchantment.EnchantItemEvent;
import org.bukkit.event.enchantment.PrepareItemEnchantEvent;
import org.bukkit.event.inventory.*;
import org.bukkit.inventory.*;
import org.bukkit.inventory.view.AnvilView;
import org.bukkit.inventory.view.EnchantmentView;
import org.bukkit.inventory.view.MerchantView;
import org.bukkit.plugin.PluginManager;

/** Action 255 dispatches inventory proposals and returns cancellations or edited values. */
final class InventoryExtraEvents {
    static final int HEADER = 22;

    private InventoryExtraEvents() {}

    static boolean listening(int sub) {
        HandlerList handlers = switch (sub) {
            case 0 -> InventoryOpenEvent.getHandlerList();
            case 1 -> InventoryCloseEvent.getHandlerList();
            case 2 -> InventoryDragEvent.getHandlerList();
            case 3 -> CraftItemEvent.getHandlerList();
            case 4 -> PrepareItemCraftEvent.getHandlerList();
            case 5 -> PrepareAnvilEvent.getHandlerList();
            case 6 -> PrepareSmithingEvent.getHandlerList();
            case 7 -> PrepareGrindstoneEvent.getHandlerList();
            case 8 -> TradeSelectEvent.getHandlerList();
            case 9 -> PrepareItemEnchantEvent.getHandlerList();
            case 10 -> EnchantItemEvent.getHandlerList();
            case 11 -> FurnaceBurnEvent.getHandlerList();
            case 12 -> FurnaceSmeltEvent.getHandlerList();
            case 13 -> FurnaceStartSmeltEvent.getHandlerList();
            case 14 -> FurnaceExtractEvent.getHandlerList();
            case 15 -> BrewEvent.getHandlerList();
            case 16 -> BrewingStandFuelEvent.getHandlerList();
            case 17 -> CampfireStartEvent.getHandlerList();
            case 19 -> BrewingStartEvent.getHandlerList();
            case 20 -> SmithItemEvent.getHandlerList();
            case 21 -> PrepareResultEvent.getHandlerList();
            case 22 -> ItemCraftedEvent.getHandlerList();
            case 23 -> io.papermc.paper.event.block.BlockLockCheckEvent.getHandlerList();
            default -> null;
        };
        return handlers != null && handlers.getRegisteredListeners().length != 0;
    }

    static boolean needsPlayer(int sub) {
        return sub <= 10 || sub == 14 || sub >= 20;
    }

    static boolean listeningSupplemental(int sub) {
        HandlerList handlers = switch (sub) {
            case 0 -> InventoryCreativeEvent.getHandlerList();
            case 1 -> SmithItemEvent.getHandlerList();
            case 2 -> PrepareResultEvent.getHandlerList();
            case 3 -> ItemCraftedEvent.getHandlerList();
            case 4 -> BrewingStartEvent.getHandlerList();
            default -> null;
        };
        return handlers != null && PaperExtraEvents.listening(handlers);
    }

    static String dispatchSupplemental(LiveHost host, RustWorld level, int id, int sub, ByteBuffer data) {
        if (sub == 4) {
            int x = data.getInt(), y = data.getInt(), z = data.getInt(), duration = data.getInt();
            if (!host.owns(level.world, x >> 4, z >> 4)) return null;
            var event = new BrewingStartEvent(level.world.getBlockAt(x, y, z), suppliedStack(data), duration);
            host.manager.callEvent(event);
            return "duration " + event.getBrewingTime();
        }
        if (!(level.liveEntity(id) instanceof Player player) || !host.ownsEntity(player)) return null;
        if (sub == 3) {
            host.manager.callEvent(new ItemCraftedEvent(player, suppliedStack(data)));
            return "allow";
        }
        var view = player.getOpenInventory();
        if (view == null) return null;
        if (sub == 2) {
            var event = new PrepareResultEvent(view, suppliedStack(data));
            host.manager.callEvent(event);
            return "item " + encodeStack(event.getResult());
        }
        int slot = data.getInt();
        if (slot != -999 && (slot < 0 || slot >= view.countSlots())) return null;
        if (sub == 0) {
            var event = new InventoryCreativeEvent(view, view.getSlotType(slot), slot, suppliedStack(data));
            host.manager.callEvent(event);
            return event.isCancelled() ? "cancel" : "item " + encodeStack(event.getCursor());
        }
        if (sub != 1 || !(view.getTopInventory() instanceof SmithingInventory)) return null;
        var event = new SmithItemEvent(view, view.getSlotType(slot), slot,
            enumValue(ClickType.values(), data.getInt(), ClickType.UNKNOWN),
            enumValue(InventoryAction.values(), data.getInt(), InventoryAction.UNKNOWN));
        host.manager.callEvent(event);
        return PaperExtraEvents.decision(event);
    }

    static ItemStack suppliedStack(ByteBuffer data) {
        byte[] bytes = new byte[data.remaining()];
        data.get(bytes);
        var input = new net.minecraft.network.RegistryFriendlyByteBuf(io.netty.buffer.Unpooled.wrappedBuffer(bytes),
            org.bukkit.craftbukkit.CraftRegistry.getMinecraftRegistry());
        try {
            var stack = net.minecraft.world.item.ItemStack.OPTIONAL_STREAM_CODEC.decode(input);
            if (input.isReadable()) throw new IllegalArgumentException("Trailing item payload");
            return CraftItemStack.asBukkitCopy(stack);
        } finally {
            input.release();
        }
    }

    private static String encodeStack(ItemStack item) {
        var output = new net.minecraft.network.RegistryFriendlyByteBuf(io.netty.buffer.Unpooled.buffer(),
            org.bukkit.craftbukkit.CraftRegistry.getMinecraftRegistry());
        try {
            net.minecraft.world.item.ItemStack.OPTIONAL_STREAM_CODEC.encode(output, CraftItemStack.asNMSCopy(item));
            byte[] bytes = new byte[output.readableBytes()];
            output.readBytes(bytes);
            return java.util.Base64.getEncoder().encodeToString(bytes);
        } finally {
            output.release();
        }
    }

    static String dispatch(PluginManager manager, World world, Player player, byte[] data, int length) {
        var input = ByteBuffer.wrap(data, 0, length);
        int sub = input.get();
        input.get(); // The caller resolves the dimension before constructing Bukkit objects.
        int x = input.getInt(), y = input.getInt(), z = input.getInt();
        int aux1 = input.getInt(), aux2 = input.getInt();
        // The optional key identifies an item, recipe or enchantment according to the subtype.
        String meta = new String(data, HEADER, length - HEADER, StandardCharsets.UTF_8);
        InventoryView view = needsPlayer(sub) ? player.getOpenInventory() : null;
        Block block = sub >= 5 && sub != 8 ? world.getBlockAt(x, y, z) : null;
        Event event = switch (sub) {
            case 1 -> new InventoryCloseEvent(view, switch (aux2) {
                case 1 -> InventoryCloseEvent.Reason.PLAYER;
                case 2 -> InventoryCloseEvent.Reason.PLUGIN;
                case 3 -> InventoryCloseEvent.Reason.UNLOADED;
                case 4 -> InventoryCloseEvent.Reason.OPEN_NEW;
                case 5 -> InventoryCloseEvent.Reason.DEATH;
                case 6 -> InventoryCloseEvent.Reason.CANT_USE;
                default -> InventoryCloseEvent.Reason.UNKNOWN;
            });
            case 2 -> drag(view, aux1, aux2 != 0);
            case 3 -> craft(player, view, aux1, aux2, meta);
            case 8 -> new TradeSelectEvent(view instanceof MerchantView current ? current : new TradeMenuView(player), aux1);
            case 17 -> cook(block, aux2, meta);
            default -> null;
        };
        if (event == null) return "allow";
        manager.callEvent(event);
        return event instanceof org.bukkit.event.Cancellable cancellable && cancellable.isCancelled()
            ? "cancel" : "allow";
    }

    private static InventoryDragEvent drag(InventoryView view, int slot, boolean right) {
        var cursor = view.getCursor();
        var item = slot >= 0 && slot < view.countSlots() ? view.getItem(slot) : null;
        Map<Integer, ItemStack> slots = item == null ? Map.of() : Map.of(slot, item);
        return new InventoryDragEvent(view, cursor, cursor == null ? ItemStack.empty() : cursor, right, slots);
    }

    private static Event craft(Player player, InventoryView view, int aux1, int aux2, String meta) {
        var requested = recipe(meta);
        var inventory = view.getTopInventory() instanceof CraftingInventory current ? current
            : crafting(view, requested, view.getType() == InventoryType.WORKBENCH ? 3 : 2);
        view = withTop(player, view, inventory);
        var recipe = requested == null ? inventory.getRecipe() : requested;
        return new CraftItemEvent(recipe, view, InventoryType.SlotType.RESULT, 0,
            enumValue(ClickType.values(), aux1, ClickType.UNKNOWN),
            enumValue(InventoryAction.values(), aux2, InventoryAction.UNKNOWN));
    }

    private static CraftingInventory crafting(InventoryView view, Recipe recipe, int grid) {
        var menu = new AbstractContainerMenu(null, -1) {
            @Override public InventoryView getBukkitView() { return view; }
            @Override public boolean stillValid(net.minecraft.world.entity.player.Player player) { return true; }
            @Override public net.minecraft.world.item.ItemStack quickMoveStack(net.minecraft.world.entity.player.Player player, int slot) {
                return net.minecraft.world.item.ItemStack.EMPTY;
            }
        };
        var inventory = new CraftInventoryCrafting(new TransientCraftingContainer(menu, grid, grid), new ResultContainer()) {
            @Override public Recipe getRecipe() { return recipe; }
        };
        if (recipe != null) inventory.setResult(recipe.getResult());
        return inventory;
    }

    private static <T> T enumValue(T[] values, int index, T fallback) {
        return index >= 0 && index < values.length ? values[index] : fallback;
    }

    static byte[] enchant(PluginManager manager, World world, Player player, byte[] data, int length) {
        var registry = CraftRegistry.getMinecraftRegistry();
        var holders = registry.lookupOrThrow(Registries.ENCHANTMENT).asHolderIdMap();
        var input = new RegistryFriendlyByteBuf(Unpooled.wrappedBuffer(data, 0, length), registry);
        var output = new RegistryFriendlyByteBuf(Unpooled.buffer(128, PluginMenus.LIMIT), registry);
        try {
            boolean prepare = input.readUnsignedByte() == 9;
            input.skipBytes(1);
            var block = world.getBlockAt(input.readInt(), input.readInt(), input.readInt());
            int value = input.readInt(), button = input.readInt(), seed = input.readInt();
            var offers = new EnchantmentOffer[3];
            int[] costs = new int[3];
            for (int i = 0; i < offers.length; i++) {
                costs[i] = input.readInt();
                int id = input.readInt(), level = input.readInt();
                if (id >= 0) {
                    offers[i] = new EnchantmentOffer(
                        CraftEnchantment.minecraftHolderToBukkit(holders.byIdOrThrow(id)), level, costs[i]);
                }
            }
            var enchantments = new HashMap<Enchantment, Integer>();
            int count = input.readInt();
            for (int i = 0; i < count; i++) {
                var holder = holders.byIdOrThrow(input.readInt());
                enchantments.put(CraftEnchantment.minecraftHolderToBukkit(holder), input.readInt());
            }
            var original = net.minecraft.world.item.ItemStack.OPTIONAL_STREAM_CODEC.decode(input);
            var lapis = net.minecraft.world.item.ItemStack.OPTIONAL_STREAM_CODEC.decode(input);
            if (input.isReadable() || original.isEmpty()) return new byte[]{0};
            var contents = new SimpleContainer(original.copy(), lapis);
            var item = CraftItemStack.asBukkitMirror(contents.getItem(0));
            var view = new EnchantmentMenuView(player, block, contents);
            view.setEnchantmentSeed(seed);
            view.setOffers(offers);
            var initialOffers = offers.clone();
            output.writeByte(2);
            if (prepare) {
                var event = new PrepareItemEnchantEvent(player, view, block, item, offers, value);
                event.setCancelled(!original.isEnchantable());
                manager.callEvent(event);
                if (event.isCancelled()) return new byte[]{0};
                for (int i = 0; i < offers.length; i++) {
                    var offer = event.getOffers()[i];
                    if (offer == null) {
                        output.writeInt(initialOffers[i] == null ? costs[i] : 0).writeInt(-1).writeInt(-1);
                    } else {
                        output.writeInt(offer.getCost());
                        output.writeInt(holders.getId(CraftEnchantment.bukkitToMinecraftHolder(offer.getEnchantment())));
                        output.writeInt(offer.getEnchantmentLevel());
                    }
                }
            } else {
                var hint = offers[button];
                if (hint == null) return new byte[]{0};
                var event = new EnchantItemEvent(player, view, block, item, value, enchantments,
                    hint.getEnchantment(), hint.getEnchantmentLevel(), button);
                manager.callEvent(event);
                if (event.isCancelled() || event.getEnchantsToAdd().isEmpty()) return new byte[]{0};
                output.writeInt(event.getExpLevelCost()).writeInt(event.getEnchantsToAdd().size());
                for (var entry : event.getEnchantsToAdd().entrySet()) {
                    output.writeInt(holders.getId(CraftEnchantment.bukkitToMinecraftHolder(entry.getKey())));
                    output.writeInt(Math.clamp(entry.getValue(), 0, 255));
                }
                var changed = CraftItemStack.asNMSCopy(event.getItem());
                if (changed.isEmpty()) return new byte[]{0};
                if (!net.minecraft.world.item.ItemStack.matches(original, changed)) {
                    output.writeBytes(PlayerInventoryView.stackPayload(changed));
                }
            }
            return io.netty.buffer.ByteBufUtil.getBytes(output);
        } finally {
            input.release();
            output.release();
        }
    }

    private static Event cook(Block block, int duration, String meta) {
        if (!(recipe(meta) instanceof CampfireRecipe recipe)) return null;
        var event = new CampfireStartEvent(block, recipe.getInputChoice().getItemStack(), recipe);
        if (duration > 0) event.setTotalCookTime(duration);
        return event;
    }

    // The player's published menu still contains the pre-click inputs. Build
    // a detached view so listeners can inspect the proposed grid atomically.
    private static Event workstation(Player player, Block block, int sub, int click, int action,
            String meta, int cost, ItemStack[] inputs, ItemStack result) {
        if (sub == 22) return new ItemCraftedEvent(player, result);
        var view = player.getOpenInventory();
        if (sub == 4) {
            var top = crafting(view, recipe(meta), inputs.length == 9 ? 3 : 2);
            top.setMatrix(inputs);
            top.setResult(result);
            return new PrepareItemCraftEvent(top, withTop(player, view, top), click != 0);
        }
        if (sub == 5) {
            var anvil = new AnvilMenuView(player, block);
            anvil.setRepairCost(cost);
            anvil.rename = meta.isEmpty() ? null : meta;
            fill(anvil.getTopInventory(), inputs, result);
            return new PrepareAnvilEvent(anvil, result);
        }
        if (sub == 6 || sub == 20) {
            var top = new CraftInventorySmithing(block.getLocation(), new SimpleContainer(3), new ResultContainer());
            fill(top, inputs, result);
            var smithing = withTop(player, view, top);
            if (sub == 6) return new PrepareSmithingEvent(smithing, result);
            return new SmithItemEvent(smithing, InventoryType.SlotType.RESULT, 3,
                enumValue(ClickType.values(), click, ClickType.UNKNOWN),
                enumValue(InventoryAction.values(), action, InventoryAction.UNKNOWN));
        }
        if (sub == 7) {
            var top = new CraftInventoryGrindstone(new SimpleContainer(2), new ResultContainer());
            fill(top, inputs, result);
            return new PrepareGrindstoneEvent(withTop(player, view, top), result);
        }
        var top = new CraftInventory(new SimpleContainer(inputs.length + 1)) {
            @Override public InventoryType getType() { return view.getType(); }
        };
        fill(top, inputs, result);
        return new PrepareResultEvent(withTop(player, view, top), result);
    }

    private static void fill(Inventory inventory, ItemStack[] inputs, ItemStack result) {
        for (int i = 0; i < inputs.length; i++) inventory.setItem(i, inputs[i]);
        inventory.setItem(inputs.length, result);
    }

    private static byte[] lockCheck(PluginManager manager, Block block, Player player,
                                    net.minecraft.network.RegistryFriendlyByteBuf input) {
        var message = AdventureComponents.read(input);
        var sound = net.kyori.adventure.sound.Sound.sound(org.bukkit.Sound.BLOCK_CHEST_LOCKED,
            net.kyori.adventure.sound.Sound.Source.BLOCK, 1.0F, 1.0F);
        var event = PaperExtraEvents.blockLockCheck(manager, block, player, message, sound);
        if (event == null) return new byte[]{1};
        if (event.getResult() == Event.Result.ALLOW) return new byte[]{2};

        var output = new net.minecraft.network.RegistryFriendlyByteBuf(
            io.netty.buffer.Unpooled.buffer(128, PluginMenus.LIMIT),
            org.bukkit.craftbukkit.CraftRegistry.getMinecraftRegistry());
        try {
            boolean denied = event.getResult() == Event.Result.DENY;
            output.writeByte(denied ? 4 : 3);
            output.writeInt(0);
            if (event.getLockedMessage() != null) {
                net.minecraft.network.chat.ComponentSerialization.TRUSTED_STREAM_CODEC.encode(output,
                    io.papermc.paper.adventure.PaperAdventure.asVanilla(event.getLockedMessage()));
                output.setInt(1, output.writerIndex() - 5);
            }
            var cue = event.getLockedSound();
            if (cue == null) {
                output.writeShort(0);
            } else {
                byte[] name = cue.name().asString().getBytes(StandardCharsets.UTF_8);
                if (name.length > 65535) return null;
                output.writeShort(name.length);
                output.writeBytes(name);
                output.writeByte(io.papermc.paper.adventure.PaperAdventure.asVanilla(cue.source()).ordinal());
                output.writeFloat(cue.volume());
                output.writeFloat(cue.pitch());
            }
            if (!denied && event.isUsingCustomKeyItemStack()) {
                output.writeBytes(PlayerInventoryView.stackPayload(CraftItemStack.asNMSCopy(event.getKeyItem())));
            }
            byte[] reply = new byte[output.readableBytes()];
            output.readBytes(reply);
            return reply;
        } finally {
            output.release();
        }
    }

    // Machines send the actual source and assembled stacks. Reading block state
    // here would expose the previous tick and could reenter the owner transaction.
    static byte[] machine(PluginManager manager, World world, Player player, byte[] data) {
        var input = new net.minecraft.network.RegistryFriendlyByteBuf(io.netty.buffer.Unpooled.wrappedBuffer(data),
            org.bukkit.craftbukkit.CraftRegistry.getMinecraftRegistry());
        try {
            int sub = input.readUnsignedByte();
            input.skipBytes(1);
            var block = world.getBlockAt(input.readInt(), input.readInt(), input.readInt());
            int amount = input.readInt();
            int action = input.readInt();
            if (sub == 23) return lockCheck(manager, block, player, input);
            var meta = input.readCharSequence(input.readInt(), StandardCharsets.UTF_8).toString();
            int value = input.readInt(), total = input.readInt(), flags = input.readUnsignedByte();
            boolean station = sub >= 4 && sub <= 7 || sub >= 20;
            if (station && (total < 0 || total > 9)) throw new IllegalArgumentException("Invalid grid size");
            var source = new ItemStack[station ? total : sub == 15 ? 5 : 1];
            for (int i = 0; i < source.length; i++) {
                source[i] = CraftItemStack.asBukkitCopy(net.minecraft.world.item.ItemStack.OPTIONAL_STREAM_CODEC.decode(input));
            }
            int count = station ? 1 : sub == 15 ? 3 : sub == 12 ? 1 : 0;
            var results = new ArrayList<ItemStack>(count);
            for (int i = 0; i < count; i++) {
                results.add(CraftItemStack.asBukkitCopy(net.minecraft.world.item.ItemStack.OPTIONAL_STREAM_CODEC.decode(input)));
            }
            if (input.isReadable()) throw new IllegalArgumentException("Trailing machine data");
            Event event = switch (sub) {
                case 4, 5, 6, 7, 20, 21, 22 -> workstation(player, block, sub, amount, action, meta, value,
                    source, results.getFirst().isEmpty() ? null : results.getFirst());
                case 11 -> {
                    var burn = new FurnaceBurnEvent(block, source[0], value);
                    burn.setBurning((flags & 2) != 0);
                    burn.setConsumeFuel((flags & 1) != 0);
                    yield burn;
                }
                case 12 -> new FurnaceSmeltEvent(block, source[0], results.getFirst(),
                    recipe(meta) instanceof CookingRecipe<?> cooking ? cooking : null);
                case 13 -> new FurnaceStartSmeltEvent(block, source[0],
                    recipe(meta) instanceof CookingRecipe<?> cooking ? cooking : null, value);
                case 14 -> new FurnaceExtractEvent(player, block, source[0], amount, value);
                case 15 -> {
                    var inventory = new CraftInventoryBrewer(new SimpleContainer(5)) {
                        @Override public InventoryType getType() { return InventoryType.BREWING; }
                        @Override public org.bukkit.Location getLocation() { return block.getLocation(); }
                    };
                    inventory.setContents(source);
                    yield new BrewEvent(block, inventory, results, value);
                }
                case 16 -> {
                    var fuel = new BrewingStandFuelEvent(block, source[0], value);
                    fuel.setConsuming((flags & 1) != 0);
                    yield fuel;
                }
                case 19 -> {
                    var start = new BrewingStartEvent(block, source[0], value);
                    start.setRecipeBrewTime(total);
                    yield start;
                }
                default -> throw new IllegalArgumentException("Unknown machine event");
            };
            manager.callEvent(event);
            if (event instanceof org.bukkit.event.Cancellable cancellable && cancellable.isCancelled()) return new byte[]{0};
            switch (event) {
                case PrepareItemCraftEvent craft -> results.set(0, craft.getInventory().getResult());
                case PrepareResultEvent prepare -> {
                    results.set(0, prepare.getResult());
                    if (prepare.getView() instanceof AnvilView anvil) value = anvil.getRepairCost();
                }
                case SmithItemEvent smith -> results.set(0, smith.getCurrentItem());
                case ItemCraftedEvent crafted -> { return new byte[]{1}; }
                case FurnaceBurnEvent burn -> {
                    value = burn.getBurnTime();
                    flags = (burn.willConsumeFuel() ? 1 : 0) | (burn.isBurning() ? 2 : 0);
                }
                case FurnaceSmeltEvent smelt -> results.set(0, smelt.getResult());
                case FurnaceStartSmeltEvent start -> value = start.getTotalCookTime();
                case FurnaceExtractEvent extract -> value = extract.getExpToDrop();
                case BrewingStandFuelEvent fuel -> {
                    value = fuel.getFuelPower();
                    flags = fuel.isConsuming() ? 1 : 0;
                }
                case BrewingStartEvent start -> {
                    value = start.getBrewingTime();
                    total = start.getRecipeBrewTime();
                }
                default -> {} // BrewEvent edits the supplied list directly.
            }
            var reply = new java.io.ByteArrayOutputStream();
            reply.writeBytes(ByteBuffer.allocate(10).put((byte) 2).putInt(value).putInt(total).put((byte) flags).array());
            for (int i = 0; i < count; i++) {
                var stack = i < results.size() ? results.get(i) : null;
                reply.writeBytes(PlayerInventoryView.stackPayload(CraftItemStack.asNMSCopy(stack)));
            }
            return reply.toByteArray();
        } finally {
            input.release();
        }
    }

    private static Recipe recipe(String meta) {
        if (meta.isEmpty()) return null;
        var key = NamespacedKey.fromString(meta);
        return key == null ? null : Bukkit.getRecipe(key);
    }

    private static InventoryView withTop(Player player, InventoryView view, Inventory inventory) {
        return inventory == view.getTopInventory() ? view : new PluginMenus.View(0, player, inventory, view.title());
    }

    private static final class AnvilMenuView extends PluginMenus.View implements AnvilView {
        private int repairCost, materialCost, maximumCost = 40;
        private boolean bypass;
        private String rename;

        AnvilMenuView(Player player, Block block) {
            super(0, player, new CraftInventoryAnvil(block.getLocation(), new SimpleContainer(2), new ResultContainer()),
                InventoryType.ANVIL.defaultTitle());
        }

        @Override public AnvilInventory getTopInventory() { return (AnvilInventory) super.getTopInventory(); }
        @Override public String getRenameText() { return rename; }
        @Override public int getRepairItemCountCost() { return materialCost; }
        @Override public int getRepairCost() { return repairCost; }
        @Override public int getMaximumRepairCost() { return maximumCost; }
        @Override public void setRepairItemCountCost(int value) { materialCost = value; }
        @Override public void setRepairCost(int value) { repairCost = value; }
        @Override public void setMaximumRepairCost(int value) { maximumCost = value; }
        @Override public boolean bypassesEnchantmentLevelRestriction() { return bypass; }
        @Override public void bypassEnchantmentLevelRestriction(boolean value) { bypass = value; }
    }

    private static final class EnchantmentMenuView extends PluginMenus.View implements EnchantmentView {
        private EnchantmentOffer[] offers = new EnchantmentOffer[3];
        private int seed;

        EnchantmentMenuView(Player player, Block block, SimpleContainer contents) {
            super(0, player, new CraftInventoryEnchanting(contents) {
                @Override public org.bukkit.Location getLocation() { return block.getLocation(); }
            }, player.getOpenInventory() == null ? InventoryType.ENCHANTING.defaultTitle() : player.getOpenInventory().title(),
                MenuType.ENCHANTMENT);
        }

        @Override public EnchantingInventory getTopInventory() { return (EnchantingInventory) super.getTopInventory(); }
        @Override public int getEnchantmentSeed() { return seed; }
        @Override public void setEnchantmentSeed(int value) { seed = value; }
        @Override public EnchantmentOffer[] getOffers() { return offers.clone(); }
        @Override public void setOffers(EnchantmentOffer[] value) {
            if (value.length != 3) throw new IllegalArgumentException("Expected three enchantment offers");
            offers = value.clone();
        }
    }

    private static final class TradeMenuView extends PluginMenus.View implements MerchantView {
        TradeMenuView(Player player) {
            this(player, new CraftMerchantCustom().getMerchant());
        }

        private TradeMenuView(Player player, net.minecraft.world.item.trading.Merchant merchant) {
            super(0, player, new CraftInventoryMerchant(merchant, new MerchantContainer(merchant)),
                InventoryType.MERCHANT.defaultTitle());
        }

        @Override public MerchantInventory getTopInventory() { return (MerchantInventory) super.getTopInventory(); }
        @Override public Merchant getMerchant() { return getTopInventory().getMerchant(); }
        @Override public void updateRecipes() {}
    }
}
