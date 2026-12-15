import com.destroystokyo.paper.event.entity.ProjectileCollideEvent;
import io.netty.buffer.Unpooled;
import io.papermc.paper.event.block.TargetHitEvent;
import java.util.ArrayList;
import java.util.List;
import java.util.UUID;
import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.network.RegistryFriendlyByteBuf;
import net.minecraft.world.entity.EntityTypes;
import net.minecraft.world.item.Item;
import net.minecraft.world.item.Items;
import org.bukkit.block.BlockFace;
import org.bukkit.craftbukkit.CraftRegistry;
import org.bukkit.entity.Cow;
import org.bukkit.entity.Entity;
import org.bukkit.entity.Player;
import org.bukkit.entity.Snowball;
import org.bukkit.event.EventPriority;
import org.bukkit.event.Listener;
import org.bukkit.event.entity.ProjectileHitEvent;
import static org.mockito.Mockito.*;

final class ProjectileHitProbe {
    @SuppressWarnings("deprecation")
    static void run(LiveHost host, Player player) {
        var plugin = host.manager.getPlugin("Foundation");
        var seen = new ArrayList<Entity>();
        var order = new StringBuilder();
        host.manager.registerEvent(ProjectileCollideEvent.class, new Listener() {}, EventPriority.NORMAL,
            (listener, raw) -> {
                var event = (ProjectileCollideEvent) raw;
                if (!(event.getEntity() instanceof Snowball) || !host.ownsEntity(event.getCollidedWith())) return;
                seen.add(event.getEntity());
                event.setCancelled(true);
                order.append('L');
            }, plugin);
        host.manager.registerEvent(ProjectileHitEvent.class, new Listener() {}, EventPriority.NORMAL,
            (listener, raw) -> {
                var event = (ProjectileHitEvent) raw;
                if (!(event.getEntity() instanceof Snowball shot) || !host.ownsEntity(shot) || !shot.isValid()) return;
                if (event.getHitBlock() != null && event.getHitBlockFace() == BlockFace.UP
                    && !event.isCancelled() && event.getHitEntity() == null) {
                    order.append('B');
                    event.setCancelled(true);
                } else if (event.isCancelled() && seen.getLast() == shot && event.getHitBlock() == null) {
                    if (event.getHitEntity() == player) {
                        order.append('P');
                        event.setCancelled(false);
                    } else if (event.getHitEntity() instanceof Cow cow && cow.getEntityId() == 404
                        && cow.getUniqueId().equals(new UUID(12, 13)) && cow.getHealth() == 8
                        && cow.getLocation().getY() == 64 && cow.isValid()) {
                        order.append('M');
                        seen.add(cow);
                    }
                }
            }, plugin);
        var previous = host.onlinePlayers();
        var input = new RegistryFriendlyByteBuf(Unpooled.buffer(), CraftRegistry.getMinecraftRegistry());
        try {
            doReturn(List.of(player)).when(host).onlinePlayers();
            input.writeInt(120).writeLong(1).writeLong(2).writeDouble(0.5).writeDouble(65).writeDouble(0.5);
            input.writeDouble(0).writeDouble(-0.5).writeDouble(0).writeFloat(0).writeFloat(-90);
            input.writeInt(6).writeByte(0).writeByte(3).writeUUID(player.getUniqueId());
            input.writeVarInt(1).writeVarInt(Item.getId(Items.SNOWBALL)).writeVarInt(0).writeVarInt(0);
            int hit = input.writerIndex();
            input.writeInt(-1).writeInt(0).writeInt(0).writeInt(0).writeByte(1);
            check(host, player, input, "cancel");
            target(host, player, input, hit);
            input.writerIndex(hit).writeInt(player.getEntityId());
            check(host, player, input, "allow");
            input.writerIndex(hit).writeInt(404).writeLong(12).writeLong(13);
            input.writeInt(BuiltInRegistries.ENTITY_TYPE.getId(EntityTypes.COW));
            int x = input.writerIndex();
            input.writeDouble(1).writeDouble(64).writeDouble(1).writeZero(32).writeFloat(8);
            check(host, null, input, "cancel");
            input.setDouble(x, 16);
            check(host, null, input, "cancel");
            if (!"BLPLM".contentEquals(order) || seen.stream().anyMatch(e -> e.isValid() || host.ownsEntity(e))) {
                throw new AssertionError("Projectile callback order or lifetime " + order);
            }
        } finally {
            doReturn(previous).when(host).onlinePlayers();
            input.release();
        }
        System.out.println("PROJECTILE HIT PROBE legacy veto block player and mob");
    }

    private static void target(LiveHost host, Player player, RegistryFriendlyByteBuf input, int hit) {
        var block = mock(org.bukkit.block.Block.class);
        when(host.blocks.world.getBlockAt(0, 64, 0)).thenReturn(block);
        when(block.getType()).thenReturn(org.bukkit.Material.TARGET);
        var seen = new ArrayList<Snowball>();
        host.manager.registerEvent(TargetHitEvent.class, new Listener() {}, EventPriority.NORMAL,
            (listener, raw) -> {
                var event = (TargetHitEvent) raw;
                int signal = event.getSignalStrength();
                if (event.getHitBlock() != block || event.getHitBlockFace() != BlockFace.UP || event.getHitEntity() != null
                    || !(event.getEntity() instanceof Snowball shot) || !host.ownsEntity(shot) || !shot.isValid()
                    || shot.getShooter() != (signal == 12 ? null : player) || event.isCancelled()) return;
                seen.add(shot);
                if (signal == 15) event.setSignalStrength(0);
                if (signal == 12) event.setSignalStrength(15);
                if (signal == 1) event.setCancelled(true);
            }, host.manager.getPlugin("Foundation"));
        input.writerIndex(hit).writeInt(-1).writeInt(0).writeInt(64).writeInt(0).writeByte(1);
        int strength = input.writerIndex();
        for (int signal : new int[]{15, 12, 1, 7, 0, 16}) {
            input.writerIndex(strength).writeByte(signal);
            String reply = LaunchEvents.dispatch(host, signal == 12 ? null : player, input.array(), input.writerIndex(), 69);
            String expected = switch (signal) {
                case 15 -> "signal 0";
                case 12 -> "signal 15";
                case 7 -> "signal 7";
                default -> "cancel";
            };
            if (!expected.equals(reply)) throw new AssertionError("Target hit reply " + reply);
        }
        if (seen.size() != 4 || seen.stream().anyMatch(e -> e.isValid() || host.ownsEntity(e))) {
            throw new AssertionError("Target hit event lifetime");
        }
        System.out.println("TARGET HIT PROBE veto, signal edits, bounds and absent shooter");
    }

    private static void check(LiveHost host, Player player, RegistryFriendlyByteBuf input, String expected) {
        String reply = LaunchEvents.dispatch(host, player, input.array(), input.writerIndex(), 63);
        if (!reply.equals(expected)) throw new AssertionError("Projectile hit reply " + reply);
    }
}
