import com.destroystokyo.paper.event.entity.WitchConsumePotionEvent;
import com.destroystokyo.paper.event.entity.WitchReadyPotionEvent;
import com.destroystokyo.paper.event.entity.WitchThrowPotionEvent;
import io.netty.buffer.Unpooled;
import net.minecraft.core.component.DataComponents;
import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.network.RegistryFriendlyByteBuf;
import net.minecraft.world.item.ItemStack;
import net.minecraft.world.item.Items;
import net.minecraft.world.item.alchemy.PotionContents;
import org.bukkit.craftbukkit.CraftRegistry;
import org.bukkit.craftbukkit.inventory.CraftItemStack;
import org.bukkit.entity.LivingEntity;
import org.bukkit.entity.Witch;

final class WitchEvents {
    static String dispatch(LiveHost host, byte[] data, int length) {
        if (MobSnapshot.current.get() != null || MobSnapshot.target.get() != null) return "cancel";
        var world = LiveHost.captured(host).world;
        var input = new RegistryFriendlyByteBuf(Unpooled.wrappedBuffer(data, 0, length), CraftRegistry.getMinecraftRegistry());
        try {
            int action = input.readUnsignedByte();
            var actor = MobSnapshot.animal(host, input, name -> switch (name) {
                case "isDrinkingPotion" -> false;
                case "getDrinkingPotion" -> CraftItemStack.asBukkitCopy(ItemStack.EMPTY);
                default -> throw new UnsupportedOperationException(name);
            });
            if (!(actor instanceof Witch witch) || actor.isDead() || action > 2) return "cancel";
            var original = ItemStack.STREAM_CODEC.decode(input);
            if (original.getCount() != 1 || !original.is(action == 2 ? Items.SPLASH_POTION : Items.POTION)) return "cancel";
            LivingEntity target = null;
            if (action == 2) {
                int id = input.readInt();
                if (input.isReadable()) {
                    var other = MobSnapshot.read(host, id, input, 0, null, null, world);
                    if (!(other instanceof org.bukkit.entity.Raider) || other.isDead()) return "cancel";
                    MobSnapshot.target.set(other);
                    target = other;
                } else {
                    target = host.onlinePlayers().stream().filter(p -> p.getEntityId() == id
                        && host.ownsEntity(p) && p.getWorld() == world).findFirst().orElse(null);
                    if (target == null) return "cancel";
                }
            }
            if (input.isReadable()) return "cancel";
            MobSnapshot.current.set(witch);
            var stack = CraftItemStack.asBukkitCopy(original);
            org.bukkit.inventory.ItemStack result;
            if (action == 0) {
                var event = new WitchReadyPotionEvent(witch, stack);
                host.manager.callEvent(event);
                if (event.isCancelled()) return "cancel";
                result = event.getPotion();
            } else if (action == 1) {
                var event = new WitchConsumePotionEvent(witch, stack);
                host.manager.callEvent(event);
                if (event.isCancelled()) return "cancel";
                result = event.getPotion();
            } else {
                var event = new WitchThrowPotionEvent(witch, target, stack);
                host.manager.callEvent(event);
                if (event.isCancelled()) return "cancel";
                result = event.getPotion();
            }
            if (result == null) return "cancel";
            var changed = CraftItemStack.asNMSCopy(result);
            if (ItemStack.matches(original, changed)) return "allow";
            var potion = changed.getOrDefault(DataComponents.POTION_CONTENTS, PotionContents.EMPTY).potion().orElse(null);
            if (potion == null) return "cancel";
            original.set(DataComponents.POTION_CONTENTS, new PotionContents(potion));
            int id = BuiltInRegistries.POTION.getId(potion.value());
            return id >= 0 && ItemStack.matches(original, changed) ? "potion " + id : "cancel";
        } finally {
            MobSnapshot.current.remove();
            MobSnapshot.target.remove();
            input.release();
        }
    }
}
