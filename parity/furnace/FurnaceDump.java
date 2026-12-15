import com.google.gson.JsonArray;
import io.netty.buffer.Unpooled;
import java.io.DataOutputStream;
import net.minecraft.network.PacketListener;
import net.minecraft.network.ProtocolInfo;
import net.minecraft.network.RegistryFriendlyByteBuf;
import net.minecraft.network.chat.Component;
import net.minecraft.network.protocol.Packet;
import net.minecraft.network.protocol.game.*;
import net.minecraft.resources.Identifier;
import net.minecraft.world.entity.EntityEquipment;
import net.minecraft.world.entity.player.Player;
import net.minecraft.world.entity.player.Inventory;
import net.minecraft.world.inventory.*;
import com.google.gson.JsonObject;
import java.io.IOException;
import java.nio.file.Files;
import java.nio.file.Path;
import java.nio.file.StandardCopyOption;
import java.util.List;
import net.minecraft.SharedConstants;
import net.minecraft.core.BlockPos;
import net.minecraft.core.RegistryAccess;
import net.minecraft.core.component.DataComponents;
import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.server.Bootstrap;
import net.minecraft.server.MinecraftServer;
import net.minecraft.server.ReloadableServerRegistries;
import net.minecraft.server.level.ServerLevel;
import net.minecraft.world.flag.FeatureFlags;
import net.minecraft.world.item.ItemStack;
import net.minecraft.world.item.Items;
import net.minecraft.world.item.crafting.*;
import net.minecraft.world.level.block.Blocks;
import net.minecraft.world.level.block.entity.*;
import net.minecraft.world.level.levelgen.LegacyRandomSource;
import static org.mockito.Mockito.*;

/** Read the resolved cooking fuels in the container's real loot context. */
public class FurnaceDump {
    static final BlockPos POS = new BlockPos(-17,65,33);

    static String name(ItemStack item) {
        return BuiltInRegistries.ITEM.getKey(item.getItem()).toString();
    }

    static AbstractFurnaceBlockEntity create(int index) {
        return switch(index) {
            case 0 -> new FurnaceBlockEntity(POS,Blocks.FURNACE.defaultBlockState());
            case 1 -> new BlastFurnaceBlockEntity(POS,Blocks.BLAST_FURNACE.defaultBlockState());
            case 2 -> new SmokerBlockEntity(POS,Blocks.SMOKER.defaultBlockState());
            default -> throw new IllegalArgumentException();
        };
    }

    static void dump(ServerLevel level, RecipeUnlocks unlocks, Path path) throws Exception {
        var root = new JsonObject();
        var version = SharedConstants.getCurrentVersion();
        root.addProperty("format",1);
        root.addProperty("protocol",version.protocolVersion());
        root.addProperty("data_version",version.dataVersion().version());
        var duration = AbstractFurnaceBlockEntity.class.getDeclaredMethod("getBurnDuration", ServerLevel.class,ItemStack.class);
        var speed = AbstractFurnaceBlockEntity.class.getDeclaredMethod("getSpeedMultiplier", ServerLevel.class,ItemStack.class);
        duration.setAccessible(true);
        speed.setAccessible(true);
        var entries = new JsonArray();
        int index=0;
        for (var type : List.of(RecipeType.SMELTING,RecipeType.BLASTING,RecipeType.SMOKING)) {
            var entity = create(index++);
            var entry = new JsonObject();
            var fuel = new JsonArray();
            var recipes = new JsonArray();
            for (var item : BuiltInRegistries.ITEM) {
                var stack = new ItemStack(item);
                if (!stack.has(DataComponents.COOKING_FUEL)) continue;
                var value = new JsonObject();
                value.addProperty("item",name(stack));
                value.addProperty("ticks",(Integer)duration.invoke(entity,level,stack));
                value.addProperty("speed",(Float)speed.invoke(entity,level,stack));
                fuel.add(value);
            }
            for (var recipe : level.recipeAccess().recipes.byType(type)) {
                AbstractCookingRecipe cooking = recipe.value();
                var result = cooking.assemble(new SingleRecipeInput(new ItemStack(cooking.input().values.get(0))));
                if (!result.getComponentsPatch().isEmpty()) throw new IOException("non-default furnace recipe");
                var inputs = new JsonArray();
                cooking.input().values.forEach(holder -> inputs.add(holder.getRegisteredName()));
                var value = new JsonObject();
                value.addProperty("id",recipe.id().identifier().toString());
                value.addProperty("ticks",cooking.cookingTime());
                value.addProperty("experience",cooking.experience());
                value.addProperty("output",name(result));
                value.addProperty("count",result.getCount());
                value.add("input",inputs);
                // IDs and groups share RecipeManager's global sequence with
                // crafting, stonecutting and the other recipe types.
                level.recipeAccess().listDisplaysForRecipe(recipe.id(), display -> {
                    var data = new JsonObject();
                    data.addProperty("id",display.id().index());
                    display.group().ifPresent(group -> data.addProperty("group",group));
                    data.addProperty("category",cooking.category().getSerializedName());
                    data.addProperty("notify",cooking.showNotification());
                    cooking.input().values.unwrapKey().ifPresent(tag -> data.addProperty("tag",tag.location().toString()));
                    if (value.has("display")) throw new IllegalStateException("multiple furnace displays");
                    value.add("display",data);
                });
                if (value.has("display")) unlocks.add(value,recipe.id().identifier().toString());
                recipes.add(value);
            }
            entry.add("fuels",fuel);
            entry.add("recipes",recipes);
            entries.add(entry);
            Bootstrap.realStdoutPrintln("TRACE " + type + " fuels " + fuel.size() + " recipes " + recipes.size());
        }
        root.add("kinds",entries);
        Files.createDirectories(path.getParent());
        var temp = Files.createTempFile(path.getParent(),"furnace-",".tmp");
        try {
            Files.writeString(temp,root.toString());
            Files.move(temp,path,StandardCopyOption.ATOMIC_MOVE,StandardCopyOption.REPLACE_EXISTING);
        } finally {
            Files.deleteIfExists(temp);
        }
    }

