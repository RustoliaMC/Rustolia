import com.google.common.base.Preconditions;
import io.papermc.paper.event.player.PlayerItemCooldownEvent;
import io.papermc.paper.event.player.PlayerItemGroupCooldownEvent;
import io.netty.buffer.Unpooled;
import java.lang.foreign.Arena;
import java.lang.foreign.FunctionDescriptor;
import java.lang.foreign.Linker;
import java.lang.foreign.MemoryLayout;
import java.lang.foreign.MemorySegment;
import java.lang.foreign.SegmentAllocator;
import java.lang.foreign.SymbolLookup;
import java.lang.invoke.MethodHandle;
import java.lang.reflect.InvocationTargetException;
import java.lang.reflect.Proxy;
import java.nio.ByteBuffer;
import java.io.ByteArrayOutputStream;
import java.util.ListIterator;
import java.util.NoSuchElementException;
import java.util.List;
import java.util.HashMap;
import net.minecraft.core.component.DataComponentType;
import net.minecraft.network.FriendlyByteBuf;
import net.minecraft.network.RegistryFriendlyByteBuf;
import net.minecraft.network.codec.ByteBufCodecs;
import net.minecraft.world.entity.EntityEquipment;
import net.minecraft.world.entity.player.Inventory;
import net.minecraft.world.item.Item;
import net.minecraft.world.item.ItemStack;
import net.minecraft.world.item.ItemCooldowns;
import net.kyori.adventure.key.Key;
import org.bukkit.Material;
import org.bukkit.craftbukkit.inventory.CraftItemType;
import org.bukkit.craftbukkit.util.CraftNamespacedKey;
import io.papermc.paper.adventure.PaperAdventure;
import org.bukkit.craftbukkit.CraftRegistry;
import org.bukkit.craftbukkit.inventory.CraftInventoryPlayer;
import org.bukkit.craftbukkit.inventory.CraftItemStack;
import org.bukkit.entity.Player;
import org.bukkit.event.inventory.InventoryType;
import org.bukkit.inventory.EquipmentSlot;
import org.bukkit.inventory.PlayerInventory;

import static java.lang.foreign.ValueLayout.*;
import static org.mockito.Mockito.*;

/** Each read uses a single immutable native snapshot. Only detached item
 * copies cross into Java. Mutators cannot implicitly discard game state. */
final class PlayerInventoryView {
    private final MethodHandle query, read, word, edit, mend;
    private final RustApiBridge api;
    private static final int SIZE = Inventory.INVENTORY_SIZE + Inventory.EQUIPMENT_SLOT_MAPPING.size();

    PlayerInventoryView(SymbolLookup symbols, RustApiBridge api) {
        this.api = api;
        var layout = MemoryLayout.structLayout(JAVA_FLOAT, JAVA_INT, JAVA_FLOAT, JAVA_FLOAT,
            JAVA_FLOAT, JAVA_FLOAT, JAVA_INT, JAVA_INT, JAVA_INT, JAVA_INT, JAVA_INT, JAVA_FLOAT, JAVA_INT);
        var linker = Linker.nativeLinker();
        mend = linker.downcallHandle(symbols.findOrThrow("rustolia_live_mend"),
            FunctionDescriptor.of(JAVA_INT, JAVA_INT, JAVA_INT, JAVA_INT));
        edit = linker.downcallHandle(symbols.findOrThrow("rustolia_live_edit_experience"),
            FunctionDescriptor.of(JAVA_INT, JAVA_INT, JAVA_INT, JAVA_INT));
        query = linker.downcallHandle(symbols.findOrThrow("rustolia_live_player_status"),
            FunctionDescriptor.of(layout, JAVA_INT));
        read = linker.downcallHandle(symbols.findOrThrow("rustolia_live_inventory"),
            FunctionDescriptor.of(JAVA_INT, JAVA_INT, JAVA_INT, JAVA_INT));
        word = linker.downcallHandle(symbols.findOrThrow("rustolia_live_inventory_word"),
            FunctionDescriptor.of(JAVA_LONG, JAVA_INT));
    }

