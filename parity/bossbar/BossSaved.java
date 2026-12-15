import java.nio.file.Path;
import java.util.Set;
import java.util.UUID;
import java.util.concurrent.TimeUnit;
import net.minecraft.ChatFormatting;
import net.minecraft.SharedConstants;
import net.minecraft.data.registries.VanillaRegistries;
import net.minecraft.nbt.CompoundTag;
import net.minecraft.nbt.NbtOps;
import net.minecraft.network.chat.Component;
import net.minecraft.resources.Identifier;
import net.minecraft.server.Bootstrap;
import net.minecraft.server.bossevents.CustomBossEvent.Packed;
import net.minecraft.server.bossevents.CustomBossEvents;
import net.minecraft.util.RandomSource;
import net.minecraft.util.Util;
import net.minecraft.util.datafix.DataFixers;
import net.minecraft.world.BossEvent.BossBarColor;
import net.minecraft.world.BossEvent.BossBarOverlay;
import net.minecraft.world.level.storage.SavedDataStorage;

/** Global SavedData, including assignments to players who are offline. */
public final class BossSaved {
    public static void main(String[] args) throws Exception {
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        var access = VanillaRegistries.createWorldLookup();
        var ops = access.createSerializationContext(NbtOps.INSTANCE);
        var fixer = DataFixers.getDataFixer();
        var root = Path.of(args[0]);
        var first = UUID.fromString("00112233-4455-6677-8899-aabbccddeeff");
        var second = UUID.fromString("ffeeddcc-bbaa-9988-7766-554433221100");
        var trial = Identifier.parse("test:race/night");
        var hidden = Identifier.parse("dawn");
        var data = new CompoundTag();
        data.put(trial.toString(), Packed.CODEC.encodeStart(ops, new Packed(
            Component.literal("Garden 🌱").withStyle(ChatFormatting.GOLD, ChatFormatting.BOLD),
            true, 37, 50, BossBarColor.BLUE, BossBarOverlay.NOTCHED_6,
            true, true, true, Set.of(first, second))).getOrThrow());
        data.put(hidden.toString(), Packed.CODEC.encodeStart(ops, new Packed(
            Component.literal("Dawn"), false, 0, 100, BossBarColor.WHITE,
            BossBarOverlay.PROGRESS, false, false, false, Set.of(first))).getOrThrow());
        data.put("test:opaque", Packed.CODEC.encodeStart(ops, new Packed(
            Component.translatable("container.lectern"), true, 1, 2, BossBarColor.PURPLE,
            BossBarOverlay.NOTCHED_20, false, false, false, Set.of())).getOrThrow());
        var type = CustomBossEvents.TYPE;
        try {
            var seed = root.resolve("world/data");
            try (var store = new SavedDataStorage(seed, fixer, access)) {
                store.set(type, type.codec().parse(ops, data).getOrThrow());
            }
            CustomBossEvents loaded;
            try (var store = new SavedDataStorage(seed, fixer, access)) {
                loaded = store.get(type);
                if (loaded.getIds().size() != 3 || loaded.get(hidden).isVisible()
                    || !loaded.get(trial).pack().players().equals(Set.of(first, second))) {
                    throw new AssertionError("Unexpected saved boss events");
                }
            }
            var race = loaded.get(trial);
            race.removeAllPlayers();
            race.setValue(150);
            race.setMax(60);
            race.setColor(BossBarColor.RED);
            race.setOverlay(BossBarOverlay.NOTCHED_12);
            loaded.get(hidden).setVisible(true);
            loaded.create(RandomSource.create(42L), Identifier.parse("fresh"), Component.literal("New"));
            try (var store = new SavedDataStorage(root.resolve("edited/data"), fixer, access)) {
                store.set(type, loaded);
            }
        } finally {
            Util.DIMENSION_DATA_IO_POOL.shutdownAndAwait(5L, TimeUnit.SECONDS);
        }
    }
}
