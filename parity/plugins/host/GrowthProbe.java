import java.nio.ByteBuffer;
import java.util.Collections;
import java.util.List;
import net.minecraft.server.Bootstrap;
import net.minecraft.world.level.block.Block;
import net.minecraft.world.level.block.Blocks;
import net.minecraft.world.level.block.VineBlock;
import net.minecraft.world.level.block.state.properties.BlockStateProperties;
import org.bukkit.Location;
import org.bukkit.Material;
import org.bukkit.TreeType;
import org.bukkit.block.BlockState;
import org.bukkit.entity.Player;
import org.bukkit.event.EventPriority;
import org.bukkit.event.Listener;
import org.bukkit.event.block.BlockFertilizeEvent;
import org.bukkit.event.world.StructureGrowEvent;
import static org.mockito.Mockito.*;

/** Feed captured changes across a chunk seam through the real plugin manager. */
final class GrowthProbe implements Listener {
    private final LiveHost host;
    private final org.bukkit.block.Block sapling, log, leaf;
    private final StringBuilder events = new StringBuilder();
    private Player actor;
    private TreeType species;
    private List<BlockState> changes;

    private GrowthProbe(LiveHost host) {
        this.host = host;
        sapling = block(15, 64);
        log = block(15, 65);
        leaf = block(16, 65);
        var owner = host.manager.getPlugin("Foundation");
        host.manager.registerEvent(StructureGrowEvent.class, this, EventPriority.NORMAL,
            (listener, event) -> grow((StructureGrowEvent) event), owner);
        host.manager.registerEvent(BlockFertilizeEvent.class, this, EventPriority.NORMAL,
            (listener, event) -> fertilize((BlockFertilizeEvent) event), owner);
    }

    private org.bukkit.block.Block block(int x, int y) {
        var world = host.blocks.world;
        var block = mock(org.bukkit.block.Block.class);
        when(block.getWorld()).thenReturn(world);
        when(block.getX()).thenReturn(x);
        when(block.getY()).thenReturn(y);
        when(block.getZ()).thenReturn(2);
        when(block.getLocation()).thenReturn(new Location(world, x, y, 2));
        when(world.getBlockAt(x, y, 2)).thenReturn(block);
        return block;
    }

    private void grow(StructureGrowEvent event) {
        changes = event.getBlocks();
        boolean jungle = species == TreeType.SMALL_JUNGLE || species == TreeType.JUNGLE;
        var side = species == TreeType.JUNGLE ? Material.VINE : jungle ? Material.JUNGLE_LEAVES : Material.OAK_LEAVES;
        if (event.isAsynchronous() || !host.isPrimaryThread() || event.isCancelled()
            || !event.getLocation().equals(sapling.getLocation()) || event.getSpecies() != species
            || event.isFromBonemeal() != (actor != null) || event.getPlayer() != actor
            || changes.size() != 3 || changes.get(0).getBlock() != sapling || !changes.get(0).isPlaced()
            || changes.get(1).getBlock() != log || changes.get(1).getType() != (jungle ? Material.JUNGLE_LOG : Material.OAK_LOG)
            || changes.get(2).getBlock() != leaf || changes.get(2).getType() != side) {
            throw new AssertionError("Structure context");
        }
        if (species == TreeType.REDWOOD) {
            changes.remove(1);
            changes.getFirst().setBlockData(Blocks.SPRUCE_LOG.defaultBlockState().asBlockData());
        }
        if (species == TreeType.ACACIA && actor != null) {
            changes.add(RustWorld.anchoredSnapshot(block(17, 66), Blocks.STONE.defaultBlockState(), true));
        }
        event.setCancelled(species == TreeType.BIG_TREE || species == TreeType.BIRCH || species == TreeType.REDWOOD);
        events.append('G');
    }

    private void fertilize(BlockFertilizeEvent event) {
        var blocks = event.getBlocks();
        if (actor == null || event.getPlayer() != actor || event.getBlock() != sapling || event.isAsynchronous()
            || event.isCancelled() != (species == TreeType.BIRCH || species == TreeType.REDWOOD)
            || (species != null && blocks != changes)) throw new AssertionError("Fertilize context");
        if (species == null) {
            if (blocks.size() != 1 || blocks.getFirst().getType() != Material.OAK_SAPLING) {
                throw new AssertionError("Sapling stage");
            }
        } else if (species == TreeType.REDWOOD) {
            // ItemStack.useOn passes the same mutable list and seeds cancellation from structure growth.
            if (blocks.size() != 2 || blocks.getFirst().getType() != Material.SPRUCE_LOG
                || blocks.getLast().getBlock() != leaf) throw new AssertionError("Missing structure edits");
            blocks.getLast().setBlockData(Blocks.SPRUCE_LEAVES.defaultBlockState().asBlockData());
            Collections.reverse(blocks);
            event.setCancelled(false);
        } else if (species == TreeType.ACACIA) {
            if (blocks.size() != 4 || blocks.getLast().getType() != Material.STONE)
                throw new AssertionError("Missing added snapshot");
            blocks.remove(1);
            blocks.set(0, RustWorld.anchoredSnapshot(sapling, Blocks.DIRT.defaultBlockState(), true));
            Collections.reverse(blocks);
        } else if (species == TreeType.MEGA_REDWOOD) {
            event.setCancelled(true);
        }
        events.append('F');
    }

