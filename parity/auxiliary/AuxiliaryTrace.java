import ca.spottedleaf.moonrise.patches.chunk_system.level.entity.ChunkEntitySlices;
import java.nio.file.Files;
import java.nio.file.Path;
import java.time.Duration;
import java.util.List;
import java.util.TreeSet;
import java.util.UUID;
import net.minecraft.SharedConstants;
import net.minecraft.core.BlockPos;
import net.minecraft.core.HolderLookup;
import net.minecraft.core.UUIDUtil;
import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.data.registries.VanillaRegistries;
import net.minecraft.nbt.CompoundTag;
import net.minecraft.nbt.NbtIo;
import net.minecraft.nbt.NbtOps;
import net.minecraft.nbt.NbtUtils;
import net.minecraft.resources.RegistryOps;
import net.minecraft.server.Bootstrap;
import net.minecraft.util.ProblemReporter;
import net.minecraft.world.entity.EntityType;
import net.minecraft.world.entity.EntityTypes;
import net.minecraft.world.entity.ai.village.poi.*;
import net.minecraft.world.level.ChunkPos;
import net.minecraft.world.level.Level;
import net.minecraft.world.level.block.BedBlock;
import net.minecraft.world.level.chunk.storage.RegionFile;
import net.minecraft.world.level.chunk.storage.RegionFileVersion;
import net.minecraft.world.level.chunk.storage.RegionStorageInfo;
import net.minecraft.world.level.storage.TagValueInput;
import net.minecraft.world.level.storage.TagValueOutput;
import net.minecraft.world.level.storage.ValueOutput;
import net.minecraft.world.phys.Vec2;
import net.minecraft.world.phys.Vec3;

public class AuxiliaryTrace {
    private static final ChunkPos POS = new ChunkPos(-33, 65);
    private static final BlockPos MEETING = new BlockPos(-528, -17, 1040);
    private static final BlockPos HOME = new BlockPos(-513, -19, 1055);
    private static final BlockPos BEEHIVE = new BlockPos(-520, -27, 1047);

    private static void check(boolean condition, String item) {
        if (!condition) throw new AssertionError(item);
    }

    private static RegionFile open(Path dimension, String kind, int version) throws Exception {
        var dir = dimension.resolve(kind);
        Files.createDirectories(dir);
        var info = new RegionStorageInfo("fixture", Level.OVERWORLD, kind);
        return new RegionFile(info, dir.resolve("r.-2.2.mca"), dir, RegionFileVersion.fromId(version), false);
    }

    private static void entity(ValueOutput output, EntityType<?> type, long number, double y) {
        output.store("id", EntityType.CODEC, type);
        output.store("UUID", UUIDUtil.CODEC, new UUID(Long.MIN_VALUE, number));
        output.store("Pos", Vec3.CODEC, new Vec3(-523.25, y, 1044.875));
        output.store("Motion", Vec3.CODEC, new Vec3(0.25, -0.5, 1.0));
        output.store("Rotation", Vec2.CODEC, new Vec2(30.5F, -1.25F));
        output.putBoolean("OnGround", true);
        output.putShort("Air", (short) 299);
        output.putShort("Fire", (short) -20);
        output.putDouble("fall_distance", 2.25);
        output.putInt("PortalCooldown", 7);
        output.putBoolean("NoGravity", true);
        output.putLong("WorldUUIDMost", -1);
        output.putLong("WorldUUIDLeast", 2);
        output.putInt("Spigot.ticksLived", 300);
        output.putString("Paper.SpawnReason", "NATURAL");
        output.store("Paper.Origin", Vec3.CODEC, new Vec3(0, 34.5, 50));
        output.store("Paper.OriginWorld", UUIDUtil.CODEC, new UUID(3, 4));
        output.putBoolean("Paper.FreezeLock", true);
        output.child("BukkitValues").putLong("fixture:custom", Long.MIN_VALUE + number);
    }

