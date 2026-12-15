import io.netty.buffer.Unpooled;
import java.io.DataOutputStream;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.EnumMap;
import java.util.List;
import net.minecraft.core.Holder;
import net.minecraft.core.Registry;
import net.minecraft.core.RegistryAccess;
import net.minecraft.core.component.DataComponents;
import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.network.PacketListener;
import net.minecraft.network.ProtocolInfo;
import net.minecraft.network.RegistryFriendlyByteBuf;
import net.minecraft.network.protocol.Packet;
import net.minecraft.network.protocol.game.*;
import net.minecraft.server.level.ServerLevel;
import net.minecraft.core.registries.Registries;
import net.minecraft.server.MinecraftServer;
import net.minecraft.server.ReloadableServerRegistries;
import net.minecraft.world.item.enchantment.EnchantmentHelper;
import net.minecraft.world.item.enchantment.Enchantments;
import net.minecraft.world.level.levelgen.LegacyRandomSource;
import net.minecraft.world.phys.Vec3;
import net.minecraft.world.damagesource.CombatTracker;
import net.minecraft.world.damagesource.DamageSource;
import net.minecraft.world.damagesource.DamageType;
import net.minecraft.world.effect.MobEffectInstance;
import net.minecraft.world.effect.MobEffects;
import net.minecraft.world.entity.EquipmentSlot;
import net.minecraft.world.entity.LivingEntity;
import net.minecraft.world.entity.ai.attributes.Attribute;
import net.minecraft.world.entity.ai.attributes.AttributeMap;
import net.minecraft.world.entity.ai.attributes.Attributes;
import net.minecraft.world.entity.player.Player;
import net.minecraft.world.item.Item;
import net.minecraft.world.item.ItemStack;
import net.minecraft.world.item.Items;
import org.bukkit.Bukkit;
import org.bukkit.craftbukkit.event.CraftEventFactory;
import org.bukkit.event.entity.EntityDamageEvent;
import org.bukkit.event.entity.EntityDamageEvent.DamageModifier;
import org.bukkit.plugin.PluginManager;
import org.mockito.Answers;
import static org.mockito.Mockito.*;

public class ArmorTrace {
    private static final int ID=16387;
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

    // Only intercept plugin dispatch. Keep Paper's actual damage modifier
    // computation and use its equipment wear and ItemStack break paths.
    static EntityDamageEvent event(Object[] args) {
        var modifiers=new EnumMap<DamageModifier,Double>(DamageModifier.class);
        int i=2;
        for (var key : List.of(DamageModifier.BASE,DamageModifier.FREEZING,DamageModifier.HARD_HAT,
                DamageModifier.BLOCKING,DamageModifier.ARMOR,DamageModifier.RESISTANCE,
                DamageModifier.MAGIC,DamageModifier.ABSORPTION)) {
            modifiers.put(key,(Double)args[i++]);
        }
        return mock(EntityDamageEvent.class, call -> switch(call.getMethod().getName()){
            case "getDamage" -> modifiers.getOrDefault(call.getArguments().length==0 ? DamageModifier.BASE : call.getArgument(0),0.);
            case "getFinalDamage" -> call.callRealMethod();
            default -> Answers.RETURNS_DEFAULTS.answer(call);
        });
    }

    private final ServerLevel level=mock(ServerLevel.class);
    private final CombatTracker tracker=mock(CombatTracker.class);
    private final EnumMap<EquipmentSlot,ItemStack> gear=new EnumMap<>(EquipmentSlot.class);
    private AttributeMap map;
    private MobEffectInstance resistance;
    private float absorption;
    private final LegacyRandomSource random=new LegacyRandomSource(0);
    private final Player player=mock(Player.class,call -> switch (call.getMethod().getName()) {
        case "getId" -> ID;
        case "getAbsorptionAmount" -> absorption;
        case "setAbsorptionAmount" -> { absorption = call.getArgument(0); yield null; }
        case "hasEffect" -> resistance != null && MobEffects.RESISTANCE.equals(call.getArgument(0));
        case "getEffect" -> MobEffects.RESISTANCE.equals(call.getArgument(0)) ? resistance : null;
        case "level" -> level;
        case "getItemBySlot" -> gear.getOrDefault(call.getArgument(0),ItemStack.EMPTY);
        case "getAttributeValue" -> map.getValue(call.<Holder<Attribute>>getArgument(0));
        case "getArmorValue","getDamageAfterArmorAbsorb","actuallyHurt","hurtArmor","hurtHelmet","doHurtEquipment" -> call.callRealMethod();
        case "getDamageAfterMagicAbsorb" -> call.callRealMethod();
        case "position" -> Vec3.ZERO;
        case "getRandom" -> random;
        case "getCombatTracker" -> tracker;
        default -> Answers.RETURNS_DEFAULTS.answer(call);
    });