    private record Status(float health, int food, float saturation, float exhaustion, float fallDistance,
            float progress, int level, int total, int needed, int seed, int selected, float maxHealth, int cooldown) {
        // CraftPlayer distinguishes earned XP from points implied by
        // current progress. Spending levels changes only the latter.
        int points() {
            double n = level;
            int base = (int) (level <= 16 ? n * n + 6 * n
                : level <= 31 ? 2.5 * n * n - 40.5 * n + 360
                : 4.5 * n * n - 162.5 * n + 2220);
            return base + Math.round(needed * progress);
        }
    }

    private Status status(int id) throws Throwable {
        try (var arena = Arena.ofConfined()) {
            var s = (MemorySegment) query.invokeExact((SegmentAllocator) arena, id);
            int selected = s.get(JAVA_INT, 40);
            if (selected < 0) throw new IllegalStateException("No player status for " + id);
            return new Status(s.get(JAVA_FLOAT, 0), s.get(JAVA_INT, 4), s.get(JAVA_FLOAT, 8),
                s.get(JAVA_FLOAT, 12), s.get(JAVA_FLOAT, 16), s.get(JAVA_FLOAT, 20),
                s.get(JAVA_INT, 24), s.get(JAVA_INT, 28), s.get(JAVA_INT, 32),
                s.get(JAVA_INT, 36), selected, s.get(JAVA_FLOAT, 44), s.get(JAVA_INT, 48));
        }
    }

    // No owner is needed for these read operations. Player-specific queries
    // are handled separately.
    private CraftInventoryPlayer fetch(int id, int start, int count) throws Throwable {
        int length = (int) read.invokeExact(id, start, count);
        if (length < count || length > count * PluginMenus.LIMIT) throw new IllegalStateException("No inventory for " + id);
        var bytes = ByteBuffer.allocate((length + 7) & ~7);
        for (int i = 0; i < length; i += 8) bytes.putLong((long) word.invokeExact(i));
        var buffer = new RegistryFriendlyByteBuf(Unpooled.wrappedBuffer(bytes.array(), 0, length),
            CraftRegistry.getMinecraftRegistry());
        try {
            var inventory = new Inventory(null, new EntityEquipment());
            // For the selected stack alone, put the result in local slot 0.
            for (int i = 0; i < count; i++) {
                inventory.setItem(Math.max(start, 0) + i, ItemStack.OPTIONAL_STREAM_CODEC.decode(buffer));
            }
            if (buffer.isReadable()) throw new IllegalStateException("Extra inventory bytes");
            return new CraftInventoryPlayer(inventory) {
                @Override public void setItem(int slot, org.bukkit.inventory.ItemStack item) {
                    // The snapshot has no ServerPlayer or connection.
                    inventory.setItem(slot, CraftItemStack.asNMSCopy(item));
                }
            };
        } finally {
            buffer.release();
        }
    }

    private int writeSlot(int held, Object slot) {
        if (slot instanceof Integer index) {
            if (index < 0 || index >= SIZE) throw new ArrayIndexOutOfBoundsException(index);
            return index;
        }
        Preconditions.checkArgument(slot != null, "slot must not be null");
        return switch ((EquipmentSlot) slot) {
            case HAND -> held;
            case OFF_HAND -> 40;
            case FEET -> 36;
            case LEGS -> 37;
            case CHEST -> 38;
            case HEAD -> 39;
            case BODY -> 41;
            case SADDLE -> 42;
        };
    }

    static byte[] stackPayload(ItemStack stack) {
        var body = new RegistryFriendlyByteBuf(Unpooled.buffer(128, PluginMenus.LIMIT),
            CraftRegistry.getMinecraftRegistry());
        var payload = new FriendlyByteBuf(Unpooled.buffer(128, PluginMenus.LIMIT));
        try {
            // Match PluginMenus' delimited stack format and bypass Paper's packet-level item sanitizer.
            body.writeVarInt(stack.getCount());
            if (!stack.isEmpty()) {
                Item.STREAM_CODEC.encode(body, stack.typeHolder());
                var patch = stack.getComponentsPatch().split();
                body.writeVarInt(patch.added().size());
                body.writeVarInt(patch.removed().size());
                for (var type : patch.added().keySet()) writeComponent(body, stack, type);
                for (var type : patch.removed()) DataComponentType.STREAM_CODEC.encode(body, type);
            }
            payload.writeVarInt(body.readableBytes());
            payload.writeBytes(body);
            byte[] bytes = new byte[payload.readableBytes()];
            payload.readBytes(bytes);
            return bytes;
        } catch (IndexOutOfBoundsException failure) {
            throw new IllegalArgumentException("Live item stack exceeds the bridge limit", failure);
        } finally {
            body.release();
            payload.release();
        }
    }

