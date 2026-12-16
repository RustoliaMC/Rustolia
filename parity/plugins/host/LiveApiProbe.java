import java.net.Socket;
import java.util.concurrent.CompletableFuture;
import net.minecraft.core.BlockPos;
import net.minecraft.core.Direction;
import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.network.protocol.game.ClientboundBlockChangedAckPacket;
import net.minecraft.network.protocol.game.ClientboundBlockUpdatePacket;
import net.minecraft.network.protocol.game.ClientboundGameEventPacket;
import net.minecraft.network.protocol.game.ClientboundSetPlayerInventoryPacket;
import net.minecraft.network.protocol.game.ClientboundSystemChatPacket;
import net.minecraft.network.protocol.game.ServerboundUseItemOnPacket;
import net.minecraft.world.InteractionHand;
import net.minecraft.world.entity.EntityTypes;
import net.minecraft.world.item.Items;
import net.minecraft.world.level.block.Block;
import net.minecraft.world.level.block.Blocks;
import net.minecraft.world.phys.BlockHitResult;
import net.minecraft.world.phys.Vec3;
import org.bukkit.block.Furnace;
import org.bukkit.entity.EntityType;
import org.bukkit.entity.Player;

final class LiveApiProbe {
    private static final BlockPos FURNACE = new BlockPos(41, 64, 40);
    private static final BlockPos EDIT = new BlockPos(42, 63, 40);
    private static final int SLOT = 40;
    private static final String MESSAGE = "Rust bridge says héllo";
    private static volatile boolean previewVerified;

    static void verifyPreview(LiveHost host, Player player, BlockPos pos, int proposed) {
        if (!pos.equals(FURNACE)) return;
        var api = host.api;
        int dimension = host.worlds.index(player.getWorld());
        int stone = api.blockStateId("stone");
        if (stone < 0 || api.blockStateAt(dimension, pos.getX(), pos.getY(), pos.getZ()) != proposed
            || api.blockSet(dimension, EDIT.getX(), EDIT.getY(), EDIT.getZ(), stone) != -1) {
            throw new AssertionError("Live block placement preview must be read-only");
        }
        previewVerified = true;
    }

    static void verify(LiveHost host, Player player) {
        if (!previewVerified) throw new AssertionError("Missing live block placement preview");
        var api = host.api;
        var worlds = host.worlds;
        var location = player.getLocation();
        int dimension = worlds.index(location.getWorld());
        int x = location.getBlockX(), y = location.getBlockY(), z = location.getBlockZ();
        int state = api.blockStateId("minecraft:oak_log[axis=y]");
        int block = api.blockStateAt(dimension, x, y, z);
        int registry = api.registryId("minecraft:block", "minecraft:stone");
        double health = api.playerHealth(player.getEntityId());
        if (state != Block.getId(Blocks.OAK_LOG.defaultBlockState())
            || block != worlds.level(dimension).stateIdAt(x, y, z)
            || registry != BuiltInRegistries.BLOCK.getId(Blocks.STONE)
            || !Double.isFinite(health) || health != player.getHealth()) {
            throw new AssertionError("Live Rust plugin API mismatch " + state + "/" + block + "/" + registry + "/" + health);
        }
        int flags = api.configFlags();
        if (flags != Integer.getInteger("rustolia.probe.configFlags", RustApiBridge.CACHE_ENTITY_TYPES)) {
            throw new AssertionError("Unexpected live Canvas config flags " + flags);
        }
        int before = host.entityTypes.lookups();
        var first = host.entityTypes.toBukkit(EntityTypes.COW);
        var second = host.entityTypes.toBukkit(EntityTypes.COW);
        int expectedLookups = (flags & RustApiBridge.CACHE_ENTITY_TYPES) != 0 ? 1 : 2;
        if (first != EntityType.COW || first != second || host.entityTypes.lookups() - before != expectedLookups) {
            throw new AssertionError("Entity type lookup did not honor the live cache setting");
        }

        var furnace = location.getWorld().getBlockAt(FURNACE.getX(), FURNACE.getY(), FURNACE.getZ());
        var configured = (Furnace) furnace.getState();
        var captured = (Furnace) furnace.getState(true);
        var live = (Furnace) furnace.getState(false);
        if (configured.isSnapshot() != ((flags & RustApiBridge.TILE_ENTITY_SNAPSHOTS) != 0)
            || !captured.isSnapshot() || live.isSnapshot() || captured.getCookTime() != live.getCookTime()) {
            throw new AssertionError("Furnace state did not honor snapshot defaults and overrides");
        }

        int editX = EDIT.getX(), editY = EDIT.getY(), editZ = EDIT.getZ();
        int offOwner = CompletableFuture.supplyAsync(() -> api.blockSet(dimension, editX, editY, editZ, state)).join();
        if (offOwner != -2
            || api.blockSet(dimension, FURNACE.getX(), FURNACE.getY(), FURNACE.getZ(), state) != -1
            || api.blockSet(dimension, editX, editY, editZ, state) != 1
            || api.blockSet(dimension, editX, editY, editZ, state) != 0
            || api.blockStateAt(dimension, editX, editY, editZ) != state) {
            throw new AssertionError("Unexpected live block write status");
        }

        int id = player.getEntityId();
        if (api.playerHasPermission(id, "bridge.paper") != 1
            || api.playerHasPermission(id, "bridge.missing") != 0
            || api.playerHasPermission(id, "é".repeat(129)) >= 0
            || api.playerHasPermission(Integer.MAX_VALUE, "bridge.paper") >= 0
            || api.playerSendMessage(Integer.MAX_VALUE, MESSAGE) != 0
            || api.playerSendMessage(id, "é".repeat(4097)) >= 0
            || api.playerSendMessage(id, MESSAGE) != 1
            || api.playerSetGameMode(Integer.MAX_VALUE, 0) != 0
            || api.playerSetGameMode(id, 4) >= 0
            || api.playerSetGameMode(id, 2) != 1
            || api.playerSetItem(Integer.MAX_VALUE, SLOT, "minecraft:diamond", 3) != 0
            || api.playerSetItem(id, SLOT, "minecraft:diamond", 65) != -1
            || api.playerSetItem(id, SLOT, "minecraft:diamond", 3) != 1
            || api.playerSetItem(id, SLOT, "", 0) != 1) {
            throw new AssertionError("Unexpected live player API status");
        }
        net.minecraft.server.Bootstrap.realStdoutPrintln("RUSTOLIA LIVE API VERIFIED");
    }

