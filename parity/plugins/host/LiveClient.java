import java.net.Socket;
import java.util.Objects;
import java.util.concurrent.Callable;
import net.minecraft.core.BlockPos;
import net.minecraft.core.Direction;
import net.minecraft.network.protocol.game.ServerboundPlayerActionPacket;
import net.minecraft.network.protocol.game.ServerboundUseItemOnPacket;
import net.minecraft.server.level.ClientInformation;
import net.minecraft.world.InteractionHand;
import net.minecraft.world.item.Items;
import net.minecraft.world.level.block.Block;
import net.minecraft.world.level.block.Blocks;
import net.minecraft.world.phys.BlockHitResult;
import net.minecraft.world.phys.Vec3;
import org.bukkit.craftbukkit.CraftRegistry;

/** Exercise actual serialized play actions using the shared Canvas client. */
final class LiveClient {
    static final String PLAYER = "PluginPlayer";
    static final BlockPos TARGET = new BlockPos(42, 63, 40);
    static final BlockPos PLACED = new BlockPos(42, 64, 41);

    static void place(LocalClient client, InteractionHand hand, int sequence, Block expected)
            throws Exception {
        var hit = new BlockHitResult(new Vec3(42.5, 64, 41.5), Direction.UP, PLACED.below(), false);
        client.send(client.server, new ServerboundUseItemOnPacket(hand, hit, sequence));
        if (expected != Blocks.AIR) client.checkUpdate(PLACED, expected);
        var correction = client.checkBlockAck(sequence);
        if (!correction.adjacent().is(expected)) throw new AssertionError("Wrong placement correction");
    }

    static LocalClient visit(int port, LocalClient first, Runnable grant,
                             Callable<?> awaitTasks, Callable<?> awaitArrival) throws Exception {
        boolean restart = first != null;
        try (var socket = new Socket()) {
            var client = new LocalClient(socket, port, restart ? "PluginReopen" : PLAYER, first,
                ClientInformation.createDefault(), Objects.requireNonNull(CraftRegistry.getMinecraftRegistry()));
            client.accept(client.join(new Vec3(40.5, 64, 40.5)));
            // A fresh LocalServer must restore the opened surface and placed
            // stone from disk, including chunk lighting.
            client.initialView(restart);
            client.checkQuiet(1);
            if (!restart) {
                client.send(client.server, new ServerboundPlayerActionPacket(
                    ServerboundPlayerActionPacket.Action.START_DESTROY_BLOCK, TARGET, Direction.UP, 1));
                client.checkUpdate(TARGET, Blocks.GRASS_BLOCK);
                client.checkBlockAck(1);
                client.give(45, Items.GLASS, 3);
                place(client, InteractionHand.OFF_HAND, 2, Blocks.AIR);
                grant.run();
                client.give(36, Items.DIRT, 4);
                place(client, InteractionHand.MAIN_HAND, 3, Blocks.AIR);
                client.give(36, Items.STONE, 5);
                place(client, InteractionHand.MAIN_HAND, 4, Blocks.STONE);
                client.breakBlock(TARGET, 5);
                // Keep the view and its ticket pinned for the scheduled reads.
                awaitTasks.call();
                client.travel("tp 1576.5 64 40.5", new Vec3(1576.5, 64, 40.5), 2, 98);
                awaitArrival.call();
                client.checkQuiet(10);
            }
            return client;
        }
    }
}