    static void writeStack(java.io.DataOutputStream out, ItemStack stack) throws Exception {
        out.writeInt(stack.isEmpty() ? -1 : BuiltInRegistries.ITEM.getId(stack.getItem()));
        out.writeByte(stack.getCount());
    }

    static void traceTicks(RegistryAccess.Frozen access, ServerLevel level, Path path) throws Exception {
        var duration = AbstractFurnaceBlockEntity.class.getDeclaredField("litTotalTime");
        duration.setAccessible(true);
        try (var out = new java.io.DataOutputStream(Files.newOutputStream(path.resolve("ticks")))) {
            for (int index=0;index<5;++index) {
                var entity = create(index % 3);
                entity.setLevel(level);
                var state = entity.getBlockState();
                var ingredient = switch(index) {
                    case 0 -> new ItemStack(Items.SAND, 6);
                    case 1 -> new ItemStack(Items.RAW_IRON, 6);
                    case 2 -> new ItemStack(Items.BEEF, 5);
                    case 3 -> new ItemStack(Items.WET_SPONGE, 2);
                    default -> new ItemStack(Items.COBBLESTONE, 6);
                };
                var fuel = switch(index) {
                    case 0 -> new ItemStack(Items.STICK, 3);
                    case 1 -> new ItemStack(Items.COAL, 1);
                    case 2 -> new ItemStack(Items.OAK_PLANKS, 2);
                    case 3 -> new ItemStack(Items.LAVA_BUCKET);
                    default -> new ItemStack(Items.COAL, 1);
                };
                if (index==4) entity.cookSpeedMultiplier = 1.7;
                entity.setItem(0,ingredient);
                entity.setItem(1,fuel);
                for (int tick=0;tick<525;++tick) {
                    if (index==0 && tick==320) entity.setItem(1,new ItemStack(Items.COAL));
                    if (index==1 && tick==150) entity.setItem(2,new ItemStack(Items.IRON_INGOT,64));
                    if (index==1 && tick==200) entity.setItem(2,ItemStack.EMPTY);
                    if (index==4 && tick==200) entity.setItem(0,new ItemStack(Items.SAND,5));
                    AbstractFurnaceBlockEntity.serverTick(level,POS,state,entity);
                    out.writeInt(entity.litTimeRemaining);
                    out.writeInt(duration.getInt(entity));
                    out.writeInt(entity.cookingTimer);
                    out.writeInt(entity.cookingTotalTime);
                    for (int slot=0; slot<3; ++slot) writeStack(out, entity.getItem(slot));
                }
                var tag = entity.saveWithFullMetadata(access);
                tag.putBoolean("keepPacked",false);
                net.minecraft.nbt.NbtIo.write(tag,path.resolve(index+".nbt"));
                traceAwards(level,entity,out);
            }
        }
    }

