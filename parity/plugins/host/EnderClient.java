import java.net.Socket;
import net.minecraft.SharedConstants;
import net.minecraft.core.BlockPos;
import net.minecraft.core.Direction;
import net.minecraft.network.chat.Component;
import net.minecraft.network.protocol.game.*;
import net.minecraft.server.Bootstrap;
import net.minecraft.world.InteractionHand;
import net.minecraft.world.inventory.ContainerInput;
import net.minecraft.world.inventory.MenuType;
import net.minecraft.world.item.Item;
import net.minecraft.world.item.Items;
import net.minecraft.world.level.block.Blocks;
import net.minecraft.world.phys.BlockHitResult;
import net.minecraft.world.phys.Vec3;

/** Two players open the same block with different permissions. */
public final class EnderClient {
    private static final BlockPos CHEST = new BlockPos(42, 64, 40);
    private static final Vec3 SPAWN = new Vec3(40.5, 64, 40.5);

    private static void use(LocalClient player, int sequence) throws Exception {
        var hit = new BlockHitResult(new Vec3(42.5,64.875,40.5), Direction.UP, CHEST, false);
        player.send(player.server, new ServerboundUseItemOnPacket(InteractionHand.MAIN_HAND, hit, sequence));
    }

    private static ClientboundContainerSetContentPacket open(LocalClient player, int sequence, int rows)
            throws Exception {
        use(player, sequence);
        var open = player.next(ClientboundOpenScreenPacket.class);
        var menus = java.util.List.of(MenuType.GENERIC_9x1, MenuType.GENERIC_9x2, MenuType.GENERIC_9x3,
            MenuType.GENERIC_9x4, MenuType.GENERIC_9x5, MenuType.GENERIC_9x6);
        if (open.getType() != menus.get(rows - 1) || !open.getTitle().equals(Component.translatable("container.enderchest"))) {
            throw new AssertionError("Expected " + rows + " rows, got " + open.getType() + " " + open.getTitle());
        }
        var content = player.next(ClientboundContainerSetContentPacket.class);
        if (content.containerId() != open.getContainerId() || content.items().size() != rows * 9 + 36
            || !content.carriedItem().isEmpty()) throw new AssertionError("Wrong private inventory");
        player.checkBlockAck(sequence);
        return content;
    }

    private static void stored(ClientboundContainerSetContentPacket menu, int index, Item item, int count) {
        var value = menu.items().get(index);
        if (!value.is(item) || value.getCount() != count) throw new AssertionError("Slot " + index + ": " + value);
    }

    private static void deposit(LocalClient player, ClientboundContainerSetContentPacket menu,
                                int index, Item item, int count) throws Exception {
        int hotbar = menu.items().size() - 3;
        stored(menu, hotbar, item, count);
        if (!menu.items().get(index).isEmpty()) throw new AssertionError("Foreign item in private storage");
        player.click(menu.containerId(), -1, index, 6, ContainerInput.SWAP);
        var placed = player.next(ClientboundContainerSetContentPacket.class);
        stored(placed, index, item, count);
        if (!placed.items().get(hotbar).isEmpty()) throw new AssertionError("Item duplicated in hotbar");
    }

    private static void close(LocalClient player, ClientboundContainerSetContentPacket menu) throws Exception {
        player.send(player.server, new ServerboundContainerClosePacket(menu.containerId()));
    }

    private static void rows(LocalClient player, String grants) throws Exception {
        player.command("garden rows " + grants);
        player.message("Rows " + grants);
    }

