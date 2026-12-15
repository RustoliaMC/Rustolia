import java.net.Socket;
import java.util.List;
import net.minecraft.SharedConstants;
import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.network.protocol.game.*;
import net.minecraft.server.Bootstrap;
import net.minecraft.world.InteractionHand;
import net.minecraft.world.item.Item;
import net.minecraft.world.item.ItemStack;
import net.minecraft.world.item.Items;
import net.minecraft.world.level.GameType;
import net.minecraft.world.phys.Vec3;

/** Compare actual packets and listener messages with ServerPlayer.completeUsingItem. */
public final class ConsumeClient {
    record Trial(int slot, Item item, int count, boolean creative, boolean cancelled,
                 boolean food, boolean forced) {
        InteractionHand hand() { return slot == 40 ? InteractionHand.OFF_HAND : InteractionHand.MAIN_HAND; }
        int menuSlot() { return slot == 40 ? 45 : 36 + slot; }
    }

    static List<Trial> trials() {
        return List.of(
            new Trial(0, Items.BREAD, 2, true, true, false, true),
            new Trial(40, Items.APPLE, 1, true, false, true, true),
            new Trial(1, Items.COOKIE, 2, false, false, true, false),
            new Trial(40, Items.DRIED_KELP, 1, false, false, true, true),
            new Trial(2, Items.POTATO, 2, false, false, false, false),
            new Trial(3, Items.BEETROOT, 3, false, false, false, false),
            new Trial(4, Items.MELON_SLICE, 2, false, false, true, false),
            new Trial(5, Items.SWEET_BERRIES, 1, false, false, true, true));
    }

    static void trace(String text) {
        Bootstrap.realStdoutPrintln("USETRACE " + text);
    }

    static void result(ItemStack item) {
        trace("result " + BuiltInRegistries.ITEM.getKey(item.getItem()) + " " + item.getCount());
    }

    private static ItemStack forcedSlot(LocalClient client, int slot) throws Exception {
        var packet = client.next(ClientboundContainerSetSlotPacket.class);
        if (packet.getContainerId() != 0 || packet.getSlot() != slot || packet.getStateId() <= 0) {
            throw new AssertionError("Wrong corrective menu slot " + packet);
        }
        return packet.getItem();
    }

    static void forced(LocalClient client, int slot, Item item, int count) throws Exception {
        var result = forcedSlot(client, slot);
        if (!result.is(item) || result.getCount() != count) throw new AssertionError("Correction " + result);
    }

    private static String health(LocalClient client) throws Exception {
        var hp = client.next(ClientboundSetHealthPacket.class);
        if (hp.getHealth() != 20) throw new AssertionError("Unexpected health");
        return "food " + hp.getFood() + " " + hp.getSaturation();
    }

    private static void run(LocalClient client, Trial trial, int sequence) throws Exception {
        if (trial.slot() != 40) client.send(client.server, new ServerboundSetCarriedItemPacket(trial.slot()));
        client.send(client.server, new ServerboundUseItemPacket(trial.hand(), sequence, 0, 0));
        client.checkFlags(trial.slot() == 40 ? 3 : 1);
        client.checkBlockAck(sequence);
        var messages = client.collectListenerMessages();
        int complete = client.next(ClientboundEntityEventPacket.class).getEventId();
        if (trial.cancelled()) {
            client.next(ClientboundBundleDelimiterPacket.class);
            client.next(ClientboundBundleDelimiterPacket.class);
        }
        String food = trial.food() ? health(client) : null;
        ItemStack result;
        if (trial.forced()) {
            result = forcedSlot(client, trial.menuSlot());
        } else {
            var slot = client.next(ClientboundSetPlayerInventoryPacket.class);
            if (slot.slot() != trial.slot()) throw new AssertionError("Wrong inventory slot");
            result = slot.contents();
        }
        if (trial.cancelled()) food = health(client);
        client.checkFlags(trial.slot() == 40 ? 2 : 0);
        if (trial.food()) {
            client.checkFoodSounds(net.minecraft.sounds.SoundEvents.GENERIC_EAT.value(), new Vec3(40.5, 64, 40.5));
        }
        client.checkQuiet(2000 + sequence);
        client.finishListenerMessages();
        if (messages.size() != (trial.food() ? 2 : 1)) throw new AssertionError("Unexpected listener messages " + messages);
        trace("complete " + complete);
        trace(messages.getFirst());
        if (trial.cancelled()) trace("bundle");
        if (trial.food()) {
            trace(messages.getLast());
            trace(food);
        }
        if (trial.forced()) trace("force " + trial.hand());
        if (trial.cancelled()) trace(food);
        result(result);
    }

    public static void main(String[] args) throws Exception {
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        try (var socket = new Socket()) {
            var client = new LocalClient(socket, Integer.parseInt(args[0]), "ConsumeTrial", null);
            client.accept(client.join(new Vec3(40.5, 64, 40.5)));
            client.initialView(false);
            client.next(ClientboundCommandsPacket.class);
            client.command("garden taste");
            client.message("Tasting enabled");
            int sequence = 0;
            for (boolean creative : new boolean[]{true, false}) {
                for (var trial : trials()) {
                    if (trial.creative() == creative) client.give(trial.menuSlot(), trial.item(), trial.count());
                }
                if (!creative) client.switchMode(GameType.SURVIVAL, "Survival", true);
                for (var trial : trials()) {
                    if (trial.creative() == creative) run(client, trial, ++sequence);
                }
            }
        }
        Bootstrap.realStdoutPrintln("CLIENT VERIFIED CONSUMPTION");
    }
}