    private static <T> void writeComponent(RegistryFriendlyByteBuf body, ItemStack stack, DataComponentType<T> type) {
        DataComponentType.STREAM_CODEC.encode(body, type);
        net.minecraft.network.codec.StreamCodec<RegistryFriendlyByteBuf, T> codec = type.streamCodec().cast();
        codec.apply(ByteBufCodecs.registryFriendlyLengthPrefixed(PluginMenus.LIMIT)).encode(body, stack.get(type));
    }

    private static ListIterator<org.bukkit.inventory.ItemStack> iterator(PlayerInventory inventory, int index) {
        int start = index < 0 ? SIZE + index + 1 : index;
        if (start < 0 || start > SIZE) throw new IndexOutOfBoundsException(index);
        return new ListIterator<>() {
            private int cursor = start;
            private int last = -1;
            public boolean hasNext() { return cursor < SIZE; }
            public boolean hasPrevious() { return cursor > 0; }
            public int nextIndex() { return cursor; }
            public int previousIndex() { return cursor - 1; }
            public org.bukkit.inventory.ItemStack next() {
                if (!hasNext()) throw new NoSuchElementException();
                return inventory.getItem(last = cursor++);
            }
            public org.bukkit.inventory.ItemStack previous() {
                if (!hasPrevious()) throw new NoSuchElementException();
                return inventory.getItem(last = --cursor);
            }
            public void set(org.bukkit.inventory.ItemStack stack) {
                if (last < 0) throw new IllegalStateException("No current item");
                inventory.setItem(last, stack);
            }
            public void add(org.bukkit.inventory.ItemStack stack) { throw new UnsupportedOperationException(); }
            public void remove() { throw new UnsupportedOperationException(); }
        };
    }

    private Object editContents(Player player, int id, java.lang.reflect.Method method, Object[] args,
            int maxStackSize, boolean equipmentOnly) throws Throwable {
        if (method.getName().equals("setContents")) {
            var items = (org.bukkit.inventory.ItemStack[]) args[0];
            Preconditions.checkArgument(items != null && items.length <= SIZE, "Expected at most %s items", SIZE);
        }
        if (method.getName().equals("addItem") && maxStackSize == 0) {
            // CraftInventory's splitting loop cannot make progress at zero capacity.
            var items = (org.bukkit.inventory.ItemStack[]) args[0];
            Preconditions.checkArgument(items != null, "items cannot be null");
            var leftovers = new HashMap<Integer, org.bukkit.inventory.ItemStack>();
            for (int i = 0; i < items.length; i++) {
                Preconditions.checkArgument(items[i] != null, "ItemStack cannot be null");
                leftovers.put(i, items[i]);
            }
            return leftovers;
        }
        var snapshot = fetch(id, 0, SIZE);
        snapshot.setMaxStackSize(maxStackSize);
        var inventory = snapshot.getInventory();
        var before = new ItemStack[SIZE];
        for (int slot = 0; slot < SIZE; slot++) before[slot] = inventory.getItem(slot).copy();
        Object result = null;
        if (equipmentOnly && method.getName().equals("clear")) {
            snapshot.clear(player.getInventory().getHeldItemSlot());
            for (int slot = Inventory.INVENTORY_SIZE; slot < SIZE; slot++) snapshot.clear(slot);
        } else {
            try {
                result = method.invoke(snapshot, args);
            } catch (InvocationTargetException error) {
                throw error.getCause();
            }
        }
        long slots = 0;
        var payload = new ByteArrayOutputStream();
        for (int slot = 0; slot < SIZE; slot++) {
            var after = inventory.getItem(slot);
            if (ItemStack.matches(before[slot], after)) continue;
            slots |= 1L << slot;
            payload.writeBytes(stackPayload(after));
        }
        if (slots != 0) api.setStacks(id, slots, false, payload.toByteArray());
        return result;
    }

