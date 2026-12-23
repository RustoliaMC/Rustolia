import com.google.common.base.Preconditions;
import io.netty.buffer.Unpooled;
import java.nio.ByteBuffer;
import java.util.ArrayList;
import java.util.function.IntFunction;
import net.minecraft.network.RegistryFriendlyByteBuf;
import org.bukkit.Location;
import org.bukkit.craftbukkit.CraftRegistry;
import org.bukkit.entity.Entity;
import org.bukkit.entity.EntityType;
import org.bukkit.entity.FishHook;
import org.bukkit.entity.Player;
import org.bukkit.event.entity.ProjectileHitEvent;
import org.bukkit.event.entity.ProjectileLaunchEvent;
import org.bukkit.event.player.PlayerFishEvent;
import org.bukkit.event.player.PlayerFishEvent.State;
import org.bukkit.inventory.EquipmentSlot;
import org.bukkit.util.Vector;

/** The hook is pending during the two cast events and live during retrieval. */
final class FishingEvents {
    static final ThreadLocal<FishHook> current = new ThreadLocal<>();
    private record Preview(FishHook hook, FishHook view) {}
    private static final ThreadLocal<Preview> snapshot = new ThreadLocal<>();

    static FishHook eventView(Object hook) {
        var preview = snapshot.get();
        return preview != null && preview.hook() == hook ? preview.view() : null;
    }

    private static boolean previewActive(Object proxy) {
        var preview = snapshot.get();
        return preview != null && preview.view() == proxy;
    }

    static Object invoke(FishHook view, java.lang.reflect.Method method, Object[] args) throws Throwable {
        try {
            return method.invoke(view, args);
        } catch (java.lang.reflect.InvocationTargetException failure) {
            throw failure.getCause();
        }
    }

