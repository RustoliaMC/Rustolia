import java.net.Socket;
import java.util.List;
import net.minecraft.SharedConstants;
import net.minecraft.core.BlockPos;
import net.minecraft.core.Direction;
import net.minecraft.network.chat.Component;
import net.minecraft.network.protocol.game.ClientboundBlockUpdatePacket;
import net.minecraft.network.protocol.game.ClientboundCommandsPacket;
import net.minecraft.network.protocol.game.ClientboundContainerSetContentPacket;
import net.minecraft.network.protocol.game.ClientboundContainerSetSlotPacket;
import net.minecraft.network.protocol.game.ClientboundRemoveEntitiesPacket;
import net.minecraft.network.protocol.game.ClientboundSetPlayerInventoryPacket;
import net.minecraft.network.protocol.game.ServerboundContainerClosePacket;
import net.minecraft.network.protocol.game.ServerboundMovePlayerPacket;
import net.minecraft.network.protocol.game.ServerboundPlayerActionPacket;
import net.minecraft.network.protocol.game.ServerboundSetCarriedItemPacket;
import net.minecraft.network.protocol.game.ServerboundUseItemOnPacket;
import net.minecraft.server.Bootstrap;
import net.minecraft.sounds.SoundEvents;
import net.minecraft.world.InteractionHand;
import net.minecraft.world.inventory.ContainerInput;
import net.minecraft.world.item.Item;
import net.minecraft.world.item.ItemStack;
import net.minecraft.world.item.Items;
import net.minecraft.world.level.block.Block;
import net.minecraft.world.level.block.Blocks;
import net.minecraft.world.level.block.ChiseledBookShelfBlock;
import net.minecraft.world.level.block.RespawnAnchorBlock;
import net.minecraft.world.level.block.entity.SignTextSlot;
import net.minecraft.world.level.block.state.BlockState;
import net.minecraft.world.phys.BlockHitResult;
import net.minecraft.world.phys.Vec3;

/** Observe the state of the three blocks through the actual play codec. */
public final class SignalClient {
    static void trace(BlockState lever, BlockState wire, BlockState lamp) {
        Bootstrap.realStdoutPrintln("SIGNAL STATES " + Block.getId(lever) + " " + Block.getId(wire) + " " + Block.getId(lamp));
    }

    private static void use(LocalClient client, int slot, BlockPos at, int sequence) throws Exception {
        client.send(client.server, new ServerboundSetCarriedItemPacket(slot));
        var hit = new BlockHitResult(Vec3.atBottomCenterOf(at.above()), Direction.UP, at, false);
        client.send(client.server, new ServerboundUseItemOnPacket(InteractionHand.MAIN_HAND, hit, sequence));
    }

    private static BlockState update(LocalClient client, BlockPos at, Block expected) throws Exception {
        var change = client.next(ClientboundBlockUpdatePacket.class);
        if (!change.getPos().equals(at) || !change.getBlockState().is(expected)) {
            throw new AssertionError("Expected " + expected + " at " + at + ", received " + change.getBlockState()
                + " at " + change.getPos());
        }
        return change.getBlockState();
    }

    private static void hopper(LocalClient client) throws Exception {
        var output = new BlockPos(42, 64, 40);
        client.command("setblock 42 65 40 hopper");
        client.checkUpdate(output.above(), Blocks.HOPPER);
        client.message("Changed the block at 42, 65, 40");
        client.give(9, Items.STONE, 1);
        var hopper = client.openStorage(7, true);
        if (!hopper.items().get(5).is(Items.STONE) || hopper.items().get(5).getCount() != 1
            || !hopper.items().subList(0, 5).stream().allMatch(ItemStack::isEmpty)) throw new AssertionError("Hopper setup");
        client.click(hopper.containerId(), -1, 5, 0, ContainerInput.QUICK_MOVE);
        var moved = client.next(ClientboundContainerSetContentPacket.class);
        if (moved.containerId() != hopper.containerId() || !moved.items().getFirst().is(Items.STONE)
            || moved.items().getFirst().getCount() != 1 || !moved.items().get(5).isEmpty()) throw new AssertionError("Hopper input");

        // Supply the output only after the deposit, keeping the source menu open.
        client.command("setblock 42 64 40 chest");
        client.checkUpdate(output, Blocks.CHEST);
        client.message("Changed the block at 42, 64, 40");
        var debit = client.next(ClientboundContainerSetSlotPacket.class);
        if (debit.getContainerId() != hopper.containerId() || debit.getSlot() != 0 || !debit.getItem().isEmpty()) {
            throw new AssertionError("Hopper transfer debit " + debit);
        }
        client.send(client.server, new ServerboundContainerClosePacket(hopper.containerId()));
        var chest = client.openStorage(8, false);
        if (!chest.items().getFirst().is(Items.DIAMOND) || chest.items().getFirst().getCount() != 1
            || !chest.items().subList(1, 28).stream().allMatch(ItemStack::isEmpty)) {
            throw new AssertionError("Hopper transfer replacement " + chest);
        }
        client.send(client.server, new ServerboundContainerClosePacket(chest.containerId()));
        client.checkQuiet(720);

        // Throw east. The first veto leaves the same stack in range for
        // the next tick despite the ordinary player pickup delay.
        client.command("setblock 41 64 40 hopper");
        client.checkUpdate(new BlockPos(41, 64, 40), Blocks.HOPPER);
        client.message("Changed the block at 41, 64, 40");
        client.send(client.server, new ServerboundMovePlayerPacket.Rot(-90, 0, true, false));
        client.give(39, Items.EMERALD, 3);
        client.send(client.server, new ServerboundPlayerActionPacket(
            ServerboundPlayerActionPacket.Action.DROP_ALL_ITEMS, BlockPos.ZERO, Direction.DOWN, 0));
        var dropped = client.next(ClientboundSetPlayerInventoryPacket.class);
        if (dropped.slot() != 3 || !dropped.contents().isEmpty()) throw new AssertionError("Hopper throw " + dropped);
        client.itemSpawn(Items.EMERALD, 3);
        var removed = client.next(ClientboundRemoveEntitiesPacket.class);
        if (removed.entityIds().size() != 1) throw new AssertionError("Hopper removal " + removed);
        client.checkQuiet(722);
    }

