import io.netty.buffer.Unpooled;
import net.minecraft.network.RegistryFriendlyByteBuf;
import org.bukkit.craftbukkit.CraftRegistry;
import org.bukkit.craftbukkit.inventory.CraftItemStack;
import org.bukkit.entity.Animals;
import org.bukkit.entity.Mob;
import org.bukkit.entity.Villager;
import org.bukkit.entity.Player;
import org.bukkit.event.entity.EntityBreedEvent;

final class BreedEvents {
    private record Family(Mob mother, Mob father, Mob child) {}
    private static final ThreadLocal<Family> family = new ThreadLocal<>();

    static boolean parent(Object actor) {
        var f = family.get();
        return f != null && (actor == f.mother() || actor == f.father());
    }

    static boolean owns(Object actor) {
        var f = family.get();
        return actor != null && f != null && (actor == f.child() || parent(actor));
    }

    private static Mob animal(LiveHost host, RegistryFriendlyByteBuf input, boolean baby) {
        var mob = MobSnapshot.animal(host, input, name -> switch (name) {
            case "isAdult" -> !baby;
            case "isBaby" -> baby;
            default -> throw new UnsupportedOperationException(name);
        });
        if (!(mob instanceof Animals || mob instanceof Villager) || mob.isDead())
            throw new IllegalArgumentException("Invalid breeding mob");
        return mob;
    }

    static String dispatch(LiveHost host, Player sender, byte[] data, int length) {
        if (family.get() != null || MobSnapshot.current.get() != null) return "cancel";
        var input = new RegistryFriendlyByteBuf(Unpooled.wrappedBuffer(data, 0, length), CraftRegistry.getMinecraftRegistry());
        try {
            int flag = input.readUnsignedByte();
            if (flag > 3) return "cancel";
            boolean egg = (flag & 2) != 0;
            var breederId = (flag & 1) != 0 ? input.readUUID() : null;
            var world = LiveHost.captured(host).world;
            var breeder = breederId == null ? null : host.onlinePlayers().stream()
                .filter(p -> breederId.equals(p.getUniqueId()) && p.getWorld() == world).findFirst().orElse(null);
            if (sender != null && (breeder != sender || !host.ownsEntity(sender))) return "cancel";
            int experience = input.readInt();
            var mother = animal(host, input, false);
            var father = animal(host, input, false);
            if (mother.getEntityId() == father.getEntityId()) return "cancel";
            var child = egg ? null : animal(host, input, true);
            var food = net.minecraft.world.item.ItemStack.OPTIONAL_STREAM_CODEC.decode(input);
            if (input.isReadable()) return "cancel";
            var stack = food.isEmpty() ? null : CraftItemStack.asBukkitCopy(food);
            if (egg) {
                if (!(mother instanceof Animals) || mother.getType() != father.getType()) return "cancel";
                family.set(new Family(mother, father, null));
                var event = new io.papermc.paper.event.entity.EntityFertilizeEggEvent(
                    mother, father, breeder, stack, experience);
                host.manager.callEvent(event);
                return event.isCancelled() ? "cancel" : "experience " + event.getExperience();
            }
            if (child.getEntityId() == mother.getEntityId() || child.getEntityId() == father.getEntityId())
                return "cancel";
            boolean villagers = child instanceof Villager;
            if ((mother instanceof Villager) != villagers || (father instanceof Villager) != villagers
                || villagers && (breederId != null || !food.isEmpty() || experience != 0)) return "cancel";
            family.set(new Family(mother, father, child));
            var event = new EntityBreedEvent(child, mother, father, breeder, stack, experience);
            host.manager.callEvent(event);
            return event.isCancelled() ? "cancel" : "experience " + event.getExperience();
        } finally {
            family.remove();
            input.release();
        }
    }
}
