import com.destroystokyo.paper.event.entity.ThrownEggHatchEvent;
import com.destroystokyo.paper.event.player.PlayerLaunchProjectileEvent;
import io.netty.buffer.Unpooled;
import io.papermc.paper.event.player.PlayerItemCooldownEvent;
import io.papermc.paper.event.player.PlayerItemGroupCooldownEvent;
import java.nio.ByteBuffer;
import java.util.ArrayList;
import java.util.UUID;
import net.minecraft.core.component.DataComponents;
import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.network.RegistryFriendlyByteBuf;
import net.minecraft.world.item.Item;
import net.minecraft.world.item.Items;
import net.minecraft.world.item.alchemy.PotionContents;
import net.minecraft.world.item.alchemy.Potions;
import org.bukkit.craftbukkit.CraftRegistry;
import org.bukkit.entity.Egg;
import org.bukkit.entity.EnderPearl;
import org.bukkit.entity.EntityType;
import org.bukkit.entity.Player;
import org.bukkit.entity.Snowball;
import org.bukkit.entity.SplashPotion;
import org.bukkit.entity.ThrownExpBottle;
import org.bukkit.entity.ThrowableProjectile;
import org.bukkit.event.EventPriority;
import org.bukkit.event.Listener;
import org.bukkit.event.entity.ExpBottleEvent;
import org.bukkit.event.entity.ProjectileLaunchEvent;
import org.bukkit.event.player.PlayerEggThrowEvent;
import org.bukkit.inventory.meta.PotionMeta;
import org.bukkit.potion.PotionEffectType;
import org.bukkit.potion.PotionType;
import org.bukkit.util.Vector;
import static org.mockito.Mockito.*;

final class LaunchProbe {
    static void run(LiveHost host) {
        var player = mock(Player.class);
        var owner = new UUID(7, 10);
        when(player.getUniqueId()).thenReturn(owner);
        when(player.getWorld()).thenReturn(host.blocks.world);
        doReturn(true).when(host).ownsEntity(player);
        var seen = new ArrayList<ThrowableProjectile>();
        var order = new StringBuilder();
        var plugin = host.manager.getPlugin("Foundation");
        host.manager.registerEvent(PlayerLaunchProjectileEvent.class, new Listener() {}, EventPriority.NORMAL,
            (listener, raw) -> {
                var event = (PlayerLaunchProjectileEvent) raw;
                if (event.getPlayer() != player || !event.shouldConsume() || !host.isPrimaryThread()
                    || !(event.getProjectile() instanceof ThrowableProjectile shot) || !host.ownsEntity(shot)
                    || shot.getShooter() != player || !owner.equals(shot.getOwnerUniqueId()) || shot.isValid()
                    || !new UUID(1, 2).equals(shot.getUniqueId()) || shot.getLocation().getX() != 4.5
                    || !shot.getVelocity().equals(new Vector(0.5, 1.25, 0))
                    || shot.getItem().getAmount() != 1 || event.getItemStack().getAmount() != 4
                    || !shot.getItem().isSimilar(event.getItemStack())) return;
                seen.add(shot);
                order.append('P');
                if (seen.size() == 1) event.setCancelled(true);
                if (seen.size() == 3 || seen.size() == 6) event.setShouldConsume(false);
                if (seen.size() == 5) event.getItemStack().setAmount(5);
                shot.setVelocity(new Vector(2, -1, 3));
            }, plugin);
        host.manager.registerEvent(ProjectileLaunchEvent.class, new Listener() {}, EventPriority.NORMAL,
            (listener, raw) -> {
                if (!(raw instanceof ProjectileLaunchEvent event) || seen.isEmpty()
                    || event.getEntity() != seen.getLast() || !host.ownsEntity(event.getEntity())
                    || !event.getEntity().getVelocity().equals(new Vector(2, -1, 3))) return;
                order.append(event.getEntity() instanceof Egg ? 'E' : event.getEntity() instanceof Snowball ? 'S'
                    : event.getEntity() instanceof EnderPearl && event.getEntityType() == EntityType.ENDER_PEARL ? 'R'
                    : event.getEntity() instanceof ThrownExpBottle ? 'X' : '?');
                if (seen.size() == 2) event.setCancelled(true);
                if (seen.size() == 3) event.getEntity().setVelocity(new Vector(0, 1, 0.25));
            }, plugin);
        var input = new RegistryFriendlyByteBuf(Unpooled.buffer(), CraftRegistry.getMinecraftRegistry());
        try {
            Item[] items = {Items.EGG, Items.SNOWBALL, Items.BLUE_EGG, Items.SNOWBALL, Items.BROWN_EGG,
                Items.ENDER_PEARL, Items.ENDER_PEARL, Items.EXPERIENCE_BOTTLE};
            String[] replies = {"cancel", "cancel", "keep 0.0 1.0 0.25", "consume 2.0 -1.0 3.0", "cancel",
                "keep 2.0 -1.0 3.0", "consume 2.0 -1.0 3.0", "consume 2.0 -1.0 3.0"};
            for (int i = 0; i < items.length; i++) {
                input.clear();
                input.writeInt(60 + i).writeLong(1).writeLong(2).writeDouble(4.5).writeDouble(65).writeDouble(1);
                input.writeDouble(0.5).writeDouble(1.25).writeDouble(0).writeFloat(-45).writeFloat(10);
                input.writeVarInt(4).writeVarInt(Item.getId(items[i])).writeVarInt(0).writeVarInt(0);
                String result = LaunchEvents.dispatch(host, player, input.array(), input.writerIndex(), 55);
                if (!replies[i].equals(result)) throw new AssertionError("Launch " + i + ": " + result);
            }
            input.setDouble(20, 16);
            if (!"cancel".equals(LaunchEvents.dispatch(host, player, input.array(), input.writerIndex(), 55))
                || !"PPSPEPSPEPRPRPX".contentEquals(order) || seen.stream().anyMatch(host::ownsEntity)) {
                throw new AssertionError("Projectile ownership or event order " + order);
            }
        } finally {
            input.release();
        }
        System.out.println("LAUNCH PROBE egg and snowball order veto consumption velocity");
        hatch(host, player);
        potion(host, player);
        cooldown(host, player);
        CloudProbe.run(host, player);
        experience(host, player);
        ProjectileHitProbe.run(host, player);
    }

