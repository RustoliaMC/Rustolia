import io.netty.buffer.Unpooled;
import java.util.ArrayList;
import java.util.Arrays;
import net.minecraft.core.Rotations;
import net.minecraft.core.Direction;
import net.minecraft.network.RegistryFriendlyByteBuf;
import org.bukkit.Location;
import org.bukkit.attribute.Attribute;
import org.bukkit.attribute.AttributeInstance;
import org.bukkit.craftbukkit.CraftRegistry;
import org.bukkit.craftbukkit.block.CraftBlock;
import org.bukkit.craftbukkit.damage.CraftDamageSource;
import org.bukkit.craftbukkit.entity.CraftArmorStand;
import org.bukkit.craftbukkit.entity.CraftPlayer;
import org.bukkit.craftbukkit.event.CraftEventFactory;
import org.bukkit.craftbukkit.inventory.CraftItemStack;
import org.bukkit.entity.EntityType;
import org.bukkit.entity.Player;
import org.bukkit.event.entity.EntityCombustByBlockEvent;
import org.bukkit.event.entity.EntityCombustEvent;
import org.bukkit.event.entity.EntityDeathEvent;
import org.bukkit.event.entity.EntityPlaceEvent;
import org.bukkit.event.player.PlayerArmorStandManipulateEvent;
import org.bukkit.inventory.EntityEquipment;
import org.bukkit.inventory.EquipmentSlot;
import org.bukkit.inventory.ItemStack;
import org.bukkit.util.Vector;
import static org.mockito.Mockito.*;

final class StandEvents {
    private static final EquipmentSlot[] SLOTS = {
        EquipmentSlot.HAND, EquipmentSlot.OFF_HAND, EquipmentSlot.FEET, EquipmentSlot.LEGS, EquipmentSlot.CHEST, EquipmentSlot.HEAD
    };
    static final ThreadLocal<CraftArmorStand> current = new ThreadLocal<>();

    private static ItemStack stack(RegistryFriendlyByteBuf input) {
        return CraftItemStack.asBukkitCopy(net.minecraft.world.item.ItemStack.OPTIONAL_STREAM_CODEC.decode(input));
    }