    private static void signs(LocalClient client) throws Exception {
        var sign = new BlockPos(38, 64, 40);
        var empty = List.of("", "", "", "");
        // The initial editor always opens the front. Facing east during
        // placement puts the player on the back side for the second edit.
        client.send(client.server, new ServerboundMovePlayerPacket.Rot(-90, 0, true, false));
        client.give(40, Items.OAK_SIGN, 1);
        use(client, 4, sign.below(), 9);
        client.checkUpdate(sign, Blocks.OAK_SIGN);
        LocalClient.checkSign(client.signData(sign), empty, empty);
        client.signEditor(sign, SignTextSlot.FRONT);
        client.checkBlockAck(9);

        // Only the unchecked veto leaves the editor open without a resync.
        client.sendSign(sign, SignTextSlot.FRONT, List.of("unchecked", "", "", ""));
        client.checkQuiet(724);
        client.sendSign(sign, SignTextSlot.FRONT, List.of("rejected", "old", "", ""));
        client.checkUpdate(sign, Blocks.OAK_SIGN);
        LocalClient.checkSign(client.signData(sign), empty, empty);

        use(client, 5, sign, 10);
        client.signEditor(sign, SignTextSlot.BACK);
        client.checkBlockAck(10);
        client.sendSign(sign, SignTextSlot.BACK, List.of("§aLeaf", "", "erase", "🍏"));
        client.checkUpdate(sign, Blocks.OAK_SIGN);
        LocalClient.checkSign(client.signData(sign), empty, List.of("Leaf", "Oak: 4", "", "🍏 east"));
        client.checkQuiet(726);
    }

    private static final BlockPos ANCHOR = new BlockPos(42, 64, 38);
    private static final BlockPos SHELF = new BlockPos(38, 64, 42);

    private static void prepareInteractions(LocalClient client) throws Exception {
        client.send(client.server, new ServerboundMovePlayerPacket.Rot(0, 0, true, false));
        client.give(42, Items.RESPAWN_ANCHOR, 1);
        client.give(43, Items.CHISELED_BOOKSHELF, 1);
        use(client, 6, ANCHOR.below(), 11);
        client.checkUpdate(ANCHOR, Blocks.RESPAWN_ANCHOR);
        client.checkBlockAck(11);
        use(client, 7, SHELF.below(), 12);
        client.checkUpdate(SHELF, Blocks.CHISELED_BOOKSHELF);
        client.checkBlockAck(12);
        client.give(42, Items.GLOWSTONE, 2);
        client.give(43, Items.BOOK, 2);
    }

    private static void veto(LocalClient client, int slot, Item held, BlockState expected, int seq) throws Exception {
        var correction = client.next(ClientboundContainerSetSlotPacket.class);
        if (correction.getContainerId() != 0 || correction.getSlot() != 36 + slot || !correction.getItem().is(held)
            || correction.getItem().getCount() != 2 || client.checkBlockAck(seq).clicked() != expected)
            throw new AssertionError("Incorrect hand or block on veto " + correction);
    }