    private static void experience(LiveHost host, Player player) {
        var previous = host.onlinePlayers();
        doReturn(java.util.List.of(player)).when(host).onlinePlayers();
        var seen = new ArrayList<ThrownExpBottle>();
        host.manager.registerEvent(ExpBottleEvent.class, new Listener() {}, EventPriority.NORMAL,
            (listener, raw) -> {
                var event = (ExpBottleEvent) raw;
                var shot = event.getEntity();
                if (!host.isPrimaryThread() || !host.ownsEntity(shot) || !shot.isValid()
                    || shot.getType() != EntityType.EXPERIENCE_BOTTLE || !event.getShowEffect()) return;
                if (event.getExperience() == 3 && event.getHitBlockFace() == org.bukkit.block.BlockFace.UP
                    && event.getHitBlock() != null && shot.getShooter() == player) {
                    event.setCancelled(true);
                    event.setExperience(27);
                    event.setShowEffect(false);
                } else if (event.getExperience() == 11 && event.getHitEntity() == player && shot.getShooter() == null) {
                    event.setExperience(0);
                } else return;
                seen.add(shot);
            }, host.manager.getPlugin("Foundation"));
        var input = new RegistryFriendlyByteBuf(Unpooled.buffer(), CraftRegistry.getMinecraftRegistry());
        try {
            input.writeInt(117).writeLong(1).writeLong(2).writeDouble(0.5).writeDouble(1).writeDouble(0.5);
            input.writeDouble(0).writeDouble(-0.5).writeDouble(0).writeFloat(0).writeFloat(-90);
            input.writeInt(6).writeByte(0).writeByte(3);
            input.writeUUID(player.getUniqueId());
            input.writeVarInt(1).writeVarInt(Item.getId(Items.EXPERIENCE_BOTTLE)).writeVarInt(0).writeVarInt(0);
            int hit = input.writerIndex();
            input.writeInt(-1).writeInt(0).writeInt(0).writeInt(0).writeByte(1).writeInt(3);
            if (!"xp 27 false".equals(LaunchEvents.dispatch(host, player, input.array(), input.writerIndex(), 62))) {
                throw new AssertionError("Edited XP, suppressed effect");
            }
            input.writerIndex(hit).writeInt(player.getEntityId()).writeInt(11);
            if (!"xp 0 true".equals(LaunchEvents.dispatch(host, null, input.array(), input.writerIndex(), 62))
                || seen.size() != 2 || seen.stream().anyMatch(host::ownsEntity)) throw new AssertionError("Zero XP");
        } finally {
            doReturn(previous).when(host).onlinePlayers();
            input.release();
        }
        System.out.println("XP BOTTLE PROBE launch impact experience and effects");
    }

