import io.netty.buffer.Unpooled;
import java.io.DataOutputStream;
import java.nio.file.Files;
import java.nio.file.Path;
import net.minecraft.core.RegistryAccess;
import net.minecraft.core.component.DataComponentPatch;
import net.minecraft.core.component.DataComponents;
import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.core.registries.Registries;
import net.minecraft.network.ProtocolInfo;
import net.minecraft.network.RegistryFriendlyByteBuf;
import net.minecraft.network.chat.Component;
import net.minecraft.network.protocol.Packet;
import net.minecraft.network.protocol.game.*;
import net.minecraft.server.Bootstrap;
import net.minecraft.server.MinecraftServer;
import net.minecraft.server.level.ServerLevel;
import net.minecraft.world.entity.EntityEquipment;
import net.minecraft.world.entity.player.Inventory;
import net.minecraft.world.entity.player.Player;
import net.minecraft.world.flag.FeatureFlags;
import net.minecraft.world.inventory.*;
import net.minecraft.world.item.ItemStack;
import net.minecraft.world.item.Items;
import net.minecraft.world.item.enchantment.*;
import net.minecraft.world.level.Level;
import net.minecraft.world.level.levelgen.LegacyRandomSource;
import org.bukkit.craftbukkit.event.CraftEventFactory;
import org.bukkit.craftbukkit.inventory.CraftInventoryView;
import static org.mockito.Mockito.*;

public final class GrindstoneTrace {
    final RegistryAccess.Frozen access;
    final Player player = mock(Player.class);
    final ServerLevel level = mock(ServerLevel.class);
    final RegistryFriendlyByteBuf buf;
    final ProtocolInfo<ClientGamePacketListener> client;
    final DataOutputStream out;
    final LegacyRandomSource random = new LegacyRandomSource(2026);
    GrindstoneMenu menu;
    int row;

    GrindstoneTrace(RegistryAccess.Frozen access, DataOutputStream out) {
        this.access = access;
        this.out = out;
        buf = new RegistryFriendlyByteBuf(Unpooled.buffer(), access);
        client = GameProtocols.CLIENTBOUND_TEMPLATE.bind(RegistryFriendlyByteBuf.decorator(access));
        when(level.registryAccess()).thenReturn(access);
        when(level.enabledFeatures()).thenReturn(FeatureFlags.DEFAULT_FLAGS);
        when(level.getRandom()).thenReturn(random);
        when(player.level()).thenReturn(level);
    }

    void flush() throws Exception {
        out.writeInt(buf.readableBytes());
        buf.readBytes(out, buf.readableBytes());
        buf.clear();
    }

    void packet(Packet<? super ClientGamePacketListener> packet) throws Exception {
        client.codec().encode(buf, packet);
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
        packet(new ClientboundContainerSetContentPacket(14, menu.incrementStateId(), menu.getItems(), menu.getCarried()));
    }

    void scenario(ItemStack first, ItemStack second) throws Exception {
        var inventory = new Inventory(player, new EntityEquipment());
        when(player.getInventory()).thenReturn(inventory);
        menu = new GrindstoneMenu(14, inventory) {
            @Override public CraftInventoryView getBukkitView() { return null; }
        };
        input(first);
        input(second);
        menu.getSlot(30).set(first.copy());
        menu.getSlot(31).set(second.copy());
        packet(new ClientboundOpenScreenPacket(14, menu.getType(), Component.translatable("container.grindstone_title")));
        menu.clicked(30, 0, ContainerInput.QUICK_MOVE, player);
        snapshot();
        menu.clicked(31, 0, ContainerInput.QUICK_MOVE, player);
        snapshot();
        var output = menu.getSlot(2);
        // The isolated menu has no ServerLevel access on take. Invoke the
        // real result slot's calculation before the inputs are consumed.
        int amount = -1;
        if (output.hasItem()) {
            var experience = output.getClass().getDeclaredMethod("getExperienceAmount", Level.class);
            experience.setAccessible(true);
            amount = (Integer)experience.invoke(output, level);
        }
        out.writeInt(amount);
        out.writeInt(random.nextInt());
        var mode = switch (row++ % 4) {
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

    void scenarios() throws Exception {
        var registry = access.lookupOrThrow(Registries.ENCHANTMENT);
        for (var holder : registry.listElements().toList()) {
            for (int n : new int[]{1, holder.value().getMaxLevel(), 255}) {
                var book = new ItemStack(Items.ENCHANTED_BOOK);
                book.set(DataComponents.CUSTOM_NAME, Component.literal("Library 雪"));
                book.enchant(holder, n);
                book.set(DataComponents.REPAIR_COST, 8);
                scenario(book, ItemStack.EMPTY);
                var pick = new ItemStack(Items.DIAMOND_PICKAXE);
                pick.setDamageValue(1337);
                pick.enchant(holder, n);
                pick.set(DataComponents.REPAIR_COST, 15);
                scenario(pick, ItemStack.EMPTY);
                var other = new ItemStack(Items.DIAMOND_PICKAXE);
                other.setDamageValue(982);
                other.enchant(registry.getOrThrow(Enchantments.VANISHING_CURSE), 2);
                other.enchant(registry.getOrThrow(Enchantments.BINDING_CURSE), 4);
                other.enchant(registry.getOrThrow(Enchantments.EFFICIENCY), 5);
                scenario(pick, other);
            }
        }
        for (var item : BuiltInRegistries.ITEM) {
            var first = new ItemStack(item);
            if (!first.isDamageableItem()) continue;
            var second = first.copy();
            first.setDamageValue(first.getMaxDamage()-1);
            first.set(DataComponents.CUSTOM_NAME, Component.literal("Keep this"));
            second.setDamageValue(second.getMaxDamage()/2);
            second.set(DataComponents.CUSTOM_NAME, Component.literal("Discard this"));
            scenario(first, second);
        }
        var enchanted = new ItemStack(Items.STONE);
        enchanted.enchant(registry.getOrThrow(Enchantments.UNBREAKING), 1);
        scenario(enchanted, ItemStack.EMPTY);
        scenario(enchanted.copyWithCount(4), ItemStack.EMPTY);
        scenario(new ItemStack(Items.STONE), ItemStack.EMPTY);
        scenario(new ItemStack(Items.IRON_PICKAXE), new ItemStack(Items.STONE));
        scenario(new ItemStack(Items.IRON_PICKAXE), new ItemStack(Items.DIAMOND_PICKAXE));
        var book = new ItemStack(Items.ENCHANTED_BOOK);
        book.enchant(registry.getOrThrow(Enchantments.MENDING), 1);
        scenario(book, book);
        scenario(ItemStack.EMPTY, book);
    }

    static void run(RegistryAccess.Frozen access, Path path) throws Exception {
        var instance = mock(MinecraftServer.class);
        when(instance.registryAccess()).thenReturn(access);
        try (var facade = mockStatic(MinecraftServer.class);
             var events = mockStatic(CraftEventFactory.class);
             var out = new DataOutputStream(Files.newOutputStream(path.resolve("trace")))) {
            facade.when(MinecraftServer::getServer).thenReturn(instance);
            var trace = new GrindstoneTrace(access, out);
            events.when(() -> CraftEventFactory.callPrepareGrindstoneEvent(isNull(), any())).thenAnswer(call -> {
                trace.menu.getSlot(2).set(call.getArgument(1));
                return null;
            });
            try {
                trace.scenarios();
                Bootstrap.realStdoutPrintln("TRACE grindstone menus " + trace.row);
            } finally {
                trace.buf.release();
            }
        }
    }
}
