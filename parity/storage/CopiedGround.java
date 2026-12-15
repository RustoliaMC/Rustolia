import ca.spottedleaf.moonrise.patches.chunk_system.level.entity.ChunkEntitySlices;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.List;
import java.util.UUID;
import net.minecraft.SharedConstants;
import net.minecraft.core.HolderLookup;
import net.minecraft.core.UUIDUtil;
import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.data.registries.VanillaRegistries;
import net.minecraft.nbt.CompoundTag;
import net.minecraft.nbt.NbtIo;
import net.minecraft.server.Bootstrap;
import net.minecraft.util.ProblemReporter;
import net.minecraft.world.entity.EntityType;
import net.minecraft.world.entity.EntityTypes;
import net.minecraft.world.entity.ExperienceOrb;
import net.minecraft.world.entity.item.ItemEntity;
import net.minecraft.world.item.Items;
import net.minecraft.world.item.ItemStack;
import net.minecraft.world.level.ChunkPos;
import net.minecraft.world.level.Level;
import net.minecraft.world.level.chunk.storage.RegionFile;
import net.minecraft.world.level.chunk.storage.RegionFileVersion;
import net.minecraft.world.level.chunk.storage.RegionStorageInfo;
import net.minecraft.world.level.storage.TagValueInput;
import net.minecraft.world.level.storage.TagValueOutput;
import net.minecraft.world.level.storage.ValueInput;
import net.minecraft.world.level.storage.ValueOutput;
import net.minecraft.world.phys.Vec2;
import net.minecraft.world.phys.Vec3;
import org.mockito.Answers;
import static org.mockito.Mockito.mock;

// Moonrise writes the chunk root. TagValueOutput uses Entity's usual codecs.
// Mock only the live item slot and orb value, invoking the actual Canvas
// implementations of the two protected save and restore methods.
public class CopiedGround {
    static final ChunkPos WEST = new ChunkPos(-1,0);
    static final UUID TRIGGER = new UUID(-44,42);
    static final Vec3 POS = new Vec3(-6.5,64,8.5);
    static final ProblemReporter.Collector errors = new ProblemReporter.Collector();
    static HolderLookup.Provider registry;

    static void pose(ValueOutput output, EntityType<?> type, int id) {
        output.store("id", EntityType.CODEC, type);
        output.store("UUID", UUIDUtil.CODEC, new UUID(Long.MIN_VALUE,id));
        output.store("Pos", Vec3.CODEC, POS);
        output.store("Motion", Vec3.CODEC, Vec3.ZERO);
        output.store("Rotation", Vec2.CODEC, Vec2.ZERO);
        output.putBoolean("OnGround",true);
        output.putBoolean("NoGravity",true);
        output.putShort("Fire",(short)-20);
        output.putInt("Spigot.ticksLived",470);
        output.putString("Paper.SpawnReason","CUSTOM");
        output.store("Paper.OriginWorld",UUIDUtil.CODEC,TRIGGER);
    }

    static void load(Object target, Class<?> owner, CompoundTag tag) throws Exception {
        var read = owner.getDeclaredMethod("readAdditionalSaveData",ValueInput.class);
        read.setAccessible(true);
        read.invoke(target,TagValueInput.create(errors, registry, tag));
    }

    static void save(Object target, Class<?> owner, ValueOutput output) throws Exception {
        var write = owner.getDeclaredMethod("addAdditionalSaveData",ValueOutput.class);
        write.setAccessible(true);
        write.invoke(target,output);
    }

    static ItemEntity item(CompoundTag tag) throws Exception {
        ItemStack[] stack = {ItemStack.EMPTY};
        var item = mock(ItemEntity.class, call -> switch (call.getMethod().getName()) {
            case "readAdditionalSaveData", "addAdditionalSaveData" -> call.callRealMethod();
            case "getItem" -> stack[0];
            case "setItem" -> { stack[0] = call.getArgument(0); yield null; }
            default -> Answers.RETURNS_DEFAULTS.answer(call);
        });
        item.frictionState = net.kyori.adventure.util.TriState.NOT_SET;
        load(item,ItemEntity.class,tag);
        return item;
    }

    static ExperienceOrb orb(CompoundTag tag) throws Exception {
        int[] value = {0};
        var orb = mock(ExperienceOrb.class, call -> switch (call.getMethod().getName()) {
            case "readAdditionalSaveData", "addAdditionalSaveData" -> call.callRealMethod();
            case "getValue" -> value[0];
            case "setValue" -> {value[0] = call.getArgument(0); yield null;}
            default -> Answers.RETURNS_DEFAULTS.answer(call);
        });
        load(orb,ExperienceOrb.class,tag);
        return orb;
    }

