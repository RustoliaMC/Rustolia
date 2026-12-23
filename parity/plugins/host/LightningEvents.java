import io.netty.buffer.Unpooled;
import java.nio.ByteBuffer;
import net.minecraft.network.FriendlyByteBuf;
import org.bukkit.entity.Player;
import org.bukkit.entity.LightningStrike;
import net.minecraft.nbt.CompoundTag;
import org.bukkit.event.block.BlockIgniteEvent;
import org.bukkit.event.entity.CreatureSpawnEvent;
import org.bukkit.event.entity.EntityCombustByEntityEvent;
import org.bukkit.event.weather.LightningStrikeEvent;
import java.util.UUID;
import net.minecraft.world.entity.LightningBolt;
import org.bukkit.Location;
import org.bukkit.World;
import org.bukkit.craftbukkit.entity.CraftLightningStrike;
import org.bukkit.entity.EntityType;
import org.bukkit.util.Vector;
import static org.mockito.Mockito.*;

final class LightningEvents {
    static final int LENGTH = 76;
    static final ThreadLocal<CraftLightningStrike> current = new ThreadLocal<>();

    static boolean validLength(int action, int length) {
        if (action == 134) return length > LENGTH + 72 && length <= HopperEvents.MAX_BYTES;
        if (action == 240) {
            int payload = length - LENGTH;
            int vehicle = 8 + Integer.BYTES + MobSnapshot.LENGTH;
            return payload == 5 + CrystalEvents.LENGTH || payload == vehicle
                || payload == vehicle + 4 || payload == vehicle + 8
                || payload == vehicle + 4 + MobSnapshot.LENGTH
                || payload == vehicle + 8 + MobSnapshot.LENGTH;
        }
        return length - LENGTH == switch (action) {
            case 124 -> 1;
            case 125 -> Integer.BYTES + MobSnapshot.LENGTH;
            case 126 -> 2 * (Integer.BYTES + MobSnapshot.LENGTH);
            case 127 -> 12;
            case 128 -> EnvironmentEvents.CHANGE_LENGTH;
            case 129 -> 0;
            default -> throw new IllegalArgumentException("Unknown lightning event");
        };
    }

    static String trap(LiveHost host, byte[] data, int length) {
        if (MobSnapshot.current.get() != null) return "cancel";
        var input = new FriendlyByteBuf(Unpooled.wrappedBuffer(data, 0, length));
        try {
            int ticks = input.readInt();
            var actor = MobSnapshot.animal(host, input, name -> switch (name) {
                case "isTrapped", "isTrap", "isAdult" -> true;
                case "getTrapTime" -> ticks;
                case "isBaby", "isTamed" -> false;
                case "getOwner", "getOwnerUniqueId" -> null;
                default -> throw new UnsupportedOperationException(name);
            });
            if (!(actor instanceof org.bukkit.entity.SkeletonHorse horse) || horse.isDead()) return "cancel";
            var players = new java.util.ArrayList<org.bukkit.entity.HumanEntity>();
            while (input.isReadable()) {
                int id = input.readInt();
                var player = host.onlinePlayers().stream().filter(p -> p.getEntityId() == id
                    && p.getWorld() == horse.getWorld() && host.ownsEntity(p)).findFirst().orElse(null);
                if (player == null) return "cancel";
                players.add(player);
            }
            MobSnapshot.current.set(horse);
            var event = new com.destroystokyo.paper.event.entity.SkeletonHorseTrapEvent(horse, players);
            host.manager.callEvent(event);
            return event.isCancelled() ? "cancel" : "allow";
        } finally {
            MobSnapshot.current.remove();
            input.release();
        }
    }

    private static String combust(LiveHost host, CraftLightningStrike bolt, org.bukkit.entity.Entity victim) {
        var event = new EntityCombustByEntityEvent(bolt, victim, 8.0F);
        host.manager.callEvent(event);
        return event.isCancelled() ? "cancel" : "combust " + event.getDuration();
    }