    void equip(Item[] items,int nearBreak) {
        gear.clear();
        map=new AttributeMap(Player.createAttributes().build());
        for(int i=0;i<items.length;++i){
            if(items[i]==null || items[i]==Items.AIR) continue;
            var stack=new ItemStack(items[i]);
            var slot=ArmorDump.SLOTS.get(i);
            if(nearBreak>0 && stack.isDamageableItem()) stack.setDamageValue(stack.getMaxDamage()-nearBreak);
            gear.put(slot,stack);
            stack.forEachModifier(slot,(attribute,modifier)->{
                var target=map.getInstance(attribute);
                if (target!=null) target.addTransientModifier(modifier);
            });
        }
    }

    void enchant(RegistryAccess.Frozen access,int variant) {
        var ench=access.lookupOrThrow(Registries.ENCHANTMENT);
        for (int i=0;i<4;++i) {
            var stack=gear.get(ArmorDump.SLOTS.get(i));
            stack.enchant(ench.getOrThrow(Enchantments.UNBREAKING),variant==5?255:i+1);
            if (variant==1 || variant==3 || variant==5) {
                stack.enchant(ench.getOrThrow(Enchantments.PROTECTION),variant==5?255:4);
            }
            if (variant==2 || variant==3) {
                var key=List.of(Enchantments.FEATHER_FALLING,Enchantments.FIRE_PROTECTION,
                    Enchantments.PROJECTILE_PROTECTION,Enchantments.BLAST_PROTECTION).get(i);
                stack.enchant(ench.getOrThrow(key),4);
                if(i==0) stack.enchant(ench.getOrThrow(Enchantments.FROST_WALKER),1);
            }
        }
    }

    void hit(DataOutputStream out,ProtocolInfo<ClientGamePacketListener> client,Registry<DamageType> types,
            int cause,float amount) throws Exception {
        hit(out,client,types,cause,amount,0);
    }

    void hit(DataOutputStream out,ProtocolInfo<ClientGamePacketListener> client,Registry<DamageType> types,
            int cause,float amount,int variant) throws Exception {
        var damage=ArmorDump.source(types,cause);
        int seed=1701+cause*41+variant*7;
        random.setSeed(seed);
        out.writeInt(variant);
        out.writeInt(resistance == null ? 0 : resistance.getAmplifier() + 1);
        out.writeFloat(absorption);
        out.writeInt(seed);
        out.writeInt(cause);
        out.writeFloat(amount);
        for (var slot:ArmorDump.SLOTS){
            var stack=gear.getOrDefault(slot,ItemStack.EMPTY);
            out.writeInt(stack.isEmpty()?-1:BuiltInRegistries.ITEM.getId(stack.getItem()));
            out.writeInt(stack.getDamageValue());
        }
        out.writeInt(player.getArmorValue());
        out.writeFloat((float)map.getValue(Attributes.ARMOR_TOUGHNESS));
        out.writeFloat((float)map.getValue(Attributes.KNOCKBACK_RESISTANCE));
        write(out,client,new ClientboundUpdateAttributesPacket(ID,ArmorDump.STATS.stream().filter(a->a.value().isClientSyncable()).map(map::getInstance).toList()));
        boolean immune=EnchantmentHelper.isImmuneToDamage(level,player,damage);
        out.writeBoolean(immune);
        if (immune) {
            out.writeFloat(0);
            out.writeFloat(0);
        } else {
            var handle=LivingEntity.class.getDeclaredMethod("handleEntityDamage",DamageSource.class,float.class,float.class);
            handle.setAccessible(true);
            var event=(EntityDamageEvent)handle.invoke(player,damage,amount,0F);
            float result=(float)event.getFinalDamage();
            var apply=Player.class.getDeclaredMethod("actuallyHurt",ServerLevel.class,DamageSource.class,float.class,EntityDamageEvent.class);
            apply.setAccessible(true);
            apply.invoke(player,level,damage,result,event);
            out.writeFloat(result);
            out.writeFloat(damage.getFoodExhaustion());
        }
        out.writeFloat(absorption);
        out.writeInt(random.nextInt());
        for(var slot:ArmorDump.SLOTS){
            var stack=gear.getOrDefault(slot,ItemStack.EMPTY);
            out.writeInt(stack.isEmpty()?-1:stack.getDamageValue());
        }
        clearInvocations(player,level,tracker);
    }

