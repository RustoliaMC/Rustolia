import io.netty.buffer.Unpooled;
import it.unimi.dsi.fastutil.ints.Int2ObjectOpenHashMap;
import java.io.DataOutputStream;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.List;
import net.minecraft.core.RegistryAccess;
import net.minecraft.core.component.DataComponentPatch;
import net.minecraft.core.component.DataComponents;
import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.core.registries.Registries;
import net.minecraft.network.HashedStack;
import net.minecraft.network.PacketListener;
import net.minecraft.network.ProtocolInfo;
import net.minecraft.network.RegistryFriendlyByteBuf;
import net.minecraft.network.chat.Component;
import net.minecraft.network.protocol.Packet;
import net.minecraft.network.protocol.game.*;
import net.minecraft.server.MinecraftServer;
import net.minecraft.server.Bootstrap;
import net.minecraft.server.level.ServerLevel;
import net.minecraft.util.HashOps;
import net.minecraft.world.entity.EntityEquipment;
import net.minecraft.world.entity.player.Inventory;
import net.minecraft.world.entity.player.Player;
import net.minecraft.world.flag.FeatureFlags;
import net.minecraft.world.inventory.*;
import net.minecraft.world.item.ItemStack;
import net.minecraft.world.item.Items;
import net.minecraft.world.item.enchantment.*;
import net.minecraft.world.level.Level;
import net.minecraft.world.level.block.Block;
import net.minecraft.world.level.block.Blocks;
import net.minecraft.world.level.block.AnvilBlock;
import net.minecraft.core.Direction;
import org.bukkit.craftbukkit.event.CraftEventFactory;
import org.bukkit.craftbukkit.inventory.view.CraftAnvilView;
import static org.mockito.Mockito.*;

public final class AnvilTrace {
    final RegistryAccess.Frozen access;
    final Player player;
    final RegistryFriendlyByteBuf buf;
    final ProtocolInfo<ClientGamePacketListener> client;
    final ProtocolInfo<ServerGamePacketListener> server;
    final DataOutputStream out;
    AnvilMenu menu;
    int row;

    AnvilTrace(RegistryAccess.Frozen access, DataOutputStream out) {
        this.access = access;
        this.out = out;
        this.buf = new RegistryFriendlyByteBuf(Unpooled.buffer(), access);
        client = GameProtocols.CLIENTBOUND_TEMPLATE.bind(RegistryFriendlyByteBuf.decorator(access));
        server = GameProtocols.SERVERBOUND_TEMPLATE.bind(RegistryFriendlyByteBuf.decorator(access), new GameProtocols.Context() {
            public boolean hasInfiniteMaterials() { return true; }
            public boolean canUseCommandBlocks() { return false; }
        });
        var level = mock(ServerLevel.class);
        when(level.registryAccess()).thenReturn(access);
        when(level.enabledFeatures()).thenReturn(FeatureFlags.DEFAULT_FLAGS);
        player = mock(Player.class);
        when(player.level()).thenReturn(level);
        doCallRealMethod().when(player).giveExperienceLevels(anyInt());
    }

    void flush() throws Exception {
        out.writeInt(buf.readableBytes());
        buf.readBytes(out, buf.readableBytes());
        buf.clear();
    }

    <T extends PacketListener> void packet(ProtocolInfo<T> protocol, Packet<? super T> packet) throws Exception {
        protocol.codec().encode(buf, packet);
        flush();
    }

    void input(ItemStack stack) throws Exception {
        if (stack.isEmpty()) { out.writeInt(-1); return; }
        out.writeInt(BuiltInRegistries.ITEM.getId(stack.getItem()));
        out.writeInt(stack.getCount());
        DataComponentPatch.DELIMITED_STREAM_CODEC.encode(buf, stack.getComponentsPatch());
        flush();
    }