    static String dispatch(LiveHost host, Player actor, byte[] data, int length) {
        var world = LiveHost.captured(host).world;
        CraftPlayer player = actor instanceof CraftPlayer craft ? craft : null;
        if (current.get() != null || actor != null && (player == null
            || !host.ownsEntity(actor) || actor.getWorld() != world)) return "cancel";
        var input = new RegistryFriendlyByteBuf(Unpooled.wrappedBuffer(data, 0, length), CraftRegistry.getMinecraftRegistry());
        try {
            int action = input.readUnsignedByte(), hand = input.readUnsignedByte();
            int slot = input.readUnsignedByte(), face = input.readUnsignedByte();
            int x = input.readInt(), y = input.readInt(), z = input.readInt(), id = input.readInt();
            var uuid = input.readUUID();
            var at = new Location(world, input.readDouble(), input.readDouble(), input.readDouble());
            var velocity = new Vector(input.readDouble(), input.readDouble(), input.readDouble());
            at.setYaw(input.readFloat());
            at.setPitch(input.readFloat());
            at.checkFinite();
            velocity.checkFinite();
            float damage = input.readFloat();
            float health = input.readFloat();
            int fire = input.readShort(), cause = input.readUnsignedByte();
            if (action > 5 || id <= 0 || hand > 1 || !Float.isFinite(damage) || !(health > 0.5F && health <= 20)
                || (cause == 0) != (player != null) || player == null && action < 2 || player != null && action > 3
                || !host.owns(world, x >> 4, z >> 4) || !host.owns(world, at.getBlockX() >> 4, at.getBlockZ() >> 4))
                return "cancel";
            var source = switch (cause) {
                case 0 -> LifeEvents.source("player_attack", player);
                case 1, 2, 3 -> {
                    var key = switch (cause) { case 1 -> "in_fire"; case 2 -> "campfire"; default -> "lava"; };
                    var damager = world.getBlockAt(x, y, z);
                    var block = spy(LifeEvents.source(key));
                    doReturn(damager).when(block).eventBlockDamager();
                    yield block;
                }
                case 4 -> LifeEvents.source("on_fire");
                case 5 -> LifeEvents.source("out_of_world");
                case 6 -> LifeEvents.source("explosion");
                case 7 -> LifeEvents.anchor(input);
                case 8 -> LifeEvents.explosionIn(host, world, -2, input);
                case 9 -> LifeEvents.explosionIn(host, world, input.readInt(), input);
                case 10, 11 -> ArrowEvents.sourceIn(host, world, input, cause == 10 ? "arrow" : "trident");
                case 12 -> FireballEvents.sourceIn(host, world, input);
                case 13 -> FireballEvents.windIn(host, world, input);
                default -> null;
            };
            if (source == null) return "cancel";
            var appearance = new Appearance(input);
            var held = stack(input);
            var armor = new ItemStack[6];
            for (int i = 0; i < armor.length; i++) armor[i] = stack(input);
            int count = input.readUnsignedByte();
            if (count > 7 || count != 0 && action != 3) return "cancel";
            var drops = new ArrayList<ItemStack>(count);
            for (int i = 0; i < count; i++) drops.add(stack(input));
            if (input.isReadable()) return "cancel";
            var stand = snapshot(host, id, uuid, at, velocity, armor, action != 0, health, fire, appearance);
            current.set(stand);
            var used = hand == 0 ? EquipmentSlot.HAND : EquipmentSlot.OFF_HAND;
            if (action == 0) {
                if (face > 5 || held.getType() != org.bukkit.Material.ARMOR_STAND) return "cancel";
                var event = new EntityPlaceEvent(stand, player, world.getBlockAt(x, y, z),
                    CraftBlock.notchToBlockFace(Direction.from3DDataValue(face)), used);
                host.manager.callEvent(event);
                return event.isCancelled() ? "cancel" : appearance.reply(stand);
            }
            if (action == 1) {
                if (slot > 5) return "cancel";
                var previousHeld = held.clone();
                var equipped = armor[slot].clone();
                var event = new PlayerArmorStandManipulateEvent(player, stand, held, equipped, SLOTS[slot], used);
                host.manager.callEvent(event);
                return event.isCancelled() || !held.equals(previousHeld) || !equipped.equals(armor[slot]) ? "cancel" : "allow";
            }
            if (action >= 4) {
                if (cause < 1 || cause > 3 || damage <= 0) return "cancel";
                var event = action == 4
                    ? new EntityCombustByBlockEvent(source.eventBlockDamager(), stand, damage)
                    : new EntityCombustEvent(stand, damage);
                host.manager.callEvent(event);
                float seconds = event.getDuration();
                return event.isCancelled() || !Float.isFinite(seconds) || seconds < 0 ? "cancel" : "ignite " + seconds;
            }
            if (action == 2) return CraftEventFactory.handleNonLivingEntityDamageEvent(
                stand.getHandle(), source, damage, true, cause != 5 && !stand.isVisible()) ? "cancel" : "allow";
            var event = new EntityDeathEvent(stand, new CraftDamageSource(source), drops);
            event.setReviveHealth(20);
            host.manager.callEvent(event);
            return deathReply(event);
        } finally {
            current.remove();
            input.release();
        }
    }

    static String deathReply(EntityDeathEvent event) {
        if (event.isCancelled()) return "cancel";
        var output = Unpooled.buffer(128, PluginMenus.LIMIT);
        try {
            int count = 0;
            for (var drop : event.getDrops()) {
                var item = CraftItemStack.asNMSCopy(drop);
                if (item.isEmpty()) continue;
                if (++count > 256) throw new IllegalArgumentException("Too many armor stand drops");
                output.writeBytes(PlayerInventoryView.stackPayload(item));
            }
            return "death " + event.getDroppedExp() + " " + count + " " + io.netty.buffer.ByteBufUtil.hexDump(output);
        } finally {
            output.release();
        }
    }

    // CraftArmorStand itself handles the Bukkit radians / Paper degrees conversions.
    // All changes stay in this callback snapshot until placement is accepted.
    private static final class Appearance {
        int flags, options, disabled;
        final Rotations[] pose = new Rotations[6];

        Appearance(RegistryFriendlyByteBuf input) {
            flags = input.readUnsignedByte();
            options = input.readUnsignedByte();
            disabled = input.readInt();
            for (int i = 0; i < pose.length; i++) pose[i] = Rotations.STREAM_CODEC.decode(input);
        }

        private static int bit(int value, int mask, boolean set) {
            return set ? value | mask : value & ~mask;
        }

        Object handle(org.mockito.invocation.InvocationOnMock call) throws Throwable {
            return switch (call.getMethod().getName()) {
                case "getHeadPose" -> pose[0];
                case "setHeadPose" -> { pose[0] = call.getArgument(0); yield null; }
                case "getBodyPose" -> pose[1];
                case "setBodyPose" -> { pose[1] = call.getArgument(0); yield null; }
                case "getLeftArmPose" -> pose[2];
                case "setLeftArmPose" -> { pose[2] = call.getArgument(0); yield null; }
                case "getRightArmPose" -> pose[3];
                case "setRightArmPose" -> { pose[3] = call.getArgument(0); yield null; }
                case "getLeftLegPose" -> pose[4];
                case "setLeftLegPose" -> { pose[4] = call.getArgument(0); yield null; }
                case "getRightLegPose" -> pose[5];
                case "setRightLegPose" -> { pose[5] = call.getArgument(0); yield null; }
                case "showArms" -> (flags & 4) != 0;
                case "isDisabled" -> call.callRealMethod();
                default -> RETURNS_DEFAULTS.answer(call);
            };
        }

