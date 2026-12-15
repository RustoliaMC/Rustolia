import com.mojang.authlib.GameProfile;
import java.nio.file.Files;
import java.nio.file.Path;
import java.time.Duration;
import net.minecraft.SharedConstants;
import net.minecraft.core.HolderLookup;
import net.minecraft.core.UUIDUtil;
import net.minecraft.core.component.DataComponents;
import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.data.registries.VanillaRegistries;
import net.minecraft.nbt.ByteTag;
import net.minecraft.nbt.CompoundTag;
import net.minecraft.nbt.IntTag;
import net.minecraft.nbt.NbtAccounter;
import net.minecraft.nbt.NbtIo;
import net.minecraft.nbt.NbtUtils;
import net.minecraft.server.Bootstrap;
import net.minecraft.server.level.ServerPlayer;
import net.minecraft.util.ProblemReporter;
import net.minecraft.world.ItemStackWithSlot;
import net.minecraft.world.entity.EntityEquipment;
import net.minecraft.world.entity.EquipmentSlot;
import net.minecraft.world.entity.player.Abilities;
import net.minecraft.world.entity.player.Inventory;
import net.minecraft.world.item.ItemStack;
import net.minecraft.world.item.Items;
import net.minecraft.world.level.GameType;
import net.minecraft.world.level.Level;
import net.minecraft.world.level.storage.LevelResource;
import net.minecraft.world.level.storage.TagValueInput;
import net.minecraft.world.level.storage.TagValueOutput;
import net.minecraft.world.level.storage.ValueInput;
import net.minecraft.world.phys.Vec2;
import net.minecraft.world.phys.Vec3;
import org.bukkit.craftbukkit.entity.CraftPlayer;
import static org.mockito.Mockito.*;

public class PlayerTrace {
    private static void check(boolean condition, String message) {
        if (!condition) throw new AssertionError(message);
    }

    private static Path file(Path root, String name) {
        return root.resolve(LevelResource.PLAYER_DATA_DIR.id())
            .resolve(UUIDUtil.createOfflinePlayerUUID(name) + ".dat");
    }

    // Mock the online handle only. The profile fields and their types come
    // from the pinned CraftPlayer methods and the actual NBT value codecs.
    private static CraftPlayer craft(ServerPlayer handle, String name) {
        var view = mock(CraftPlayer.class);
        when(view.getHandle()).thenReturn(handle);
        when(handle.getGameProfile()).thenReturn(new GameProfile(UUIDUtil.createOfflinePlayerUUID(name), name));
        when(view.getFirstPlayed()).thenReturn(1234567891011L);
        doCallRealMethod().when(view).setExtraData(any());
        doCallRealMethod().when(view).readExtraData(any());
        return view;
    }

    private static void readRespawnExperience(ValueInput input, String name, boolean edited) {
        var handle = mock(ServerPlayer.class);
        craft(handle, name).readExtraData(input);
        check(handle.keepLevel == !edited, "keepLevel");
        check(handle.newLevel == (edited ? 11 : -77), "newLevel");
        check(handle.newTotalExp == (edited ? 130 : -123), "newTotalExp");
        check(handle.newExp == (edited ? -17 : -31), "newExp");
        check(handle.expToDrop == (edited ? -91 : 0), "expToDrop");
        if (edited) {
            var fields = input.child("bukkit").orElseThrow();
            check(fields.getLongOr("firstPlayed", 0) == 1234567891011L, "firstPlayed");
        }
    }

    // Exercise Inventory.save and the codecs used in Entity, LivingEntity,
    // Player and ServerPlayer without constructing a live CraftServer.
    private static CompoundTag create(HolderLookup.Provider registry) {
        var reporter = new ProblemReporter.Collector();
        var output = TagValueOutput.createWithContext(reporter, registry);
        NbtUtils.addCurrentDataVersion(output);
        output.store("UUID", UUIDUtil.CODEC, UUIDUtil.createOfflinePlayerUUID("JavaFixture"));
        output.store("Pos", Vec3.CODEC, new Vec3(-220.75, 73, 12000.5));
        output.store("Rotation", Vec2.CODEC, new Vec2(-151.25F, 61.5F));
        output.store("Motion", Vec3.CODEC, Vec3.ZERO);
        output.putBoolean("OnGround", true);
        output.putString("Dimension", Level.NETHER.identifier().toString());
        var handle = mock(ServerPlayer.class);
        handle.keepLevel = true;
        handle.newLevel = -1234;
        handle.newTotalExp = Integer.MIN_VALUE;
        handle.newExp = Integer.MAX_VALUE;
        handle.expToDrop = -91;
        craft(handle, "JavaFixture").setExtraData(output);
        var abilities = new Abilities();
        GameType.CREATIVE.updatePlayerAbilities(abilities);
        output.store("playerGameType", GameType.LEGACY_ID_CODEC, GameType.CREATIVE);
        output.store("abilities", Abilities.Packed.CODEC, abilities.pack());
        var equipment = new EntityEquipment();
        var inventory = new Inventory(null, equipment);
        var decorated = new ItemStack(Items.STONE, 14);
        decorated.set(DataComponents.REPAIR_COST, 3);
        inventory.setItem(0, decorated);
        inventory.setItem(4, new ItemStack(Items.GLASS, 63));
        inventory.setItem(15, new ItemStack(Items.DIAMOND, 44));
        inventory.setItem(Inventory.SLOT_OFFHAND, new ItemStack(Items.OBSIDIAN, 9));
        inventory.setItem(39, new ItemStack(Items.DIAMOND_HELMET));
        inventory.setSelectedSlot(4);
        inventory.save(output.list("Inventory", ItemStackWithSlot.CODEC));
        output.putInt("SelectedItemSlot", inventory.getSelectedSlot());
        output.store("equipment", EntityEquipment.CODEC, equipment);
        output.child("CustomPlugin").putLong("never_touch", Long.MIN_VALUE);
        check(reporter.isEmpty(), reporter.getReport());
        return output.buildResult();
    }