    void snapshot() throws Exception {
        out.writeInt(menu.getCost());
        packet(client, new ClientboundContainerSetDataPacket(14, 0, menu.getCost()));
        packet(client, new ClientboundContainerSetContentPacket(14, menu.incrementStateId(), menu.getItems(), menu.getCarried()));
        packet(client, new ClientboundSetExperiencePacket(player.experienceProgress, player.totalExperience, player.experienceLevel));
    }

    void scenario(ItemStack first, ItemStack second, String name, boolean creative, int levels) throws Exception {
        when(player.hasInfiniteMaterials()).thenReturn(creative);
        player.experienceLevel = levels;
        player.experienceProgress = 0.5F;
        player.totalExperience = 2048;
        var inventory = new Inventory(player, new EntityEquipment());
        when(player.getInventory()).thenReturn(inventory);
        menu = new AnvilMenu(14, inventory) {
            @Override public CraftAnvilView getBukkitView() { return null; }
        };
        out.writeBoolean(creative);
        out.writeInt(levels);
        input(first);
        input(second);
        menu.getSlot(30).set(first.copy());
        menu.getSlot(31).set(second.copy());
        packet(client, new ClientboundOpenScreenPacket(14, menu.getType(), Component.translatable("container.repair")));
        menu.clicked(30, 0, ContainerInput.QUICK_MOVE, player);
        menu.clicked(31, 0, ContainerInput.QUICK_MOVE, player);
        snapshot();
        packet(server, new ServerboundRenameItemPacket(name));
        out.writeBoolean(menu.setItemName(name));
        snapshot();
        var mode = switch (row++ % 4) {
            case 0 -> ContainerInput.PICKUP;
            case 1 -> ContainerInput.QUICK_MOVE;
            case 2 -> ContainerInput.SWAP;
            default -> ContainerInput.PICKUP;
        };
        int button = mode == ContainerInput.SWAP ? 3 : row % 2;
        out.writeInt(mode.ordinal());
        out.writeInt(button);
        menu.clicked(2, button, mode, player);
        snapshot();
    }

    static ItemStack damaged(net.minecraft.world.item.Item item, int damage, int tax) {
        var stack = new ItemStack(item);
        stack.setDamageValue(damage);
        stack.set(DataComponents.REPAIR_COST, tax);
        return stack;
    }

    void combinations() throws Exception {
        var registry = access.lookupOrThrow(Registries.ENCHANTMENT);
        var all = BuiltInRegistries.ITEM.stream().map(ItemStack::new).filter(stack -> !stack.isEmpty()).toList();
        for (var input : all) {
            if (!input.isDamageableItem()) continue;
            for (var material : all) {
                if (!input.isValidRepairItem(material)) continue;
                var tool = damaged(input.getItem(), input.getMaxDamage()-1, 3);
                scenario(tool, material.copyWithCount(Math.min(material.getMaxStackSize(), 1+row%6)), "", false, 40);
            }
        }
        for (var holder : registry.listElements().toList()) {
            var book = new ItemStack(Items.ENCHANTED_BOOK);
            book.enchant(holder, 1);
            var base = all.stream().filter(holder.value()::canEnchant).findFirst().orElseThrow().copy();
            base.enchant(holder, 1);
            scenario(base, book, "", false, 35);
            scenario(book, book, "Ωmega", false, 35);
            scenario(new ItemStack(Items.STONE), book, "", false, 35);
            scenario(new ItemStack(Items.STONE), book, "", true, 0);
        }
        var names = List.of("Excavator", "Iron Pickaxe", "a\nb§c", "雪🥕", " ", "", "x".repeat(51),
            "x".repeat(48)+"🥕", "x".repeat(49)+"🥕");
        for (var name : names) {
            for (int tax : new int[]{0, 31, 38, 39, 40, 2147483647}) {
                var left = damaged(Items.IRON_PICKAXE, 201, tax);
                var right = damaged(Items.IRON_PICKAXE, 221, 2);
                scenario(left, ItemStack.EMPTY, name, false, 40);
                scenario(left, right, name, false, 35);
                scenario(left, right, name, true, 0);
                left.set(DataComponents.CUSTOM_NAME, Component.literal("Old"));
                scenario(left, ItemStack.EMPTY, name, false, 2);
            }
        }
        var left = damaged(Items.DIAMOND_PICKAXE, 701, 1);
        left.enchant(registry.getOrThrow(Enchantments.FORTUNE), 3);
        var book = new ItemStack(Items.ENCHANTED_BOOK);
        book.enchant(registry.getOrThrow(Enchantments.SILK_TOUCH), 1);
        scenario(left, book, "Conflict", false, 30);
        book.enchant(registry.getOrThrow(Enchantments.EFFICIENCY), 3);
        scenario(left, book, "Partial", false, 30);
        scenario(left, book, "Partial", false, 1);
        scenario(new ItemStack(Items.STONE, 32), ItemStack.EMPTY, "Named stone", false, 9);
        scenario(new ItemStack(Items.STONE, 32), book, "", true, 0);
        scenario(new ItemStack(Items.IRON_PICKAXE), new ItemStack(Items.IRON_INGOT), "New", false, 30);
        scenario(left, new ItemStack(Items.DIRT), "Invalid", false, 30);
    }