    private static void interactions(LocalClient client) throws Exception {
        var anchor = Blocks.RESPAWN_ANCHOR.defaultBlockState();
        use(client, 6, ANCHOR, 13);
        veto(client, 6, Items.GLOWSTONE, anchor, 13);
        use(client, 6, ANCHOR, 14);
        var charged = anchor.setValue(RespawnAnchorBlock.CHARGE, 1);
        client.checkInteractionUpdate(ANCHOR, charged, SoundEvents.RESPAWN_ANCHOR_CHARGE);
        client.checkSlot(6, Items.GLOWSTONE, 1);
        if (client.checkBlockAck(14).clicked() != charged) throw new AssertionError("Missing anchor charge");

        // Denying the block vetoes insertion. Denying just the held item still lets the block insert.
        var shelf = Blocks.CHISELED_BOOKSHELF.defaultBlockState();
        var hit = new BlockHitResult(Vec3.atLowerCornerOf(SHELF).add(.5, .25, 0), Direction.NORTH, SHELF, false);
        client.send(client.server, new ServerboundSetCarriedItemPacket(7));
        client.send(client.server, new ServerboundUseItemOnPacket(InteractionHand.MAIN_HAND, hit, 15));
        veto(client, 7, Items.BOOK, shelf, 15);
        client.send(client.server, new ServerboundUseItemOnPacket(InteractionHand.MAIN_HAND, hit, 16));
        var filled = shelf.setValue(ChiseledBookShelfBlock.SLOT_OCCUPIED_PROPERTIES.get(4), true);
        client.checkInteractionUpdate(SHELF, filled, SoundEvents.CHISELED_BOOKSHELF_INSERT);
        client.checkSlot(7, Items.BOOK, 1);
        if (client.checkBlockAck(16).clicked() != filled) throw new AssertionError("Missing book");

        // On the top face the block passes, so denying the item must prevent glowstone placement.
        use(client, 6, SHELF, 17);
        var result = client.checkBlockAck(17);
        if (result.clicked() != filled || !result.adjacent().isAir()) throw new AssertionError("Denied placement");
        client.checkQuiet(728);
    }

    public static void main(String[] args) throws Exception {
        var errors = System.err;
        Thread.currentThread().setUncaughtExceptionHandler((thread, error) -> {
            error.printStackTrace(errors);
            errors.flush();
        });
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        try (var socket = new Socket()) {
            var client = new LocalClient(socket, Integer.parseInt(args[0]), "SignalTrial", null);
            client.accept(client.join(new Vec3(40.5, 64, 40.5)));
            client.initialView(false);
            client.next(ClientboundCommandsPacket.class);
            client.command("gamerule random_tick_speed 0");
            client.message(Component.translatable("commands.gamerule.set", "random_tick_speed", "0").getString());
            client.command("gamerule random_tick_speed");
            client.message(Component.translatable("commands.gamerule.query", "random_tick_speed", "0").getString());
            var sounds = client.enableLeverSounds();
            var source = new BlockPos(40, 64, 42);
            client.give(36, Items.LEVER, 1);
            client.give(37, Items.REDSTONE, 1);
            client.give(38, Items.REDSTONE_LAMP, 1);
            use(client, 0, source.below(), 1);
            var lever = update(client, source, Blocks.LEVER);
            client.checkBlockAck(1);
            use(client, 1, source.east().below(), 2);
            var wire = update(client, source.east(), Blocks.REDSTONE_WIRE);
            client.checkBlockAck(2);
            use(client, 2, source.east(2).below(), 3);
            var lamp = update(client, source.east(2), Blocks.REDSTONE_LAMP);
            client.checkBlockAck(3);
            for (int click = 0; click < 3; click++) {
                use(client, 3, source, click + 4);
                if (click > 0) {
                    var change = update(client, source, Blocks.LEVER);
                    if (change == lever) throw new AssertionError("Missing lever change");
                    lever = change;
                    wire = update(client, source.east(), Blocks.REDSTONE_WIRE);
                }
                if (click == 1) lamp = update(client, source.east(2), Blocks.REDSTONE_LAMP);
                var correction = client.checkBlockAck(click + 4);
                if (correction.clicked() != lever) throw new AssertionError("Wrong lever correction");
                client.checkQuiet(710 + click * 2);
                if (sounds.size() != click) throw new AssertionError("Wrong click count " + sounds);
                if (click > 0) {
                    var sound = sounds.getLast();
                    if (sound.getPitch() != (click == 1 ? 0.6F : 0.5F)
                            || !new Vec3(sound.getX(), sound.getY(), sound.getZ()).equals(Vec3.atCenterOf(source))) {
                        throw new AssertionError("Wrong click " + sound);
                    }
                }
                trace(lever, wire, lamp);
            }
            // The harness signals us once the delayed lamp handler ran.
            Bootstrap.realStdoutPrintln("CLIENT WAITING FOR LAMP");
            if (System.in.read() < 0) throw new AssertionError("Missing lamp signal");
            client.checkQuiet(718);
            trace(lever, wire, lamp);
            Bootstrap.realStdoutPrintln("CLIENT VERIFIED REDSTONE");
            hopper(client);
            Bootstrap.realStdoutPrintln("CLIENT VERIFIED HOPPER REPLACEMENT");
            signs(client);
            Bootstrap.realStdoutPrintln("CLIENT VERIFIED SIGN EDITS");
            prepareInteractions(client);
            client.lecternEvents();
            Bootstrap.realStdoutPrintln("CLIENT VERIFIED LECTERN EVENTS");
            interactions(client);
            Bootstrap.realStdoutPrintln("CLIENT VERIFIED SHELF AND ANCHOR");
        }
    }
}