    public static void main(String[] args) throws Exception {
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        int port = Integer.parseInt(args[0]);
        try (var first = new Socket(); var second = new Socket()) {
            var a = new LocalClient(first, port, "EnderA", null);
            var posA = a.join(SPAWN);
            a.initialView(false);
            var b = new LocalClient(second, port, "EnderB", a);
            var posB = b.join(SPAWN);
            b.initialView(false);
            a.accept(posA);
            a.next(ClientboundCommandsPacket.class);
            b.accept(posB);
            b.next(ClientboundCommandsPacket.class);
            a.checkTabEntry(b);
            a.checkSpawn(b);
            b.checkTabEntry(a);
            b.checkSpawn(a);
            a.command("setblock 42 64 40 ender_chest");
            a.checkUpdate(CHEST, Blocks.ENDER_CHEST);
            a.message("Changed the block at 42, 64, 40");
            b.checkUpdate(CHEST, Blocks.ENDER_CHEST);
            rows(b, "one two");
            b.command("garden vault");
            b.message("Vault 54 false AIR 0 AIR 0");
            a.give(42, Items.DIAMOND, 11);
            var diamonds = Component.translatable("chat.type.advancement.task", "EnderA",
                Component.literal("[").append(Component.translatable("advancements.story.mine_diamond.title")).append("]"));
            a.message(diamonds.getString());
            b.message(diamonds.getString());
            b.give(42, Items.GOLD_INGOT, 3);
            var full = open(a, 1, 6);
            a.checkOpeners(CHEST, 1);
            a.checkContainerSound(1, net.minecraft.sounds.SoundEvents.ENDER_CHEST_OPEN, Vec3.atCenterOf(CHEST));
            var limited = open(b, 2, 2);
            b.checkOpeners(CHEST, 2);
            b.checkContainerSound(1, net.minecraft.sounds.SoundEvents.ENDER_CHEST_OPEN, Vec3.atCenterOf(CHEST));
            deposit(a, full, 53, Items.DIAMOND, 11);
            deposit(b, limited, 0, Items.GOLD_INGOT, 3);
            close(a, full);
            rows(a, "one two four");
            a.give(42, Items.REDSTONE, 5);
            var smaller = open(a, 3, 4);
            deposit(a, smaller, 0, Items.REDSTONE, 5);
            close(a, smaller);
            a.command("garden vault");
            a.message("Vault 36 false REDSTONE 5 AIR 0");
            rows(a, "six");
            full = open(a, 4, 6);
            stored(full, 53, Items.DIAMOND, 11);
            stored(full, 0, Items.REDSTONE, 5);
            a.command("garden vault");
            a.message("Vault 54 true REDSTONE 5 DIAMOND 11");
            close(a, full);
            close(b, limited);
            rows(b, "none");
            var other = open(b, 5, 6);
            stored(other, 0, Items.GOLD_INGOT, 3);
            b.command("garden vault");
            b.message("Vault 54 true GOLD_INGOT 3 AIR 0");
            if (!other.items().get(53).isEmpty()) throw new AssertionError("Hidden rows crossed players");
            close(b, other);
            a.command("setblock 42 65 40 stone");
            a.checkUpdate(CHEST.above(), Blocks.STONE);
            a.message("Changed the block at 42, 65, 40");
            b.checkUpdate(CHEST.above(), Blocks.STONE);
            use(a, 6);
            a.checkBlockAck(6);
            a.command("setblock 42 65 40 glass");
            a.checkUpdate(CHEST.above(), Blocks.GLASS);
            a.message("Changed the block at 42, 65, 40");
            b.checkUpdate(CHEST.above(), Blocks.GLASS);
            var glass = open(a, 7, 6);
            stored(glass, 53, Items.DIAMOND, 11);
            close(a, glass);
            a.command("setblock 42 65 40 air");
            a.checkUpdate(CHEST.above(), Blocks.AIR);
            a.message("Changed the block at 42, 65, 40");
            b.checkUpdate(CHEST.above(), Blocks.AIR);
            rows(a, "one");
            var last = open(a, 8, 1);
            stored(last, 0, Items.REDSTONE, 5);
            a.command("setblock 42 64 40 air");
            a.checkUpdate(CHEST, Blocks.AIR);
            a.message("Changed the block at 42, 64, 40");
            if (a.next(ClientboundContainerClosePacket.class).getContainerId() != last.containerId()) {
                throw new AssertionError("Stale ender menu");
            }
            b.checkUpdate(CHEST, Blocks.AIR);
            a.command("setblock 42 64 40 ender_chest");
            a.checkUpdate(CHEST, Blocks.ENDER_CHEST);
            a.message("Changed the block at 42, 64, 40");
            b.checkUpdate(CHEST, Blocks.ENDER_CHEST);
            var reopened = open(a, 9, 1);
            stored(reopened, 0, Items.REDSTONE, 5);
            a.command("garden vault edit");
            var changed = a.next(ClientboundContainerSetSlotPacket.class);
            if (changed.getContainerId() != reopened.containerId() || changed.getSlot() != 8
                || !changed.getItem().is(Items.EMERALD) || changed.getItem().getCount() != 3) {
                throw new AssertionError("Missing plugin inventory update");
            }
            a.message("Vault 9 true REDSTONE 5 EMERALD 3");
            a.checkQuiet(538);
            b.checkQuiet(539);
            Bootstrap.realStdoutPrintln("CLIENT VERIFIED ENDER CHESTS");
        }
    }
}
