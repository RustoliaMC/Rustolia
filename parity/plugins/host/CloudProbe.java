import com.destroystokyo.paper.event.player.PlayerLaunchProjectileEvent;
import io.netty.buffer.Unpooled;
import io.papermc.paper.event.entity.WaterBottleSplashEvent;
import java.nio.ByteBuffer;
import java.util.ArrayList;
import java.util.List;
import java.util.UUID;
import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.network.RegistryFriendlyByteBuf;
import net.minecraft.world.item.alchemy.Potions;
import net.minecraft.world.item.Item;
import net.minecraft.world.item.Items;
import org.bukkit.block.BlockFace;
import org.bukkit.craftbukkit.CraftRegistry;
import org.bukkit.entity.AreaEffectCloud;
import org.bukkit.entity.LingeringPotion;
import org.bukkit.entity.Player;
import org.bukkit.event.EventPriority;
import org.bukkit.event.Listener;
import org.bukkit.event.entity.AreaEffectCloudApplyEvent;
import org.bukkit.event.entity.LingeringPotionSplashEvent;
import org.bukkit.potion.PotionType;
import static org.mockito.Mockito.*;

final class CloudProbe {
    static void run(LiveHost host, Player player) {
        var plugin = host.manager.getPlugin("Foundation");
        var seen = new ArrayList<AreaEffectCloud>();
        var order = new StringBuilder();
        host.manager.registerEvent(PlayerLaunchProjectileEvent.class, new Listener() {}, EventPriority.NORMAL,
            (listener, raw) -> {
                var event = (PlayerLaunchProjectileEvent) raw;
                if (event.getPlayer() == player && event.getProjectile() instanceof LingeringPotion shot
                    && shot.getPotionMeta().getBasePotionType() == PotionType.STRONG_SWIFTNESS) event.setShouldConsume(false);
            }, plugin);
        host.manager.registerEvent(WaterBottleSplashEvent.class, new Listener() {}, EventPriority.NORMAL,
            (listener, raw) -> {
                if (raw instanceof WaterBottleSplashEvent event && event.getEntity() instanceof LingeringPotion) {
                    order.append('W');
                    event.setCancelled(event.getEntity().getEntityId() == 101);
                }
            }, plugin);
        host.manager.registerEvent(LingeringPotionSplashEvent.class, new Listener() {}, EventPriority.NORMAL,
            (listener, raw) -> {
                var event = (LingeringPotionSplashEvent) raw;
                var cloud = event.getAreaEffectCloud();
                int id = event.getEntity().getEntityId();
                if (!host.ownsEntity(cloud) || !host.isPrimaryThread() || cloud.isValid()
                    || !cloud.getUniqueId().equals(new UUID(3, 4)) || cloud.getEntityId() != 110
                    || cloud.getSource() != player || cloud.getLocation().getX() != 2.25
                    || cloud.getRadius() != 3 || cloud.getDuration() != 600 || cloud.getWaitTime() != 10
                    || cloud.getRadiusPerTick() != -0.005F || cloud.getRadiusOnUse() != -0.5F
                    || event.getHitBlockFace() != BlockFace.UP || event.allowsEmptyCreation()
                    || (id < 103 && cloud.getBasePotionType() != PotionType.STRONG_SWIFTNESS)) return;
                order.append('L');
                seen.add(cloud);
                if (id == 101) event.setCancelled(true);
                if (id == 102) cloud.remove();
                if (id == 104) event.allowsEmptyCreation(true);
            }, plugin);
        var input = new RegistryFriendlyByteBuf(Unpooled.buffer(), CraftRegistry.getMinecraftRegistry());
        try {
            String[] replies = {"keep 0.0 -0.5 0.0", "splash true true true", "splash false false false",
                "splash true true false", "splash true true false", "splash true true true"};
            for (int i = 0; i < replies.length; i++) {
                input.clear();
                input.writeInt(99 + i).writeLong(1).writeLong(2).writeDouble(0.5).writeDouble(1).writeDouble(0.5);
                input.writeDouble(0).writeDouble(-0.5).writeDouble(0).writeFloat(0).writeFloat(-90);
                if (i != 0) {
                    input.writeInt(8).writeByte(0).writeByte(3);
                    input.writeUUID(player.getUniqueId());
                }
                if (i < 4) LaunchProbe.potionStack(input, Items.LINGERING_POTION);
                else input.writeVarInt(1).writeVarInt(Item.getId(Items.LINGERING_POTION)).writeVarInt(0).writeVarInt(0);
                if (i != 0) {
                    input.writeInt(-1).writeInt(0).writeInt(0).writeInt(0).writeByte(1).writeShort(0).writeShort(0);
                    input.writeInt(110).writeLong(3).writeLong(4).writeDouble(2.25).writeDouble(1).writeDouble(0.5);
                }
                var reply = LaunchEvents.dispatch(host, player, input.array(), input.writerIndex(), i == 0 ? 55 : 60);
                if (!replies[i].equals(reply)) throw new AssertionError("Cloud " + i + ": " + reply);
            }
            if (!"WLWLWLWLWL".contentEquals(order) || seen.stream().anyMatch(host::ownsEntity)) {
                throw new AssertionError("Lingering callback scope " + order);
            }
        } finally {
            input.release();
        }
        System.out.println("CLOUD PROBE launch order veto removal and empty creation");
        apply(host, player);
    }

