import io.netty.buffer.Unpooled;
import java.io.DataOutputStream;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.HashMap;
import java.util.List;
import java.util.Optional;
import java.util.function.BiFunction;
import net.minecraft.core.BlockPos;
import net.minecraft.core.RegistryAccess;
import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.core.registries.Registries;
import net.minecraft.network.PacketListener;
import net.minecraft.network.ProtocolInfo;
import net.minecraft.network.RegistryFriendlyByteBuf;
import net.minecraft.network.protocol.Packet;
import net.minecraft.network.protocol.game.*;
import net.minecraft.server.MinecraftServer;
import net.minecraft.server.level.ServerLevel;
import net.minecraft.world.entity.Entity;
import net.minecraft.world.entity.EntityEquipment;
import net.minecraft.world.entity.player.Abilities;
import net.minecraft.world.entity.player.Inventory;
import net.minecraft.world.entity.player.Player;
import net.minecraft.world.flag.FeatureFlags;
import net.minecraft.world.inventory.*;
import net.minecraft.world.item.ItemStack;
import net.minecraft.world.item.Items;
import net.minecraft.world.level.Level;
import net.minecraft.world.level.block.Block;
import net.minecraft.world.level.block.Blocks;
import net.minecraft.world.level.block.ChiseledBookShelfBlock;
import net.minecraft.world.level.block.EnchantingTableBlock;
import net.minecraft.world.level.block.state.BlockState;
import net.minecraft.world.level.levelgen.LegacyRandomSource;
import org.bukkit.Bukkit;
import org.bukkit.craftbukkit.CraftRegistry;
import org.bukkit.craftbukkit.CraftServer;
import org.bukkit.craftbukkit.inventory.view.CraftEnchantmentView;
import org.bukkit.plugin.PluginManager;
import static org.mockito.Mockito.*;

public class EnchantingTrace {
    static <T extends PacketListener> void packet(DataOutputStream out, ProtocolInfo<T> protocol,
                                                 Packet<? super T> packet) throws Exception {
        var bytes = Unpooled.buffer();
        try {
            protocol.codec().encode(bytes, packet);
            out.writeInt(bytes.readableBytes());
            bytes.readBytes(out, bytes.readableBytes());
        } finally {
            bytes.release();
        }
    }

    static void offers(RegistryAccess.Frozen access, Path path) throws Exception {
        var ids=access.lookupOrThrow(Registries.ENCHANTMENT).asHolderIdMap();
        var random = new LegacyRandomSource(1L);
        var seeds = new LegacyRandomSource(754717L);
        try (var out = new DataOutputStream(Files.newOutputStream(path.resolve("offers")))) {
            for (var item : BuiltInRegistries.ITEM) {
                var stack = new ItemStack(item);
                if (!stack.isEnchantable()) continue;
                for (int n=0; n<21; ++n) {
                    int seed = switch(n) {
                        case 0 -> 0;
                        case 1 -> -1;
                        case 2 -> Integer.MIN_VALUE;
                        case 3 -> Integer.MAX_VALUE;
                        default -> seeds.nextInt();
                    };
                    int shelves=n==20?32:n;
                    int[] costs=new int[3],clues=new int[3],levels=new int[3];
                    EnchantmentMenu.fillEnchantmentOffers(random,seed,shelves,stack,access,costs,clues,levels);
                    out.writeInt(BuiltInRegistries.ITEM.getId(item));
                    out.writeInt(seed);
                    out.writeInt(shelves);
                    for (int i=0; i<3; ++i) {
                        out.writeInt(costs[i]);
                        out.writeInt(clues[i]);
                        out.writeInt(levels[i]);
                        var choices=EnchantmentMenu.getEnchantmentList(access,stack,i,costs[i],random,seed);
                        out.writeInt(costs[i]==0?0:choices.size());
                        if(costs[i]>0) for(var enchantment:choices) {
                            out.writeInt(ids.getId(enchantment.enchantment()));
                            out.writeInt(enchantment.level());
                        }
                    }
                }
            }
        }
    }

    final ServerLevel level=mock(ServerLevel.class,withSettings().stubOnly());
    final BlockPos pos=new BlockPos(-72,64,95);
    final HashMap<BlockPos,BlockState> blocks=new HashMap<>();
    final io.canvasmc.canvas.WorldConfig config=new io.canvasmc.canvas.WorldConfig();