    private void check(Player player, int feature, TreeType tree, String order, String reply) {
        actor = player;
        species = tree;
        changes = null;
        events.setLength(0);
        var packet = ByteBuffer.allocate(68).putInt(15).putInt(64).putInt(2).putInt(feature);
        if (feature == 0) {
            var stage = Blocks.OAK_SAPLING.defaultBlockState().setValue(BlockStateProperties.STAGE, 1);
            packet.putInt(1).putInt(15).putInt(64).putInt(2).putInt(Block.getId(stage));
        } else {
            boolean jungle = feature == 11 || feature == 12;
            int trunk = Block.getId((jungle ? Blocks.JUNGLE_LOG : Blocks.OAK_LOG).defaultBlockState());
            var side = feature == 12 ? Blocks.VINE.defaultBlockState().setValue(VineBlock.WEST, true)
                : (jungle ? Blocks.JUNGLE_LEAVES : Blocks.OAK_LEAVES).defaultBlockState();
            packet.putInt(3).putInt(15).putInt(64).putInt(2).putInt(trunk)
                .putInt(15).putInt(65).putInt(2).putInt(trunk)
                .putInt(16).putInt(65).putInt(2).putInt(Block.getId(side));
        }
        var result = player == null ? host.environment(34, packet.array(), packet.position())
            : GrowthEvents.dispatch(host, player, packet.array(), packet.position());
        if (!order.contentEquals(events) || !reply.equals(result)) {
            throw new AssertionError("Growth " + feature + " events " + events + " reply " + result);
        }
    }

    static void run(LiveHost host, Player player) {
        doReturn(true).when(host).ownsEntity(player);
        when(host.owns(1, 0)).thenReturn(true);
        var probe = new GrowthProbe(host);
        probe.check(null, 1, TreeType.TREE, "G", "allow");
        probe.check(null, 2, TreeType.BIG_TREE, "G", "cancel");
        probe.check(player, 3, TreeType.BIRCH, "GF", "cancel");
        probe.check(player, 4, TreeType.REDWOOD, "GF", "edit 2:" + Block.getId(Blocks.SPRUCE_LEAVES.defaultBlockState())
            + " 0:" + Block.getId(Blocks.SPRUCE_LOG.defaultBlockState()));
        probe.check(player, 5, TreeType.MEGA_REDWOOD, "GF", "cancel");
        probe.check(player, 6, TreeType.MEGA_PINE, "GF", "allow");
        probe.check(null, 7, TreeType.ACACIA, "G", "allow");
        probe.check(player, 7, TreeType.ACACIA, "GF",
            "blocks 00000011004200000002%08x00000010004100000002%08x0000000f004000000002%08x".formatted(
                Block.getId(Blocks.STONE.defaultBlockState()), Block.getId(Blocks.OAK_LEAVES.defaultBlockState()),
                Block.getId(Blocks.DIRT.defaultBlockState())));
        probe.check(null, 8, TreeType.DARK_OAK, "G", "allow");
        probe.check(player, 8, TreeType.DARK_OAK, "GF", "allow");
        probe.check(null, 9, TreeType.PALE_OAK, "G", "allow");
        probe.check(player, 9, TreeType.PALE_OAK, "GF", "allow");
        probe.check(null, 10, TreeType.CHERRY, "G", "allow");
        probe.check(player, 10, TreeType.CHERRY, "GF", "allow");
        probe.check(null, 11, TreeType.SMALL_JUNGLE, "G", "allow");
        probe.check(player, 11, TreeType.SMALL_JUNGLE, "GF", "allow");
        probe.check(null, 12, TreeType.JUNGLE, "G", "allow");
        probe.check(player, 12, TreeType.JUNGLE, "GF", "allow");
        probe.check(player, 0, null, "F", "allow");
        probe.check(null, 0, null, "", "cancel");
        when(host.owns(1, 0)).thenReturn(false);
        probe.check(null, 1, TreeType.TREE, "", "cancel");
        int[] reversed = new int[2048];
        for (int i = 0; i < reversed.length; i++) reversed[i] = ((2047 - i) << 16) | (i == 0 ? 0x1234 : 5);
        String packed = GrowthEvents.editReply(reversed);
        if (packed.length() != GrowthEvents.replyLimit(32788) || !packed.startsWith("packed 7ff1234")
            || !packed.endsWith("0000005")) throw new AssertionError("Large growth reply");
        Bootstrap.realStdoutPrintln("GROWTH PROBE verified event order, cancellation, edits and ownership");
    }
}