    private static CompoundTag entities(HolderLookup.Provider registry) {
        // Exercise Moonrise's forced-empty save and list merge. The same
        // codecs used in Entity.saveWithoutId supply the entity-specific data.
        var chunk = ChunkEntitySlices.saveEntityChunk0(List.of(), POS, null, true);
        check(chunk != null && ChunkEntitySlices.saveEntityChunk0(List.of(), POS, null, false) == null,
              "Moonrise empty save");
        var reporter = new ProblemReporter.Collector();
        var output = TagValueOutput.createWithContext(reporter, registry);
        var cart = output.childrenList("Entities").addChild();
        entity(cart, EntityTypes.MINECART, 1, 70);
        var pig = cart.childrenList("Passengers").addChild();
        entity(pig, EntityTypes.PIG, 2, 70.5);
        entity(pig.childrenList("Passengers").addChild(), EntityTypes.CHICKEN, 3, 71);
        check(reporter.isEmpty(), reporter.getReport());
        ChunkEntitySlices.copyEntities(output.buildResult(), chunk);
        chunk.putString("fixture:root", "entity");
        return chunk;
    }

    private static CompoundTag pois(HolderLookup.Provider registry) throws Exception {
        var ops = RegistryOps.create(NbtOps.INSTANCE, registry);
        var section = new PoiSection(() -> {});
        var types = BuiltInRegistries.POINT_OF_INTEREST_TYPE;
        var meeting = section.add(MEETING, types.getOrThrow(PoiTypes.MEETING));
        var home = section.add(HOME, types.getOrThrow(PoiTypes.HOME));
        var acquire = PoiRecord.class.getDeclaredMethod("acquireTicket");
        acquire.setAccessible(true);
        check((boolean)acquire.invoke(home) && !(boolean)acquire.invoke(home), "home capacity");
        for (int i = 0; i < 3; i++) check((boolean)acquire.invoke(meeting), "meeting capacity");
        var packed = (CompoundTag)PoiSection.Packed.CODEC.encodeStart(ops, section.pack()).getOrThrow();
        for (var record : packed.getListOrEmpty("Records")) {
            ((CompoundTag)record).putInt("fixture:record", 72);
        }
        packed.putByte("fixture:section", (byte)99);
        var sections = new CompoundTag();
        sections.put("-2", packed);
        var invalid = new PoiSection.Packed(false, List.of());
        sections.put("0", PoiSection.Packed.CODEC.encodeStart(ops, invalid).getOrThrow());
        var root = NbtUtils.addCurrentDataVersion(new CompoundTag());
        root.put("Sections", sections);
        root.putString("fixture:root", "poi");
        return root;
    }

    private static void verifyEntities(HolderLookup.Provider registry, CompoundTag root) {
        check(root.read("Position", ChunkPos.CODEC).orElseThrow().equals(POS), "chunk position");
        check(root.getStringOr("fixture:root", "").equals("entity"), "entity root extension");
        var reporter = new ProblemReporter.Collector();
        var value = TagValueInput.create(reporter, registry, root);
        var roots = value.childrenListOrEmpty("Entities").stream().toList();
        check(roots.size() == 2 && EntityType.by(roots.get(1)).orElseThrow() == EntityTypes.COW, "inserted cow");
        var current = roots.getFirst();
        int n = 0;
        for (var type : List.of(EntityTypes.MINECART, EntityTypes.PIG, EntityTypes.CHICKEN)) {
            n++;
            check(EntityType.by(current).orElseThrow() == type, "id");
            check(current.read("UUID", UUIDUtil.CODEC).orElseThrow().equals(new UUID(Long.MIN_VALUE, n)), "uuid");
            var pos = current.read("Pos", Vec3.CODEC).orElseThrow();
            check(pos.equals(new Vec3(-524.75, n == 1 ? 74 : 69.5 + n / 2.0, 1043.5)), "vehicle position " + pos);
            var motion = current.read("Motion", Vec3.CODEC).orElseThrow();
            check(motion.equals(n == 1 ? Vec3.ZERO : new Vec3(0.25, -0.5, 1.0)), "motion");
            var angles = current.read("Rotation", Vec2.CODEC).orElseThrow();
            check(angles.x == (n == 1 ? 88.5F : 30.5F) && angles.y == -1.25F, "rotation");
            check(current.child("BukkitValues").orElseThrow().getLongOr("fixture:custom", 0) == Long.MIN_VALUE + n, "plugin field");
            if (n < 3) current = current.childrenListOrEmpty("Passengers").iterator().next();
        }
        check(reporter.isEmpty(), reporter.getReport());
    }

