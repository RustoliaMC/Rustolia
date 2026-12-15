import com.google.gson.JsonArray;
import com.google.gson.JsonObject;
import java.io.IOException;
import java.nio.file.Files;
import java.nio.file.Path;
import java.nio.file.StandardCopyOption;
import java.util.List;
import net.minecraft.SharedConstants;
import net.minecraft.core.Registry;
import net.minecraft.core.component.DataComponents;
import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.core.registries.Registries;
import net.minecraft.server.Bootstrap;
import net.minecraft.tags.DamageTypeTags;
import net.minecraft.tags.ItemTags;
import net.minecraft.world.damagesource.DamageSource;
import net.minecraft.world.damagesource.DamageType;
import net.minecraft.world.entity.EquipmentSlot;
import net.minecraft.world.entity.ai.attributes.AttributeModifier;
import net.minecraft.world.entity.ai.attributes.Attributes;
import net.minecraft.world.entity.player.Player;
import net.minecraft.world.item.ItemStack;

/** Vanilla armor modifiers, equipment wear, damage tags and item resistance. */
public class ArmorDump {
    static {
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
    }
    static final List<EquipmentSlot> SLOTS = List.of(EquipmentSlot.FEET,EquipmentSlot.LEGS,EquipmentSlot.CHEST,EquipmentSlot.HEAD);
    static final List<net.minecraft.core.Holder<net.minecraft.world.entity.ai.attributes.Attribute>> STATS =
        List.of(Attributes.ARMOR,Attributes.ARMOR_TOUGHNESS,Attributes.KNOCKBACK_RESISTANCE);
    static DamageSource source(Registry<DamageType> types,int i) {
        return new DamageSource(types.get(i).orElseThrow());
    }
    static void dump(Path path,Registry<DamageType> types) throws IOException {
        var version=SharedConstants.getCurrentVersion();
        var root=new JsonObject();
        root.addProperty("format",2);
        root.addProperty("protocol",version.protocolVersion());
        root.addProperty("data_version",version.dataVersion().version());
        var causes=new JsonArray();
        for(int i=0;i<types.size();++i){
            var src=source(types,i);
            var cause=new JsonObject();
            cause.addProperty("name",types.getKey(src.type()).toString());
            cause.addProperty("bypass",src.is(DamageTypeTags.BYPASSES_ARMOR));
            cause.addProperty("helmet",src.is(DamageTypeTags.DAMAGES_HELMET));
            cause.addProperty("exhaustion",src.getFoodExhaustion());
            cause.addProperty("bypass_effects",src.is(DamageTypeTags.BYPASSES_EFFECTS));
            cause.addProperty("bypass_enchantments",src.is(DamageTypeTags.BYPASSES_ENCHANTMENTS));
            cause.addProperty("bypass_invulnerability",src.is(DamageTypeTags.BYPASSES_INVULNERABILITY));
            cause.addProperty("fire",src.is(DamageTypeTags.IS_FIRE));
            cause.addProperty("fall",src.is(DamageTypeTags.IS_FALL));
            cause.addProperty("explosion",src.is(DamageTypeTags.IS_EXPLOSION));
            cause.addProperty("projectile",src.is(DamageTypeTags.IS_PROJECTILE));
            cause.addProperty("burn_from_stepping",src.is(DamageTypeTags.BURN_FROM_STEPPING));
            causes.add(cause);
        }
        root.add("causes",causes);
        var base=Player.createAttributes().build();
        var values=new JsonArray();
        for(var key:STATS) values.add(base.getBaseValue(key));
        root.add("base",values);
        var gear=new JsonArray();
        for(var item:BuiltInRegistries.ITEM) {
            var stack=new ItemStack(item);
            var equipped=stack.get(DataComponents.EQUIPPABLE);
            if (equipped==null || !SLOTS.contains(equipped.slot())) continue;
            var entry=new JsonObject();
            entry.addProperty("item",BuiltInRegistries.ITEM.getKey(item).toString());
            entry.addProperty("slot",equipped.slot().ordinal());
            entry.addProperty("wear",equipped.damageOnHurt() && stack.isDamageableItem());
            entry.addProperty("durability",stack.getMaxDamage());
            entry.addProperty("armor_enchantable",stack.is(ItemTags.ARMOR_ENCHANTABLE));
            var resistant=new JsonArray();
            for(int i=0;i<types.size();++i) if (!stack.canBeHurtBy(source(types,i))) resistant.add(i);
            entry.add("resistant",resistant);
            var modifiers=new JsonArray();
            stack.forEachModifier(equipped.slot(),(attribute,modifier)->{
                int index=STATS.indexOf(attribute);
                if (index<0) return;
                if (modifier.operation()!=AttributeModifier.Operation.ADD_VALUE) throw new AssertionError("unexpected operation");
                var data=new JsonObject();
                data.addProperty("attribute",index);
                data.addProperty("id",modifier.id().toString());
                data.addProperty("amount",modifier.amount());
                modifiers.add(data);
            });
            entry.add("modifiers",modifiers);
            gear.add(entry);
        }
        root.add("items",gear);
        Bootstrap.realStdoutPrintln("TRACE armor slots "+gear.size()+" damage types "+types.size());
        Files.createDirectories(path.getParent());
        var tmp=Files.createTempFile(path.getParent(),"armor-",".tmp");
        try{
            Files.writeString(tmp,root.toString());
            Files.move(tmp,path,StandardCopyOption.ATOMIC_MOVE,StandardCopyOption.REPLACE_EXISTING);
        }finally{
            Files.deleteIfExists(tmp);
        }
    }
    public static void main(String[] args) throws Exception {
        var access=RegistryDump.load().compositeAccess();
        var types=access.lookupOrThrow(Registries.DAMAGE_TYPE);
        dump(Path.of(args[0]),types);
        if (args.length>1) ArmorTrace.run(Path.of(args[1]),access,types);
    }
}