    @SuppressWarnings("deprecation")
    static String dispatch(LiveHost host, Player player, int action, byte[] data, int length) {
        if (current.get() != null || MobSnapshot.current.get() != null || ConversionEvents.candidate.get() != null
            || !validLength(action, length) || length > data.length) return "cancel";
        var world = player == null ? LiveHost.captured(host).world : player.getWorld();
        var input = ByteBuffer.wrap(data, 0, length);
        var bolt = read(host, world, input, action != 124);
        current.set(bolt);
        try {
            if (action == 124) {
                int flag = input.get();
                if (flag < 0 || flag > 3) return "cancel";
                doReturn(flag >= 2).when(bolt).isEffect();
                var event = new LightningStrikeEvent(world, bolt,
                    flag == 0 ? LightningStrikeEvent.Cause.COMMAND
                        : flag == 2 ? LightningStrikeEvent.Cause.TRAP : LightningStrikeEvent.Cause.WEATHER);
                host.manager.callEvent(event);
                return event.isCancelled() ? "cancel" : "allow";
            }
            if (action == 240) return fixture(host, bolt, input);
            if (action == 134) return item(host, bolt, input);
            if (action == 129) return player == null || !host.ownsEntity(player) ? "cancel" : combust(host, bolt, player);
            if (action == 128) return EnvironmentEvents.change(host, bolt, input);
            if (action == 127) {
                int x = input.getInt(), y = input.getInt(), z = input.getInt();
                if (!host.owns(world, x >> 4, z >> 4) || y < world.getMinHeight() || y >= world.getMaxHeight())
                    return "cancel";
                var block = world.getBlockAt(x, y, z);
                if (!block.getType().isAir()) return "cancel";
                var ignite = new BlockIgniteEvent(block, BlockIgniteEvent.IgniteCause.LIGHTNING, bolt);
                host.manager.callEvent(ignite);
                return ignite.isCancelled() ? "cancel" : "allow";
            }
            var bytes = new FriendlyByteBuf(Unpooled.wrappedBuffer(input));
            try {
                var victim = MobSnapshot.read(host, bytes.readInt(), bytes, 0, null, null, world);
                if (action == 125) {
                    MobSnapshot.current.set(victim);
                    return combust(host, bolt, victim);
                }
                var next = MobSnapshot.read(host, bytes.readInt(), bytes, 0,
                    CreatureSpawnEvent.SpawnReason.LIGHTNING, null, world);
                if (victim instanceof org.bukkit.entity.Pig pig
                        && next instanceof org.bukkit.entity.PigZombie piglin) {
                    MobSnapshot.current.set(pig);
                    ConversionEvents.candidate.set(piglin);
                    var event = new org.bukkit.event.entity.PigZapEvent(pig, bolt, piglin);
                    host.manager.callEvent(event);
                    return event.isCancelled() ? "cancel" : "allow";
                }
                if (victim instanceof org.bukkit.entity.Villager
                        && next instanceof org.bukkit.entity.Witch) {
                    MobSnapshot.current.set(victim);
                    ConversionEvents.candidate.set(next);
                    var event = PaperExtraEvents.entityZap(host.manager, victim, bolt, next);
                    return event == null || !event.isCancelled() ? "allow" : "cancel";
                }
                return "cancel";
            } finally {
                ConversionEvents.candidate.remove();
                MobSnapshot.current.remove();
                bytes.release();
            }
        } finally {
            current.remove();
        }
    }

    private static String fixture(LiveHost host, CraftLightningStrike bolt, ByteBuffer input) {
        int action = input.get();
        float amount = input.getFloat();
        if (!Float.isFinite(amount)) return "cancel";
        var cause = LifeEvents.source("lightning_bolt").eventEntityDamager(bolt.getHandle());
        if (action == 3 || action == 4) {
            if (CrystalEvents.current.get() != null || input.remaining() != CrystalEvents.LENGTH) return "cancel";
            var crystal = CrystalEvents.read(host, bolt.getWorld(), input, true, false);
            CrystalEvents.current.set(crystal);
            try {
                if (action == 4) return combust(host, bolt, crystal);
                return org.bukkit.craftbukkit.event.CraftEventFactory.handleNonLivingEntityDamageEvent(
                    crystal.getHandle(), cause, amount, false) ? "cancel" : "allow";
            } finally {
                CrystalEvents.current.remove();
            }
        }
        if (action < 0 || action > 2 || BoatEvents.current.get() != null) return "cancel";
        int fire = input.getShort();
        var bytes = Unpooled.wrappedBuffer(input);
        try {
            var vehicle = BoatEvents.contact(host, bytes, fire);
            if (bytes.isReadable()) return "cancel";
            BoatEvents.current.set(vehicle);
            if (action == 0) return combust(host, bolt, vehicle);
            var source = new org.bukkit.craftbukkit.damage.CraftDamageSource(cause);
            if (action == 2) {
                var event = new org.bukkit.event.vehicle.VehicleDestroyEvent(vehicle, source, bolt);
                host.manager.callEvent(event);
                return event.isCancelled() ? "cancel" : "allow";
            }
            var event = new org.bukkit.event.vehicle.VehicleDamageEvent(vehicle, source, bolt, amount);
            host.manager.callEvent(event);
            return event.isCancelled() ? "cancel" : "damage " + (float) event.getDamage();
        } finally {
            BoatEvents.current.remove();
            bytes.release();
        }
    }

    private static String item(LiveHost host, CraftLightningStrike bolt, ByteBuffer input) {
        if (HopperEvents.current.get() != null) return "cancel";
        var bytes = new net.minecraft.network.RegistryFriendlyByteBuf(Unpooled.wrappedBuffer(input),
            org.bukkit.craftbukkit.CraftRegistry.getMinecraftRegistry());
        try {
            var world = bolt.getWorld();
            var item = new GroundItemView(bytes, world, true);
            var at = item.view.getLocation();
            at.checkFinite();
            if (bytes.isReadable() || item.view.getEntityId() == bolt.getEntityId()
                || !host.owns(world, at.getBlockX() >> 4, at.getBlockZ() >> 4)) return "cancel";
            var handle = item.damageHandle();
            HopperEvents.current.set(item.view);
            var source = LifeEvents.source("lightning_bolt").eventEntityDamager(bolt.getHandle());
            // ItemEntity checks only cancellation or zero damage, then subtracts the original amount.
            boolean veto = org.bukkit.craftbukkit.event.CraftEventFactory.handleNonLivingEntityDamageEvent(handle, source, 5.0);
            return veto || item.change() != 0 ? "cancel" : "allow";
        } finally {
            HopperEvents.current.remove();
            bytes.release();
        }
    }

