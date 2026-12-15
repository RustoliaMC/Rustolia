import io.netty.buffer.Unpooled;
import io.papermc.paper.world.saveddata.PaperLevelOverrides;
import java.io.DataOutputStream;
import java.nio.file.Files;
import java.nio.file.Path;
import net.minecraft.SharedConstants;
import net.minecraft.core.BlockPos;
import net.minecraft.data.registries.VanillaRegistries;
import net.minecraft.network.FriendlyByteBuf;
import net.minecraft.network.protocol.game.ClientboundInitializeBorderPacket;
import net.minecraft.server.Bootstrap;
import net.minecraft.util.Util;
import java.util.concurrent.TimeUnit;
import net.minecraft.util.datafix.DataFixers;
import net.minecraft.world.level.Level;
import net.minecraft.world.level.border.WorldBorder;
import net.minecraft.world.level.dimension.DimensionType;
import net.minecraft.world.level.storage.LevelData;
import net.minecraft.world.level.storage.SavedDataStorage;

// No game or client is started. Exercise SavedDataStorage itself and the
// border initialization path called by ServerLevel.getWorldBorder().
public class BorderTrace {
    private static final int[] STEPS = {0, 1, 2, 3, 7, 16, 49, 88, 89, 90, 128, 177, 512};

    private static void sample(DataOutputStream out, WorldBorder border, int elapsed) throws Exception {
        out.writeInt(elapsed);
        out.writeDouble(border.getDamagePerBlock());
        out.writeDouble(border.getSafeZone());
        var packet = new ClientboundInitializeBorderPacket(border);
        var bytes = new FriendlyByteBuf(Unpooled.buffer());
        try {
            ClientboundInitializeBorderPacket.STREAM_CODEC.encode(bytes, packet);
            out.writeInt(bytes.readableBytes());
            bytes.readBytes(out, bytes.readableBytes());
        } finally {
            bytes.release();
        }
    }

    public static void main(String[] args) throws Exception {
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        var registry = VanillaRegistries.createWorldLookup();
        var fixer = DataFixers.getDataFixer();
        var dir = Path.of(args[0]);
        var cases = new WorldBorder.Settings[] {
            WorldBorder.Settings.DEFAULT,
            new WorldBorder.Settings(-29999984., 29999984., 0.7, 1.25, 12, 1, 87.25, 0, 24.),
            new WorldBorder.Settings(-7.25, 10.5, 0.34, 8.5, 17, 410, 1500.25, 132, 103.125),
            new WorldBorder.Settings(4.5, -144.75, 0., 9., 199, 4, 55.2, 177, 10900.78),
            new WorldBorder.Settings(0., 111., 0.5, 0., 0, 0, 56.25, 44, 56.25),
            new WorldBorder.Settings(-40., -100., 0., 0., 270, 9001, 1500., Long.MAX_VALUE, 3400.),
            new WorldBorder.Settings(88., 100., 0.1, 60., 313, 220, 540.125, 16, 201.8)
        };
        var blank = new WorldBorder();
        if (blank.getWarningTime()!=15) throw new AssertionError("raw constructor default");
        blank.applyInitialSettings(0);
        if (blank.getWarningTime()!=300) throw new AssertionError("initialized default");
        try (var out = new DataOutputStream(Files.newOutputStream(dir.resolve("border.bin")))) {
            out.writeInt(cases.length);
            for (int i = 0; i < cases.length; ++i) {
                var world = dir.resolve("world" + i);
                var path = DimensionType.getStorageFolder(Level.OVERWORLD, world).resolve("data");
                long at = i == 6 ? Long.MAX_VALUE - 4L : 34567890123L+i;
                int prior = i == 2 ? 43 : 0;
                int max = 29999984 - 32*i;
                var border = new WorldBorder(cases[i]);
                border.applyInitialSettings(at-prior);
                for (int j=0; j<prior; ++j) border.tick();
                try (var storage = new SavedDataStorage(path,fixer,registry)) {
                    storage.set(WorldBorder.TYPE,border);
                    if (i!=0) {
                        var overrides = PaperLevelOverrides.createFromRawLevelData(null);
                        overrides.setSpawn(LevelData.RespawnData.of(Level.OVERWORLD,new BlockPos(-7,64,8),0,0));
                        overrides.setGameTime(at);
                        overrides.setInitialized(true);
                        storage.set(PaperLevelOverrides.TYPE,overrides);
                    }
                }
                try (var storage = new SavedDataStorage(path,fixer,registry)) {
                    var restored = storage.get(WorldBorder.TYPE);
                    if (restored == null) throw new AssertionError("failed to restore " + i);
                    restored.applyInitialSettings(at);
                    restored.setAbsoluteMaxSize(max);
                    out.writeLong(at);
                    out.writeInt(max);
                    out.writeInt(STEPS.length);
                    int elapsed = 0;
                    for (int sample : STEPS) {
                        for (; elapsed<sample; ++elapsed) restored.tick();
                        sample(out,restored,elapsed);
                    }
                    // Keep the original, partially elapsed saved data as the Rust input.
                    restored.setDirty(false);
                }
            }
        } finally {
            Util.DIMENSION_DATA_IO_POOL.shutdownAndAwait(5L,TimeUnit.SECONDS);
        }
        Bootstrap.realStdoutPrintln("TRACE borders " + cases.length);
    }
}
