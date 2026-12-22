import io.netty.buffer.Unpooled;
import java.lang.foreign.FunctionDescriptor;
import java.lang.foreign.Linker;
import java.lang.foreign.SymbolLookup;
import java.lang.invoke.MethodHandle;
import java.nio.ByteBuffer;
import java.nio.charset.StandardCharsets;
import net.minecraft.network.RegistryFriendlyByteBuf;
import net.minecraft.network.chat.ComponentSerialization;
import org.bukkit.craftbukkit.CraftRegistry;
import org.bukkit.boss.BarFlag;
import java.util.ArrayList;
import java.util.LinkedHashMap;
import java.util.LinkedHashSet;
import java.util.List;
import java.util.Set;
import java.util.UUID;
import net.minecraft.network.FriendlyByteBuf;
import net.minecraft.network.chat.Component;
import org.bukkit.Location;
import org.bukkit.Raid;
import org.bukkit.boss.BarColor;
import org.bukkit.boss.BarStyle;
import org.bukkit.boss.BossBar;
import org.bukkit.craftbukkit.util.CraftChatMessage;
import org.bukkit.entity.Player;
import org.bukkit.entity.Raider;
import org.bukkit.event.raid.RaidFinishEvent;
import org.bukkit.event.raid.RaidSpawnWaveEvent;
import org.bukkit.event.raid.RaidStopEvent;
import org.bukkit.event.raid.RaidTriggerEvent;

import static java.lang.foreign.ValueLayout.*;

/** Each mounted world owns the handles shared by registry lookups and event callbacks. */
final class RaidEvents {
    private static final ThreadLocal<List<Raider>> current = new ThreadLocal<>();

    static boolean owns(Object entity) {
        var roster = current.get();
        if (roster != null) for (var raider : roster) if (raider == entity) return true;
        return false;
    }

    private static LinkedHashMap<Integer, Raider> roster(LiveHost host, org.bukkit.World world, Raid raid, FriendlyByteBuf input) {
        var roster = new LinkedHashMap<Integer, Raider>();
        int count = input.readUnsignedShort();
        if (input.readableBytes() != count * (9 + MobSnapshot.LENGTH)) throw new IllegalStateException("Invalid raid roster");
        for (int n = 0; n < count; n++) {
            int wave = input.readInt();
            boolean captain = input.readBoolean();
            int actor = input.getInt(input.readerIndex());
            var mob = MobSnapshot.raider(host, input, world, method -> switch (method) {
                case "getRaid" -> raid;
                case "isPatrolLeader" -> captain;
                case "getWave" -> wave;
                case "isCanJoinRaid" -> true;
                case "getCelebrationSound" -> org.bukkit.Registry.SOUND_EVENT.get(
                    org.bukkit.NamespacedKey.minecraft("entity." + roster.get(actor).getType().getKey().getKey() + ".celebrate"));
                default -> throw new UnsupportedOperationException(method);
            });
            if (!(mob instanceof Raider raider) || roster.put(actor, raider) != null) throw new IllegalStateException("Invalid raid roster");
        }
        return roster;
    }

