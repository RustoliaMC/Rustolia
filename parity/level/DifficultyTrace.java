import com.mojang.serialization.Dynamic;
import io.papermc.paper.world.saveddata.PaperLevelOverrides;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.concurrent.TimeUnit;
import net.minecraft.SharedConstants;
import net.minecraft.core.BlockPos;
import net.minecraft.core.HolderLookup;
import net.minecraft.data.registries.VanillaRegistries;
import net.minecraft.nbt.CompoundTag;
import net.minecraft.nbt.NbtAccounter;
import net.minecraft.nbt.NbtIo;
import net.minecraft.nbt.NbtOps;
import net.minecraft.nbt.NbtUtils;
import net.minecraft.server.Bootstrap;
import net.minecraft.util.Util;
import net.minecraft.util.datafix.DataFixers;
import net.minecraft.world.Difficulty;
import net.minecraft.world.level.GameType;
import net.minecraft.world.level.Level;
import net.minecraft.world.level.LevelSettings;
import net.minecraft.world.level.dimension.DimensionType;
import net.minecraft.world.level.storage.LevelData;
import net.minecraft.world.level.storage.PrimaryLevelData;
import net.minecraft.world.level.storage.SavedDataStorage;
import net.minecraft.world.level.storage.WorldData;

/** Generate a copied dimension, then reopen Rust's outer save through Canvas. */
public class DifficultyTrace {
    private static Path file(Path dimension) {
        return PaperLevelOverrides.TYPE.id().withSuffix(".dat").resolveAgainst(dimension.resolve("data"));
    }

    private static void seed(Path copy, Path dimension, String name) throws Exception {
        Files.createDirectories(dimension);
        var data = NbtUtils.addCurrentDataVersion(new CompoundTag());
        PrimaryLevelData.writeVersionTag(data);
        data.putInt("version", WorldData.ANVIL_VERSION_ID);
        data.putInt("GameType", GameType.CREATIVE.getId());
        data.putLong("Time", 9876543210L);
        data.store("spawn", LevelData.RespawnData.CODEC,
            LevelData.RespawnData.of(Level.NETHER, new BlockPos(-33, 64, 507), 73.5F, -11.25F));
        data.store("difficulty_settings", LevelSettings.DifficultySettings.CODEC,
            new LevelSettings.DifficultySettings(Difficulty.HARD, false, false));
        if (name.equals("incomplete")) {
            var partial = data.getCompoundOrEmpty("difficulty_settings");
            partial.putString("difficulty", "easy");
            partial.putBoolean("locked", true);
            partial.remove("hardcore");
        }
        var distance = new CompoundTag();
        distance.putInt("ViewDistance", 11);
        distance.putInt("SimulationDistance", 6);
        data.put("Canvas.Distance", distance);
        var level = new CompoundTag();
        level.put("Data", data);
        NbtIo.writeCompressed(level, copy.resolve("level.dat"));
        if (name.equals("metadata") || name.equals("incomplete")) return;

        var paper = PaperLevelOverrides.createFromRawLevelData(new Dynamic<>(NbtOps.INSTANCE, data));
        paper.setGameTime(7321L);
        paper.setGameType(GameType.ADVENTURE);
        paper.setInitialized(false);
        paper.setDifficulty(name.equals("peaceful") || name.equals("hardcore") ? Difficulty.EASY : Difficulty.PEACEFUL);
        paper.setDifficultyLocked(true);
        paper.setHardcore(name.equals("hardcore"));
        var tag = NbtUtils.addCurrentDataVersion(new CompoundTag());
        tag.put("data", PaperLevelOverrides.CODEC.encodeStart(NbtOps.INSTANCE, paper).getOrThrow());
        var path = file(dimension);
        Files.createDirectories(path.getParent());
        if (name.equals("easy")) NbtIo.write(tag, path);
        else NbtIo.writeCompressed(tag, path);
    }

    private static PaperLevelOverrides read(Path dimension, HolderLookup.Provider registry) throws Exception {
        try (var storage = new SavedDataStorage(dimension.resolve("data"), DataFixers.getDataFixer(), registry)) {
            var value = storage.get(PaperLevelOverrides.TYPE);
            if (value == null) throw new AssertionError("Cannot load " + file(dimension));
            return value;
        }
    }

    public static void main(String[] args) throws Exception {
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        boolean generate = args[1].equals("seed");
        var registry = generate ? null : VanillaRegistries.createWorldLookup();
        for (var name : new String[]{"peaceful", "easy", "normal", "hard", "hardcore", "metadata", "incomplete", "native"}) {
            var root = Path.of(args[0], name, "world");
            var copy = root.resolve("world");
            var dimension = DimensionType.getStorageFolder(Level.OVERWORLD, copy);
            if (generate) {
                if (!name.equals("native")) seed(copy, dimension, name);
                continue;
            }
            var expected = switch (name) {
                case "native" -> PaperLevelOverrides.createFromRawLevelData(null);
                case "metadata", "incomplete" -> {
                    var tag = NbtIo.readCompressed(copy.resolve("level.dat"), NbtAccounter.uncompressedQuota());
                    yield PaperLevelOverrides.createFromRawLevelData(new Dynamic<>(NbtOps.INSTANCE, tag.getCompoundOrEmpty("Data")));
                }
                default -> read(dimension, registry);
            };
            var requested = switch (name) {
                case "hardcore", "native" -> Difficulty.PEACEFUL;
                case "metadata" -> Difficulty.NORMAL;
                case "incomplete" -> Difficulty.HARD;
                default -> Difficulty.byName(name);
            };
            if (name.equals("incomplete") && (expected.getDifficulty() != Difficulty.NORMAL
                    || expected.isHardcore() || expected.isDifficultyLocked()))
                throw new AssertionError("Partial settings must fall back to DifficultySettings.DEFAULT");
            // MinecraftServer.setDifficulty applies hardcore after ignoring the lock.
            expected.setDifficulty(expected.isHardcore() ? Difficulty.HARD : requested);
            var codec = PaperLevelOverrides.CODEC;
            var canonical = codec.encodeStart(NbtOps.INSTANCE, expected).getOrThrow();
            var loaded = read(root, registry);
            var raw = NbtIo.readCompressed(file(root), NbtAccounter.uncompressedQuota());
            if (!canonical.equals(raw.get("data")) || !canonical.equals(codec.encodeStart(NbtOps.INSTANCE, loaded).getOrThrow()))
                throw new AssertionError(name + " expected " + canonical + " got " + raw);
        }
        if (!generate) Util.DIMENSION_DATA_IO_POOL.shutdownAndAwait(5L, TimeUnit.SECONDS);
        Bootstrap.realStdoutPrintln("TRACE difficulty " + args[1]);
    }
}
