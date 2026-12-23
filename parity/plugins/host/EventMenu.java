import io.netty.buffer.ByteBufUtil;
import java.util.List;
import java.nio.charset.StandardCharsets;
import java.util.Objects;
import net.kyori.adventure.text.Component;
import net.kyori.adventure.text.serializer.legacy.LegacyComponentSerializer;
import net.minecraft.network.RegistryFriendlyByteBuf;
import net.minecraft.world.SimpleContainer;
import net.minecraft.world.entity.EntityEquipment;
import net.minecraft.world.item.ItemStack;
import org.bukkit.craftbukkit.inventory.CraftInventoryCustom;
import org.bukkit.craftbukkit.inventory.CraftInventoryPlayer;
import org.bukkit.craftbukkit.inventory.CraftItemStack;
import org.bukkit.entity.HumanEntity;
import org.bukkit.entity.Player;
import org.bukkit.event.inventory.InventoryType;
import org.bukkit.inventory.Inventory;
import org.bukkit.inventory.MenuType;
import org.bukkit.inventory.PlayerInventory;

/** A callback owns this copy until Rust accepts the resulting menu edits. */
class EventMenu extends PluginMenus.View {
    static class Top extends CraftInventoryCustom {
        private final InventoryType type;

        Top(Player player, int size, InventoryType type) {
            super(player, size, type.defaultTitle());
            this.type = type;
        }

        @Override public InventoryType getType() { return type; }
        @Override public List<HumanEntity> getViewers() { return List.of((Player) getHolder()); }
    }

    record State(ItemStack[] top, ItemStack[] bottom, ItemStack cursor, int selected) {
        static State read(RegistryFriendlyByteBuf input, int size) {
            var top = new ItemStack[size];
            var bottom = new ItemStack[41];
            for (int i = 0; i < size; i++) top[i] = ItemStack.OPTIONAL_STREAM_CODEC.decode(input);
            for (int i = 0; i < bottom.length; i++) bottom[i] = ItemStack.OPTIONAL_STREAM_CODEC.decode(input);
            var cursor = ItemStack.OPTIONAL_STREAM_CODEC.decode(input);
            int selected = input.readUnsignedByte();
            if (selected > 8 || input.isReadable()) throw new IllegalArgumentException("Invalid event menu");
            return new State(top, bottom, cursor, selected);
        }

        void fill(SimpleContainer container, int start, int size) {
            for (int i = 0; i < size; i++) container.setItem(i, top[start + i].copy());
        }
    }

    private final State original;
    private final InventoryType type;
    private final int slots;
    private final PlayerInventory bottom;
    private final MenuType menuType;
    private String changedTitle;

    EventMenu(Player player, Inventory top, InventoryType type, int slots, State state) {
        this(player, top, type, slots, state, player.getOpenInventory());
    }

    private EventMenu(Player player, Inventory top, InventoryType type, int slots, State state,
                      org.bukkit.inventory.InventoryView active) {
        super(0, player, top, active == null ? type.defaultTitle() : active.title());
        this.type = type;
        this.slots = slots;
        this.original = state;
        this.menuType = active != null && active.getType() == type ? active.getMenuType() : type.getMenuType();
        var items = new net.minecraft.world.entity.player.Inventory(null, new EntityEquipment());
        items.setSelectedSlot(state.selected());
        for (int i = 0; i < state.bottom().length; i++) items.setItem(i, state.bottom()[i].copy());
        this.bottom = new CraftInventoryPlayer(items) {
            @Override public HumanEntity getHolder() { return player; }
            @Override public org.bukkit.Location getLocation() { return player.getLocation(); }
            @Override public List<HumanEntity> getViewers() { return List.of(player); }
            @Override public void setHeldItemSlot(int slot) {
                if (slot < 0 || slot > 8) throw new IllegalArgumentException("Invalid held slot");
                player.getInventory().setHeldItemSlot(slot);
                items.setSelectedSlot(slot);
            }
            @Override public int close() {
                player.closeInventory();
                return 1;
            }
            @Override public void setItem(int slot, org.bukkit.inventory.ItemStack item) {
                items.setItem(slot, CraftItemStack.asNMSCopy(item));
            }
        };
        this.cursor = state.cursor().copy();
    }