    private <T> T view(Class<T> type, Player player, LiveHost host, int id) {
        boolean equipmentOnly = type == org.bukkit.inventory.EntityEquipment.class;
        var maxStackSize = new java.util.concurrent.atomic.AtomicInteger(net.minecraft.world.Container.MAX_STACK);
        return type.cast(Proxy.newProxyInstance(type.getClassLoader(), new Class<?>[]{type},
            (proxy, method, args) -> switch (method.getName()) {
                case "hashCode" -> System.identityHashCode(proxy);
                case "equals" -> proxy == args[0];
                case "toString" -> "PlayerInventory[" + id + "]";
                case "getHolder" -> player;
                case "getSize" -> SIZE;
                case "getType" -> InventoryType.PLAYER;
                case "getMaxStackSize" -> maxStackSize.get();
                case "setMaxStackSize" -> {
                    Preconditions.checkArgument((int) args[0] >= 0, "Negative maximum stack size");
                    maxStackSize.set((int) args[0]);
                    yield null;
                }
                case "getViewers" -> player.isOnline() ? List.of(player) : List.of();
                case "close" -> {
                    if (!player.isOnline()) yield 0;
                    player.closeInventory();
                    yield 1;
                }
                case "getLocation" -> player.getLocation();
                case "getHeldItemSlot" -> status(id).selected();
                case "setHeldItemSlot" -> {
                    int slot = (int) args[0];
                    Preconditions.checkArgument(slot >= 0 && slot < 9, "Slot must be between 0 and 8");
                    requireOwner(host, player);
                    api.selectSlot(id, slot);
                    yield null;
                }
                case "getItemInMainHand", "getItemInHand" -> fetch(id, -1, 1).getItemInMainHand();
                case "getItemInOffHand" -> fetch(id, 40, 1).getItemInOffHand();
                case "getBoots" -> fetch(id, 36, 1).getBoots();
                case "getLeggings" -> fetch(id, 37, 1).getLeggings();
                case "getChestplate" -> fetch(id, 38, 1).getChestplate();
                case "getHelmet" -> fetch(id, 39, 1).getHelmet();
                case "getItem" -> {
                    if (args[0] instanceof Integer slot) {
                        if (slot >= SIZE) yield null;
                        if (slot < 0) throw new IndexOutOfBoundsException(slot);
                        yield fetch(id, slot, 1).getItem(slot);
                    }
                    var slot = (EquipmentSlot) args[0];
                    yield fetch(id, writeSlot(-1, slot), 1).getItem(slot);
                }
                case "setItem", "clear", "setItemInMainHand", "setItemInHand", "setItemInOffHand",
                     "setBoots", "setLeggings", "setChestplate", "setHelmet" -> {
                    String name = method.getName();
                    int supportedArgs = name.equals("setItem") ? 2 : 1;
                    requireOwner(host, player);
                    if (name.equals("clear") && args == null) {
                        yield editContents(player, id, method, args, maxStackSize.get(), equipmentOnly);
                    }
                    boolean silent = args.length > supportedArgs && (boolean) args[supportedArgs];
                    int slot = switch (name) {
                        case "setItem", "clear" -> writeSlot(args[0] == EquipmentSlot.HAND ? status(id).selected() : -1, args[0]);
                        case "setItemInMainHand", "setItemInHand" -> status(id).selected();
                        case "setItemInOffHand" -> 40;
                        case "setBoots" -> 36;
                        case "setLeggings" -> 37;
                        case "setChestplate" -> 38;
                        case "setHelmet" -> 39;
                        default -> throw new AssertionError(name);
                    };
                    var stack = name.equals("clear") ? null : (org.bukkit.inventory.ItemStack) args[supportedArgs - 1];
                    api.setStacks(id, 1L << slot, silent, stackPayload(CraftItemStack.asNMSCopy(stack)));
                    yield null;
                }
                case "setContents", "setStorageContents", "setArmorContents", "setExtraContents", "addItem",
                     "remove", "removeItem", "removeItemAnySlot" -> {
                    requireOwner(host, player);
                    yield editContents(player, id, method, args, maxStackSize.get(), equipmentOnly);
                }
                case "getContents" -> fetch(id, 0, SIZE).getContents();
                case "getArmorContents" -> fetch(id, 36, 4).getArmorContents();
                case "getExtraContents" -> fetch(id, 40, 3).getExtraContents();
                case "isEmpty" -> fetch(id, 0, SIZE).isEmpty();
                case "iterator" -> iterator((PlayerInventory) proxy, args == null ? 0 : (int) args[0]);
                case "forEach", "spliterator" -> java.lang.reflect.InvocationHandler.invokeDefault(proxy, method, args);
                case "getStorageContents", "contains", "containsAtLeast", "first", "firstEmpty", "all" -> {
                    try {
                        yield method.invoke(fetch(id, 0, Inventory.INVENTORY_SIZE), args);
                    } catch (InvocationTargetException e) {
                        throw e.getCause();
                    }
                }
                default -> {
                    if (method.getName().endsWith("DropChance") && method.getName().startsWith("get")) {
                        if (args != null) Preconditions.checkArgument(args[0] != null, "slot must not be null");
                        yield 1.0f;
                    }
                    throw new UnsupportedOperationException(method.toString());
                }
            }));
    }

