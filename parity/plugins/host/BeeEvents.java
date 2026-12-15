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
        var settings = withSettings().stubOnly();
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
        when(handle.getBukkitEntity()).thenReturn(entity);
        when(handle.getId()).thenReturn(actor.getEntityId());
        when(handle.getUUID()).thenReturn(actor.getUniqueId());
        when(handle.position()).thenReturn(new net.minecraft.world.phys.Vec3(actor.getX(), actor.getY(), actor.getZ()));
        when(entity.getHandle()).thenReturn(handle);
        when(entity.getEntityId()).thenReturn(actor.getEntityId());
        when(entity.getUniqueId()).thenReturn(actor.getUniqueId());
        when(entity.getType()).thenReturn(actor.getType());
        when(entity.getWorld()).thenReturn(actor.getWorld());
        when(entity.getX()).thenReturn(actor.getX());
        when(entity.getY()).thenReturn(actor.getY());
        when(entity.getZ()).thenReturn(actor.getZ());
        when(entity.getLocation()).thenAnswer(call -> actor.getLocation());
        when(entity.getVelocity()).thenAnswer(call -> actor.getVelocity());
        when(entity.getHealth()).thenReturn(actor.getHealth());
        when(entity.isValid()).thenAnswer(call -> MobSnapshot.current.get() == entity || RocketEvents.owns(entity));
        when(entity.isInWorld()).thenAnswer(call -> MobSnapshot.current.get() == entity || RocketEvents.owns(entity));
        return entity;
    }
}