    static EventMenu create(Player player, InventoryType type, int slots, State state) {
        var top = new Top(player, state.top().length, type);
        for (int i = 0; i < state.top().length; i++) {
            top.getInventory().setItem(i, state.top()[i].copy());
        }
        return new EventMenu(player, top, type, slots, state);
    }

    @Override public InventoryType getType() { return type; }
    @Override public int countSlots() { return slots; }
    @Override public PlayerInventory getBottomInventory() { return bottom; }
    @Override public MenuType getMenuType() { return menuType; }
    @Override public Component title() {
        return changedTitle == null ? super.title() : LegacyComponentSerializer.legacySection().deserialize(changedTitle);
    }
    @Override public String getTitle() {
        return changedTitle == null ? super.getTitle() : changedTitle;
    }
    @Override public String getOriginalTitle() { return super.getTitle(); }
    @Override public void setTitle(String title) {
        if (!type.isCreatable()) throw new IllegalArgumentException("Only creatable inventories can have their title changed");
        changedTitle = Objects.requireNonNull(title);
    }

    @Override public Inventory mapValidSlotToInventory(int raw) {
        if (type == InventoryType.CRAFTER) return raw < 9 || raw == 45 ? top : bottom;
        return raw < top.getSize() ? top : bottom;
    }

    @Override public org.bukkit.inventory.ItemStack getItem(int raw) {
        if (type == InventoryType.CRAFTER && raw == 45) return top.getItem(9);
        return super.getItem(raw);
    }

    @Override public void setItem(int raw, org.bukkit.inventory.ItemStack item) {
        if (raw == OUTSIDE || raw == -1) {
            if (item != null && !item.isEmpty()) player.getWorld().dropItem(player.getLocation(), item);
        } else if (type == InventoryType.CRAFTER && raw == 45) {
            top.setItem(9, item);
        } else {
            super.setItem(raw, item);
        }
    }

    @Override public int convertSlot(int raw) {
        if (type == InventoryType.CRAFTER) {
            if (raw == 45) return 9;
            int relative = raw - 9;
            return relative < 0 ? raw : relative < 27 ? relative + 9 : relative - 27;
        }
        return super.convertSlot(raw);
    }

    @Override public InventoryType.SlotType getSlotType(int raw) {
        if (type == InventoryType.CRAFTER && raw == 45) return InventoryType.SlotType.RESULT;
        return super.getSlotType(raw);
    }

    String edits(String decision) {
        var reply = new StringBuilder(decision);
        for (int raw = 0; raw < slots; raw++) {
            if (getInventory(raw) == top) {
                append(reply, raw, original.top()[convertSlot(raw)], CraftItemStack.asNMSCopy(getItem(raw)));
            }
        }
        for (int i = 0; i < original.bottom().length; i++) {
            append(reply, 100 + i, original.bottom()[i], CraftItemStack.asNMSCopy(bottom.getItem(i)));
        }
        append(reply, -1, original.cursor(), cursor);
        if (changedTitle != null) {
            reply.append(" title=").append(ByteBufUtil.hexDump(changedTitle.getBytes(StandardCharsets.UTF_8)));
        }
        return reply.length() <= 524288 ? reply.toString() : "cancel";
    }

    private static void append(StringBuilder reply, int raw, ItemStack before, ItemStack after) {
        if (!ItemStack.matches(before, after)) {
            reply.append(' ').append(raw).append('=')
                .append(ByteBufUtil.hexDump(PlayerInventoryView.stackPayload(after)));
        }
    }
}