    static String dispatch(LiveHost host, Player player, byte[] data, int length) {
        if (!host.ownsEntity(player)) return "cancel";
        var previousHook = current.get();
        var previousPreview = snapshot.get();
        var previousMob = MobSnapshot.current.get();
        var previousItem = HopperEvents.current.get();
        if (previousHook == null && (previousMob != null || previousItem != null)) return "cancel";
        var input = new RegistryFriendlyByteBuf(Unpooled.wrappedBuffer(data, 0, length), CraftRegistry.getMinecraftRegistry());
        try {
            int id = input.readInt();
            var uuid = input.readUUID();
            if (previousHook != null && previousHook.getEntityId() != id) return "cancel";
            MobSnapshot.current.remove();
            HopperEvents.current.remove();
            var world = player.getWorld();
            var at = new Location(world, input.readDouble(), input.readDouble(), input.readDouble());
            var motion = new Vector(input.readDouble(), input.readDouble(), input.readDouble());
            at.setYaw(input.readFloat());
            at.setPitch(input.readFloat());
            at.checkFinite();
            motion.checkFinite();
            int hand = input.readUnsignedByte(), flags = input.readUnsignedByte();
            int hookTarget = input.readInt();
            var settings = new HookSettings(hookTarget, flags, input.nioBuffer(input.readerIndex(), 48));
            input.skipBytes(48);
            int kind = input.readUnsignedByte();
            if (id <= 0 || hand > 2 || flags > 3 || kind > 13 || !host.owns(world, at.getBlockX() >> 4, at.getBlockZ() >> 4)
                || (hand == 2) != (kind >= 1 && kind <= 4 || kind >= 11)) return "cancel";
            var slot = hand == 2 ? null : hand == 0 ? EquipmentSlot.HAND : EquipmentSlot.OFF_HAND;
            int xp = kind == 5 ? input.readInt() : 0;
            var item = kind == 5 || kind == 8 || kind == 11 ? new GroundItemView(input, world, kind != 5) : null;
            Entity target;
            if (kind == 9 || kind == 12) {
                int value = input.readInt();
                target = host.onlinePlayers().stream().filter(p -> p.getEntityId() == value
                    && host.ownsEntity(p) && p.getWorld() == world).findFirst().orElse(null);
                if (target == null) return "cancel";
            } else if (kind == 10 || kind == 13) {
                var mob = MobSnapshot.read(host, input.readInt(), input, 0, null, null, world);
                if (mob.isDead()) return "cancel";
                MobSnapshot.current.set(mob);
                target = mob;
            } else {
                target = item == null ? null : item.view;
            }
            if (input.isReadable()) return "cancel";
            if (item != null) {
                var point = item.view.getLocation();
                point.checkFinite();
                if (!host.owns(world, point.getBlockX() >> 4, point.getBlockZ() >> 4)) return "cancel";
                HopperEvents.current.set(item.view);
            }
            var level = RustWorld.liveLevel(world);
            var preview = RustWorld.adapter(FishHook.class, (proxy, method, args) -> {
                return switch (method.getName()) {
                    case "getEntityId" -> id;
                    case "getUniqueId" -> uuid;
                    case "getType" -> EntityType.FISHING_BOBBER;
                    case "getShooter" -> player;
                    case "getOwnerUniqueId" -> player.getUniqueId();
                    case "getWorld" -> world;
                    case "getX" -> at.getX();
                    case "getY" -> at.getY();
                    case "getZ" -> at.getZ();
                    case "getYaw" -> at.getYaw();
                    case "getPitch" -> at.getPitch();
                    case "getLocation" -> {
                        if (args == null) yield at.clone();
                        var loc = (Location) args[0];
                        if (loc == null) yield null;
                        loc.setWorld(world);
                        loc.setYaw(at.getYaw());
                        loc.setPitch(at.getPitch());
                        yield loc.set(at.getX(), at.getY(), at.getZ());
                    }
                    case "getVelocity" -> motion.clone();
                    case "isInWorld", "isValid" -> kind >= 2 && previewActive(proxy) && !settings.retrieved;
                    case "isDead" -> !previewActive(proxy) || settings.retrieved;
                    case "retrieve" -> {
                        var requested = args[0];
                        Preconditions.checkArgument(requested == EquipmentSlot.HAND || requested == EquipmentSlot.OFF_HAND,
                            "Equipment slot must be HAND or OFF_HAND");
                        Preconditions.checkState(level != null && previewActive(proxy), "Fishing hook is no longer available");
                        int status = level.retrieveFishingDuringEvent(id,
                            "event_retrieve " + (requested == EquipmentSlot.HAND ? 0 : 1)
                                + (settings.changed ? " " + settings.edits() : ""));
                        Preconditions.checkState(status > 0, "Fishing hook owner must hold a fishing rod in the requested slot");
                        if (status >= 2) settings.refreshAfterRetrieval(level.fishingState(id));
                        if (status >= 3) settings.retrieved = true;
                        yield Math.max(0, status - 3);
                    }
                    default -> {
                        if (!HookSettings.supports(method.getName())) yield EntityAdapterDefaults.read(proxy, method, args);
                        if (!previewActive(proxy)) throw new IllegalStateException("Fishing hook is no longer available");
                        yield settings.access(method.getName(), args, world, entity ->
                            target != null && target.getEntityId() == entity ? target
                                : level == null ? null : level.fishingEntity(entity));
                    }
                };
            });
            var hook = level == null ? preview : level.fishingHook(id, uuid, at, motion);
            current.set(hook);
            snapshot.set(new Preview(hook, preview));
            if (kind >= 11) {
                var hit = new ProjectileHitEvent(hook, target, null, null);
                host.manager.callEvent(hit);
                return settings.reply(!hit.isCancelled() && (item == null || item.change() == 0), 0);
            }
            if (kind == 1) {
                var launch = new ProjectileLaunchEvent(hook);
                host.manager.callEvent(launch);
                return settings.reply(!launch.isCancelled(), 0);
            }
            var state = switch (kind) {
                case 0 -> State.FISHING;
                case 2 -> State.LURED;
                case 3 -> State.BITE;
                case 4 -> State.FAILED_ATTEMPT;
                case 5 -> State.CAUGHT_FISH;
                case 6 -> State.IN_GROUND;
                case 7 -> State.REEL_IN;
                case 8, 9, 10 -> State.CAUGHT_ENTITY;
                default -> throw new IllegalArgumentException("Unexpected fishing phase");
            };
            var event = new PlayerFishEvent(player, target, hook, slot, state);
            event.setExpToDrop(xp);
            host.manager.callEvent(event);
            // FAILED_ATTEMPT is only a notification in FishingHook.
            boolean allowed = kind == 4 || !event.isCancelled() && (item == null || item.change() == 0);
            return settings.reply(allowed, kind == 5 ? event.getExpToDrop() : 0);
        } finally {
            current.set(previousHook);
            snapshot.set(previousPreview);
            MobSnapshot.current.set(previousMob);
            HopperEvents.current.set(previousItem);
            input.release();
        }
    }
    static final class HookSettings {
        private static final int WAIT = 0, BITE = 1, MIN_WAIT = 2, MAX_WAIT = 3, MIN_LURE = 4, MAX_LURE = 5,
            MIN_ANGLE = 6, MAX_ANGLE = 7, DISTANCE = 8, INFLUENCES = 9, CHANCE_HIGH = 10, CHANCE_LOW = 11;

