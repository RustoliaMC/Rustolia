import net.minecraft.network.RegistryFriendlyByteBuf;
import net.minecraft.world.damagesource.DamageSource;
import org.bukkit.craftbukkit.entity.CraftBee;
import org.bukkit.craftbukkit.entity.CraftMob;
import org.bukkit.craftbukkit.entity.CraftGuardian;
import org.bukkit.craftbukkit.entity.CraftElderGuardian;
import org.bukkit.entity.Player;
import static org.mockito.Mockito.*;

final class BeeEvents {
    static DamageSource source(LiveHost host, Player victim, RegistryFriendlyByteBuf input, String cause) {
        var entity = actor(host, victim.getWorld(), input, cause);
        return entity == null ? null : new DamageSource(LifeEvents.source(cause).typeHolder(), entity.getHandle());
    }

    static CraftMob actor(LiveHost host, org.bukkit.World world, RegistryFriendlyByteBuf input, String cause) {
        var actor = MobSnapshot.read(host, input.readInt(), input, 0, null, null, world);
        if (actor.isDead()) return null;
        var settings = EntityAdapterDefaults.mockSettings();
        boolean guardian = cause.equals("mob_attack") || cause.equals("indirect_magic") || cause.equals("thorns");
        CraftMob entity;
        net.minecraft.world.entity.Mob handle;
        switch (actor.getType()) {
            case VILLAGER -> {
                if (!cause.equals("fireworks")) return null;
                entity = mock(org.bukkit.craftbukkit.entity.CraftVillager.class, settings);
                handle = mock(net.minecraft.world.entity.npc.villager.Villager.class, withSettings().stubOnly());
            }
            case EVOKER -> {
                if (!cause.equals("fangs")) return null;
                entity = mock(org.bukkit.craftbukkit.entity.CraftEvoker.class, settings);
                handle = mock(net.minecraft.world.entity.monster.illager.Evoker.class, withSettings().stubOnly());
            }
            case WARDEN -> {
                if (!cause.equals("sonic_boom") && !cause.equals("mob_attack")) return null;
                entity = mock(org.bukkit.craftbukkit.entity.CraftWarden.class, settings);
                handle = mock(net.minecraft.world.entity.monster.warden.Warden.class, withSettings().stubOnly());
            }
            case LLAMA -> {
                if (!cause.equals("spit")) return null;
                entity = mock(org.bukkit.craftbukkit.entity.CraftLlama.class, settings);
                handle = mock(net.minecraft.world.entity.animal.equine.Llama.class, withSettings().stubOnly());
            }
            case TRADER_LLAMA -> {
                if (!cause.equals("spit")) return null;
                entity = mock(org.bukkit.craftbukkit.entity.CraftTraderLlama.class, settings);
                handle = mock(net.minecraft.world.entity.animal.equine.TraderLlama.class, withSettings().stubOnly());
            }
            case NAUTILUS -> {
                if (!cause.equals("mob_attack")) return null;
                entity = mock(org.bukkit.craftbukkit.entity.CraftNautilus.class, settings);
                handle = mock(net.minecraft.world.entity.animal.nautilus.Nautilus.class, withSettings().stubOnly());
            }
            case ZOMBIE_NAUTILUS -> {
                if (!cause.equals("mob_attack")) return null;
                entity = mock(org.bukkit.craftbukkit.entity.CraftZombieNautilus.class, settings);
                handle = mock(net.minecraft.world.entity.animal.nautilus.ZombieNautilus.class, withSettings().stubOnly());
            }
            case GOAT -> {
                if (!cause.equals("mob_attack_no_aggro")) return null;
                entity = mock(org.bukkit.craftbukkit.entity.CraftGoat.class, settings);
                handle = mock(net.minecraft.world.entity.animal.goat.Goat.class, withSettings().stubOnly());
            }
            case PUFFERFISH -> {
                if (!cause.equals("mob_attack")) return null;
                entity = mock(org.bukkit.craftbukkit.entity.CraftPufferFish.class, settings);
                handle = mock(net.minecraft.world.entity.animal.fish.Pufferfish.class, withSettings().stubOnly());
            }
            case BEE -> {
                if (!cause.equals("sting")) return null;
                entity = mock(CraftBee.class, settings);
                handle = mock(net.minecraft.world.entity.animal.bee.Bee.class, withSettings().stubOnly());
            }
            case GUARDIAN -> {
                if (!guardian) return null;
                entity = mock(CraftGuardian.class, settings);
                handle = mock(net.minecraft.world.entity.monster.Guardian.class, withSettings().stubOnly());
            }
            case ELDER_GUARDIAN -> {
                if (!guardian) return null;
                entity = mock(CraftElderGuardian.class, settings);
                handle = mock(net.minecraft.world.entity.monster.ElderGuardian.class, withSettings().stubOnly());
            }
            default -> { return null; }
        }
        doReturn(entity).when(handle).getBukkitEntity();
        doReturn(actor.getEntityId()).when(handle).getId();
        doReturn(actor.getUniqueId()).when(handle).getUUID();
        doReturn(new net.minecraft.world.phys.Vec3(actor.getX(), actor.getY(), actor.getZ())).when(handle).position();
        doReturn(handle).when(entity).getHandle();
        doReturn(actor.getEntityId()).when(entity).getEntityId();
        doReturn(actor.getUniqueId()).when(entity).getUniqueId();
        doAnswer(call -> actor.getPersistentDataContainer()).when(entity).getPersistentDataContainer();
        doReturn(actor.getType()).when(entity).getType();
        doReturn(actor.getWorld()).when(entity).getWorld();
        doReturn(actor.getX()).when(entity).getX();
        doReturn(actor.getY()).when(entity).getY();
        doReturn(actor.getZ()).when(entity).getZ();
        doAnswer(call -> actor.getLocation()).when(entity).getLocation();
        doAnswer(call -> actor.getVelocity()).when(entity).getVelocity();
        doReturn(actor.getHealth()).when(entity).getHealth();
        doAnswer(call -> MobSnapshot.current.get() == entity || RocketEvents.owns(entity)).when(entity).isValid();
        doAnswer(call -> MobSnapshot.current.get() == entity || RocketEvents.owns(entity)).when(entity).isInWorld();
        return entity;
    }
}