    public static void main(String[] args) throws Exception {
        net.minecraft.SharedConstants.tryDetectVersion();
        net.minecraft.server.Bootstrap.bootStrap();
        boolean setup = args.length == 2 && args[1].equals("setup");
        int port = Integer.parseInt(args[0]);
        var spawn = new Vec3(40.5, 64, 40.5);
        try (var socket = new Socket()) {
            var client = new LocalClient(socket, port, setup ? "BridgeSetup" : "BridgeProbe", null);
            client.accept(client.join(spawn));
            if (setup) {
                client.give(36, Items.FURNACE, 1);
                var hit = new BlockHitResult(Vec3.atBottomCenterOf(FURNACE), Direction.UP, FURNACE.below(), false);
                client.send(client.server, new ServerboundUseItemOnPacket(InteractionHand.MAIN_HAND, hit, 1));
                while (true) {
                    if (client.receivePlayPacket() instanceof ClientboundBlockChangedAckPacket ack && ack.sequence() == 1) return;
                }
            }
            boolean delivered = false, changedMode = false, changedBlock = false, set = false, cleared = false;
            while (!delivered || !changedMode || !changedBlock || !cleared) {
                var packet = client.receivePlayPacket();
                if (packet instanceof ClientboundSystemChatPacket chat && !chat.overlay()) {
                    delivered |= chat.content().getString().equals(MESSAGE);
                }
                if (packet instanceof ClientboundGameEventPacket event
                    && event.getEvent() == ClientboundGameEventPacket.CHANGE_GAME_MODE) {
                    if (event.getParam() != 2) throw new AssertionError("Unexpected game mode " + event.getParam());
                    changedMode = true;
                }
                if (packet instanceof ClientboundBlockUpdatePacket update && update.getPos().equals(EDIT)) {
                    if (!update.getBlockState().equals(Blocks.OAK_LOG.defaultBlockState())) {
                        throw new AssertionError("Unexpected live block update " + update.getBlockState());
                    }
                    changedBlock = true;
                }
                if (packet instanceof ClientboundSetPlayerInventoryPacket slot && slot.slot() == SLOT) {
                    var stack = slot.contents();
                    if (!set && stack.is(Items.DIAMOND) && stack.getCount() == 3) set = true;
                    else if (set && stack.isEmpty()) cleared = true;
                    else throw new AssertionError("Unexpected live slot update " + stack);
                }
            }
        }
    }
}
