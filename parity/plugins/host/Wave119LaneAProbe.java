import io.netty.buffer.ByteBufUtil;
import io.netty.buffer.Unpooled;
import io.papermc.paper.plugin.manager.PaperPluginManagerImpl;
import java.nio.ByteBuffer;
import java.util.List;
import net.kyori.adventure.text.Component;
import net.kyori.adventure.text.TranslatableComponent;
import net.kyori.adventure.text.format.NamedTextColor;
import net.minecraft.SharedConstants;
import net.minecraft.core.component.DataComponents;
import net.minecraft.core.registries.Registries;
import net.minecraft.nbt.CompoundTag;
import net.minecraft.network.RegistryFriendlyByteBuf;
import net.minecraft.server.Bootstrap;
import net.minecraft.server.network.Filterable;
import net.minecraft.world.item.Item;
import net.minecraft.world.item.ItemStack;
import net.minecraft.world.item.Items;
import net.minecraft.world.item.component.CustomData;
import net.minecraft.world.item.component.WritableBookContent;
import net.minecraft.world.item.enchantment.Enchantments;
import org.bukkit.Bukkit;
import org.bukkit.World;
import org.bukkit.block.Block;
import org.bukkit.craftbukkit.CraftRegistry;
import org.bukkit.craftbukkit.CraftServer;
import org.bukkit.craftbukkit.enchantments.CraftEnchantment;
import org.bukkit.craftbukkit.entity.CraftPlayer;
import org.bukkit.craftbukkit.inventory.CraftItemFactory;
import org.bukkit.craftbukkit.inventory.CraftItemStack;
import org.bukkit.entity.Player;
import org.bukkit.event.enchantment.EnchantItemEvent;
import org.bukkit.event.enchantment.PrepareItemEnchantEvent;
import org.bukkit.event.player.PlayerEditBookEvent;
import org.bukkit.event.player.PlayerItemConsumeEvent;
import org.bukkit.event.player.PlayerJoinEvent;
import org.bukkit.event.player.PlayerSwapHandItemsEvent;
import org.bukkit.inventory.view.EnchantmentView;

import static org.mockito.Mockito.*;

public final class Wave119LaneAProbe {
    private static void check(boolean condition, String message) {
        if (!condition) throw new AssertionError(message);
    }

    private static RegistryFriendlyByteBuf buffer() {
        return new RegistryFriendlyByteBuf(Unpooled.buffer(), CraftRegistry.getMinecraftRegistry());
    }

    private static void writeStack(RegistryFriendlyByteBuf out, ItemStack stack) {
        out.writeVarInt(stack.getCount());
        if (stack.isEmpty()) return;
        Item.STREAM_CODEC.encode(out, stack.typeHolder());
        var patch = stack.getComponentsPatch().split();
        out.writeVarInt(patch.added().size()).writeVarInt(patch.removed().size());
        patch.added().keySet().forEach(type -> writeComponent(out, stack, type));
        patch.removed().forEach(type -> net.minecraft.core.component.DataComponentType.STREAM_CODEC.encode(out, type));
    }

    private static <T> void writeComponent(RegistryFriendlyByteBuf out, ItemStack stack,
            net.minecraft.core.component.DataComponentType<T> type) {
        net.minecraft.core.component.DataComponentType.STREAM_CODEC.encode(out, type);
        type.streamCodec().encode(out, stack.get(type));
    }

    private static ItemStack replacement(String reply) {
        check(reply.startsWith("stack:"), "missing stack replacement");
        var input = new RegistryFriendlyByteBuf(Unpooled.wrappedBuffer(ByteBufUtil.decodeHexDump(reply.substring(6))),
            CraftRegistry.getMinecraftRegistry());
        try {
            check(input.readVarInt() == input.readableBytes(), "incorrect stack length");
            var stack = ItemStack.OPTIONAL_UNTRUSTED_STREAM_CODEC.decode(input);
            check(!input.isReadable(), "trailing stack bytes");
            return stack;
        } finally {
            input.release();
        }
    }