    static void traceAwards(ServerLevel level, AbstractFurnaceBlockEntity entity, DataOutputStream out) throws Exception {
        if (entity.getItem(2).isEmpty()) {
            if (!entity.recipesUsed.isEmpty()) throw new AssertionError("unexpected recipe");
            out.writeInt(0);
            out.writeInt(0);
            return;
        }
        var player = mock(net.minecraft.server.level.ServerPlayer.class);
        when(player.level()).thenReturn(level);
        when(level.getRandom()).thenReturn(new LegacyRandomSource(777));
        var keys = new java.util.ArrayList<String>();
        var points = new java.util.ArrayList<Integer>();
        doAnswer(call -> {
            java.util.Collection<RecipeHolder<?>> recipes = call.getArgument(0);
            for (var recipe : recipes) keys.add(recipe.id().identifier().toString());
            return recipes.size();
        }).when(player).awardRecipes(anyCollection());
        try (var orbs = mockStatic(net.minecraft.world.entity.ExperienceOrb.class, call -> {
            if (call.getMethod().getName().equals("awardWithDirection")) {
                int xp = call.getArgument(3);
                if (xp > 0) points.add(xp);
            }
            return null;
        })) {
            var removed = entity.removeItem(2,1);
            entity.awardUsedRecipesAndPopExperience(player, removed, 1);
            if (!entity.recipesUsed.isEmpty()) throw new AssertionError("unsettled recipes");
            entity.awardUsedRecipesAndPopExperience(player, removed, 1);
        }
        out.writeInt(keys.size());
        for (String key : keys) out.writeUTF(key);
        out.writeInt(points.size());
        for (int xp : points) out.writeInt(xp);
    }

    private static <T extends PacketListener> void write(DataOutputStream out, ProtocolInfo<T> protocol,
                                                       Packet<? super T> packet) throws Exception {
        var bytes = Unpooled.buffer();
        try {
            protocol.codec().encode(bytes, packet);
            out.writeInt(bytes.readableBytes());
            bytes.getBytes(bytes.readerIndex(), out, bytes.readableBytes());
            var decoded = protocol.codec().decode(bytes);
            if (!decoded.type().equals(packet.type()) || bytes.isReadable()) throw new AssertionError(packet.type());
        } finally {
            bytes.release();
        }
    }

    static void traceDisplays(RegistryAccess.Frozen access, RecipeManager manager, Path path) throws Exception {
        var client = GameProtocols.CLIENTBOUND_TEMPLATE.bind(RegistryFriendlyByteBuf.decorator(access));
        var entries = new java.util.ArrayList<ClientboundRecipeBookAddPacket.Entry>();
        for (var type : List.of(RecipeType.SMELTING, RecipeType.BLASTING, RecipeType.SMOKING)) {
            for (var holder : manager.recipes.byType(type)) {
                manager.listDisplaysForRecipe(holder.id(), display -> entries.add(
                    new ClientboundRecipeBookAddPacket.Entry(display, holder.value().showNotification(), true)));
            }
        }
        entries.sort(java.util.Comparator.comparingInt(entry -> entry.contents().id().index()));
        try (var out = new DataOutputStream(Files.newOutputStream(path.resolve("displays")))) {
            out.writeInt(entries.size());
            for (var entry : entries) {
                write(out, client, new ClientboundRecipeBookAddPacket(List.of(entry), false));
                write(out, client, new ClientboundPlaceGhostRecipePacket(14, entry.contents().display()));
            }
            write(out, client, new ClientboundRecipeBookAddPacket(entries, false));
            write(out, client, new ClientboundRecipeBookAddPacket(entries.stream().map(entry ->
                new ClientboundRecipeBookAddPacket.Entry(entry.contents(), false, true)).toList(), true));
        }
        Bootstrap.realStdoutPrintln("TRACE furnace displays " + entries.size());
    }

    static void tracePlacement(RegistryAccess.Frozen access, ServerLevel level, Path path) throws Exception {
        var player = mock(Player.class);
        when(player.level()).thenReturn(level);
        var client = GameProtocols.CLIENTBOUND_TEMPLATE.bind(RegistryFriendlyByteBuf.decorator(access));
        try (var out = new DataOutputStream(Files.newOutputStream(path.resolve("placement")))) {
            for (int type = 0; type < 3; ++type) {
                var inventory = new Inventory(player,new EntityEquipment());
                when(player.getInventory()).thenReturn(inventory);
                var entity = create(type);
                entity.setLevel(level);
                var data = new SimpleContainerData(4);
                AbstractFurnaceMenu menu = switch(type) {
                    case 0 -> new FurnaceMenu(14, inventory, entity, data);
                    case 1 -> new BlastFurnaceMenu(14, inventory, entity, data);
                    default -> new SmokerMenu(14, inventory, entity, data);
                };
                var input = type == 2 ? Items.BEEF : Items.RAW_GOLD;
                var missing = type == 2 ? Items.CHICKEN : Items.RAW_IRON;
                var result = type == 2 ? Items.COOKED_BEEF : Items.GOLD_INGOT;
                var recipes = List.of(RecipeType.SMELTING, RecipeType.BLASTING, RecipeType.SMOKING).get(type);
                inventory.setItem(11, new ItemStack(input, 7));
                entity.setItem(1, new ItemStack(Items.COAL, 3));
                entity.setItem(2, new ItemStack(result, 2));
                for (int step = 0; step < 5; ++step) {
                    var ingredient = new SingleRecipeInput(new ItemStack(step == 4 ? missing : input));
                    var recipe = level.recipeAccess().getRecipeFor(recipes, ingredient, level).orElseThrow();
                    if (step == 0) entity.setRecipeUsed(recipe);
                    entity.cookingTimer = 8;
                    var action = menu.handlePlacement(step >= 2, false, recipe, level, inventory);
                    if (entity.recipesUsed.size() != 1) throw new AssertionError("placement consumed awards");
                    out.writeUTF(recipe.id().identifier().toString());
                    out.writeBoolean(action == RecipeBookMenu.PostPlaceAction.PLACE_GHOST_RECIPE);
                    out.writeInt(entity.cookingTimer);
                    out.writeInt(entity.cookingTotalTime);
                    write(out, client, new ClientboundContainerSetContentPacket(14, menu.incrementStateId(),
                        menu.getItems(), menu.getCarried()));
                }
            }
        }
    }

