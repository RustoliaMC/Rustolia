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

/** Orb callbacks snapshot identity and provenance, and return value and count edits to the owner. */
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
        var orb = mock(CraftExperienceOrb.class, EntityAdapterDefaults.mockSettings());
        doReturn(id).when(orb).getEntityId();
        doReturn(tag.read("UUID", UUIDUtil.CODEC).orElseThrow()).when(orb).getUniqueId();
        bindReward(orb, tag.getIntOr("Value", 0), tag.getIntOr("Count", 1));
        doReturn(EntityType.EXPERIENCE_ORB).when(orb).getType();
        doReturn(reason).when(orb).getSpawnReason();
        doReturn(paper.read("source", UUIDUtil.CODEC).orElse(null)).when(orb).getSourceEntityId();
        doReturn(paper.read("trigger", UUIDUtil.CODEC).orElse(null)).when(orb).getTriggerEntityId();
        doReturn(world).when(orb).getWorld();
        doAnswer(ignored -> new Location(world, pos.x, pos.y, pos.z)).when(orb).getLocation();
        doReturn(pos.x).when(orb).getX();
        doReturn(pos.y).when(orb).getY();
        doReturn(pos.z).when(orb).getZ();
        doReturn(true).when(orb).isValid();
        return orb;
    }

    static void bindReward(CraftExperienceOrb orb, int value, int count) {
        int[] reward = {value, count};
        doAnswer(call -> reward[0]).when(orb).getExperience();
        doAnswer(call -> reward[1]).when(orb).getCount();
        doAnswer(call -> { reward[0] = call.getArgument(0); return null; }).when(orb).setExperience(anyInt());
        doAnswer(call -> { reward[1] = call.getArgument(0); return null; }).when(orb).setCount(anyInt());
    }

    record Mend(boolean cancelled, int repair, ItemStack item) {}

    static Mend mending(org.bukkit.event.player.PlayerItemMendEvent event, ItemStack original) {
        var item = org.bukkit.craftbukkit.inventory.CraftItemStack.asNMSCopy(event.getItem());
        return new Mend(event.isCancelled(), event.getRepairAmount(), ItemStack.matches(original, item) ? null : item);
    }

    private static final java.util.concurrent.atomic.AtomicInteger virtualId = new java.util.concurrent.atomic.AtomicInteger(-1);

    static Mend pluginMend(org.bukkit.entity.Player player, ItemStack stack, int slot, int amount, int repair, int cost) {
        var at = player.getLocation();
        var orb = mock(CraftExperienceOrb.class, EntityAdapterDefaults.mockSettings());
        doReturn(virtualId.decrementAndGet()).when(orb).getEntityId();
        doReturn(java.util.UUID.randomUUID()).when(orb).getUniqueId();
        bindReward(orb, amount, 1);
        doReturn(SpawnReason.CUSTOM).when(orb).getSpawnReason();
        doReturn(EntityType.EXPERIENCE_ORB).when(orb).getType();
        doReturn(at.getWorld()).when(orb).getWorld();
        doAnswer(call -> at.clone()).when(orb).getLocation();
        doReturn(at.getX()).when(orb).getX();
        doReturn(at.getY()).when(orb).getY();
        doReturn(at.getZ()).when(orb).getZ();
        var before = stack.copy();
        var event = new org.bukkit.event.player.PlayerItemMendEvent(player,
            org.bukkit.craftbukkit.inventory.CraftItemStack.asBukkitMirror(stack),
            org.bukkit.craftbukkit.CraftEquipmentSlot.getSlot(equipment(slot)), orb, repair, cost);
        try {
            org.bukkit.Bukkit.getPluginManager().callEvent(event);
            return mending(event, before);
        } finally {
            doReturn(true).when(orb).isDead();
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
                if (!pickup.callEvent()) return "pickup_cancel" + reward(orb);
                var delay = CraftEventFactory.callPlayerXpCooldownEvent(player.getHandle(),
                    input, ChangeReason.PICKUP_ORB);
                return "cooldown " + delay.getNewCooldown() + reward(orb);
            }
            var handle = mock(net.minecraft.world.entity.ExperienceOrb.class, withSettings().stubOnly());
            doReturn(orb).when(handle).getBukkitEntity();
            if (action == 23) {
                int index = bytes.readUnsignedByte();
                var slot = equipment(index);
                int cost = bytes.readInt();
                var stack = ItemStack.OPTIONAL_STREAM_CODEC.decode(bytes);
                if (stack.isEmpty() || bytes.isReadable()) throw new IllegalStateException("Invalid repair stack");
                var original = stack.copy();
                var mend = CraftEventFactory.callPlayerItemMendEvent(player.getHandle(), handle,
                    stack, slot, input, cost);
                return mendReply(mending(mend, original), orb);
            }
            var event = CraftEventFactory.callPlayerExpChangeEvent(player.getHandle(), handle, input);
            return "experience " + event.getAmount() + reward(orb);
        } finally {
            bytes.release();
        }
    }
    private static String reward(CraftExperienceOrb orb) {
        return " " + orb.getExperience() + " " + orb.getCount();
    }

    static String mendReply(Mend mend, CraftExperienceOrb orb) {
        return (mend.cancelled() ? "repair_cancel" : "repair " + mend.repair()) + reward(orb)
            + (mend.item() == null ? "" : " " + java.util.HexFormat.of().formatHex(PlayerInventoryView.stackPayload(mend.item())));
    }

}