    private static void cooldown(LiveHost host, Player player) {
        var seen = new java.util.concurrent.atomic.AtomicInteger();
        host.manager.registerEvent(PlayerItemGroupCooldownEvent.class, new Listener() {}, EventPriority.NORMAL,
            (listener, raw) -> {
                if (!(raw instanceof PlayerItemCooldownEvent event) || event.getPlayer() != player
                    || event.getCooldown() != 20 || event.getType() != org.bukkit.Material.ENDER_PEARL
                    || !event.getCooldownGroup().equals(org.bukkit.NamespacedKey.minecraft("ender_pearl"))) return;
                switch (seen.incrementAndGet()) {
                    case 1 -> event.setCancelled(true);
                    case 2 -> event.setCooldown(0);
                    case 3 -> event.setCooldown(45);
                }
            }, host.manager.getPlugin("Foundation"));
        var data = ByteBuffer.allocate(8).putInt(Item.getId(Items.ENDER_PEARL)).putInt(20).array();
        for (var expected : new String[]{"cancel", "cooldown 0", "cooldown 45", "cooldown 20"}) {
            String result = LaunchEvents.cooldown(host, player, data, data.length);
            if (!expected.equals(result)) throw new AssertionError("Pearl cooldown: " + result);
        }
        if (seen.get() != 4) throw new AssertionError("Duplicate item group cooldown");
        System.out.println("PEARL PROBE launch and cooldown group veto zero and edit");
    }

    static void potionStack(RegistryFriendlyByteBuf input) {
        potionStack(input, Items.SPLASH_POTION);
    }

    static void potionStack(RegistryFriendlyByteBuf input, Item item) {
        input.writeVarInt(1).writeVarInt(Item.getId(item)).writeVarInt(1).writeVarInt(0);
        input.writeVarInt(BuiltInRegistries.DATA_COMPONENT_TYPE.getId(DataComponents.POTION_CONTENTS));
        PotionContents.STREAM_CODEC.encode(input, new PotionContents(Potions.STRONG_SWIFTNESS));
    }

    private static void potion(LiveHost host, Player player) {
        var plugin = host.manager.getPlugin("Foundation");
        var attempts = new ArrayList<SplashPotion>();
        host.manager.registerEvent(PlayerLaunchProjectileEvent.class, new Listener() {}, EventPriority.NORMAL,
            (listener, raw) -> {
                var event = (PlayerLaunchProjectileEvent) raw;
                if (!(event.getProjectile() instanceof SplashPotion potion)) return;
                if (event.getPlayer() != player || potion.getShooter() != player || !host.ownsEntity(potion)
                    || potion.getType() != EntityType.SPLASH_POTION || !event.shouldConsume()
                    || !(event.getItemStack().getItemMeta() instanceof PotionMeta meta)
                    || meta.getBasePotionType() != PotionType.STRONG_SWIFTNESS
                    || potion.getPotionMeta().getBasePotionType() != meta.getBasePotionType()
                    || !potion.getItem().equals(event.getItemStack()) || potion.getEffects().size() != 1) return;
                var speed = potion.getEffects().iterator().next();
                if (speed.getType() != PotionEffectType.SPEED || speed.getDuration() != 1800 || speed.getAmplifier() != 1) return;
                attempts.add(potion);
                event.setCancelled(attempts.size() == 1);
                event.setShouldConsume(attempts.size() != 3);
                potion.setVelocity(new Vector(0, 0.25, 0.5));
            }, plugin);
        host.manager.registerEvent(ProjectileLaunchEvent.class, new Listener() {}, EventPriority.NORMAL,
            (listener, raw) -> {
                if (!(raw instanceof ProjectileLaunchEvent event) || !(event.getEntity() instanceof SplashPotion potion)
                    || attempts.isEmpty() || attempts.getLast() != potion
                    || !potion.getVelocity().equals(new Vector(0, 0.25, 0.5))) return;
                event.setCancelled(attempts.size() == 2);
                potion.setVelocity(new Vector(0, 0.5, 0));
            }, plugin);
        var input = new RegistryFriendlyByteBuf(Unpooled.buffer(), CraftRegistry.getMinecraftRegistry());
        try {
            input.writeInt(90).writeLong(1).writeLong(2).writeDouble(4.5).writeDouble(65).writeDouble(1);
            input.writeDouble(0).writeDouble(0.1).writeDouble(0.5).writeFloat(0).writeFloat(10);
            potionStack(input);
            for (String expected : new String[]{"cancel", "cancel", "keep 0.0 0.5 0.0", "consume 0.0 0.5 0.0"}) {
                String result = LaunchEvents.dispatch(host, player, input.array(), input.writerIndex(), 55);
                if (!expected.equals(result)) throw new AssertionError("Splash launch: " + result);
            }
        } finally {
            input.release();
        }
        System.out.println("SPLASH LAUNCH PROBE contents effects veto consumption velocity");
    }