    static String dispatch(LiveHost host, Player player, byte[] data, int length) {
        if (current.get() != null) return "cancel";
        var world = LiveHost.captured(host).world;
        var input = new FriendlyByteBuf(Unpooled.wrappedBuffer(data, 0, length));
        try {
            int id = input.readInt();
            var center = new Location(world, input.readInt(), input.readInt(), input.readInt());
            if (!host.owns(world, center.getBlockX() >> 4, center.getBlockZ() >> 4)) return "cancel";
            // The event supplies the participants captured by the owner. All
            // mutable fields are read back from the controller through the handle.
            input.skipBytes(1 + 8 + 12);
            float health = input.readFloat();
            input.skipBytes(1 + 1 + 4 + 4);
            input.skipBytes(4 * input.readUnsignedShort());
            input.skipBytes(16 * input.readUnsignedShort());
            int action = input.readUnsignedByte();
            if (action > 3 || (action == 0) != (player != null) || !Float.isFinite(health)) return "cancel";
            int reason = action == 2 ? input.readUnsignedByte() : -1;
            int leader = action == 3 ? input.readInt() : -1;
            var participants = new LinkedHashSet<Integer>();
            if (action == 1 || action == 3) {
                for (int n = input.readUnsignedShort(); n > 0; n--) participants.add(input.readInt());
            }
            var raid = LiveHost.captured(host).raids.get(id);
            if (raid == null) return "cancel";
            var roster = roster(host, world, raid, input);
            eventRaid.set(raid);
            current.set(List.copyOf(roster.values()));
            switch (action) {
                case 0 -> {
                    if (!host.ownsEntity(player) || player.getWorld() != world) return "cancel";
                    var event = new RaidTriggerEvent(raid, world, player);
                    host.manager.callEvent(event);
                    if (event.isCancelled()) return "cancel";
                }
                case 1 -> {
                    var winners = new ArrayList<Player>();
                    for (var online : host.onlinePlayers()) {
                        if (participants.contains(online.getEntityId()) && online.getWorld() == world) winners.add(online);
                    }
                    host.manager.callEvent(new RaidFinishEvent(raid, world, winners));
                }
                case 2 -> {
                    var why = switch (reason) {
                        case 0 -> RaidStopEvent.Reason.PEACE;
                        case 1 -> RaidStopEvent.Reason.TIMEOUT;
                        case 2 -> RaidStopEvent.Reason.FINISHED;
                        case 3 -> RaidStopEvent.Reason.UNSPAWNABLE;
                        case 4 -> RaidStopEvent.Reason.NOT_IN_VILLAGE;
                        default -> throw new IllegalArgumentException("Invalid raid stop reason");
                    };
                    host.manager.callEvent(new RaidStopEvent(raid, world, why));
                }
                case 3 -> {
                    var patrol = roster.get(leader);
                    if (patrol == null || !roster.keySet().containsAll(participants)) return "cancel";
                    var wave = new ArrayList<Raider>();
                    for (int member : participants) wave.add(roster.get(member));
                    host.manager.callEvent(new RaidSpawnWaveEvent(raid, world, patrol, wave));
                }
            }
            return "allow";
        } finally {
            eventRaid.remove();
            current.remove();
            input.release();
        }
    }

    private static final ThreadLocal<Raid> eventRaid = new ThreadLocal<>();
    private final RustWorld level;
    private final int mode;
    private final MethodHandle read;
    private final ComponentWriter writer;
    // A pending trigger is only visible on its owner. A concurrent lookup on
    // another region must not evict the handle held by the event listener.
    private final java.util.Map<Integer, Handle> handles =
        new com.google.common.collect.MapMaker().weakValues().makeMap();

    RaidEvents(RustWorld level, SymbolLookup symbols, int dimension) {
        this.level = level;
        mode = 10 + dimension;
        read = symbols == null ? null : Linker.nativeLinker().downcallHandle(
            symbols.findOrThrow("rustolia_live_client_info"), FunctionDescriptor.of(JAVA_LONG, JAVA_INT, JAVA_INT, JAVA_INT));
        writer = symbols == null ? null : new ComponentWriter(symbols, "rustolia_live_custom_payload", 1024 * 1024);
    }

    private ByteBuffer read(int id) {
        if (read == null) return ByteBuffer.allocate(0);
        try {
            int size = Math.toIntExact((long) read.invokeExact(id, mode, -1));
            if (size < 0) throw new IllegalStateException("Raid is no longer available on this owner");
            var data = ByteBuffer.allocate(Math.ceilDiv(size, 8) * 8);
            for (int i = 0; i < size; i += 8) data.putLong((long) read.invokeExact(id, mode, i));
            return data.flip().limit(size);
        } catch (Throwable error) {
            throw new IllegalStateException(error);
        }
    }

    private synchronized LinkedHashMap<Integer, Handle> refresh() {
        var index = read(0);
        var live = new LinkedHashMap<Integer, Handle>();
        while (index.hasRemaining()) {
            int id = index.getInt();
            var handle = handles.computeIfAbsent(id, Handle::new);
            handle.center = new Location(level.world, index.getInt(), index.getInt(), index.getInt());
            handle.active = index.get() != 0;
            live.put(id, handle);
        }
        return live;
    }