    static CompoundTag seed() throws Exception {
        var chunk = ChunkEntitySlices.saveEntityChunk0(List.of(),WEST,null,true);
        chunk.putString("fixture:preserved","signed region");
        var output = TagValueOutput.createWithContext(errors,registry);
        var list = output.childrenList("Entities");
        var first = list.addChild();
        pose(first,EntityTypes.ITEM,1);
        var stackData = TagValueOutput.createWithContext(errors,registry);
        stackData.store("Item",ItemStack.CODEC,new ItemStack(Items.STONE,42));
        stackData.store("Thrower",UUIDUtil.CODEC,TRIGGER);
        var drop = item(stackData.buildResult());
        drop.age = 121;
        save(drop,ItemEntity.class,first);

        var second = list.addChild();
        pose(second,EntityTypes.EXPERIENCE_ORB,2);
        var data = new CompoundTag();
        data.putInt("Value",130001);
        data.putInt("Count",2);
        var award = orb(data);
        award.triggerEntityId = TRIGGER;
        award.spawnReason = org.bukkit.entity.ExperienceOrb.SpawnReason.FURNACE;
        save(award,ExperienceOrb.class,second);

        var cart = list.addChild();
        pose(cart,EntityTypes.MINECART,3);
        pose(cart.childrenList("Passengers").addChild(),EntityTypes.PIG,4);
        var custom = list.addChild();
        pose(custom,EntityTypes.ITEM,5);
        custom.child("BukkitValues").putLong("fixture:private",Long.MIN_VALUE);
        save(drop,ItemEntity.class,custom);
        ChunkEntitySlices.copyEntities(output.buildResult(),chunk);
        return chunk;
    }

    static void check(CompoundTag chunk) throws Exception {
        var expected = seed();
        var list = chunk.getList("Entities").orElseThrow();
        var old = expected.getList("Entities").orElseThrow();
        if (list.size()!=4 || !list.get(2).equals(old.get(2)) || !list.get(3).equals(old.get(3))
            || !chunk.read("Position",ChunkPos.CODEC).orElseThrow().equals(WEST)
            || !chunk.get("DataVersion").equals(expected.get("DataVersion"))
            || !chunk.get("fixture:preserved").equals(expected.get("fixture:preserved"))) {
            throw new AssertionError("unsupported roots or chunk changed " + chunk);
        }
        for (int i = 0; i < 2; ++i) {
            var root = (CompoundTag)list.get(i);
            if (!root.read("UUID",UUIDUtil.CODEC).orElseThrow().equals(new UUID(Long.MIN_VALUE,i+1))
                || !root.read("Paper.OriginWorld",UUIDUtil.CODEC).orElseThrow().equals(TRIGGER)
                || !root.read("Pos",Vec3.CODEC).orElseThrow().equals(POS)) {
                throw new AssertionError("pose or identity changed " + root);
            }
        }
        var stack = item((CompoundTag)list.get(0));
        var xp = orb((CompoundTag)list.get(1));
        if (!stack.getItem().is(Items.STONE) || stack.getItem().getCount()!=40
            || stack.age<121 || stack.health!=5 || !stack.thrower.getUUID().equals(TRIGGER)
            || xp.getValue()!=130001 || xp.count!=1 || !xp.triggerEntityId.equals(TRIGGER)
            || xp.spawnReason!=org.bukkit.entity.ExperienceOrb.SpawnReason.FURNACE) {
            throw new AssertionError("unexpected item or orb " + chunk);
        }
    }

    public static void main(String[] args) throws Exception {
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        registry = VanillaRegistries.createWorldLookup();
        BuiltInRegistries.DATA_COMPONENT_INITIALIZERS.build(registry).forEach(entry -> entry.apply());
        Path dir = Path.of(args[0]);
        Files.createDirectories(dir);
        var info = new RegionStorageInfo("copied-ground", Level.OVERWORLD, "entities");
        try (var region = new RegionFile(info,dir.resolve("r.-1.0.mca"),dir,RegionFileVersion.fromId(2),false)) {
            if (args[1].equals("seed")) {
                try (var output = region.getChunkDataOutputStream(WEST)) {NbtIo.write(seed(),output);}
            } else {
                try (var input = region.getChunkDataInputStream(WEST)) {check(NbtIo.read(input));}
            }
        }
        if (!errors.isEmpty()) throw new AssertionError(errors.getReport());
        Bootstrap.realStdoutPrintln("TRACE copied-ground " + args[1]);
    }
}