    private static void items() throws Exception {
        var server = mock(CraftServer.class);
        when(server.getLogger()).thenReturn(java.util.logging.Logger.getLogger(Wave119LaneAProbe.class.getName()));
        when(server.getItemFactory()).thenReturn(CraftItemFactory.instance());
        Bukkit.setServer(server);
        var manager = mock(PaperPluginManagerImpl.class);
        var player = mock(CraftPlayer.class);
        var host = mock(LiveHost.class);
        var field = LiveHost.class.getDeclaredField("manager");
        field.setAccessible(true);
        field.set(host, manager);

        var custom = new CompoundTag();
        custom.putString("probe", "metadata");
        var changed = new ItemStack(Items.APPLE);
        changed.set(DataComponents.CUSTOM_DATA, CustomData.of(custom));
        changed.remove(DataComponents.FOOD);
        var wrapped = CraftItemStack.asBukkitCopy(changed);
        doAnswer(call -> {
            PlayerSwapHandItemsEvent event = call.getArgument(0);
            event.setMainHandItem(wrapped);
            event.setOffHandItem(null);
            return null;
        }).when(manager).callEvent(any(PlayerSwapHandItemsEvent.class));
        doAnswer(call -> {
            PlayerItemConsumeEvent event = call.getArgument(0);
            event.setItem(wrapped);
            event.setReplacement(wrapped);
            return null;
        }).when(manager).callEvent(any(PlayerItemConsumeEvent.class));
        var pages = java.util.Collections.nCopies(20, "listener page ".repeat(17));
        doAnswer(call -> {
            PlayerEditBookEvent event = call.getArgument(0);
            var meta = event.getNewBookMeta();
            meta.setPages(pages);
            event.setNewBookMeta(meta);
            return null;
        }).when(manager).callEvent(any(PlayerEditBookEvent.class));

        var input = buffer();
        try {
            writeStack(input, new ItemStack(Items.APPLE));
            writeStack(input, new ItemStack(Items.STICK));
            var swap = ItemChanges.swap(manager, player, ByteBufUtil.getBytes(input), input.readableBytes()).split(" ");
            check(swap.length == 3 && swap[0].equals("swap"), "swap rejected metadata");
            check(ItemStack.matches(changed, replacement(swap[1])) && swap[2].equals("1"), "swap edited stacks");

            input.clear().writeBoolean(false);
            writeStack(input, new ItemStack(Items.APPLE));
            var consume = LifeEvents.dispatch(host, player, 19, ByteBufUtil.getBytes(input), input.readableBytes()).split(" ");
            check(consume.length == 3 && consume[0].equals("consume"), "consume rejected metadata");
            check(ItemStack.matches(changed, replacement(consume[1]))
                && ItemStack.matches(changed, replacement(consume[2])), "consume and hand replacement");

            input.clear().writeByte(0);
            var book = new ItemStack(Items.WRITABLE_BOOK);
            book.set(DataComponents.CUSTOM_DATA, CustomData.of(custom));
            writeStack(input, book);
            book.set(DataComponents.WRITABLE_BOOK_CONTENT, new WritableBookContent(List.of(Filterable.passThrough("packet page"))));
            writeStack(input, book);
            var edit = ItemChanges.editBook(manager, player, ByteBufUtil.getBytes(input), input.readableBytes());
            check(edit.startsWith("book "), "book rejected metadata");
            var result = replacement(edit.substring(5));
            check(result.get(DataComponents.CUSTOM_DATA).copyTag().equals(custom), "book lost custom data");
            check(result.get(DataComponents.WRITABLE_BOOK_CONTENT).getPages(false).toList().equals(pages),
                "book did not use listener pages");
        } finally {
            input.release();
        }
    }