    synchronized Raid get(int id) {
        var handle = refresh().get(id);
        return handle == null ? null : handle.raid;
    }

    synchronized List<Raid> list() {
        var raids = new ArrayList<Raid>();
        for (var handle : refresh().values()) raids.add(handle.raid);
        return raids;
    }

    synchronized Raid nearest(Location origin, int radius) {
        if (origin == null || radius < 0) throw new IllegalArgumentException("Invalid raid search");
        double distance = (double) radius * radius;
        Raid nearest = null;
        for (var handle : refresh().values()) {
            if (!handle.active) continue;
            var center = handle.center;
            double x = center.getX() - origin.getBlockX(), y = center.getY() - origin.getBlockY();
            double z = center.getZ() - origin.getBlockZ();
            double d = x * x + y * y + z * z;
            if (d < distance) {
                nearest = handle.raid;
                distance = d;
            }
        }
        return nearest;
    }

    private static final class State {
        final boolean started, visible;
        final long ticks;
        final int omen, groups, waves, remaining, flags;
        final float health, progress;
        final Raid.RaidStatus status;
        final BarColor color;
        final BarStyle style;
        final String customTitle;
        final Set<Integer> viewers = new LinkedHashSet<>();
        final Set<UUID> heroes = new LinkedHashSet<>();
        final byte[] persistent;
        final ByteBuffer members;

        State(ByteBuffer data) {
            started = data.get() != 0;
            ticks = data.getLong();
            omen = data.getInt();
            groups = data.getInt();
            waves = data.getInt();
            health = data.getFloat();
            status = Raid.RaidStatus.values()[data.get()];
            visible = data.get() != 0;
            progress = data.getFloat();
            remaining = data.getInt();
            color = BarColor.values()[data.get()];
            style = BarStyle.values()[data.get()];
            flags = data.get();
            int length = data.getInt();
            customTitle = length < 0 ? null : StandardCharsets.UTF_8.decode(data.slice(data.position(), length)).toString();
            if (length >= 0) data.position(data.position() + length);
            for (int n = Short.toUnsignedInt(data.getShort()); n > 0; n--) viewers.add(data.getInt());
            for (int n = Short.toUnsignedInt(data.getShort()); n > 0; n--) heroes.add(new UUID(data.getLong(), data.getLong()));
            persistent = new byte[data.getInt()];
            data.get(persistent);
            members = data.slice();
        }

        String title() {
            if (customTitle != null) return customTitle;
            var title = switch (status) {
                case VICTORY -> Component.translatable("event.minecraft.raid.victory.full");
                case LOSS -> Component.translatable("event.minecraft.raid.defeat.full");
                default -> Component.translatable("event.minecraft.raid");
            };
            if (status == Raid.RaidStatus.ONGOING && (remaining == 1 || remaining == 2)) {
                title.append(" - ").append(Component.translatable("event.minecraft.raid.raiders_remaining", remaining));
            }
            return CraftChatMessage.fromComponent(title);
        }
    }

    private final class Handle {
        final int id;
        final Raid raid;
        final BossBar bar;
        final LivePersistentData persistent;
        volatile Location center;
        boolean active;

        Handle(int id) {
            this.id = id;
            bar = RustWorld.adapter(BossBar.class, (proxy, method, args) -> boss(method.getName(), args));
            raid = RustWorld.adapter(Raid.class, (proxy, method, args) -> invoke(method.getName(), args));
            persistent = new LivePersistentData(() -> LivePersistentData.decode(state().persistent),
                value -> edit(11, LivePersistentData.encode(value)));
        }

        State state() { return new State(read(id)); }

        Void edit(int op, int value) { return edit(op, ByteBuffer.allocate(4).putInt(value).array()); }

        Void edit(int op, byte[] body) {
            var data = ByteBuffer.allocate(5 + body.length).putInt(0).put((byte) op).put(body);
            if (!writer.sendBytes(id, mode, data)) throw new IllegalStateException("Raid edit rejected by owner");
            return null;
        }