    private static void requireOwner(LiveHost host, Player player) {
        if (!host.ownsEntity(player)) throw new IllegalStateException("Not on player owner");
    }

    private int mend(LiveHost host, Player player, int amount) throws Throwable {
        if (!host.ownsEntity(player)) throw new IllegalStateException("Not on player owner");
        int id = player.getEntityId();
        // The number of eligible equipment slots divides 60 for every
        // possible number of candidates, from one through six.
        int roll = java.util.concurrent.ThreadLocalRandom.current().nextInt(60);
        int slot = (int) mend.invokeExact(id, -1, roll);
        if (slot < 0) return amount;
        boolean finish = false;
        try {
            var stack = CraftItemStack.asNMSCopy(fetch(id, slot, 1).getItem(slot));
            if (stack.isEmpty()) return amount;
            int possible = (int) (amount * 2.0F);
            int repair = Math.min(possible, stack.getDamageValue());
            int cost = repair > 0 ? repair * amount / possible : possible;
            var change = ExperienceEvents.pluginMend(player, stack, slot, amount, repair, cost);
            if (change == null) return amount;
            finish = true;
            return (int) mend.invokeExact(id, slot, change.intValue()) == 1 ? amount - cost : amount;
        } finally {
            if (!finish) {
                int discarded = (int) mend.invokeExact(id, -2, 0);
            }
        }
    }

    private Void experience(int id, int kind, int value) throws Throwable {
        if (kind >= 1 && kind <= 3 && value < 0) throw new IllegalArgumentException("Negative experience");
        int status = (int) edit.invokeExact(id, kind, value);
        if (status == -2) throw new IllegalStateException("Not on player owner");
        if (status == -3) throw new IllegalArgumentException("Invalid experience");
        if (status != 1) throw new IllegalStateException("Experience edit is unavailable");
        return null;
    }

    private Void setVital(LiveHost host, Player player, int id, int field, double value) throws Throwable {
        if (!host.ownsEntity(player)) throw new IllegalStateException("Not on player owner");
        if (!Double.isFinite(value)) throw new IllegalArgumentException("Non-finite player vital");
        value = switch (field) {
            case 0 -> {
                if (value == 0) throw new UnsupportedOperationException("Setting health to zero requires the death event");
                if ((float) value <= 0 || value > status(id).maxHealth()) {
                    throw new IllegalArgumentException("Health is outside the supported range");
                }
                yield value;
            }
            // The owner applies the food-dependent saturation cap after earlier queued edits.
            case 1, 2 -> Math.clamp(value, 0, 20);
            case 3 -> Math.clamp(value, 0, 40);
            default -> throw new IllegalArgumentException("Unknown player vital");
        };
        if (api.playerSetVitals(id, field, value) != 1) {
            throw new UnsupportedOperationException("Player vitals edit is unavailable");
        }
        return null;
    }

