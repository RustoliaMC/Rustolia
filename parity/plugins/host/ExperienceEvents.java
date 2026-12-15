import com.destroystokyo.paper.event.player.PlayerPickupExperienceEvent;
import io.netty.buffer.Unpooled;
import net.minecraft.core.UUIDUtil;
import net.minecraft.network.RegistryFriendlyByteBuf;
import net.minecraft.world.entity.EquipmentSlot;
import net.minecraft.world.item.ItemStack;
import net.minecraft.world.phys.Vec3;
import org.bukkit.Location;
import org.bukkit.craftbukkit.CraftRegistry;
import org.bukkit.craftbukkit.entity.CraftExperienceOrb;
import org.bukkit.craftbukkit.entity.CraftPlayer;
import org.bukkit.craftbukkit.event.CraftEventFactory;
import org.bukkit.entity.EntityType;
import org.bukkit.entity.ExperienceOrb.SpawnReason;
import org.bukkit.event.player.PlayerExpCooldownChangeEvent.ChangeReason;
import static org.mockito.Mockito.*;

/** The native owner retains the orb. Each event gets a read-only snapshot
 * with its persistent UUID, value, count and original Paper provenance. */
final class ExperienceEvents {
    static CraftExperienceOrb snapshot(int id, net.minecraft.nbt.CompoundTag tag, org.bukkit.World world) {
        var paper = tag.getCompoundOrEmpty("Paper.ExpData");
        SpawnReason reason;
        try {
            reason = SpawnReason.valueOf(paper.getStringOr("reason", "UNKNOWN"));
        } catch (IllegalArgumentException invalid) {
            reason = SpawnReason.UNKNOWN;
        }
        var pos = tag.read("Pos", Vec3.CODEC).orElseThrow();
        var orb = mock(CraftExperienceOrb.class, withSettings().stubOnly());
        when(orb.getEntityId()).thenReturn(id);
        when(orb.getUniqueId()).thenReturn(tag.read("UUID", UUIDUtil.CODEC).orElseThrow());
        when(orb.getExperience()).thenReturn(tag.getIntOr("Value", 0));
        when(orb.getCount()).thenReturn(tag.getIntOr("Count", 1));
        when(orb.getType()).thenReturn(EntityType.EXPERIENCE_ORB);
        when(orb.getSpawnReason()).thenReturn(reason);
        when(orb.getSourceEntityId()).thenReturn(paper.read("source", UUIDUtil.CODEC).orElse(null));
        when(orb.getTriggerEntityId()).thenReturn(paper.read("trigger", UUIDUtil.CODEC).orElse(null));
        when(orb.getWorld()).thenReturn(world);
        when(orb.getLocation()).thenAnswer(ignored -> new Location(world, pos.x, pos.y, pos.z));
        when(orb.getX()).thenReturn(pos.x);
        when(orb.getY()).thenReturn(pos.y);
        when(orb.getZ()).thenReturn(pos.z);
        when(orb.isValid()).thenReturn(true);
        doThrow(new UnsupportedOperationException("Detached orb")).when(orb).setExperience(anyInt());
        doThrow(new UnsupportedOperationException("Detached orb")).when(orb).setCount(anyInt());
        return orb;
    }

    private static final java.util.concurrent.atomic.AtomicInteger virtualId = new java.util.concurrent.atomic.AtomicInteger(-1);

    static Integer pluginMend(org.bukkit.entity.Player player, ItemStack stack, int slot, int amount, int repair, int cost) {
        var at = player.getLocation();
        var orb = mock(CraftExperienceOrb.class, withSettings().stubOnly());
        when(orb.getEntityId()).thenReturn(virtualId.decrementAndGet());
        when(orb.getUniqueId()).thenReturn(java.util.UUID.randomUUID());
        when(orb.getExperience()).thenReturn(amount);
        when(orb.getCount()).thenReturn(1);
        when(orb.getSpawnReason()).thenReturn(SpawnReason.CUSTOM);
        when(orb.getType()).thenReturn(EntityType.EXPERIENCE_ORB);
        when(orb.getWorld()).thenReturn(at.getWorld());
        when(orb.getLocation()).thenAnswer(call -> at.clone());
        when(orb.getX()).thenReturn(at.getX());
        when(orb.getY()).thenReturn(at.getY());
        when(orb.getZ()).thenReturn(at.getZ());
        var before = stack.copy();
        var event = new org.bukkit.event.player.PlayerItemMendEvent(player,
            org.bukkit.craftbukkit.inventory.CraftItemStack.asBukkitMirror(stack),
            org.bukkit.craftbukkit.CraftEquipmentSlot.getSlot(equipment(slot)), orb, repair, cost);
        try {
            org.bukkit.Bukkit.getPluginManager().callEvent(event);
            return event.isCancelled() || !ItemStack.matches(before, stack) ? null : event.getRepairAmount();
        } finally {
            when(orb.isDead()).thenReturn(true);
        }
    }

    private static EquipmentSlot equipment(int index) {
        return switch (index) {
            case 0, 1, 2, 3, 4, 5, 6, 7, 8 -> EquipmentSlot.MAINHAND;
            case 36 -> EquipmentSlot.FEET;
            case 37 -> EquipmentSlot.LEGS;
            case 38 -> EquipmentSlot.CHEST;
            case 39 -> EquipmentSlot.HEAD;
            case 40 -> EquipmentSlot.OFFHAND;
            default -> throw new IllegalStateException("Invalid repair slot");
        };
    }

    static String dispatch(CraftPlayer player, int action, byte[] data, int length) {
        var bytes = new RegistryFriendlyByteBuf(Unpooled.wrappedBuffer(data, 0, length),
            CraftRegistry.getMinecraftRegistry());
        try {
            int id = bytes.readInt();
            int input = bytes.readInt();
            var tag = bytes.readNbt();
            if (tag == null || action != 23 && bytes.isReadable()) throw new IllegalStateException("Invalid orb snapshot");
            var orb = snapshot(id, tag, player.getWorld());
            if (action == 21) {
                var pickup = new PlayerPickupExperienceEvent(player, orb);
                if (!pickup.callEvent()) return "cancel";
                var delay = CraftEventFactory.callPlayerXpCooldownEvent(player.getHandle(),
                    input, ChangeReason.PICKUP_ORB);
                return "cooldown " + delay.getNewCooldown();
            }
            var handle = mock(net.minecraft.world.entity.ExperienceOrb.class, withSettings().stubOnly());
            when(handle.getBukkitEntity()).thenReturn(orb);
            if (action == 23) {
                int index = bytes.readUnsignedByte();
                var slot = equipment(index);
                int cost = bytes.readInt();
                var stack = ItemStack.OPTIONAL_STREAM_CODEC.decode(bytes);
                if (stack.isEmpty() || bytes.isReadable()) throw new IllegalStateException("Invalid repair stack");
                var original = stack.copy();
                var mend = CraftEventFactory.callPlayerItemMendEvent(player.getHandle(), handle,
                    stack, slot, input, cost);
                if (mend.isCancelled() || !ItemStack.matches(original, stack)) return "cancel";
                return "repair " + mend.getRepairAmount();
            }
            var event = CraftEventFactory.callPlayerExpChangeEvent(player.getHandle(), handle, input);
            return "experience " + event.getAmount();
        } finally {
            bytes.release();
        }
    }
}