        Object invoke(String method, Object[] args) {
            return switch (method) {
                case "getId" -> id;
                case "getLocation" -> { refresh(); yield center.clone(); }
                case "getBossBar" -> bar;
                case "getPersistentDataContainer", "getPersistentDataView" -> persistent;
                case "isStarted" -> state().started;
                case "getActiveTicks" -> state().ticks;
                case "getBadOmenLevel" -> state().omen;
                case "getSpawnedGroups" -> state().groups;
                case "getTotalWaves" -> state().waves;
                case "getTotalGroups" -> {
                    var data = state();
                    yield data.waves + (data.omen > 1 ? 1 : 0);
                }
                case "getTotalHealth" -> state().health;
                case "getStatus" -> get(id) == null ? Raid.RaidStatus.STOPPED : state().status;
                case "getHeroes" -> Set.copyOf(state().heroes);
                case "getRaiders" -> {
                    if (eventRaid.get() == raid) yield current.get();
                    var input = new FriendlyByteBuf(Unpooled.wrappedBuffer(state().members));
                    try { yield List.copyOf(roster(level.host(), level.world, raid, input).values()); }
                    finally { input.release(); }
                }
                case "setBadOmenLevel" -> {
                    int omen = (int) args[0];
                    if (omen < 0 || omen > 5) throw new IllegalArgumentException("Invalid bad omen level");
                    yield edit(0, omen);
                }
                case "setTotalWaves" -> {
                    int waves = (int) args[0];
                    if (waves < 1 || waves > 7 || waves < state().groups) throw new IllegalArgumentException("Invalid total waves");
                    yield edit(1, waves);
                }
                default -> throw new UnsupportedOperationException(method);
            };
        }

        Void title(String value) {
            var text = value == null ? "" : value;
            var out = new RegistryFriendlyByteBuf(Unpooled.buffer(), CraftRegistry.getMinecraftRegistry());
            try {
                byte[] label = text.getBytes(StandardCharsets.UTF_8);
                out.writeInt(label.length);
                out.writeBytes(label);
                ComponentSerialization.TRUSTED_STREAM_CODEC.encode(out, CraftChatMessage.fromString(text, true)[0]);
                var bytes = new byte[out.readableBytes()];
                out.readBytes(bytes);
                return edit(2, bytes);
            } finally {
                out.release();
            }
        }

        Object boss(String method, Object[] args) {
            return switch (method) {
                case "getTitle" -> state().title();
                case "getProgress" -> (double) state().progress;
                case "getColor" -> state().color;
                case "getStyle" -> state().style;
                case "getPlayers" -> {
                    var viewers = state().viewers;
                    yield level.world.getPlayers().stream().filter(p -> viewers.contains(p.getEntityId())).toList();
                }
                case "hasFlag" -> (state().flags & (1 << ((BarFlag) args[0]).ordinal())) != 0;
                case "isVisible" -> state().visible;
                case "setTitle" -> title((String) args[0]);
                case "setProgress" -> {
                    double progress = (double) args[0];
                    if (!(progress >= 0 && progress <= 1)) throw new IllegalArgumentException("Invalid progress");
                    yield edit(3, Float.floatToIntBits((float) progress));
                }
                case "setColor" -> edit(4, ((BarColor) args[0]).ordinal());
                case "setStyle" -> edit(5, ((BarStyle) args[0]).ordinal());
                case "addFlag", "removeFlag" -> {
                    int mask = 1 << ((BarFlag) args[0]).ordinal();
                    yield edit(6, method.equals("addFlag") ? state().flags | mask : state().flags & ~mask);
                }
                case "setVisible" -> edit(7, (boolean) args[0] ? 1 : 0);
                case "show" -> edit(7, 1);
                case "hide" -> edit(7, 0);
                case "addPlayer", "removePlayer" -> {
                    var player = (Player) args[0];
                    if (player == null || (method.equals("addPlayer") && (!player.isConnected() || player.getWorld() != level.world)))
                        throw new IllegalArgumentException("Invalid raid viewer");
                    yield edit(method.equals("addPlayer") ? 8 : 9, player.getEntityId());
                }
                case "removeAll" -> edit(10, new byte[0]);
                default -> throw new UnsupportedOperationException(method);
            };
        }
    }
}
