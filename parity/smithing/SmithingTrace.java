import io.netty.buffer.Unpooled;
import it.unimi.dsi.fastutil.ints.Int2ObjectOpenHashMap;
import java.io.DataOutputStream;
import java.nio.file.Files;
import java.nio.file.Path;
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
import net.minecraft.world.item.crafting.*;
import org.bukkit.craftbukkit.event.CraftEventFactory;
import org.bukkit.craftbukkit.inventory.CraftInventoryView;
import static org.mockito.Mockito.*;

public final class SmithingTrace {
    final RegistryAccess.Frozen access;
    final Player player;
    final RegistryFriendlyByteBuf buf;
    final ProtocolInfo<ClientGamePacketListener> client;
    final ProtocolInfo<ServerGamePacketListener> server;
    final DataOutputStream out;
    final ServerLevel level = mock(ServerLevel.class);
    final RecipeManager recipes;
    SmithingMenu menu;
    int row;

    SmithingTrace(RegistryAccess.Frozen access, RecipeManager recipes, DataOutputStream out) {
        this.access = access;
        this.out = out;
        this.buf = new RegistryFriendlyByteBuf(Unpooled.buffer(), access);
        client = GameProtocols.CLIENTBOUND_TEMPLATE.bind(RegistryFriendlyByteBuf.decorator(access));
        server = GameProtocols.SERVERBOUND_TEMPLATE.bind(RegistryFriendlyByteBuf.decorator(access), new GameProtocols.Context() {
            public boolean hasInfiniteMaterials() { return true; }
            public boolean canUseCommandBlocks() { return false; }
        });
        this.recipes = recipes;
        when(level.recipeAccess()).thenReturn(recipes);
        when(level.registryAccess()).thenReturn(access);
        when(level.enabledFeatures()).thenReturn(FeatureFlags.DEFAULT_FLAGS);
        player = mock(Player.class);
        when(player.level()).thenReturn(level);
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
        packet(client, new ClientboundContainerSetDataPacket(14, 0, menu.hasRecipeError() ? 1 : 0));
        packet(client, new ClientboundContainerSetContentPacket(14, menu.incrementStateId(), menu.getItems(), menu.getCarried()));
    }

    void scenario(ItemStack template, ItemStack base, ItemStack addition) throws Exception {
        var inventory = new Inventory(player, new EntityEquipment());
        when(player.getInventory()).thenReturn(inventory);
        menu = new SmithingMenu(14, inventory) {
            @Override public CraftInventoryView getBukkitView() { return null; }
        };
        var items = new ItemStack[]{template, base, addition};
        for (int i = 0; i < 3; ++i) {
            input(items[i]);
            menu.getSlot(31 + i).set(items[i].copy());
        }
        packet(client, new ClientboundOpenScreenPacket(14, menu.getType(), Component.translatable("container.upgrade")));
        for (int slot = 31; slot <= 33; ++slot) {
            menu.clicked(slot, 0, ContainerInput.QUICK_MOVE, player);
            snapshot();
        }
        var mode = switch (row++ % 4) {
            case 1 -> ContainerInput.QUICK_MOVE;
            case 2 -> ContainerInput.SWAP;
            default -> ContainerInput.PICKUP;
        };
        int button = mode == ContainerInput.SWAP ? 3 : row % 2;
        out.writeInt(mode.ordinal());
        out.writeInt(button);
        menu.clicked(3, button, mode, player);
        snapshot();
    }

    ItemStack result(ItemStack template, ItemStack base, ItemStack addition) {
        var grid = new SmithingRecipeInput(template, base, addition);
        return recipes.getRecipeFor(RecipeType.SMITHING, grid, level)
            .map(holder -> holder.value().assemble(grid)).orElse(ItemStack.EMPTY);
    }

    ItemStack named(ItemStack base) {
        var copy = base.copy();
        copy.set(DataComponents.CUSTOM_NAME, Component.literal("雪🥕"));
        if (base.isDamageableItem()) copy.setDamageValue(base.getMaxDamage() - 1);
        copy.enchant(access.lookupOrThrow(Registries.ENCHANTMENT).getOrThrow(Enchantments.UNBREAKING), 3);
        copy.set(DataComponents.REPAIR_COST, 7);
        return copy;
    }

    void scenarios() throws Exception {
        var slots = SmithingDump.inputs(recipes);
        int total = 0, matches = 0;
        for (var template : slots.get(0)) for (var base : slots.get(1)) for (var addition : slots.get(2)) {
            var output = result(template, base, addition);
            ItemStack.OPTIONAL_STREAM_CODEC.encode(buf, output);
            flush();
            total++;
            if (!output.isEmpty()) matches++;
        }
        Bootstrap.realStdoutPrintln("TRACE smithing combinations " + total + ", matches " + matches);
        var upgrade = new ItemStack(Items.NETHERITE_UPGRADE_SMITHING_TEMPLATE);
        var netherite = new ItemStack(Items.NETHERITE_INGOT, 5);
        var chest = named(new ItemStack(Items.DIAMOND_CHESTPLATE));
        var gold = new ItemStack(Items.GOLD_INGOT, 3);
        var coast = new ItemStack(Items.COAST_ARMOR_TRIM_SMITHING_TEMPLATE, 4);
        var goldTrim = result(coast, chest, gold);
        for (var template : slots.get(0)) {
            for (var addition : slots.get(2)) {
                var base = chest.copy();
                var many = addition.copyWithCount(3);
                var stacked = template.copyWithCount(2);
                scenario(stacked, base, many);
                var crafted = result(stacked, base, many);
                if (!crafted.isEmpty()) scenario(stacked, crafted, many);
            }
        }
        for (var base : slots.get(1)) {
            scenario(upgrade, named(base), netherite);
            scenario(coast, named(base), gold);
        }
        scenario(upgrade, goldTrim, netherite);
        scenario(coast, goldTrim, netherite);
        scenario(coast, coast, gold);
        scenario(coast, chest, chest);
        scenario(new ItemStack(Items.STONE), chest, gold);
        scenario(coast, ItemStack.EMPTY, gold);
        scenario(coast, chest, new ItemStack(Items.STONE));
    }

    void codec(Path path) throws Exception {
        var stack = result(new ItemStack(Items.COAST_ARMOR_TRIM_SMITHING_TEMPLATE),
                           new ItemStack(Items.DIAMOND_CHESTPLATE), new ItemStack(Items.AMETHYST_SHARD));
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
    }

    static void run(RegistryAccess.Frozen access, RecipeManager manager, Path path) throws Exception {
        var instance = mock(MinecraftServer.class);
        when(instance.registryAccess()).thenReturn(access);
        try (var facade = mockStatic(MinecraftServer.class);
             var events = mockStatic(CraftEventFactory.class);
             var out = new DataOutputStream(Files.newOutputStream(path.resolve("trace")))) {
            facade.when(MinecraftServer::getServer).thenReturn(instance);
            var trace = new SmithingTrace(access, manager, out);
            events.when(() -> CraftEventFactory.callPrepareSmithingEvent(isNull(), any())).thenAnswer(call -> {
                trace.menu.getSlot(3).set(call.getArgument(1));
                return null;
            });
            try {
                trace.codec(path);
                trace.scenarios();
                Bootstrap.realStdoutPrintln("TRACE smithing menus " + trace.row);
            } finally {
                trace.buf.release();
            }
        }
    }
}