    void shelves(Path path) throws Exception {
        var random=new LegacyRandomSource(17021L);
        var full=Blocks.CHISELED_BOOKSHELF.defaultBlockState();
        for (var property:ChiseledBookShelfBlock.SLOT_OCCUPIED_PROPERTIES) full=full.setValue(property,true);
        var incomplete=full.setValue(ChiseledBookShelfBlock.SLOT_OCCUPIED_PROPERTIES.get(2),false);
        var states=List.of(Blocks.AIR.defaultBlockState(), Blocks.BOOKSHELF.defaultBlockState(),
            full, incomplete, Blocks.TORCH.defaultBlockState(), Blocks.STONE.defaultBlockState(),
            Blocks.WATER.defaultBlockState(), Blocks.SNOW.defaultBlockState());
        try(var out=new DataOutputStream(Files.newOutputStream(path.resolve("shelves")))){
            for(int n=0;n<48;++n){
                for(var at:BlockPos.betweenClosed(-2,0,-2,2,1,2)){
                    var state=states.get(random.nextInt(states.size()));
                    blocks.put(pos.offset(at),state);
                    out.writeInt(Block.getId(state));
                }
                for(boolean enabled:new boolean[]{false,true}){
                    config.blocks.fullChiseledBookShelvesCountAsValidEnchantPowerSources=enabled;
                    int valid=0;
                    for(var offset:EnchantingTableBlock.BOOKSHELF_OFFSETS) {
                        if(EnchantingTableBlock.isValidBookShelf(level,pos,offset)) ++valid;
                    }
                    out.writeInt(valid);
                }
            }
        }
    }

    static void data(DataOutputStream out, ProtocolInfo<ClientGamePacketListener> client,
                     EnchantmentMenu menu) throws Exception {
        packet(out,client,new ClientboundContainerSetContentPacket(42,menu.incrementStateId(),
            menu.getItems(),menu.getCarried()));
        for (int i=0;i<10;++i) {
            int value = i<3?menu.costs[i]:i==3?menu.getEnchantmentSeed():i<7?menu.enchantClue[i-4]:menu.levelClue[i-7];
            packet(out,client,new ClientboundContainerSetDataPacket(42,i,value));
        }
    }

