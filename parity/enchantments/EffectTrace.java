import io.netty.buffer.Unpooled;
import java.io.DataOutputStream;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.EnumMap;
import java.util.List;
import net.minecraft.core.Holder;
import net.minecraft.core.RegistryAccess;
import net.minecraft.core.registries.Registries;
import net.minecraft.network.RegistryFriendlyByteBuf;
import net.minecraft.network.protocol.game.ClientboundUpdateAttributesPacket;
import net.minecraft.server.MinecraftServer;
import net.minecraft.server.ReloadableServerRegistries;
import net.minecraft.server.level.ServerLevel;
import net.minecraft.server.level.ServerPlayer;
import net.minecraft.world.entity.*;
import net.minecraft.world.entity.ai.attributes.*;
import net.minecraft.world.entity.player.Inventory;
import net.minecraft.world.entity.player.Player;
import net.minecraft.world.item.ItemStack;
import net.minecraft.world.item.Items;
import net.minecraft.world.item.enchantment.EnchantmentHelper;
import net.minecraft.world.item.enchantment.Enchantments;
import net.minecraft.world.level.block.Blocks;
import net.minecraft.world.level.levelgen.LegacyRandomSource;
import org.bukkit.craftbukkit.event.CraftEventFactory;
import org.bukkit.event.player.PlayerItemMendEvent;
import org.mockito.Answers;
import static org.mockito.Mockito.*;

public class EffectTrace {
    private final ServerLevel level = mock(ServerLevel.class);
    private final LegacyRandomSource random = new LegacyRandomSource(93821L);
    private final EnumMap<EquipmentSlot, ItemStack> gear = new EnumMap<>(EquipmentSlot.class);
    private AttributeMap map;
    private boolean wet;
    private final ServerPlayer player = mock(ServerPlayer.class, call -> switch (call.getMethod().getName()) {
        case "level" -> level;
        case "getAttribute" -> map.getInstance(call.<Holder<Attribute>>getArgument(0));
        case "getAttributeValue" -> map.getValue(call.<Holder<Attribute>>getArgument(0));
        case "getItemBySlot" -> gear.getOrDefault(call.getArgument(0), ItemStack.EMPTY);
        case "getRandom" -> random;
        case "onGround" -> true;
        case "isEyeInFluid" -> wet;
        case "decreaseAirSupply", "getDestroySpeed" -> call.callRealMethod();
        default -> Answers.RETURNS_DEFAULTS.answer(call);
    });

    static void field(Class<?> owner, String name, Object instance, Object value) throws Exception {
        var f = owner.getDeclaredField(name);
        f.setAccessible(true);
        f.set(instance, value);
    }