    private static void verifyPois(HolderLookup.Provider registry, CompoundTag root) {
        var sections = root.getCompoundOrEmpty("Sections");
        var ops = RegistryOps.create(NbtOps.INSTANCE, registry);
        var raw = sections.getCompoundOrEmpty("-2");
        var section = PoiSection.Packed.CODEC.parse(ops, raw).getOrThrow().unpack(() -> {});
        check(section.isValid() && section.getFreeTickets(MEETING) == 28 && section.getFreeTickets(HOME) == 1,
              "ticket edits");
        check(section.getType(BEEHIVE).orElseThrow().is(PoiTypes.BEEHIVE), "inserted POI");
        check(section.getRecords(type -> true, PoiManager.Occupancy.IS_OCCUPIED).count() == 1, "occupied");
        check(section.getRecords(type -> true, PoiManager.Occupancy.HAS_SPACE).count() == 2, "available");
        check(root.getStringOr("fixture:root", "").equals("poi") && raw.getByteOr("fixture:section", (byte)0) == 99,
              "POI extensions");
        int extensions = 0;
        for (var entry : raw.getListOrEmpty("Records")) {
            if (((CompoundTag)entry).getIntOr("fixture:record", 0) == 72) extensions++;
        }
        check(extensions == 2, "POI record extensions");
        var invalid = PoiSection.Packed.CODEC.parse(ops, sections.getCompoundOrEmpty("0")).getOrThrow().unpack(() -> {});
        check(!invalid.isValid() && !invalid.moonrise$isEmpty(), "invalid section");
    }

    private static void mappings(Path dir) throws Exception {
        var types = BuiltInRegistries.POINT_OF_INTEREST_TYPE;
        var lines = new TreeSet<String>();
        for (var block : BuiltInRegistries.BLOCK) {
            for (var state : block.getStateDefinition().getPossibleStates()) {
                var type = PoiTypes.forState(state);
                String name = BuiltInRegistries.BLOCK.getKey(block).toString();
                String part = state.hasProperty(BedBlock.PART) ? state.getValue(BedBlock.PART).getSerializedName() : "-";
                String result = "-";
                if (type.isPresent()) {
                    var info = type.get().value();
                    result = types.getKey(info) + " " + info.maxTickets() + " " + info.validRange();
                }
                lines.add(name + " " + part + " " + result);
            }
        }
        Files.write(dir.resolve("mappings"), lines);
    }

    public static void main(String[] args) throws Exception {
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        var registry = VanillaRegistries.createWorldLookup();
        var dir = Path.of(args[0]);
        var dimension = dir.resolve("world/dimensions/minecraft/overworld");
        try (var file = open(dimension, "entities", 4); var out = file.getChunkDataOutputStream(POS)) {
            NbtIo.write(entities(registry), out);
        }
        try (var file = open(dimension, "poi", 1); var out = file.getChunkDataOutputStream(POS)) {
            NbtIo.write(pois(registry), out);
        }
        mappings(dir);
        Files.createFile(dir.resolve("ready"));
        long start = System.nanoTime();
        while (!Files.exists(dir.resolve("done"))) {
            if (System.nanoTime() - start > Duration.ofSeconds(60).toNanos()) throw new AssertionError("Rust timeout");
            Thread.sleep(10);
        }
        try (var file = open(dimension, "entities", 4); var in = file.getChunkDataInputStream(POS)) {
            verifyEntities(registry, NbtIo.read(in));
        }
        try (var file = open(dimension, "poi", 1); var in = file.getChunkDataInputStream(POS)) {
            verifyPois(registry, NbtIo.read(in));
        }
        Bootstrap.realStdoutPrintln("TRACE passed");
    }
}