    private static ItemStack cooldownStack(Material material) {
        Preconditions.checkArgument(material != null, "Material cannot be null");
        Preconditions.checkArgument(material.isItem(), "Material %s is not an item", material);
        return CraftItemStack.asNMSCopy(new org.bukkit.inventory.ItemStack(material));
    }

    private static ItemStack cooldownStack(org.bukkit.inventory.ItemStack stack) {
        Preconditions.checkArgument(stack != null, "Item cannot be null");
        return CraftItemStack.asNMSCopy(stack);
    }

    private static net.minecraft.resources.Identifier cooldownGroup(Key key) {
        Preconditions.checkArgument(key != null, "cooldownGroup cannot be null");
        return PaperAdventure.asVanilla(key);
    }

    private int cooldown(Player player, ItemStack stack) {
        var group = new ItemCooldowns().getCooldownGroup(stack);
        return api.playerCooldown(player.getEntityId(), group.toString(), -1, null);
    }

    private void setCooldown(LiveHost host, Player player, ItemStack stack,
            net.minecraft.resources.Identifier group, int ticks) {
        Preconditions.checkArgument(ticks >= 0, "Cannot have negative cooldown");
        api.playerCooldown(player.getEntityId(), group.toString(), ticks, requested -> {
            var key = CraftNamespacedKey.fromMinecraft(group);
            var event = stack == null ? new PlayerItemGroupCooldownEvent(player, key, requested)
                : new PlayerItemCooldownEvent(player, CraftItemType.minecraftToBukkit(stack.getItem()), key, requested);
            host.manager.callEvent(event);
            return event.isCancelled() ? -1 : event.getCooldown();
        });
    }

    private void setCooldown(LiveHost host, Player player, ItemStack stack, int ticks) {
        setCooldown(host, player, stack, new ItemCooldowns().getCooldownGroup(stack), ticks);
    }