    private static void enchanting() {
        var manager = mock(PaperPluginManagerImpl.class);
        var world = mock(World.class);
        var block = mock(Block.class);
        var player = mock(Player.class);
        when(world.getBlockAt(2, 64, 3)).thenReturn(block);
        var registry = CraftRegistry.getMinecraftRegistry().lookupOrThrow(Registries.ENCHANTMENT);
        var sharp = registry.getOrThrow(Enchantments.SHARPNESS);
        var mending = registry.getOrThrow(Enchantments.MENDING);
        int sharpId = registry.asHolderIdMap().getId(sharp), mendingId = registry.asHolderIdMap().getId(mending);
        doAnswer(call -> {
            PrepareItemEnchantEvent event = call.getArgument(0);
            var view = (EnchantmentView) event.getView();
            check(event.getEnchantBlock() == block && event.getEnchantmentBonus() == 12, "table and bookshelf count");
            check(view.getEnchantmentSeed() == 31 && view.getTopInventory().getSecondary().getAmount() == 3, "enchanting view");
            check(event.getOffers()[0].getEnchantmentLevel() == 2 && event.getOffers()[1] != null, "initial offers");
            event.getOffers()[0].setCost(9);
            event.getOffers()[0].setEnchantment(CraftEnchantment.minecraftHolderToBukkit(mending));
            event.getOffers()[1] = null;
            return null;
        }).when(manager).callEvent(any(PrepareItemEnchantEvent.class));
        doAnswer(call -> {
            EnchantItemEvent event = call.getArgument(0);
            check(event.getLevelHint() == 2 && event.whichButton() == 0 && event.getExpLevelCost() == 4, "offer click");
            check(event.getEnchantsToAdd().size() == 2 && event.getEnchantsToAdd().get(event.getEnchantmentHint()) == 2,
                "complete enchantment proposal");
            event.setExpLevelCost(19);
            event.getEnchantsToAdd().clear();
            event.getEnchantsToAdd().put(CraftEnchantment.minecraftHolderToBukkit(mending), 3);
            return null;
        }).when(manager).callEvent(any(EnchantItemEvent.class));
        var input = buffer();
        try {
            for (int subtype : new int[]{9, 10}) {
                input.clear().writeByte(subtype).writeByte(0).writeInt(2).writeInt(64).writeInt(3)
                    .writeInt(subtype == 9 ? 12 : 4).writeInt(0).writeInt(31);
                input.writeInt(4).writeInt(sharpId).writeInt(2);
                input.writeInt(8).writeInt(sharpId).writeInt(3);
                input.writeInt(0).writeInt(-1).writeInt(-1);
                input.writeInt(2).writeInt(sharpId).writeInt(2).writeInt(mendingId).writeInt(1);
                writeStack(input, new ItemStack(Items.DIAMOND_SWORD));
                writeStack(input, new ItemStack(Items.LAPIS_LAZULI, 3));
                var reply = ByteBuffer.wrap(InventoryExtraEvents.enchant(manager, world, player,
                    ByteBufUtil.getBytes(input), input.readableBytes()));
                check(reply.get() == 2, "enchanting reply rejected");
                if (subtype == 9) {
                    check(reply.getInt() == 9 && reply.getInt() == mendingId && reply.getInt() == 2, "edited offer");
                    check(reply.getInt() == 0 && reply.getInt() == -1 && reply.getInt() == -1, "removed offer");
                } else {
                    check(reply.getInt() == 19 && reply.getInt() == 1 && reply.getInt() == mendingId
                        && reply.getInt() == 3 && !reply.hasRemaining(), "edited cost and enchantment map");
                }
            }
        } finally {
            input.release();
        }
    }

    private static void join() throws Exception {
        var host = mock(LiveHost.class);
        var manager = mock(PaperPluginManagerImpl.class);
        var field = LiveHost.class.getDeclaredField("manager");
        field.setAccessible(true);
        field.set(host, manager);
        var player = mock(Player.class);
        var viewer = mock(Player.class);
        var hidden = mock(Player.class);
        when(hidden.getClientOption(com.destroystokyo.paper.ClientOption.CHAT_VISIBILITY))
            .thenReturn(com.destroystokyo.paper.ClientOption.ChatVisibility.HIDDEN);
        when(host.onlinePlayers()).thenReturn(List.of(player, viewer, hidden));
        var name = Component.text("Player");
        var replacement = Component.text("Welcome!", NamedTextColor.AQUA);
        when(player.displayName()).thenReturn(name);
        doCallRealMethod().when(host).notifyPlayer(player, LiveHost.Lifecycle.JOIN);
        doAnswer(call -> {
            PlayerJoinEvent event = call.getArgument(0);
            check(event.joinMessage() instanceof TranslatableComponent message
                && message.key().equals("multiplayer.player.joined") && message.color() == NamedTextColor.YELLOW
                && message.arguments().getFirst().asComponent().equals(name), "default join message");
            event.joinMessage(replacement);
            return null;
        }).doAnswer(call -> {
            call.<PlayerJoinEvent>getArgument(0).joinMessage(null);
            return null;
        }).doAnswer(call -> {
            call.<PlayerJoinEvent>getArgument(0).joinMessage(Component.empty());
            return null;
        }).when(manager).callEvent(any(PlayerJoinEvent.class));
        for (int i = 0; i < 3; i++) {
            host.notifyPlayer(player, LiveHost.Lifecycle.JOIN);
        }
        verify(player).sendMessage(replacement);
        verify(viewer).sendMessage(replacement);
        verify(player, times(1)).sendMessage(any(Component.class));
        verify(viewer, times(1)).sendMessage(any(Component.class));
        verify(hidden, never()).sendMessage(any(Component.class));
    }

    public static void main(String[] args) throws Exception {
        var stderr = System.err;
        Thread.currentThread().setUncaughtExceptionHandler((thread, failure) -> failure.printStackTrace(stderr));
        CraftAliases.install();
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        CraftRegistry.setMinecraftRegistry(RegistryDump.load().compositeAccess());
        switch (args[0]) {
            case "176" -> items();
            case "180" -> enchanting();
            case "186" -> join();
            default -> throw new IllegalArgumentException("Unknown issue " + args[0]);
        }
        Bootstrap.realStdoutPrintln("Lane A regression passed #" + args[0]);
    }
}
