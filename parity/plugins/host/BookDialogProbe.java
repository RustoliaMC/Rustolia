import io.papermc.paper.dialog.Dialog;
import java.util.ArrayList;
import java.util.List;
import net.kyori.adventure.inventory.Book;
import net.kyori.adventure.text.Component;
import net.minecraft.SharedConstants;
import net.minecraft.core.component.DataComponents;
import net.minecraft.network.protocol.Packet;
import net.minecraft.network.protocol.common.ClientboundClearDialogPacket;
import net.minecraft.network.protocol.common.ClientboundShowDialogPacket;
import net.minecraft.network.protocol.game.ClientboundOpenBookPacket;
import net.minecraft.network.protocol.game.ClientboundSetPlayerInventoryPacket;
import net.minecraft.server.Bootstrap;
import net.minecraft.world.InteractionHand;
import net.minecraft.world.item.ItemStack;
import net.minecraft.world.item.Items;
import net.minecraft.world.item.component.WrittenBookContent;
import org.bukkit.craftbukkit.CraftRegistry;
import org.bukkit.craftbukkit.inventory.CraftItemStack;
import org.bukkit.entity.Player;
import org.bukkit.inventory.PlayerInventory;

import static org.mockito.Mockito.*;

final class BookDialogProbe {
    private static void check(boolean condition, String message) {
        if (!condition) throw new AssertionError(message);
    }

    private static void checkBook(List<Packet<?>> bundle, String page) {
        check(bundle.size() == 3, "Book bundle size");
        var temporary = (ClientboundSetPlayerInventoryPacket) bundle.get(0);
        var open = (ClientboundOpenBookPacket) bundle.get(1);
        var restored = (ClientboundSetPlayerInventoryPacket) bundle.get(2);
        check(temporary.slot() == 4 && restored.slot() == 4, "Book used the wrong hotbar slot");
        check(open.hand() == InteractionHand.MAIN_HAND, "Book opened in the wrong hand");
        check(restored.contents().is(Items.DIAMOND) && restored.contents().getCount() == 2,
            "Book did not restore the held stack");
        var contents = temporary.contents().get(DataComponents.WRITTEN_BOOK_CONTENT);
        check(contents != null && contents.pages().getFirst().raw().getString().equals(page), "Wrong book page");
    }

    public static void main(String[] args) throws Exception {
        var stderr = System.err;
        Thread.currentThread().setUncaughtExceptionHandler((thread, failure) -> failure.printStackTrace(stderr));
        CraftAliases.install();
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        CraftRegistry.setMinecraftRegistry(RegistryDump.load().compositeAccess());

        var player = mock(Player.class);
        var inventory = mock(PlayerInventory.class);
        when(player.isOnline()).thenReturn(true);
        when(player.getEntityId()).thenReturn(3);
        when(player.getInventory()).thenReturn(inventory);
        when(inventory.getHeldItemSlot()).thenReturn(4);
        when(inventory.getItemInMainHand()).thenReturn(CraftItemStack.asBukkitMirror(new ItemStack(Items.DIAMOND, 2)));
        var packets = mock(LiveGame.PlayPackets.class);
        var bundles = new ArrayList<List<Packet<?>>>();
        var singles = new ArrayList<Packet<?>>();
        when(packets.sendBundle(eq(3), anyList())).thenAnswer(call -> bundles.add(call.getArgument(1)));
        when(packets.send(eq(3), any())).thenAnswer(call -> singles.add(call.getArgument(1)));
        LiveGame.attachBooksAndDialogs(player, packets);

        var custom = new ItemStack(Items.STONE);
        var page = net.minecraft.server.network.Filterable.<net.minecraft.network.chat.Component>passThrough(
            net.minecraft.network.chat.Component.literal("Item page"));
        custom.set(DataComponents.WRITTEN_BOOK_CONTENT, new WrittenBookContent(
            net.minecraft.server.network.Filterable.passThrough("title"), "author", 0, List.of(page), true));
        player.openBook(CraftItemStack.asBukkitMirror(custom));
        player.openBook(Book.book(Component.text("title"), Component.text("author"), List.of(Component.text("Adventure page"))));
        check(bundles.size() == 2, "Both overloads must submit one bundle each");
        checkBook(bundles.get(0), "Item page");
        checkBook(bundles.get(1), "Adventure page");
        try {
            player.openBook(CraftItemStack.asBukkitMirror(new ItemStack(Items.STONE)));
            throw new AssertionError("Accepted a stack without written-book content");
        } catch (IllegalArgumentException expected) {
            check(bundles.size() == 2, "Invalid book submitted a packet");
        }

        player.showDialog(Dialog.SERVER_LINKS);
        player.closeDialog();
        check(singles.size() == 2 && singles.get(0) instanceof ClientboundShowDialogPacket
            && singles.get(1) == ClientboundClearDialogPacket.INSTANCE, "Dialog packets were missing or reordered");
        Bootstrap.realStdoutPrintln("PASS #505 book and dialog host bindings");
    }
}