    void run(Path dir, RegistryAccess.Frozen access, MinecraftServer server) throws Exception {
        when(server.reloadableRegistries()).thenReturn(new ReloadableServerRegistries.Holder(access));
        when(level.getServer()).thenReturn(server);
        when(level.getRandom()).thenReturn(random);
        when(level.registryAccess()).thenReturn(access);
        var inventory = mock(Inventory.class);
        when(inventory.getSelectedItem()).thenAnswer(call -> gear.get(EquipmentSlot.MAINHAND));
        field(Entity.class, "random", player, random);
        field(Player.class, "inventory", player, inventory);
        var decrease = LivingEntity.class.getDeclaredMethod("decreaseAirSupply", int.class);
        decrease.setAccessible(true);
        var mend = ExperienceOrb.class.getDeclaredMethod("repairPlayerItems", ServerPlayer.class, int.class);
        mend.setAccessible(true);
        var orb = mock(ExperienceOrb.class);
        var enchantments = access.lookupOrThrow(Registries.ENCHANTMENT);
        var attrs = List.of(Attributes.BURNING_TIME, Attributes.EXPLOSION_KNOCKBACK_RESISTANCE,
            Attributes.OXYGEN_BONUS, Attributes.SUBMERGED_MINING_SPEED, Attributes.WATER_MOVEMENT_EFFICIENCY,
            Attributes.SNEAKING_SPEED, Attributes.MINING_EFFICIENCY);
        var keys = List.of(Enchantments.FIRE_PROTECTION, Enchantments.BLAST_PROTECTION, Enchantments.RESPIRATION,
            Enchantments.AQUA_AFFINITY, Enchantments.DEPTH_STRIDER, Enchantments.SWIFT_SNEAK, Enchantments.EFFICIENCY);
        var items = List.of(Items.DIAMOND_PICKAXE, Items.SHIELD, Items.IRON_BOOTS, Items.IRON_LEGGINGS, Items.IRON_CHESTPLATE, Items.IRON_HELMET);
        var events = new ArrayList<EquipmentSlot>();
        try (var out = new DataOutputStream(Files.newOutputStream(dir.resolve("effects")));
             var factory = mockStatic(CraftEventFactory.class, call -> {
                 if (call.getMethod().getName().equals("callPlayerItemMendEvent")) {
                     events.add(call.getArgument(3));
                     int repair = call.getArgument(4);
                     var event = mock(PlayerItemMendEvent.class);
                     when(event.getRepairAmount()).thenReturn(repair);
                     return event;
                 }
                 return Answers.RETURNS_DEFAULTS.answer(call);
             })) {
            for (int n : new int[]{0, 1, 2, 3, 4, 5, 32, 255}) {
                map = new AttributeMap(Player.createAttributes().build());
                for (int i=0; i<items.size(); ++i) {
                    var slot = EquipmentSlot.VALUES.get(i);
                    var item = new ItemStack(items.get(i));
                    if (n > 0) {
                        for (var key : keys) item.enchant(enchantments.getOrThrow(key), n);
                        item.enchant(enchantments.getOrThrow(Enchantments.UNBREAKING), n);
                    }
                    gear.put(slot, item);
                    item.forEachModifier(slot, (attribute, modifier) -> {
                        if (attrs.contains(attribute)) map.getInstance(attribute).addTransientModifier(modifier);
                    });
                }
                var packet = new ClientboundUpdateAttributesPacket(2089, attrs.stream().map(map::getInstance).toList());
                var buf = new RegistryFriendlyByteBuf(Unpooled.buffer(), access);
                try {
                    ClientboundUpdateAttributesPacket.STREAM_CODEC.encode(buf, packet);
                    out.writeInt(buf.readableBytes());
                    buf.readBytes(out, buf.readableBytes());
                } finally {
                    buf.release();
                }
                for (var attribute : attrs) out.writeDouble(map.getValue(attribute));
                for (int i=0; i<160; ++i) out.writeInt((int)decrease.invoke(player, 70-i));
                for (boolean water : new boolean[]{false,true}) {
                    wet = water;
                    for (var block : List.of(Blocks.DIRT,Blocks.STONE)) {
                        out.writeFloat(player.getDestroySpeed(block.defaultBlockState()));
                    }
                }
                for (int damage : new int[]{1,2,3,5,12,127,128,129,130,200,1024,10000}) {
                    out.writeInt(EnchantmentHelper.processDurabilityChange(level, gear.get(EquipmentSlot.MAINHAND), damage));
                }
                out.writeInt(random.nextInt());
            }
            for (int n=0; n<42; ++n) {
                for (int i=0; i<items.size(); ++i) {
                    var stack = new ItemStack(items.get(i));
                    if ((n & (1<<i)) == 0) stack.enchant(enchantments.getOrThrow(Enchantments.MENDING), 1);
                    stack.setDamageValue((n*7+i*11)%16);
                    gear.put(EquipmentSlot.VALUES.get(i), stack);
                }
                events.clear();
                int award = 1 + (n*13)%32;
                out.writeInt((int)mend.invoke(orb, player, award));
                out.writeInt(events.size());
                for (var slot : events) out.writeInt(slot.ordinal());
                for (var stack : gear.values()) out.writeInt(stack.getDamageValue());
                out.writeInt(random.nextInt());
            }
        }
    }
}