    private static void verify(HolderLookup.Provider registry, Path path, String name, boolean edited) throws Exception {
        var reporter = new ProblemReporter.Collector();
        var data = NbtIo.readCompressed(path, NbtAccounter.uncompressedQuota());
        var input = TagValueInput.create(reporter, registry, data);
        check(NbtUtils.getDataVersion(data) == SharedConstants.getCurrentVersion().dataVersion().version(), "version");
        check(input.read("UUID", UUIDUtil.CODEC).orElseThrow().equals(UUIDUtil.createOfflinePlayerUUID(name)), "uuid");
        check(input.child("bukkit").orElseThrow().getStringOr("lastKnownName", "").equals(name), "name");
        var bukkit = data.getCompound("bukkit").orElseThrow();
        check(bukkit.get("keepLevel") instanceof ByteTag, "keepLevel tag");
        for (var key : new String[]{"newExp", "newLevel", "newTotalExp"}) {
            check(bukkit.get(key) instanceof IntTag, key + " tag");
        }
        readRespawnExperience(input, name, edited);
        var saved = input.read(ServerPlayer.SavedPosition.MAP_CODEC).orElseThrow();
        check(saved.dimension().orElseThrow() == (edited ? Level.NETHER : Level.OVERWORLD), "dimension");
        check(saved.position().orElseThrow().equals(new Vec3(41.5, 67.25, -27)), "pos");
        var angles = saved.rotation().orElseThrow();
        check(angles.x == -71.5F && angles.y == 2.25F, "rotation");
        check(input.getBooleanOr("OnGround", true) == false, "ground");
        check(input.read("Motion", Vec3.CODEC).orElseThrow().equals(Vec3.ZERO), "velocity");
        check(input.read("playerGameType", GameType.LEGACY_ID_CODEC).orElseThrow() == GameType.CREATIVE, "game type");
        var abilities = new Abilities();
        GameType.CREATIVE.updatePlayerAbilities(abilities);
        check(input.read("abilities", Abilities.Packed.CODEC).orElseThrow().equals(abilities.pack()), "abilities");
        var equipment = input.read("equipment", EntityEquipment.CODEC).orElseThrow();
        var inventory = new Inventory(null, equipment);
        inventory.load(input.listOrEmpty("Inventory", ItemStackWithSlot.CODEC));
        inventory.setSelectedSlot(input.getIntOr("SelectedItemSlot", -1));
        check(inventory.getSelectedSlot() == 8, "selected slot");
        check(inventory.getSelectedItem().is(Items.IRON_BLOCK) && inventory.getSelectedItem().getCount() == 26, "selected item");
        check(inventory.getItem(Inventory.SLOT_OFFHAND).is(Items.GOLD_BLOCK)
            && inventory.getItem(Inventory.SLOT_OFFHAND).getCount() == 7, "offhand");
        check(inventory.getItem(29).is(Items.ENDER_PEARL) && inventory.getItem(29).getCount() == 16, "main inventory");
        check(equipment.get(EquipmentSlot.CHEST).is(Items.IRON_CHESTPLATE), "chest armor");
        if (edited) {
            check(inventory.getItem(4).isEmpty(), "cleared slot");
            check(inventory.getItem(0).getCount() == 12 && inventory.getItem(0).get(DataComponents.REPAIR_COST) == 3, "component");
            check(inventory.getItem(15).is(Items.DIAMOND) && inventory.getItem(15).getCount() == 44, "other slot");
            check(equipment.get(EquipmentSlot.HEAD).is(Items.DIAMOND_HELMET), "helmet");
            check(input.child("CustomPlugin").orElseThrow().getLongOr("never_touch", 0) == Long.MIN_VALUE, "plugin");
        }
        check(reporter.isEmpty(), reporter.getReport());
    }

    public static void main(String[] args) throws Exception {
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        var registry = VanillaRegistries.createWorldLookup();
        BuiltInRegistries.DATA_COMPONENT_INITIALIZERS.build(registry).forEach(entry -> entry.apply());
        var root = Path.of(args[0]);
        verify(registry, file(root, "RustFixture"), "RustFixture", false);
        var path = file(root, "JavaFixture");
        var original = create(registry);
        NbtIo.writeCompressed(original, path);
        Files.createFile(root.resolve("ready"));
        long deadline = System.nanoTime() + Duration.ofSeconds(30).toNanos();
        while (!Files.exists(root.resolve("done"))) {
            check(System.nanoTime() < deadline && Files.exists(root), "Rust handshake timed out");
            Thread.sleep(20);
        }
        verify(registry, path, "JavaFixture", true);
        var backup = path.resolveSibling(path.getFileName().toString() + "_old");
        check(NbtIo.readCompressed(backup, NbtAccounter.uncompressedQuota()).equals(original), "backup");
        Bootstrap.realStdoutPrintln("TRACE passed");
    }
}