        Object api(org.mockito.invocation.InvocationOnMock call) throws Throwable {
            switch (call.getMethod().getName()) {
                case "isSmall" -> { return (flags & 1) != 0; }
                case "hasArms" -> { return (flags & 4) != 0; }
                case "hasBasePlate" -> { return (flags & 8) == 0; }
                case "isMarker" -> { return (flags & 16) != 0; }
                case "isVisible" -> { return (options & 1) == 0; }
                case "isInvisible" -> { return (options & 1) != 0; }
                case "hasGravity" -> { return (options & 2) == 0; }
                case "isCustomNameVisible" -> { return (options & 4) != 0; }
                case "setSmall" -> flags = bit(flags, 1, call.getArgument(0));
                case "setArms" -> flags = bit(flags, 4, call.getArgument(0));
                case "setBasePlate" -> flags = bit(flags, 8, !call.getArgument(0, Boolean.class));
                case "setMarker" -> flags = bit(flags, 16, call.getArgument(0));
                case "setVisible" -> options = bit(options, 1, !call.getArgument(0, Boolean.class));
                case "setInvisible" -> options = bit(options, 1, call.getArgument(0));
                case "setGravity" -> options = bit(options, 2, !call.getArgument(0, Boolean.class));
                case "setCustomNameVisible" -> options = bit(options, 4, call.getArgument(0));
                case "getHeadPose", "getBodyPose", "getLeftArmPose", "getRightArmPose", "getLeftLegPose", "getRightLegPose",
                     "setHeadPose", "setBodyPose", "setLeftArmPose", "setRightArmPose", "setLeftLegPose", "setRightLegPose",
                     "getHeadRotations", "getBodyRotations", "getLeftArmRotations", "getRightArmRotations", "getLeftLegRotations", "getRightLegRotations",
                     "setHeadRotations", "setBodyRotations", "setLeftArmRotations", "setRightArmRotations", "setLeftLegRotations", "setRightLegRotations",
                     "isSlotDisabled", "getDisabledSlots", "setDisabledSlots", "addDisabledSlots",
                     "removeDisabledSlots", "hasEquipmentLock", "addEquipmentLock", "removeEquipmentLock" -> {
                    return call.callRealMethod();
                }
                default -> { return EntityAdapterDefaults.mockDefault(call); }
            }
            return null;
        }

        String reply(CraftArmorStand stand) {
            var data = java.nio.ByteBuffer.allocate(78);
            data.put((byte)flags).put((byte)options).putInt(stand.getHandle().disabledSlots);
            for (var angles : pose) data.putFloat(angles.x()).putFloat(angles.y()).putFloat(angles.z());
            return "stand " + java.util.HexFormat.of().formatHex(data.array());
        }
    }

    static String dispense(LiveHost host, org.bukkit.World world, RegistryFriendlyByteBuf input) {
        if (current.get() != null) return "cancel";
        int id = input.readInt();
        var uuid = input.readUUID();
        var at = new Location(world, input.readDouble(), input.readDouble(), input.readDouble());
        var motion = new Vector(input.readDouble(), input.readDouble(), input.readDouble());
        at.setYaw(input.readFloat());
        at.setPitch(input.readFloat());
        at.checkFinite();
        motion.checkFinite();
        if (id <= 0 || !host.owns(world, at.getBlockX() >> 4, at.getBlockZ() >> 4)) return "cancel";
        var appearance = new Appearance(input);
        var armor = new ItemStack[6];
        Arrays.setAll(armor, i -> ItemStack.empty());
        var stand = snapshot(host, id, uuid, at, motion, armor, false, 20, 0, appearance);
        if (input.isReadable()) {
            var name = input.readCharSequence(input.readUnsignedShort(), java.nio.charset.StandardCharsets.UTF_8).toString();
            if (input.isReadable()) return "cancel";
            doReturn(name).when(stand).getCustomName();
            doReturn(net.kyori.adventure.text.Component.text(name)).when(stand).customName();
        }
        var reason = org.bukkit.event.entity.CreatureSpawnEvent.SpawnReason.DEFAULT;
        doReturn(reason).when(stand).getEntitySpawnReason();
        current.set(stand);
        try {
            var spawn = new org.bukkit.event.entity.CreatureSpawnEvent(stand, reason);
            host.manager.callEvent(spawn);
            return spawn.isCancelled() ? "cancel" : "allow";
        } finally {
            current.remove();
        }
    }

