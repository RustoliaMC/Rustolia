import io.netty.buffer.Unpooled;
import it.unimi.dsi.fastutil.ints.Int2ObjectOpenHashMap;
import java.io.DataOutputStream;
import java.nio.file.Files;
import java.nio.file.Path;
import net.minecraft.SharedConstants;
import net.minecraft.core.BlockPos;
import net.minecraft.core.HolderLookup;
import net.minecraft.core.component.DataComponents;
import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.nbt.NbtIo;
import net.minecraft.network.HashedStack;
import net.minecraft.network.PacketListener;
import net.minecraft.network.ProtocolInfo;
import net.minecraft.network.RegistryFriendlyByteBuf;
import net.minecraft.network.chat.Component;
import net.minecraft.network.protocol.Packet;
import net.minecraft.network.protocol.game.*;
import net.minecraft.resources.Identifier;
import net.minecraft.server.Bootstrap;
import net.minecraft.server.MinecraftServer;
import net.minecraft.server.RegistryLayer;
import net.minecraft.util.HashOps;
import net.minecraft.world.entity.EntityEquipment;
import net.minecraft.world.entity.EquipmentSlot;
import net.minecraft.world.entity.player.Inventory;
import net.minecraft.world.entity.player.Player;
import net.minecraft.world.flag.FeatureFlags;
import net.minecraft.world.inventory.*;
import net.minecraft.world.item.ItemStack;
import net.minecraft.world.item.Items;
import net.minecraft.world.level.Level;
import net.minecraft.world.level.block.Blocks;
import net.minecraft.world.level.block.entity.BlockEntity;
import net.minecraft.world.level.block.entity.ChestBlockEntity;
import org.bukkit.Bukkit;
import org.bukkit.craftbukkit.inventory.CraftInventoryView;
import org.bukkit.craftbukkit.inventory.CraftItemStack;
import org.bukkit.plugin.PluginManager;
import static org.mockito.Mockito.*;

public class MenuTrace {
    private static void chestData(Path dir, HolderLookup.Provider lookup) throws Exception {
        var pos = new BlockPos(-17, 65, 33);
        var state = Blocks.CHEST.defaultBlockState();
        var raw = NbtIo.read(dir.resolve("rust.nbt"));
        var loaded = (ChestBlockEntity)BlockEntity.loadStatic(pos, state, raw, lookup);
        if (loaded == null || loaded.getContainerSize() != 27 ||
            !loaded.getItem(0).is(Items.STONE) || loaded.getItem(0).getCount() != 42 ||
            !loaded.getItem(26).is(Items.DIAMOND_PICKAXE) || loaded.getItem(26).getDamageValue() != 131) {
            throw new AssertionError("Rust chest contents");
        }
        loaded.setItem(0, ItemStack.EMPTY);
        loaded.setItem(12, new ItemStack(Items.DIRT, 17));
        var tag = loaded.saveWithFullMetadata(lookup);
        tag.putBoolean("keepPacked", false);
        NbtIo.write(tag, dir.resolve("java.nbt"));
    }

    private static <T extends PacketListener> void write(DataOutputStream out, ProtocolInfo<T> protocol,
                                                       Packet<? super T> packet) throws Exception {
        var bytes = Unpooled.buffer();
        try {
            protocol.codec().encode(bytes, packet);
            out.writeInt(bytes.readableBytes());
            bytes.getBytes(bytes.readerIndex(), out, bytes.readableBytes());
            var decoded = protocol.codec().decode(bytes);
            if (!decoded.type().equals(packet.type()) || bytes.isReadable()) throw new AssertionError(packet.type());
        } finally {
            bytes.release();
        }
    }

    private static EquipmentSlot equipment(ItemStack item) {
        var value = item.get(DataComponents.EQUIPPABLE);
        return value == null ? EquipmentSlot.MAINHAND : value.slot();
    }

    // Only intercept the Bukkit view bridge. AbstractContainerMenu applies
    // its drag result through InventoryView.setItem after the plugin event.
    private static AbstractContainerMenu chest(int rows, Inventory inventory) {
        var menu = spy(switch (rows) {
            case 1 -> ChestMenu.oneRow(12, inventory);
            case 2 -> ChestMenu.twoRows(12, inventory);
            case 3 -> ChestMenu.threeRows(12, inventory);
            case 4 -> ChestMenu.fourRows(12, inventory);
            case 5 -> ChestMenu.fiveRows(12, inventory);
            case 6 -> ChestMenu.sixRows(12, inventory);
            default -> throw new IllegalArgumentException();
        });
        var view = mock(CraftInventoryView.class);
        doReturn(view).when(menu).getBukkitView();
        doAnswer(call -> {
            int slot = call.getArgument(0);
            org.bukkit.inventory.ItemStack value = call.getArgument(1);
            menu.getSlot(slot).set(CraftItemStack.asNMSCopy(value));
            return null;
        }).when(view).setItem(anyInt(), any());
        return menu;
    }