    private static void apply(LiveHost host, Player shooter) {
        var previous = host.onlinePlayers();
        var players = new ArrayList<Player>();
        for (int id = 1; id <= 4; id++) {
            var player = mock(Player.class);
            when(player.getEntityId()).thenReturn(id);
            when(player.getWorld()).thenReturn(host.blocks.world);
            doReturn(id != 4).when(host).ownsEntity(player);
            players.add(player);
        }
        doReturn(players).when(host).onlinePlayers();
        var clouds = new ArrayList<AreaEffectCloud>();
        host.manager.registerEvent(AreaEffectCloudApplyEvent.class, new Listener() {}, EventPriority.NORMAL,
            (listener, raw) -> {
                var event = (AreaEffectCloudApplyEvent) raw;
                var cloud = event.getEntity();
                var targets = event.getAffectedEntities();
                if (!host.isPrimaryThread() || !host.ownsEntity(cloud) || !cloud.isValid() || !cloud.isInWorld()
                    || cloud.getRadius() != 2.25F || cloud.getBasePotionType() != PotionType.STRONG_SWIFTNESS
                    || !shooter.getUniqueId().equals(cloud.getOwnerUniqueId())) return;
                if (cloud.getTicksLived() == 20) {
                    if (cloud.getSource() != null || !targets.isEmpty()) return;
                } else {
                    if (cloud.getSource() != shooter || !targets.equals(players.subList(0, 3))) return;
                    if (cloud.getTicksLived() == 15) event.setCancelled(true);
                    targets.remove(1);
                    java.util.Collections.reverse(targets);
                    targets.add(players.get(2));
                    targets.add(players.get(3));
                }
                clouds.add(cloud);
            }, host.manager.getPlugin("Foundation"));
        var bytes = ByteBuffer.allocate(91);
        bytes.putInt(110).putLong(3).putLong(4).putDouble(2.25).putDouble(1).putDouble(0.5);
        bytes.putInt(10).putFloat(2.25F).putInt(BuiltInRegistries.POTION.getId(Potions.STRONG_SWIFTNESS.value()));
        bytes.put((byte) 1).putLong(shooter.getUniqueId().getMostSignificantBits())
            .putLong(shooter.getUniqueId().getLeastSignificantBits()).putShort((short)4);
        for (int id = 1; id <= 4; id++) bytes.putInt(id);
        try {
            if (!"targets 3 1".equals(CloudEvents.apply(host, shooter, bytes.array(), 91))) {
                throw new AssertionError("Filter and reorder cloud targets");
            }
            bytes.putInt(44, 15);
            if (!"cancel".equals(CloudEvents.apply(host, shooter, bytes.array(), 91))) throw new AssertionError("Cloud veto");
            bytes.putInt(44, 20).putShort(73, (short)0);
            if (!"targets".equals(CloudEvents.apply(host, null, bytes.array(), 75))
                || clouds.size() != 3 || clouds.stream().anyMatch(host::ownsEntity)) throw new AssertionError("Cloud scope");
        } finally {
            doReturn(previous).when(host).onlinePlayers();
        }
        System.out.println("CLOUD APPLY PROBE filtering order cancellation and empty list");
    }
}
