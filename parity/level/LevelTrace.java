import com.mojang.serialization.Dynamic;
import com.mojang.serialization.Lifecycle;
import io.papermc.paper.world.saveddata.PaperLevelOverrides;
import java.nio.file.Files;
import java.nio.file.Path;
import java.time.Duration;
import net.minecraft.SharedConstants;
import net.minecraft.core.BlockPos;
import net.minecraft.core.registries.Registries;
import net.minecraft.data.registries.VanillaRegistries;
import net.minecraft.nbt.CompoundTag;
import net.minecraft.nbt.NbtAccounter;
import net.minecraft.nbt.NbtIo;
import net.minecraft.nbt.NbtOps;
import net.minecraft.nbt.NbtUtils;
import net.minecraft.resources.Identifier;
import net.minecraft.resources.RegistryOps;
import net.minecraft.resources.ResourceKey;
import net.minecraft.server.Bootstrap;
import net.minecraft.util.DirectoryLock;
import net.minecraft.world.Difficulty;
import net.minecraft.world.level.GameType;
import net.minecraft.world.level.Level;
import net.minecraft.world.level.LevelSettings;
import net.minecraft.world.level.WorldDataConfiguration;
import net.minecraft.world.level.dimension.DimensionType;
import net.minecraft.world.level.levelgen.WorldGenSettings;
import net.minecraft.world.level.levelgen.WorldOptions;
import net.minecraft.world.level.levelgen.presets.WorldPresets;
import net.minecraft.world.level.storage.LevelData;
import net.minecraft.world.level.storage.LevelStorageSource;
import net.minecraft.world.level.storage.LevelVersion;
import net.minecraft.world.level.storage.PrimaryLevelData;
import net.minecraft.world.level.storage.WorldData;

public class LevelTrace {
    private static void check(boolean condition, String message) {
        if (!condition) throw new AssertionError(message);
    }

    // createTag calls Bukkit.getServer(). Instead use its version writer,
    // respawn and difficulty codecs without a running CraftServer.
    private static CompoundTag root() {
        var data = NbtUtils.addCurrentDataVersion(new CompoundTag());
        PrimaryLevelData.writeVersionTag(data);
        data.putInt("version", WorldData.ANVIL_VERSION_ID);
        data.putLong("Time", 9876543210L);
        data.putLong("LastPlayed", 1797156000123L);
        data.putString("LevelName", "Canvas — 雪");
        data.putInt("GameType", 1);
        data.putBoolean("allowCommands", false);
        data.putBoolean("initialized", true);
        data.store("spawn", LevelData.RespawnData.CODEC,
            LevelData.RespawnData.of(Level.NETHER, new BlockPos(-513, 67, 31), -130.5F, 13.25F));
        data.store("paperSpawnDimension", Level.RESOURCE_KEY_CODEC, Level.END);
        data.store("difficulty_settings", LevelSettings.DifficultySettings.CODEC,
            new LevelSettings.DifficultySettings(Difficulty.HARD, true, false));
        data.store(WorldDataConfiguration.MAP_CODEC, WorldDataConfiguration.DEFAULT);
        data.putByteArray("custom:payload", new byte[]{-1, 0, 4});
        var root = new CompoundTag();
        root.put("Data", data);
        root.putLong("outside", Long.MIN_VALUE);
        return root;
    }

    private static void verify(Path file, CompoundTag original) throws Exception {
        var copy = NbtIo.readCompressed(file, NbtAccounter.uncompressedQuota());
        var data = copy.getCompoundOrEmpty("Data");
        var dynamic = new Dynamic<>(NbtOps.INSTANCE, data);
        var version = LevelVersion.parse(dynamic);
        check(version.levelDataVersion() == WorldData.ANVIL_VERSION_ID, "wrong storage version");
        check(version.minecraftVersion().equals(SharedConstants.getCurrentVersion().dataVersion()), "wrong version");
        var settings = LevelSettings.parse(dynamic, LevelStorageSource.readDataConfig(dynamic));
        var parsed = PrimaryLevelData.parse(dynamic, settings, PrimaryLevelData.SpecialWorldProperty.NONE, Lifecycle.stable());
        check(parsed.getGameTime() == 12345678901L && parsed.getLevelName().equals("Rust copy"), "lost edits");
        check(parsed.getRespawnData().pos().equals(new BlockPos(-17, 70, 10)), "spawn not decoded");
        check(parsed.getDifficulty() == Difficulty.HARD && parsed.isHardcore(), "lost difficulty");
        // Compare all fields beyond the three intentional mutations.
        var old = original.getCompoundOrEmpty("Data");
        old.putString("LevelName", "Rust copy");
        old.putLong("Time", 12345678901L);
        old.getCompoundOrEmpty("spawn").putIntArray("pos", new int[]{-17,70,10});
        check(original.equals(copy), "altered unrelated level fields");
    }

