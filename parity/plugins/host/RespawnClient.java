import java.net.Socket;
import java.util.Optional;
import net.minecraft.SharedConstants;
import net.minecraft.core.BlockPos;
import net.minecraft.core.Direction;
import net.minecraft.network.chat.Component;
import net.minecraft.network.protocol.game.*;
import net.minecraft.server.Bootstrap;
import net.minecraft.world.InteractionHand;
import net.minecraft.world.entity.Pose;
import net.minecraft.world.level.GameType;
import net.minecraft.world.level.block.Blocks;
import net.minecraft.world.level.block.state.properties.BlockStateProperties;
import net.minecraft.world.phys.BlockHitResult;
import net.minecraft.world.phys.Vec3;

/** The real client checks the new terrain center, player position, rotation
 * and complete chunk batch before confirming each respawn. */
public final class RespawnClient {
    private static void occupancy(LocalClient client, BlockPos head, boolean occupied) throws Exception {
        for (var pos : new BlockPos[]{head, head.north()}) {
            var update = client.next(ClientboundBlockUpdatePacket.class);
            if (!update.getPos().equals(pos) || !update.getBlockState().is(Blocks.BED.red())
                || update.getBlockState().getValue(BlockStateProperties.OCCUPIED) != occupied) {
                throw new AssertionError("Bed occupancy " + update);
            }
        }
    }

    private static void bedTrial(int port, LocalClient first) throws Exception {
        try (var socket = new Socket()) {
            var client = new LocalClient(socket, port, "BedTrial", first);
            client.accept(client.join(new Vec3(40.5, 64, 40.5)));
            client.initialView(false);
            client.next(ClientboundCommandsPacket.class);
            client.switchMode(GameType.SURVIVAL, "Survival", true);
            client.command("time set midnight");
            client.message("Set the time to 18000");
            var head = new BlockPos(42, 64, 40);
            client.placeBed(head);
            // Click the foot twice. Spawn is selected before the first sleep veto.
            var hit = new BlockHitResult(Vec3.atBottomCenterOf(head.north()).add(0, 9.0 / 16, 0),
                Direction.UP, head.north(), false);
            client.send(client.server, new ServerboundUseItemOnPacket(InteractionHand.MAIN_HAND, hit, 2));
            client.message(Component.translatable("block.minecraft.set_spawn").getString());
            client.checkInteractionSwing(InteractionHand.MAIN_HAND);
            if (client.checkBlockAck(2).clicked().getValue(BlockStateProperties.OCCUPIED)) {
                throw new AssertionError("Cancelled entry occupied the bed");
            }
            long swingDone = client.next(ClientboundSetTimePacket.class).gameTime() + 6;
            while (client.next(ClientboundSetTimePacket.class).gameTime() < swingDone) {
                // Let the denied interaction's swing finish before the next click.
            }
            var landing = Vec3.atBottomCenterOf(head.west());
            // Second cycle permits deep sleep. A vetoed clock proposal must
            // leave the vote alive for the listener's edit on the next tick.
            for (int sequence = 3; sequence <= 4; ++sequence) {
                if (sequence == 4) client.send(client.server, new ServerboundMovePlayerPacket.Rot(0, 0, true, false));
                client.send(client.server, new ServerboundUseItemOnPacket(InteractionHand.MAIN_HAND, hit, sequence));
                var asleep = client.next(ClientboundSetEntityDataPacket.class);
                if (asleep.packedItems().getFirst().value() != Pose.SLEEPING
                    || !asleep.packedItems().getLast().value().equals(Optional.of(head))) throw new AssertionError("Missing sleep");
                client.accept(client.checkPosition(Vec3.atBottomCenterOf(head).add(0, 11.0 / 16, 0)));
                client.checkInteractionSwing(InteractionHand.MAIN_HAND);
                occupancy(client, head, true);
                client.checkBlockAck(sequence);
                var status = client.next(ClientboundSystemChatPacket.class);
                if (!status.overlay() || !status.content().equals(Component.translatable("sleep.skipping_night"))) {
                    throw new AssertionError("Wrong sleep vote " + status);
                }
                if (sequence == 3) {
                    var sweetDreams = Component.translatable("chat.type.advancement.task", "BedTrial",
                        Component.translatable("chat.square_brackets", Component.translatable("advancements.adventure.sleep_in_bed.title")));
                    client.message(sweetDreams.getString());
                    client.message("Deep sleep veto 100");
                    // A vetoed player stays asleep across the next clock update.
                    client.next(ClientboundSetTimePacket.class);
                    client.playerCommand(ServerboundPlayerCommandPacket.Action.STOP_SLEEPING);
                    client.checkQuiet(224); // The first leave is cancelled too.
                    client.playerCommand(ServerboundPlayerCommandPacket.Action.STOP_SLEEPING);
                }
                var wake = client.next(ClientboundAnimatePacket.class);
                var awake = client.next(ClientboundSetEntityDataPacket.class);
                if (wake.getId() != asleep.id() || wake.getAction() != ClientboundAnimatePacket.WAKE_UP
                    || awake.id() != asleep.id() || awake.packedItems().getFirst().value() != Pose.STANDING
                    || !awake.packedItems().getLast().value().equals(Optional.empty())) throw new AssertionError("Missing wake");
                client.accept(client.checkPosition(landing));
                occupancy(client, head, false);
            }
            client.command("time query day");
            var reply = client.next(ClientboundSystemChatPacket.class).content().getString();
            int day = Integer.parseInt(reply.substring("The time is ".length()));
            if (day < 2345 || day >= 2600) throw new AssertionError("Clock edit lost " + reply);

            var remote = new Vec3(1576.5, 64, 40.5);
            client.travelWithPostTeleport("tp 1576.5 64 40.5", remote, 2, 98);
            client.command("garden respawn default");
            client.message("Next respawn default");
            DeathClient.fallAndCheck(client, 0, "BedTrial fell from a high place");
            client.respawnAt(remote, landing, -90, 0, true);
            client.checkQuiet(226);
        }
    }