        final int flags;
        final int[] values = new int[12];
        final ArrayList<Integer> pulls = new ArrayList<>();
        int target, targetEdit = -1, transition;
        boolean changed, retrieved;
        Entity replacement;

        HookSettings(int target, int flags, ByteBuffer input) {
            this.target = target;
            this.flags = flags;
            for (int i = 0; i < values.length; i++) values[i] = input.getInt();
        }

        static HookSettings pending() {
            var defaults = ByteBuffer.allocate(48);
            for (int value : new int[] {0, 0, 100, 600, 20, 80, 0, Float.floatToIntBits(360),
                    Float.floatToIntBits(32), 7, (int) (Double.doubleToLongBits(-1) >>> 32), 0}) {
                defaults.putInt(value);
            }
            return new HookSettings(0, 1, defaults.flip());
        }

        static boolean supports(String name) {
            return switch (name) {
                case "getWaitTime", "setWaitTime", "getTimeUntilBite", "setTimeUntilBite",
                    "getMinWaitTime", "getMaxWaitTime", "setMinWaitTime", "setMaxWaitTime",
                    "getMinLureTime", "getMaxLureTime", "setMinLureTime", "setMaxLureTime", "setLureTime",
                    "getMinLureAngle", "getMaxLureAngle", "setMinLureAngle", "setMaxLureAngle", "setLureAngle",
                    "getMaxFishHookDistance", "setMaxFishHookDistance", "getApplyLure", "setApplyLure",
                    "isRainInfluenced", "setRainInfluenced", "isSkyInfluenced", "setSkyInfluenced",
                    "getBiteChance", "setBiteChance", "isInOpenWater", "getState", "getHookedEntity",
                    "setHookedEntity", "pullHookedEntity", "resetFishingState" -> true;
                default -> false;
            };
        }

        private void set(int field, int value) {
            values[field] = value;
            changed = true;
        }

        private void range(int field, int min, int max) {
            Preconditions.checkArgument(min >= 0 && min <= max, "Invalid fishing timer range");
            set(field, min);
            set(field + 1, max);
        }

        private void angles(float min, float max) {
            Preconditions.checkArgument(Float.isFinite(min) && Float.isFinite(max) && min <= max, "Invalid lure angle range");
            set(MIN_ANGLE, Float.floatToIntBits(min));
            set(MAX_ANGLE, Float.floatToIntBits(max));
        }

        private void influence(int mask, boolean enabled) {
            set(INFLUENCES, enabled ? values[INFLUENCES] | mask : values[INFLUENCES] & ~mask);
        }

