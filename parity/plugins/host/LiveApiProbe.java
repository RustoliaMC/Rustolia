import java.net.Socket;
import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.world.level.block.Block;
import net.minecraft.world.level.block.Blocks;
import net.minecraft.world.phys.Vec3;
import org.bukkit.entity.Player;

final class LiveApiProbe {
    static void verify(RustApiBridge api, MountedWorlds worlds, Player player) {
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
        net.minecraft.server.Bootstrap.realStdoutPrintln("RUSTOLIA LIVE API VERIFIED");
    }

    public static void main(String[] args) throws Exception {
        net.minecraft.SharedConstants.tryDetectVersion();
        net.minecraft.server.Bootstrap.bootStrap();
        try (var socket = new Socket()) {
            var client = new LocalClient(socket, Integer.parseInt(args[0]), "BridgeProbe", null);
            client.accept(client.join(new Vec3(40.5, 64, 40.5)));
        }
    }
}
