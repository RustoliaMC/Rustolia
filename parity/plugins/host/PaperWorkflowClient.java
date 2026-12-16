import io.papermc.paper.plugin.provider.type.paper.PaperPluginParent;
import java.net.Socket;
import java.nio.file.Path;
import java.util.EnumSet;
import java.util.HashMap;
import java.util.HashSet;
import java.util.jar.JarFile;
import net.minecraft.SharedConstants;
import net.minecraft.core.BlockPos;
import net.minecraft.core.Direction;
import net.minecraft.network.protocol.game.ClientboundAddEntityPacket;
import net.minecraft.network.protocol.game.ClientboundBlockUpdatePacket;
import net.minecraft.network.protocol.game.ClientboundChangeDifficultyPacket;
import net.minecraft.network.protocol.game.ClientboundChunkBatchFinishedPacket;
import net.minecraft.network.protocol.game.ClientboundGameEventPacket;
import net.minecraft.network.protocol.game.ClientboundRemoveEntitiesPacket;
import net.minecraft.network.protocol.game.ClientboundSetEntityDataPacket;
import net.minecraft.network.protocol.game.ClientboundSetHealthPacket;
import net.minecraft.network.protocol.game.ClientboundSetPlayerInventoryPacket;
import net.minecraft.network.protocol.game.ClientboundSystemChatPacket;
import net.minecraft.server.Bootstrap;
import net.minecraft.world.Difficulty;
import net.minecraft.world.entity.EntityTypes;
import net.minecraft.world.item.ItemStack;
import net.minecraft.world.item.Items;
import net.minecraft.world.level.block.Blocks;
import net.minecraft.world.level.block.RotatedPillarBlock;
import net.minecraft.world.phys.Vec3;

final class PaperWorkflowClient {
    private static final Vec3 START = new Vec3(40.5, 64, 40.5);
    private static final Vec3 SPAWN = START.add(2, 0, 0);
    private static final BlockPos EDIT = new BlockPos(42, 63, 40);

    private enum Receipt { OAK, BIRCH, ADVENTURE, OFFHAND, VITALS, HARD }

    private static void check(boolean condition, String message) {
        if (!condition) throw new AssertionError(message);
    }

    private static void canvasRejection(Path path) throws Exception {
        var factory = PaperPluginParent.FACTORY;
        try (var jar = new JarFile(path.toFile())) {
            var meta = factory.create(jar, jar.getJarEntry("paper-plugin.yml"));
            try {
                factory.build(jar, meta, path);
            } catch (RuntimeException rejected) {
                Bootstrap.realStdoutPrintln("CANVAS REJECTED " + rejected.getMessage());
                return;
            }
            throw new AssertionError("Canvas accepted an unmarked Paper plugin");
        }
    }