    static boolean handles(String name) {
        return switch (name) {
            case "getFlashes", "setFlashes", "getFlashCount", "setFlashCount", "getLifeTicks", "setLifeTicks",
                "getCausingPlayer", "getCausingEntity", "setCausingPlayer" -> true;
            default -> false;
        };
    }

    private static boolean published(LightningStrike bolt) {
        var level = RustWorld.liveLevel(bolt.getWorld());
        if (level == null) return false;
        var fields = level.entityFields(bolt, RustApiBridge.PersistentHolder.LIGHTNING);
        return fields != null && fields.getIntOr("Published", 0) == 1;
    }

    static Object property(LightningStrike bolt, String name, Object[] args) {
        var level = RustWorld.liveLevel(bolt.getWorld());
        if (level == null) throw new IllegalStateException("Lightning requires a mounted world");
        var kind = RustApiBridge.PersistentHolder.LIGHTNING;
        if (name.startsWith("set")) {
            var edit = new CompoundTag();
            switch (name) {
                case "setLifeTicks" -> edit.putInt("Life", (int) args[0]);
                case "setFlashes", "setFlashCount" -> {
                    int flashes = (int) args[0];
                    if (name.equals("setFlashCount") && flashes < 0)
                        throw new IllegalArgumentException("Negative flash count");
                    edit.putInt("Flashes", flashes);
                }
                case "setCausingPlayer" -> {
                    var player = (Player) args[0];
                    edit.putInt("Cause", player == null ? 0 : player.getEntityId());
                }
                default -> throw new IllegalArgumentException(name);
            }
            level.editEntityFields(bolt, kind, edit);
            return null;
        }
        var fields = level.entityFields(bolt, kind);
        if (fields == null) throw new IllegalStateException("Lightning is no longer available on this owner");
        return switch (name) {
            case "getLifeTicks" -> fields.getIntOr("Life", 0);
            case "getFlashes", "getFlashCount" -> fields.getIntOr("Flashes", 0);
            case "getCausingPlayer", "getCausingEntity" -> {
                int id = fields.getIntOr("Cause", 0);
                yield id == 0 ? null : level.host().onlinePlayers().stream()
                    .filter(player -> player.getEntityId() == id).findFirst().orElse(null);
            }
            default -> throw new IllegalArgumentException(name);
        };
    }

    static CraftLightningStrike read(LiveHost host, World world, ByteBuffer input, boolean placed) {
        int id = input.getInt();
        var uuid = new UUID(input.getLong(), input.getLong());
        var at = new Location(world, input.getDouble(), input.getDouble(), input.getDouble());
        var velocity = new Vector(input.getDouble(), input.getDouble(), input.getDouble());
        at.setYaw(input.getFloat());
        at.setPitch(input.getFloat());
        at.checkFinite();
        velocity.checkFinite();
        if (id <= 0 || current.get() != null || !host.owns(world, at.getBlockX() >> 4, at.getBlockZ() >> 4))
            throw new IllegalArgumentException("Invalid lightning strike");
        var handle = mock(LightningBolt.class, withSettings().stubOnly());
        var bolt = mock(CraftLightningStrike.class, EntityAdapterDefaults.mockSettings().defaultAnswer(call ->
            handles(call.getMethod().getName())
                ? property((LightningStrike) call.getMock(), call.getMethod().getName(), call.getArguments())
                : EntityAdapterDefaults.mockDefault(call)));
        doReturn(bolt).when(handle).getBukkitEntity();
        doReturn(id).when(handle).getId();
        doReturn(uuid).when(handle).getUUID();
        doReturn(new net.minecraft.world.phys.Vec3(at.getX(), at.getY(), at.getZ())).when(handle).position();
        doReturn(handle).when(bolt).getHandle();
        doReturn(id).when(bolt).getEntityId();
        doReturn(uuid).when(bolt).getUniqueId();
        doReturn(world).when(bolt).getWorld();
        doReturn(EntityType.LIGHTNING_BOLT).when(bolt).getType();
        doAnswer(call -> at.clone()).when(bolt).getLocation();
        doAnswer(call -> velocity.clone()).when(bolt).getVelocity();
        doReturn(at.getX()).when(bolt).getX();
        doReturn(at.getY()).when(bolt).getY();
        doReturn(at.getZ()).when(bolt).getZ();
        doReturn(at.getYaw()).when(bolt).getYaw();
        doReturn(at.getPitch()).when(bolt).getPitch();
        doAnswer(call -> current.get() == bolt ? placed : published(bolt)).when(bolt).isValid();
        doAnswer(call -> bolt.isValid()).when(bolt).isInWorld();
        doAnswer(call -> current.get() != bolt && !published(bolt)).when(bolt).isDead();
        return bolt;
    }
}