    void codec(Path path) throws Exception {
        var stack = new ItemStack(Items.STONE, 5);
        stack.set(DataComponents.CUSTOM_NAME, Component.literal("雪🥕"));
        var ops = access.createSerializationContext(net.minecraft.nbt.NbtOps.INSTANCE);
        var fields = (net.minecraft.nbt.CompoundTag)ItemStack.CODEC.encodeStart(ops, stack).getOrThrow();
        fields.putByte("Slot", (byte)0);
        net.minecraft.nbt.NbtIo.write(fields, path.resolve("java.nbt"));
        input(stack);
        ItemStack.OPTIONAL_STREAM_CODEC.encode(buf, stack);
        flush();
        var hashes = access.createSerializationContext(HashOps.CRC32C_INSTANCE);
        var changes = new Int2ObjectOpenHashMap<HashedStack>();
        changes.put(36, HashedStack.EMPTY);
        var carried = HashedStack.create(stack, component -> component.encodeValue(hashes).getOrThrow().asInt());
        packet(server, new ServerboundContainerClickPacket(0, 0, (short)36, (byte)0, ContainerInput.PICKUP, changes, carried));
        for (var block : List.of(Blocks.ANVIL, Blocks.CHIPPED_ANVIL, Blocks.DAMAGED_ANVIL)) {
            for (var dir : Direction.Plane.HORIZONTAL) {
                var state = block.defaultBlockState().setValue(AnvilBlock.FACING, dir);
                var next = AnvilBlock.damage(state);
                out.writeInt(Block.getId(state));
                out.writeInt(Block.getId(next == null ? Blocks.AIR.defaultBlockState() : next));
            }
        }
    }

    static void run(RegistryAccess.Frozen access, Path path) throws Exception {
        var instance = mock(MinecraftServer.class);
        when(instance.registryAccess()).thenReturn(access);
        try (var facade = mockStatic(MinecraftServer.class);
             var events = mockStatic(CraftEventFactory.class);
             var out = new DataOutputStream(Files.newOutputStream(path.resolve("trace")))) {
            facade.when(MinecraftServer::getServer).thenReturn(instance);
            var trace = new AnvilTrace(access, out);
            // Forward the unmodified prepare result to slot 2. The untouched
            // CraftBukkit helper normally writes it through InventoryView.
            events.when(() -> CraftEventFactory.callPrepareAnvilEvent(isNull(), any())).thenAnswer(call -> {
                trace.menu.getSlot(2).set(call.getArgument(1));
                return null;
            });
            try {
                trace.codec(path);
                trace.combinations();
                Bootstrap.realStdoutPrintln("TRACE anvil menus " + trace.row);
            } finally {
                trace.buf.release();
            }
        }
    }
}