    private static void workflow(LocalClient client) throws Exception {
        var messages = client.collectListenerMessages();
        client.accept(client.join(START));
        client.finishListenerMessages();
        boolean joined = messages.contains("Workflow joined");
        boolean chunks = false;
        while (!joined || !chunks) {
            var packet = client.receivePlayPacket();
            if (packet instanceof ClientboundChunkBatchFinishedPacket) chunks = true;
            if (packet instanceof ClientboundSystemChatPacket chat && !chat.overlay()
                && chat.content().getString().equals("Workflow joined")) joined = true;
        }
        client.command("workflow");

        var missing = EnumSet.allOf(Receipt.class);
        var spawns = new HashMap<Integer, ClientboundAddEntityPacket>();
        var emeralds = new HashSet<Integer>();
        var removals = new HashSet<Integer>();
        int sheep = -1, item = -1, removed = -1;
        while (!(missing.isEmpty() && removed > 0 && removals.contains(sheep) && emeralds.contains(item))) {
            var packet = client.receivePlayPacket();
            switch (packet) {
                case ClientboundSystemChatPacket chat when !chat.overlay() -> {
                    var words = chat.content().getString().split(" ");
                    if (words.length == 4 && words[0].equals("Workflow") && words[1].equals("spawned")) {
                        sheep = Integer.parseInt(words[2]);
                        item = Integer.parseInt(words[3]);
                        check(sheep > 0 && item > 0 && sheep != item, "Workflow entity IDs");
                    }
                    if (words.length == 3 && words[0].equals("Workflow") && words[1].equals("removed")) {
                        removed = Integer.parseInt(words[2]);
                    }
                }
                case ClientboundBlockUpdatePacket block when block.getPos().equals(EDIT) -> {
                    if (missing.remove(Receipt.OAK)) {
                        check(block.getBlockState().equals(Blocks.OAK_LOG.defaultBlockState()), "Expected oak log");
                    } else {
                        check(missing.remove(Receipt.BIRCH) && block.getBlockState().equals(
                            Blocks.BIRCH_LOG.defaultBlockState().setValue(RotatedPillarBlock.AXIS, Direction.Axis.X)),
                            "Expected horizontal birch log");
                    }
                }
                case ClientboundGameEventPacket mode when mode.getEvent() == ClientboundGameEventPacket.CHANGE_GAME_MODE -> {
                    check(mode.getParam() == 2 && missing.remove(Receipt.ADVENTURE), "Expected Adventure mode");
                }
                case ClientboundSetPlayerInventoryPacket slot when slot.slot() == 40 -> {
                    var stack = slot.contents();
                    check(stack.is(Items.DIAMOND) && stack.getCount() == 3 && stack.getComponentsPatch().isEmpty()
                        && missing.remove(Receipt.OFFHAND), "Expected three offhand diamonds");
                }
                case ClientboundSetHealthPacket health when health.getHealth() == 14.0f
                    && health.getFood() == 12 && health.getSaturation() == 3.5f -> missing.remove(Receipt.VITALS);
                case ClientboundChangeDifficultyPacket difficulty -> {
                    check(difficulty.difficulty() == Difficulty.HARD && !difficulty.locked()
                        && missing.remove(Receipt.HARD), "Expected unlocked Hard difficulty");
                }
                case ClientboundAddEntityPacket add -> spawns.put(add.getId(), add);
                case ClientboundSetEntityDataPacket data -> {
                    if (data.packedItems().stream().anyMatch(field -> field.id() == 8
                        && field.value() instanceof ItemStack stack && stack.is(Items.EMERALD)
                        && stack.getCount() == 2 && stack.getComponentsPatch().isEmpty())) emeralds.add(data.id());
                }
                case ClientboundRemoveEntitiesPacket gone -> {
                    for (int id : gone.entityIds()) {
                        if (spawns.containsKey(id)) removals.add(id);
                    }
                }
                default -> {}
            }
        }
        var sheepSpawn = spawns.get(sheep);
        var itemSpawn = spawns.get(item);
        check(removed == sheep && sheepSpawn.getType() == EntityTypes.SHEEP, "Expected tracked sheep removal");
        check(itemSpawn != null && itemSpawn.getType() == EntityTypes.ITEM && !removals.contains(item),
            "Expected tracked emerald item");
        for (var add : new ClientboundAddEntityPacket[]{sheepSpawn, itemSpawn}) {
            var position = new Vec3(add.getX(), add.getY(), add.getZ());
            // The tracker can pair an entity after it has ticked.
            check(position.distanceToSqr(SPAWN) < 1, "Unexpected " + add.getType() + " spawn position " + position);
        }
    }

    public static void main(String[] args) throws Exception {
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        if (args.length == 2 && args[0].equals("canvas-rejection")) {
            canvasRejection(Path.of(args[1]));
        } else {
            try (var socket = new Socket()) {
                workflow(new LocalClient(socket, Integer.parseInt(args[0]), "WorkflowPlayer", null));
            }
            Bootstrap.realStdoutPrintln("CLIENT VERIFIED PAPER WORKFLOW");
        }
    }
}