    void menus(RegistryAccess.Frozen access,Path path) throws Exception {
        var client=GameProtocols.CLIENTBOUND_TEMPLATE.bind(RegistryFriendlyByteBuf.decorator(access));
        var server=GameProtocols.SERVERBOUND_TEMPLATE.bind(RegistryFriendlyByteBuf.decorator(access),new GameProtocols.Context(){
            public boolean hasInfiniteMaterials(){return true;}
            public boolean canUseCommandBlocks(){return false;}
        });
        var location=mock(org.bukkit.Location.class);
        var table=new ContainerLevelAccess() {
            public <T> Optional<T> evaluate(BiFunction<Level,BlockPos,T> action) {
                return Optional.ofNullable(action.apply(level,pos));
            }
            public org.bukkit.Location getLocation(){return location;}
        };
        var randomField=Entity.class.getDeclaredField("random");
        randomField.setAccessible(true);
        var materials=List.of(Items.DIAMOND_PICKAXE,Items.BOOK,Items.IRON_HELMET,Items.BOW,Items.TRIDENT,Items.MACE,Items.STONE);
        try (var out=new DataOutputStream(Files.newOutputStream(path.resolve("menus")))) {
            for(int n=0;n<42;++n) {
                int seed=2147483646-144735733*n;
                int shelves=n%17;
                int button=n%3;
                boolean creative=n%4==0;
                int lapis=n%5==0?0:n%5==1?1:5;
                int xp=n%4<2?1:39;
                blocks.clear();
                for(int i=0;i<shelves;++i) blocks.put(pos.offset(EnchantingTableBlock.BOOKSHELF_OFFSETS.get(i)),Blocks.BOOKSHELF.defaultBlockState());
                var player=mock(Player.class);
                when(player.level()).thenReturn(level);
                when(player.hasInfiniteMaterials()).thenReturn(creative);
                var abilities=new Abilities();
                abilities.instabuild=creative;
                when(player.getAbilities()).thenReturn(abilities);
                player.experienceLevel=xp;
                player.totalExperience=3781;
                player.experienceProgress=0.625F;
                player.enchantmentSeed=seed;
                var random=new LegacyRandomSource(517+n);
                randomField.set(player,random);
                doCallRealMethod().when(player).onEnchantmentPerformed(any(),anyInt());
                doCallRealMethod().when(player).getEnchantmentSeed();
                var inventory=new Inventory(player,new EntityEquipment());
                when(player.getInventory()).thenReturn(inventory);
                var menu=new EnchantmentMenu(42,inventory,table) {
                    @Override public CraftEnchantmentView getBukkitView() {return null;}
                };
                var item=materials.get(n%materials.size());
                var stack=new ItemStack(item,item==Items.BOOK?4:1);
                if(stack.isDamageableItem()) stack.setDamageValue(11);
                menu.getSlot(29).set(stack);
                if(lapis>0) menu.getSlot(30).set(new ItemStack(Items.LAPIS_LAZULI,lapis));
                out.writeInt(BuiltInRegistries.ITEM.getId(item));
                out.writeInt(seed);
                out.writeInt(shelves);
                out.writeInt(xp);
                out.writeInt(lapis);
                out.writeBoolean(creative);
                var entity = new net.minecraft.world.level.block.entity.EnchantingTableBlockEntity(
                    pos, Blocks.ENCHANTING_TABLE.defaultBlockState());
                packet(out,client,new ClientboundOpenScreenPacket(42,menu.getType(),entity.getName()));
                for (int slot:new int[]{29,30}) {
                    menu.clicked(slot,0,ContainerInput.QUICK_MOVE,player);
                    data(out,client,menu);
                }
                packet(out,server,new ServerboundContainerButtonClickPacket(42,button));
                menu.clickMenuButton(player,button);
                data(out,client,menu);
                out.writeInt(player.getEnchantmentSeed());
                out.writeInt(random.nextInt());
                packet(out,client,new ClientboundSetExperiencePacket(player.experienceProgress,player.totalExperience,player.experienceLevel));
                for(int slot:new int[]{0,1}) {
                    menu.clicked(slot,0,ContainerInput.QUICK_MOVE,player);
                    data(out,client,menu);
                }
            }
        }
    }

    static void blockEntity(RegistryAccess.Frozen access, Path path) throws Exception {
        var pos = new BlockPos(-17, 65, 33);
        var state = Blocks.ENCHANTING_TABLE.defaultBlockState();
        var raw = net.minecraft.nbt.NbtIo.read(path.resolve("rust.nbt"));
        var loaded = net.minecraft.world.level.block.entity.BlockEntity.loadStatic(pos, state, raw, access);
        if (!(loaded instanceof net.minecraft.world.level.block.entity.EnchantingTableBlockEntity table)
                || table.getCustomName() != null) {
            throw new AssertionError("Rust enchanting table block entity");
        }
        var tag = table.saveWithFullMetadata(access);
        tag.putBoolean("keepPacked", false);
        net.minecraft.nbt.NbtIo.write(tag, path.resolve("java.nbt"));
    }

    static void run(RegistryAccess.Frozen access,Path path) throws Exception {
        blockEntity(access, path);
        offers(access,path);
        CraftRegistry.setMinecraftRegistry(access);
        var instance=mock(MinecraftServer.class);
        when(instance.registryAccess()).thenReturn(access);
        var trace=new EnchantingTrace();
        var level=trace.level;
        when(level.registryAccess()).thenReturn(access);
        when(level.canvasConfig()).thenReturn(trace.config);
        when(level.getRandom()).thenReturn(new LegacyRandomSource(94821L));
        when(level.enabledFeatures()).thenReturn(FeatureFlags.DEFAULT_FLAGS);
        when(level.getBlockState(any())).thenAnswer(call -> trace.blocks.getOrDefault(call.getArgument(0),Blocks.AIR.defaultBlockState()));
        trace.shelves(path);
        var craft=mock(CraftServer.class);
        var manager=mock(PluginManager.class);
        when(craft.getPluginManager()).thenReturn(manager);
        when(level.getCraftServer()).thenReturn(craft);
        try(var bukkit=mockStatic(Bukkit.class);var facade=mockStatic(MinecraftServer.class)){
            bukkit.when(Bukkit::getPluginManager).thenReturn(manager);
            facade.when(MinecraftServer::getServer).thenReturn(instance);
            trace.menus(access,path);
        }
    }
}