    public static void main(String[] args) throws Exception {
        var errors = System.err;
        Thread.currentThread().setUncaughtExceptionHandler((thread, error) -> {
            error.printStackTrace(errors);
            errors.flush();
        });
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        LocalClient client;
        try (var socket = new Socket()) {
            var spawn = new Vec3(40.5, 64, 40.5);
            var remote = new Vec3(1576.5, 64, 40.5);
            var target = new Vec3(3112.5, 64, 40.5);
            client = new LocalClient(socket, Integer.parseInt(args[0]), "RespawnTrial", null);
            client.accept(client.join(spawn));
            client.initialView(false);
            client.next(ClientboundCommandsPacket.class);
            client.switchMode(GameType.SURVIVAL, "Survival", true);
            for (boolean redirected : new boolean[]{false, true}) {
                client.travelWithPostTeleport("tp 1576.5 64 40.5", remote, 2, 98);
                String trial = redirected ? "redirect" : "default";
                client.command("garden respawn " + trial);
                client.message("Next respawn " + trial);
                DeathClient.fallAndCheck(client, 0, "RespawnTrial fell from a high place");
                var menu = client.respawnAt(remote, redirected ? target : spawn,
                    redirected ? 31.5f : 0, redirected ? -14 : 0, true);
                if (menu.items().stream().anyMatch(stack -> !stack.isEmpty())) throw new AssertionError("Respawn menu");
                client.checkQuiet(redirected ? 222 : 220);
            }
        }
        Bootstrap.realStdoutPrintln("CLIENT VERIFIED RESPAWN LOCATIONS");
        // Wait until the first session has left the roster and the sleep vote.
        System.in.read();
        bedTrial(Integer.parseInt(args[0]), client);
        Bootstrap.realStdoutPrintln("CLIENT VERIFIED BED EVENTS");
    }
}