    public static void main(String[] args) throws Exception {
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        var lookup = net.minecraft.data.registries.VanillaRegistries.createWorldLookup();
        BuiltInRegistries.DATA_COMPONENT_INITIALIZERS.build(lookup).forEach(entry -> entry.apply());
        var dir = Path.of(args[0]);
        chestData(dir, lookup);
        var registries = RegistryLayer.createRegistryAccess().compositeAccess();
        var decorator = RegistryFriendlyByteBuf.decorator(registries);
        var client = GameProtocols.CLIENTBOUND_TEMPLATE.bind(decorator);
        var server = GameProtocols.SERVERBOUND_TEMPLATE.bind(decorator, new GameProtocols.Context() {
            public boolean hasInfiniteMaterials() { return true; }
            public boolean canUseCommandBlocks() { return false; }
        });
        var hashes = registries.createSerializationContext(HashOps.CRC32C_INSTANCE);
        var player = mock(Player.class);
        var level = mock(Level.class);
        when(player.level()).thenReturn(level);
        when(level.enabledFeatures()).thenReturn(FeatureFlags.DEFAULT_FLAGS);
        when(player.canDropItems()).thenReturn(true);
        when(player.getEquipmentSlotForItem(any())).thenAnswer(call -> equipment(call.getArgument(0)));
        when(player.isEquippableInSlot(any(), any())).thenAnswer(call -> equipment(call.getArgument(0)) == call.getArgument(1));
        var manager = mock(PluginManager.class);
        // The item encoder initializes Paper's display component sanitizer
        // by looking up this registry via the live server singleton.
        var instance = mock(MinecraftServer.class);
        var enchantments = new net.minecraft.core.MappedRegistry<>(
            net.minecraft.core.registries.Registries.ENCHANTMENT, com.mojang.serialization.Lifecycle.stable());
        when(instance.registryAccess()).thenReturn(
            new net.minecraft.core.RegistryAccess.ImmutableRegistryAccess(java.util.List.of(enchantments)).freeze());
        try (var bukkit = mockStatic(Bukkit.class);
             var serverFacade = mockStatic(MinecraftServer.class);
             var out = new DataOutputStream(Files.newOutputStream(dir.resolve("trace")))) {
            bukkit.when(Bukkit::getPluginManager).thenReturn(manager);
            serverFacade.when(MinecraftServer::getServer).thenReturn(instance);
            Inventory inventory = null;
            AbstractContainerMenu menu = null;
            for (String line : Files.readAllLines(dir.resolve("script"))) {
                String[] fields = line.split(" ");
                int index = Integer.parseInt(fields[1]);
                if (fields[0].equals("open")) {
                    inventory = new Inventory(player, new EntityEquipment());
                    when(player.getInventory()).thenReturn(inventory);
                    menu = index == 0 ? new InventoryMenu(inventory, true, player) : chest(index, inventory);
                    if (index != 0) {
                        write(out, client, new ClientboundOpenScreenPacket(12, menu.getType(), Component.literal("Chest Ω")));
                        write(out, client, new ClientboundContainerClosePacket(12));
                        write(out, server, new ServerboundContainerClosePacket(12));
                    }
                    continue;
                }
                if (fields[0].equals("set")) {
                    var item = BuiltInRegistries.ITEM.getValue(Identifier.withDefaultNamespace(fields[2]));
                    var stack = new ItemStack(item, Integer.parseInt(fields[3]));
                    if (fields.length > 4) stack.setDamageValue(Integer.parseInt(fields[4]));
                    menu.getSlot(index).set(stack);
                    continue;
                }
                int button = Integer.parseInt(fields[2]);
                var input = ContainerInput.valueOf(fields[3]);
                boolean creative = fields.length > 4;
                when(player.hasInfiniteMaterials()).thenReturn(creative);
                when(player.isCreative()).thenReturn(creative);
                int state = menu.getStateId();
                var before = menu.getItems().stream().map(ItemStack::copy).toList();
                try {
                    menu.clicked(index, button, input, player);
                } catch (Throwable error) {
                    throw new AssertionError(line, error);
                }
                var changes = new Int2ObjectOpenHashMap<HashedStack>();
                for (int i = 0; i < menu.slots.size(); i++) {
                    var now = menu.getSlot(i).getItem();
                    if (!ItemStack.matches(before.get(i), now)) {
                        changes.put(i, HashedStack.create(now, component -> component.encodeValue(hashes).getOrThrow().asInt()));
                    }
                }
                var carried = HashedStack.create(menu.getCarried(), component -> component.encodeValue(hashes).getOrThrow().asInt());
                write(out, server, new ServerboundContainerClickPacket(menu.containerId, state, (short)index, (byte)button, input, changes, carried));
                write(out, client, new ClientboundContainerSetContentPacket(menu.containerId, menu.incrementStateId(), menu.getItems(), menu.getCarried()));
                int slot = Math.max(0, index);
                write(out, client, new ClientboundContainerSetSlotPacket(menu.containerId, menu.incrementStateId(), slot, menu.getSlot(slot).getItem()));
                write(out, client, new ClientboundSetCursorItemPacket(menu.getCarried()));
                write(out, client, inventory.createInventoryUpdatePacket(40));
            }
        }
    }
}
