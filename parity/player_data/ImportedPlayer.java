import io.canvasmc.canvas.GlobalConfiguration;
import java.nio.file.Files;
import java.nio.file.Path;
import net.minecraft.SharedConstants;
import net.minecraft.core.HolderLookup;
import net.minecraft.core.UUIDUtil;
import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.data.registries.VanillaRegistries;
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
import net.minecraft.world.food.FoodData;
import net.minecraft.world.inventory.PlayerEnderChestContainer;
import net.minecraft.world.item.ItemStack;
import net.minecraft.world.item.Items;
import net.minecraft.world.level.GameType;
import net.minecraft.world.level.Level;
import net.minecraft.world.level.storage.LevelResource;
import net.minecraft.world.level.storage.TagValueInput;
import net.minecraft.world.level.storage.TagValueOutput;
import net.minecraft.world.phys.Vec2;
import net.minecraft.world.phys.Vec3;

// This uses the actual storage components without opening a listening server.
public class ImportedPlayer {
    static final String NAME = "ImportFixture";
    static final java.util.UUID UUID = UUIDUtil.createOfflinePlayerUUID(NAME);

    private static void seed(Path path, HolderLookup.Provider lookup) throws Exception {
        var errors = new ProblemReporter.Collector();
        var out = TagValueOutput.createWithContext(errors,lookup);
        NbtUtils.addCurrentDataVersion(out);
        out.store("UUID", UUIDUtil.CODEC, UUID);
        out.store("Pos", Vec3.CODEC, new Vec3(-6.75,64,8.5));
        out.store("Rotation", Vec2.CODEC, new Vec2(-103.5F,15.25F));
        out.store("Motion", Vec3.CODEC, Vec3.ZERO);
        out.putBoolean("OnGround", true);
        out.putString("Dimension", Level.OVERWORLD.identifier().toString());
        out.child("bukkit").putString("lastKnownName", NAME);
        var abilities = new Abilities();
        GameType.SURVIVAL.updatePlayerAbilities(abilities);
        out.store("playerGameType", GameType.LEGACY_ID_CODEC, GameType.SURVIVAL);
        out.store("abilities", Abilities.Packed.CODEC, abilities.pack());
        var equipment = new EntityEquipment();
        var inventory = new Inventory(null, equipment);
        inventory.setItem(2, new ItemStack(Items.STONE,14));
        inventory.setItem(29,new ItemStack(Items.APPLE,8));
        inventory.setItem(Inventory.SLOT_OFFHAND,new ItemStack(Items.OBSIDIAN,4));
        var helmet = new ItemStack(Items.DIAMOND_HELMET);
        helmet.setDamageValue(19);
        inventory.setItem(39,helmet);
        inventory.setSelectedSlot(2);
        inventory.save(out.list("Inventory",ItemStackWithSlot.CODEC));
        out.putInt("SelectedItemSlot",inventory.getSelectedSlot());
        out.store("equipment", EntityEquipment.CODEC,equipment);
        var ender = new PlayerEnderChestContainer(null);
        ender.setItem(4,new ItemStack(Items.EMERALD,16));
        ender.setItem(53,new ItemStack(Items.GOLD_INGOT,22));
        ender.storeAsSlots(out.list("EnderItems",ItemStackWithSlot.CODEC));
        var food = new FoodData();
        food.setFoodLevel(17);
        food.setSaturation(2.5F);
        food.addExhaustion(1.25F);
        food.addAdditionalSaveData(out);
        out.putFloat("Health",13.5F);
        out.putInt("XpLevel",5);
        out.putFloat("XpP",0.5F);
        out.putInt("XpTotal",64);
        out.putInt("XpSeed",32);
        out.child("PrivateData").putLong("example",Long.MIN_VALUE);
        if (!errors.isEmpty()) throw new AssertionError(errors.getReport());
        Files.createDirectories(path.getParent());
        NbtIo.writeCompressed(out.buildResult(),path);
    }

    private static void verify(Path path, HolderLookup.Provider lookup) throws Exception {
        var errors = new ProblemReporter.Collector();
        var data = NbtIo.readCompressed(path,NbtAccounter.uncompressedQuota());
        var in = TagValueInput.create(errors,lookup,data);
        if (NbtUtils.getDataVersion(data) != SharedConstants.getCurrentVersion().dataVersion().version()
            || !in.read("UUID",UUIDUtil.CODEC).orElseThrow().equals(UUID)
            || !in.child("bukkit").orElseThrow().getStringOr("lastKnownName","").equals(NAME)
            || in.read("playerGameType",GameType.LEGACY_ID_CODEC).orElseThrow() != GameType.SURVIVAL) {
            throw new AssertionError("player identity or mode");
        }
        var saved = in.read(ServerPlayer.SavedPosition.MAP_CODEC).orElseThrow();
        var rotation = saved.rotation().orElseThrow();
        if (saved.dimension().orElseThrow() != Level.OVERWORLD
            || !saved.position().orElseThrow().equals(new Vec3(-5.5,65,7.25))
            || rotation.x != 33.25F || rotation.y != 4.5F || in.getBooleanOr("OnGround",true)) {
            throw new AssertionError("saved position");
        }
        var equipment = in.read("equipment",EntityEquipment.CODEC).orElseThrow();
        var inventory = new Inventory(null,equipment);
        inventory.load(in.listOrEmpty("Inventory",ItemStackWithSlot.CODEC));
        inventory.setSelectedSlot(in.getIntOr("SelectedItemSlot",-1));
        var ender = new PlayerEnderChestContainer(null);
        ender.fromSlots(in.listOrEmpty("EnderItems",ItemStackWithSlot.CODEC));
        if (inventory.getSelectedSlot()!=2 || !inventory.getSelectedItem().is(Items.STONE)
            || inventory.getSelectedItem().getCount()!=11 || inventory.getItem(29).getCount()!=8
            || equipment.get(EquipmentSlot.HEAD).getDamageValue()!=19
            || equipment.get(EquipmentSlot.OFFHAND).getCount()!=4
            || !ender.getItem(4).is(Items.EMERALD) || ender.getItem(4).getCount()!=13
            || !ender.getItem(53).is(Items.GOLD_INGOT) || ender.getItem(53).getCount()!=22) {
            throw new AssertionError("inventory, equipment or hidden ender rows");
        }
        var food = new FoodData();
        food.readAdditionalSaveData(in);
        if (food.getFoodLevel()!=15 || food.getSaturationLevel()!=2.5F || food.exhaustionLevel!=1.25F
            || in.getFloatOr("Health",0)!=14.5F || in.getIntOr("XpLevel",0)!=5
            || in.getIntOr("XpTotal",0)!=64 || in.getIntOr("XpSeed",0)!=32
            || in.child("PrivateData").orElseThrow().getLongOr("example",0)!=Long.MIN_VALUE) {
            throw new AssertionError("food, vitals, experience or private data");
        }
        if (!errors.isEmpty()) throw new AssertionError(errors.getReport());
    }

    public static void main(String[] args) throws Exception {
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        var lookup = VanillaRegistries.createWorldLookup();
        BuiltInRegistries.DATA_COMPONENT_INITIALIZERS.build(lookup).forEach(entry -> entry.apply());
        GlobalConfiguration.getInstance().purpurContainers.enderChestSixRows = true;
        GlobalConfiguration.getInstance().purpurContainers.enderChestPersistHiddenRows = true;
        var path = Path.of(args[0]).resolve(LevelResource.PLAYER_DATA_DIR.id()).resolve(UUID + ".dat");
        if (args[1].equals("seed")) seed(path,lookup);
        else verify(path,lookup);
    }
}