    void attach(Player player, LiveHost host) {
        int id = player.getEntityId();
        var items = view(PlayerInventory.class, player, host, id);
        doAnswer(call ->
            cooldown(player, cooldownStack(call.<Material>getArgument(0))) > 0).when(player).hasCooldown(nullable(Material.class));
        doAnswer(call ->
            cooldown(player, cooldownStack(call.<org.bukkit.inventory.ItemStack>getArgument(0))) > 0).when(player).hasCooldown(nullable(org.bukkit.inventory.ItemStack.class));
        doAnswer(call ->
            cooldown(player, cooldownStack(call.<Material>getArgument(0)))).when(player).getCooldown(nullable(Material.class));
        doAnswer(call ->
            cooldown(player, cooldownStack(call.<org.bukkit.inventory.ItemStack>getArgument(0)))).when(player).getCooldown(nullable(org.bukkit.inventory.ItemStack.class));
        doAnswer(call ->
            api.playerCooldown(id, cooldownGroup(call.getArgument(0)).toString(), -1, null)).when(player).getCooldown(nullable(Key.class));
        doAnswer(call -> {
            setCooldown(host, player, cooldownStack(call.<Material>getArgument(0)), call.getArgument(1));
            return null;
        }).when(player).setCooldown(nullable(Material.class), anyInt());
        doAnswer(call -> {
            setCooldown(host, player, cooldownStack(call.<org.bukkit.inventory.ItemStack>getArgument(0)), call.getArgument(1));
            return null;
        }).when(player).setCooldown(nullable(org.bukkit.inventory.ItemStack.class), anyInt());
        doAnswer(call -> {
            setCooldown(host, player, null, cooldownGroup(call.getArgument(0)), call.getArgument(1));
            return null;
        }).when(player).setCooldown(nullable(Key.class), anyInt());
        doAnswer(call -> {
            api.updateInventory(id);
            return null;
        }).when(player).updateInventory();
        doReturn(items).when(player).getInventory();
        doReturn(view(org.bukkit.inventory.EntityEquipment.class, player, host, id)).when(player).getEquipment();
        doAnswer(call -> items.getItemInMainHand()).when(player).getItemInHand();
        doAnswer(call -> (double) status(id).health()).when(player).getHealth();
        doAnswer(call -> (double) status(id).maxHealth()).when(player).getMaxHealth();
        // EntityDeathEvent validates a proposed revive against the actual
        // maximum via AttributeInstance, including during event construction.
        var maximum = mock(org.bukkit.attribute.AttributeInstance.class, withSettings().stubOnly());
        doAnswer(call -> (double) status(id).maxHealth()).when(maximum).getValue();
        doAnswer(call -> (double) status(id).maxHealth()).when(maximum).getBaseValue();
        doReturn(org.bukkit.attribute.Attribute.MAX_HEALTH).when(maximum).getAttribute();
        doReturn(maximum).when(player).getAttribute(org.bukkit.attribute.Attribute.MAX_HEALTH);
        doAnswer(call -> status(id).health() <= 0).when(player).isDead();
        doAnswer(call -> status(id).food()).when(player).getFoodLevel();
        doAnswer(call -> status(id).saturation()).when(player).getSaturation();
        doAnswer(call -> status(id).exhaustion()).when(player).getExhaustion();
        doAnswer(call -> setVital(host, player, id, 0, call.<Double>getArgument(0))).when(player).setHealth(anyDouble());
        doAnswer(call -> setVital(host, player, id, 1, call.<Integer>getArgument(0))).when(player).setFoodLevel(anyInt());
        doAnswer(call -> setVital(host, player, id, 2, call.<Float>getArgument(0))).when(player).setSaturation(anyFloat());
        doAnswer(call -> setVital(host, player, id, 3, call.<Float>getArgument(0))).when(player).setExhaustion(anyFloat());
        doAnswer(call -> EntityAdapterDefaults.playerFallDistance(player, status(id).fallDistance()))
            .when(player).getFallDistance();
        doAnswer(call -> status(id).progress()).when(player).getExp();
        doAnswer(call -> status(id).level()).when(player).getLevel();
        doAnswer(call -> status(id).total()).when(player).getTotalExperience();
        doAnswer(call -> status(id).needed()).when(player).getExpToLevel();
        doAnswer(call -> status(id).needed()).when(player).getExperiencePointsNeededForNextLevel();
        doAnswer(call -> status(id).points()).when(player).calculateTotalExperiencePoints();
        doAnswer(call -> status(id).seed()).when(player).getEnchantmentSeed();
        doAnswer(call -> status(id).cooldown()).when(player).getExpCooldown();
        doAnswer(call -> {
            float progress = call.getArgument(0);
            if (!(progress >= 0 && progress <= 1)) throw new IllegalArgumentException("Invalid XP progress");
            return experience(id, 0, Float.floatToRawIntBits(progress));
        }).when(player).setExp(anyFloat());
        doAnswer(call -> experience(id, 1, call.getArgument(0))).when(player).setLevel(anyInt());
        doAnswer(call -> experience(id, 2, call.getArgument(0))).when(player).setTotalExperience(anyInt());
        doAnswer(call -> experience(id, 3, call.getArgument(0))).when(player).setExperienceLevelAndProgress(anyInt());
        doAnswer(call -> mend(host, player, call.getArgument(0))).when(player).applyMending(anyInt());
        doCallRealMethod().when(player).giveExp(anyInt());
        doAnswer(call -> {
            int amount = call.getArgument(0);
            if ((boolean) call.getArgument(1)) amount = player.applyMending(amount);
            return experience(id, 4, amount);
        }).when(player).giveExp(anyInt(), anyBoolean());
        doAnswer(call -> experience(id, 5, call.getArgument(0))).when(player).giveExpLevels(anyInt());
        doAnswer(call -> {
            if (!host.ownsEntity(player)) throw new IllegalStateException("Not on player owner");
            var event = new org.bukkit.event.player.PlayerExpCooldownChangeEvent(player, call.getArgument(0),
                org.bukkit.event.player.PlayerExpCooldownChangeEvent.ChangeReason.PLUGIN);
            host.manager.callEvent(event);
            return experience(id, 6, event.getNewCooldown());
        }).when(player).setExpCooldown(anyInt());
    }
}