    private static void writeWorldGenSettings(Path dimension) throws Exception {
        var registries = VanillaRegistries.createWorldLookup();
        var settings = new WorldGenSettings(new WorldOptions(-1234567890123456789L, false, true),
            WorldPresets.createNormalWorldDimensions(registries));
        var ops = RegistryOps.create(NbtOps.INSTANCE, registries);
        var outer = NbtUtils.addCurrentDataVersion(new CompoundTag());
        outer.put("data", WorldGenSettings.CODEC.encodeStart(ops, settings).getOrThrow());
        var file = WorldGenSettings.TYPE.id().withSuffix(".dat").resolveAgainst(dimension.resolve("data"));
        Files.createDirectories(file.getParent());
        NbtIo.writeCompressed(outer, file);
    }

    private static void writeOverrides(Path dimension) throws Exception {
        var overrides = PaperLevelOverrides.createFromRawLevelData(null);
        overrides.setSpawn(LevelData.RespawnData.of(Level.NETHER, new BlockPos(313, 80, -19), -40.5F, -4.5F));
        overrides.setDifficulty(Difficulty.EASY);
        overrides.setDifficultyLocked(true);
        overrides.setGameType(GameType.ADVENTURE);
        overrides.setGameTime(7321L);
        overrides.setInitialized(true);
        overrides.canvas$distanceConfig.setViewDistance(11);
        overrides.canvas$distanceConfig.setSimulationDistance(6);
        var outer = NbtUtils.addCurrentDataVersion(new CompoundTag());
        outer.put("data", PaperLevelOverrides.CODEC.encodeStart(NbtOps.INSTANCE, overrides).getOrThrow());
        var file = PaperLevelOverrides.TYPE.id().withSuffix(".dat").resolveAgainst(dimension.resolve("data"));
        Files.createDirectories(file.getParent());
        NbtIo.writeCompressed(outer, file);
    }

    public static void main(String[] args) throws Exception {
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        var dir = Path.of(args[0]);
        var source = dir.resolve("java");
        var level = new LevelStorageSource.LevelDirectory(source);
        check(DirectoryLock.isLocked(dir.resolve("rust")), "JDK did not see the Rust session lock");
        try (var guard = DirectoryLock.create(source)) {
            var data = root();
            NbtIo.writeCompressed(data, level.dataFile());
            NbtIo.writeCompressed(data, level.oldDataFile());
            for (var id : new String[]{"minecraft:overworld", "minecraft:the_nether", "minecraft:the_end", "test:caves/frozen"}) {
                ResourceKey<Level> key = ResourceKey.create(Registries.DIMENSION, Identifier.parse(id));
                Files.createDirectories(DimensionType.getStorageFolder(key, source).resolve("region"));
            }
            writeWorldGenSettings(DimensionType.getStorageFolder(Level.OVERWORLD, source));
            writeOverrides(DimensionType.getStorageFolder(Level.NETHER, source));
            Files.createFile(dir.resolve("ready"));
            long deadline = System.nanoTime() + Duration.ofSeconds(30).toNanos();
            while (!Files.exists(dir.resolve("done"))) {
                check(System.nanoTime() < deadline && Files.exists(dir), "Rust handshake timed out");
                Thread.sleep(20);
            }
            verify(dir.resolve("copy.dat"), data);
            check(!DirectoryLock.isLocked(dir.resolve("rust")), "Rust lock remained held after drop");
        }
        Bootstrap.realStdoutPrintln("TRACE passed");
    }
}