        Object access(String name, Object[] args, org.bukkit.World world, IntFunction<Entity> entity) {
            return switch (name) {
                case "getWaitTime" -> values[WAIT];
                case "getTimeUntilBite" -> values[BITE];
                case "getMinWaitTime" -> values[MIN_WAIT];
                case "getMaxWaitTime" -> values[MAX_WAIT];
                case "getMinLureTime" -> values[MIN_LURE];
                case "getMaxLureTime" -> values[MAX_LURE];
                case "getMinLureAngle" -> Float.intBitsToFloat(values[MIN_ANGLE]);
                case "getMaxLureAngle" -> Float.intBitsToFloat(values[MAX_ANGLE]);
                case "getMaxFishHookDistance" -> Float.intBitsToFloat(values[DISTANCE]);
                case "getApplyLure" -> (values[INFLUENCES] & 1) != 0;
                case "isRainInfluenced" -> (values[INFLUENCES] & 2) != 0;
                case "isSkyInfluenced" -> (values[INFLUENCES] & 4) != 0;
                case "getBiteChance" -> {
                    double chance = Double.longBitsToDouble(((long) values[CHANCE_HIGH] << 32)
                        | Integer.toUnsignedLong(values[CHANCE_LOW]));
                    yield chance >= 0 ? chance : 1.0 / (world.hasStorm() ? 300 : 500);
                }
                case "isInOpenWater" -> (flags & 1) != 0;
                case "getState" -> target != 0 ? FishHook.HookState.HOOKED_ENTITY
                    : (flags & 2) != 0 ? FishHook.HookState.BOBBING : FishHook.HookState.UNHOOKED;
                case "getHookedEntity" -> target == 0 ? null : replacement == null ? entity.apply(target) : replacement;
                case "setWaitTime" -> {
                    if (args.length == 2) range(MIN_WAIT, (int) args[0], (int) args[1]);
                    else {
                        if (transition == 1) transition = 0;
                        set(WAIT, (int) args[0]);
                    }
                    yield null;
                }
                case "setTimeUntilBite" -> {
                    int ticks = (int) args[0];
                    Preconditions.checkArgument(ticks >= 1, "Time until bite must be at least 1");
                    if (values[BITE] <= 0 || values[WAIT] > 0) {
                        transition = 2;
                        set(WAIT, 0);
                    }
                    set(BITE, ticks);
                    yield null;
                }
                case "setMinWaitTime" -> { range(MIN_WAIT, (int) args[0], values[MAX_WAIT]); yield null; }
                case "setMaxWaitTime" -> { range(MIN_WAIT, values[MIN_WAIT], (int) args[0]); yield null; }
                case "setMinLureTime" -> { range(MIN_LURE, (int) args[0], values[MAX_LURE]); yield null; }
                case "setMaxLureTime" -> { range(MIN_LURE, values[MIN_LURE], (int) args[0]); yield null; }
                case "setLureTime" -> { range(MIN_LURE, (int) args[0], (int) args[1]); yield null; }
                case "setMinLureAngle" -> { angles((float) args[0], Float.intBitsToFloat(values[MAX_ANGLE])); yield null; }
                case "setMaxLureAngle" -> { angles(Float.intBitsToFloat(values[MIN_ANGLE]), (float) args[0]); yield null; }
                case "setLureAngle" -> { angles((float) args[0], (float) args[1]); yield null; }
                case "setMaxFishHookDistance" -> {
                    float distance = (float) args[0];
                    Preconditions.checkArgument(Float.isFinite(distance) && distance > 0, "Invalid hook distance");
                    set(DISTANCE, Float.floatToIntBits(distance));
                    yield null;
                }
                case "setApplyLure" -> { influence(1, (boolean) args[0]); yield null; }
                case "setRainInfluenced" -> { influence(2, (boolean) args[0]); yield null; }
                case "setSkyInfluenced" -> { influence(4, (boolean) args[0]); yield null; }
                case "setBiteChance" -> {
                    double chance = (double) args[0];
                    Preconditions.checkArgument(chance >= 0 && chance <= 1, "Invalid bite chance");
                    long bits = Double.doubleToLongBits(chance);
                    set(CHANCE_HIGH, (int) (bits >>> 32));
                    set(CHANCE_LOW, (int) bits);
                    yield null;
                }
                case "setHookedEntity" -> {
                    var selected = (Entity) args[0];
                    Preconditions.checkArgument(selected == null || selected.getWorld() == world && selected.isValid(),
                        "Expected a live entity in the hook's world");
                    replacement = selected;
                    target = selected == null ? 0 : selected.getEntityId();
                    targetEdit = target;
                    changed = true;
                    yield null;
                }
                case "pullHookedEntity" -> {
                    if (target == 0) yield false;
                    if (pulls.size() == 32) throw new IllegalStateException("Too many pulls in one fishing event");
                    pulls.add(target);
                    changed = true;
                    yield true;
                }
                case "resetFishingState" -> {
                    transition = 1;
                    set(WAIT, values[MIN_WAIT]);
                    set(BITE, 0);
                    yield null;
                }
                default -> throw new IllegalArgumentException(name);
            };
        }

        String reply(boolean allowed, int xp) {
            return (allowed ? "allow " : "cancel ") + xp + (changed ? " " + edits() : "");
        }

        void refreshAfterRetrieval(ByteBuffer state) {
            if (state != null) {
                state.getInt(); // Owner
                state.getInt(); // Open-water and bobbing flags
                target = state.getInt();
                if (replacement != null && replacement.getEntityId() != target) replacement = null;
                for (int i = 0; i < values.length; ++i) values[i] = state.getInt();
            }
            changed = false;
            targetEdit = -1;
            transition = 0;
            pulls.clear();
        }

        String edits() {
            var result = new StringBuilder().append(targetEdit).append(' ').append(transition);
            for (int value : values) result.append(' ').append(value);
            for (int pulled : pulls) result.append(' ').append(pulled);
            return result.toString();
        }
    }

}