    static void run(Path path,RegistryAccess.Frozen access, Registry<DamageType> types) throws Exception {
        var client=GameProtocols.CLIENTBOUND_TEMPLATE.bind(RegistryFriendlyByteBuf.decorator(access));
        var oracle = new ArmorTrace();
        var manager=mock(PluginManager.class);
        var server=mock(MinecraftServer.class);
        when(server.registryAccess()).thenReturn(access);
        when(server.reloadableRegistries()).thenReturn(new ReloadableServerRegistries.Holder(access));
        when(oracle.level.getServer()).thenReturn(server);
        when(oracle.level.getRandom()).thenReturn(oracle.random);
        when(oracle.level.registryAccess()).thenReturn(access);
        var kits=List.of(
            new Item[4],
            new Item[]{Items.IRON_BOOTS,Items.IRON_LEGGINGS,Items.IRON_CHESTPLATE,Items.IRON_HELMET},
            new Item[]{Items.NETHERITE_BOOTS,Items.NETHERITE_LEGGINGS,Items.NETHERITE_CHESTPLATE,Items.NETHERITE_HELMET},
            new Item[]{Items.DIAMOND_BOOTS,Items.CHAINMAIL_LEGGINGS,Items.ELYTRA,Items.CARVED_PUMPKIN},
            new Item[]{Items.LEATHER_BOOTS,Items.GOLDEN_LEGGINGS,Items.NETHERITE_CHESTPLATE,Items.TURTLE_HELMET},
            new Item[]{Items.COPPER_BOOTS,Items.COPPER_LEGGINGS,Items.COPPER_CHESTPLATE,Items.COPPER_HELMET}
        );
        try(var bukkit=mockStatic(Bukkit.class);
            var factory=mockStatic(CraftEventFactory.class,call -> {
                if(call.getMethod().getName().equals("handleLivingEntityDamageEvent")) return event(call.getArguments());
                return Answers.RETURNS_DEFAULTS.answer(call);
            });
            var out=new DataOutputStream(Files.newOutputStream(path.resolve("trace")))){
            bukkit.when(Bukkit::getPluginManager).thenReturn(manager);
            for(var slot:ArmorDump.SLOTS) write(out,client,new ClientboundEntityEventPacket(oracle.player,LivingEntity.entityEventForEquipmentBreak(slot)));
            int count=0;
            float[] amounts={0.5F,1F,2F,3.25F,4F,5.75F,8F,17F,23.1F,51F};
            for(int i=0;i<types.size();++i){
                for(int n=0;n<kits.size();++n){
                    oracle.equip(kits.get(n),n>=4?1:0);
                    oracle.hit(out,client,types,i,amounts[count++%amounts.length]);
                }
            }
            for(var item:BuiltInRegistries.ITEM){
                var equip=item.components().get(DataComponents.EQUIPPABLE);
                if(equip==null || !ArmorDump.SLOTS.contains(equip.slot()))continue;
                var gear=new Item[4];
                gear[ArmorDump.SLOTS.indexOf(equip.slot())]=item;
                for(int i=0;i<types.size();++i){
                    String name=types.getKey(types.byId(i)).getPath();
                    if(!List.of("cactus","lava","falling_anvil").contains(name)) continue;
                    oracle.equip(gear,2);
                    oracle.hit(out,client,types,i,3F);
                    ++count;
                }
            }
            for(int variant=1;variant<=5;++variant){
                for(int i=0;i<types.size();++i){
                    oracle.equip(kits.get(variant%2+1),variant==2?1:0);
                    oracle.enchant(access,variant);
                    float amount=variant>=4?640F:amounts[count%amounts.length];
                    oracle.hit(out,client,types,i,amount,variant);
                    ++count;
                }
            }
            // Combine different resistance levels with the actual equipment,
            // protection and unbreaking paths. Include all bypass tags.
            for (int level=1;level<=5;++level) {
                oracle.resistance = new MobEffectInstance(MobEffects.RESISTANCE, 200, level-1);
                for (int i=0;i<types.size();++i) {
                    oracle.equip(kits.get(level%2+1),0);
                    oracle.enchant(access,1);
                    oracle.hit(out,client,types,i,amounts[count%amounts.length],1);
                    ++count;
                }
            }
            for (float hearts : new float[]{0.125F, 4F, 16F}) {
                for (int i=0;i<types.size();++i) {
                    oracle.equip(kits.get(i%3),0);
                    oracle.absorption = hearts;
                    oracle.resistance = i%2==0 ? null : new MobEffectInstance(MobEffects.RESISTANCE, 200, 1);
                    oracle.hit(out,client,types,i,amounts[count%amounts.length]);
                    ++count;
                }
            }
            // A pearl bypasses armor but uses fall protection. The magic
            // modifier rounds before EntityDamageEvent adds it back.
            oracle.absorption = 0F;
            oracle.resistance = null;
            for (int i = 0; i < types.size(); ++i) {
                if (!types.getKey(types.byId(i)).getPath().equals("ender_pearl")) continue;
                oracle.equip(new Item[]{Items.DIAMOND_BOOTS, Items.DIAMOND_LEGGINGS,
                    Items.DIAMOND_CHESTPLATE, Items.DIAMOND_HELMET}, 0);
                var ench = access.lookupOrThrow(Registries.ENCHANTMENT);
                var keys = List.of(Enchantments.FEATHER_FALLING, Enchantments.PROTECTION,
                    Enchantments.PROJECTILE_PROTECTION);
                for (int j = 0; j < keys.size(); ++j) {
                    oracle.gear.get(ArmorDump.SLOTS.get(j)).enchant(ench.getOrThrow(keys.get(j)), 4);
                }
                oracle.hit(out, client, types, i, 5F, 6);
                ++count;
            }
            net.minecraft.server.Bootstrap.realStdoutPrintln("TRACE armor interactions "+count);
        }
    }
}