    static void traceMenus(RegistryAccess.Frozen access, ServerLevel level, Path path) throws Exception {
        var player = mock(Player.class);
        when(player.level()).thenReturn(level);
        when(player.canDropItems()).thenReturn(true);
        var client = GameProtocols.CLIENTBOUND_TEMPLATE.bind(RegistryFriendlyByteBuf.decorator(access));
        try (var out = new DataOutputStream(Files.newOutputStream(path.resolve("menus")))) {
            for (int type = 0; type < 3; ++type) {
                var inventory = new Inventory(player,new EntityEquipment());
                when(player.getInventory()).thenReturn(inventory);
                AbstractFurnaceMenu menu = switch(type) {
                    case 0 -> new FurnaceMenu(14, inventory);
                    case 1 -> new BlastFurnaceMenu(14, inventory);
                    default -> new SmokerMenu(14, inventory);
                };
                write(out,client,new ClientboundOpenScreenPacket(14,menu.getType(),Component.literal("Cook")));
                int[] values = {19990,20000,87,100};
                for (int i=0;i<4;++i) write(out,client,new ClientboundContainerSetDataPacket(14,i,values[i]));
                for (String line : Files.readAllLines(path.resolve("script"))) {
                    String[] fields = line.split(" ");
                    int index = Integer.parseInt(fields[1]);
                    if (fields[0].equals("set")) {
                        var item = BuiltInRegistries.ITEM.getValue(Identifier.withDefaultNamespace(fields[2]));
                        var stack = new ItemStack(item,Integer.parseInt(fields[3]));
                        menu.getSlot(index).set(stack);
                    } else {
                        menu.clicked(index,Integer.parseInt(fields[2]),ContainerInput.valueOf(fields[3]),player);
                        write(out,client,new ClientboundContainerSetContentPacket(14,menu.incrementStateId(),
                            menu.getItems(),menu.getCarried()));
                    }
                }
            }
        }
    }

    static void trace(RegistryAccess.Frozen access, ServerLevel level, MinecraftServer server, Path path) throws Exception {
        Files.createDirectories(path);
        var manager=mock(org.bukkit.plugin.PluginManager.class);
        try(var bukkit=mockStatic(org.bukkit.Bukkit.class); var facade=mockStatic(MinecraftServer.class)) {
            bukkit.when(org.bukkit.Bukkit::getPluginManager).thenReturn(manager);
            facade.when(MinecraftServer::getServer).thenReturn(server);
            traceDisplays(access,level.recipeAccess(),path);
            tracePlacement(access,level,path);
            traceTicks(access,level,path);
            traceMenus(access,level,path);
        }
    }

    public static void main(String[] args) throws Exception {
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        var access = RegistryDump.load().compositeAccess();
        var manager = new RecipeManager(access);
        manager.finalizeRecipeLoading(FeatureFlags.DEFAULT_FLAGS);
        var server = mock(MinecraftServer.class, withSettings().stubOnly());
        when(server.reloadableRegistries()).thenReturn(new ReloadableServerRegistries.Holder(access));
        when(server.registryAccess()).thenReturn(access);
        var level = mock(ServerLevel.class, withSettings().stubOnly());
        when(level.getServer()).thenReturn(server);
        when(level.registryAccess()).thenReturn(access);
        when(level.getRandom()).thenReturn(new LegacyRandomSource(777));
        when(level.enabledFeatures()).thenReturn(FeatureFlags.DEFAULT_FLAGS);
        when(level.recipeAccess()).thenReturn(manager);
        var unlocks = new RecipeUnlocks(access);
        dump(level,unlocks,Path.of(args[0]));
        if (args.length>1) {
            var path = Path.of(args[1]);
            trace(access,level,server,path);
            unlocks.trace(path.resolve("unlocks.json"));
        }
    }
}