    // ProjectileHitEvent accepts any living entity, including a stand
    // which cannot be represented by the ordinary Mob adapter.
    static CraftArmorStand target(LiveHost host, org.bukkit.World world, int id, RegistryFriendlyByteBuf input) {
        var uuid = input.readUUID();
        input.readInt(); // Registry id checked by the hit dispatcher.
        var at = new Location(world, input.readDouble(), input.readDouble(), input.readDouble());
        var motion = new Vector(input.readDouble(), input.readDouble(), input.readDouble());
        at.setYaw(input.readFloat());
        at.setPitch(input.readFloat());
        float health = input.readFloat();
        at.checkFinite();
        motion.checkFinite();
        if (id <= 0 || !(health > 0.5F && health <= 20) || current.get() != null
            || !host.owns(world, at.getBlockX() >> 4, at.getBlockZ() >> 4))
            throw new IllegalArgumentException("Invalid or unowned armor stand");
        int fire = input.readShort();
        var appearance = new Appearance(input);
        var equipment = new ItemStack[6];
        Arrays.setAll(equipment, i -> stack(input));
        return snapshot(host, id, uuid, at, motion, equipment, true, health, fire, appearance);
    }

    private static CraftArmorStand snapshot(LiveHost host, int id, java.util.UUID uuid, Location at, Vector motion,
                                             ItemStack[] armor, boolean live, float hitpoints, int fire, Appearance appearance) {
        var stand = mock(CraftArmorStand.class, withSettings().stubOnly().defaultAnswer(appearance::api));
        var handle = mock(net.minecraft.world.entity.decoration.ArmorStand.class,
            withSettings().stubOnly().defaultAnswer(appearance::handle));
        handle.disabledSlots = appearance.disabled;
        doReturn(stand).when(handle).getBukkitEntity();
        doReturn(id).when(handle).getId();
        doReturn(uuid).when(handle).getUUID();
        doReturn(new net.minecraft.world.phys.Vec3(at.getX(), at.getY(), at.getZ())).when(handle).position();
        doReturn(handle).when(stand).getHandle();
        doReturn(id).when(stand).getEntityId();
        doReturn(uuid).when(stand).getUniqueId();
        doAnswer(call -> EntityAdapterDefaults.eventPersistentData(host, stand)).when(stand).getPersistentDataContainer();
        doReturn(EntityType.ARMOR_STAND).when(stand).getType();
        doReturn(at.getWorld()).when(stand).getWorld();
        doAnswer(call -> at.clone()).when(stand).getLocation();
        doAnswer(call -> motion.clone()).when(stand).getVelocity();
        doReturn(at.getX()).when(stand).getX();
        doReturn(at.getY()).when(stand).getY();
        doReturn(at.getZ()).when(stand).getZ();
        doAnswer(call -> live && (current.get() == stand || PlateEvents.current.get() == stand)).when(stand).isValid();
        doAnswer(call -> live && (current.get() == stand || PlateEvents.current.get() == stand)).when(stand).isInWorld();
        doReturn((double)hitpoints).when(stand).getHealth();
        doReturn(hitpoints).when(handle).getHealth();
        doReturn(fire).when(stand).getFireTicks();
        doReturn(fire).when(handle).getRemainingFireTicks();
        var health = mock(AttributeInstance.class, withSettings().stubOnly());
        doReturn(20.0).when(health).getValue();
        doReturn(health).when(stand).getAttribute(Attribute.MAX_HEALTH);
        var equipment = mock(EntityEquipment.class, withSettings().stubOnly());
        doReturn(equipment).when(stand).getEquipment();
        doReturn(stand).when(equipment).getHolder();
        doAnswer(call -> Arrays.stream(armor, 2, 6).map(ItemStack::clone).toArray(ItemStack[]::new)).when(equipment).getArmorContents();
        for (int i = 0; i < armor.length; i++) {
            var item = armor[i];
            doAnswer(call -> item.clone()).when(equipment).getItem(SLOTS[i]);
            doAnswer(call -> item.clone()).when(stand).getItem(SLOTS[i]);
        }
        doAnswer(call -> armor[0].clone()).when(equipment).getItemInMainHand();
        doAnswer(call -> armor[1].clone()).when(equipment).getItemInOffHand();
        doAnswer(call -> armor[2].clone()).when(equipment).getBoots();
        doAnswer(call -> armor[3].clone()).when(equipment).getLeggings();
        doAnswer(call -> armor[4].clone()).when(equipment).getChestplate();
        doAnswer(call -> armor[5].clone()).when(equipment).getHelmet();
        return stand;
    }
}