    private static void hatch(LiveHost host, Player player) {
        var plugin = host.manager.getPlugin("Foundation");
        var actors = new ArrayList<Egg>();
        var impacts = new ArrayList<Egg>();
        host.manager.registerEvent(PlayerEggThrowEvent.class, new Listener() {}, EventPriority.NORMAL,
            (listener, raw) -> {
                var event = (PlayerEggThrowEvent) raw;
                var egg = event.getEgg();
                if (event.getPlayer() != player || egg.getShooter() != player || !host.ownsEntity(egg)
                    || event.getHatchingType() != EntityType.CHICKEN || event.isHatching() != (event.getNumHatches() != 0)) return;
                actors.add(egg);
                switch (egg.getEntityId()) {
                    case 70 -> {
                        event.setHatching(true);
                        event.setNumHatches((byte) 3);
                        event.setHatchingType(EntityType.COW);
                    }
                    case 71 -> event.setHatching(false);
                }
            }, plugin);
        host.manager.registerEvent(ThrownEggHatchEvent.class, new Listener() {}, EventPriority.NORMAL,
            (listener, raw) -> {
                var event = (ThrownEggHatchEvent) raw;
                var egg = event.getEgg();
                int id = egg.getEntityId();
                if (!host.isPrimaryThread() || !host.ownsEntity(egg) || !egg.isValid() || !egg.isInWorld()
                    || !egg.hasBeenShot() || !egg.hasLeftShooter() || egg.getTicksLived() != 6
                    || egg.getItem().getAmount() != 1 || !player.getUniqueId().equals(egg.getOwnerUniqueId())
                    || (id < 73 ? actors.getLast() != egg : egg.getShooter() != null)) return;
                switch (id) {
                    case 70 -> {
                        if (!event.isHatching() || event.getNumHatches() != 3 || event.getHatchingType() != EntityType.COW) return;
                        event.setHatchingType(EntityType.CHICKEN);
                        event.setNumHatches((byte) 5);
                    }
                    case 71, 73 -> {
                        if (event.isHatching() || event.getNumHatches() != 0) return;
                        event.setHatching(true);
                        event.setNumHatches((byte) 127);
                    }
                    case 72 -> event.setHatching(false);
                    case 74 -> event.setNumHatches((byte) -1);
                    case 75 -> event.setHatchingType(EntityType.COW);
                }
                impacts.add(egg);
            }, plugin);
        var input = new RegistryFriendlyByteBuf(Unpooled.buffer(), CraftRegistry.getMinecraftRegistry());
        try {
            int[] rolls = {0, 4, 1, 0, 1, 1};
            int[] results = {5, 127, 0, 127, 0, 0};
            for (int i = 0; i < rolls.length; i++) {
                input.clear();
                input.writeInt(70 + i).writeLong(1).writeLong(2).writeDouble(4.5).writeDouble(65).writeDouble(1);
                input.writeDouble(0.5).writeDouble(1.25).writeDouble(0).writeFloat(-45).writeFloat(10);
                input.writeInt(6).writeByte(rolls[i]).writeByte(3);
                input.writeUUID(player.getUniqueId());
                input.writeVarInt(1).writeVarInt(Item.getId(Items.BLUE_EGG)).writeVarInt(0).writeVarInt(0);
                String result = LaunchEvents.dispatch(host, i < 3 ? player : null, input.array(), input.writerIndex(), 56);
                if (!("hatch " + results[i]).equals(result)) throw new AssertionError("Hatch " + i + ": " + result);
            }
            if (actors.size() != 3 || impacts.size() != 6 || impacts.stream().anyMatch(host::ownsEntity)) {
                throw new AssertionError("Hatch callbacks or ownership");
            }
        } finally {
            input.release();
        }
        System.out.println("HATCH PROBE order edits veto and absent shooter");
    }
}
