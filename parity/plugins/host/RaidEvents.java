import io.netty.buffer.Unpooled;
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

/** Immutable view of the raid at the region tick that issued the callback. */
final class RaidEvents {
    private static final ThreadLocal<List<Raider>> current = new ThreadLocal<>();

    static boolean owns(Object entity) {
        var roster = current.get();
        if (roster != null) for (var raider : roster) if (raider == entity) return true;
        return false;
    }

    private static BossBar bar(LiveHost host, FriendlyByteBuf input, org.bukkit.World world, Raid.RaidStatus status) {
        boolean visible = input.readBoolean();
        float progress = input.readFloat();
        int remaining = input.readInt();
        var subscribed = new LinkedHashSet<Integer>();
        for (int n = input.readUnsignedShort(); n > 0; n--) subscribed.add(input.readInt());
        var viewers = host.onlinePlayers().stream().filter(p -> subscribed.contains(p.getEntityId())
            && host.ownsEntity(p) && p.getWorld() == world).toList();
        var title = switch (status) {
            case VICTORY -> Component.translatable("event.minecraft.raid.victory.full");
            case LOSS -> Component.translatable("event.minecraft.raid.defeat.full");
            default -> Component.translatable("event.minecraft.raid");
        };
        if (status == Raid.RaidStatus.ONGOING && (remaining == 1 || remaining == 2)) {
            title.append(" - ").append(Component.translatable("event.minecraft.raid.raiders_remaining", remaining));
        }
        return RustWorld.adapter(BossBar.class, (proxy, method, args) -> switch (method.getName()) {
            case "getTitle" -> CraftChatMessage.fromComponent(title);
            case "getProgress" -> status == Raid.RaidStatus.VICTORY || !Float.isFinite(progress)
                ? 0.0D : Math.clamp((double) progress, 0.0D, 1.0D);
            case "getColor" -> BarColor.RED;
            case "getStyle" -> BarStyle.SEGMENTED_10;
            case "getPlayers" -> viewers;
            case "hasFlag" -> false;
            case "isVisible" -> visible;
            default -> throw new UnsupportedOperationException(method.toString());
        });
    }

    static String dispatch(LiveHost host, Player player, byte[] data, int length) {
        if (current.get() != null) return "cancel";
        var world = LiveHost.captured(host).world;
        var input = new FriendlyByteBuf(Unpooled.wrappedBuffer(data, 0, length));
        try {
            int id = input.readInt();
            var center = new Location(world, input.readInt(), input.readInt(), input.readInt());
            if (!host.owns(world, center.getBlockX() >> 4, center.getBlockZ() >> 4)) return "cancel";
            boolean started = input.readBoolean();
            long ticks = input.readLong();
            int omen = input.readInt(), groups = input.readInt(), waves = input.readInt();
            float health = input.readFloat();
            var status = switch (input.readUnsignedByte()) {
                case 0 -> Raid.RaidStatus.ONGOING;
                case 1 -> Raid.RaidStatus.VICTORY;
                case 2 -> Raid.RaidStatus.LOSS;
                case 3 -> Raid.RaidStatus.STOPPED;
                default -> throw new IllegalArgumentException("Invalid raid status");
            };
            var bar = bar(host, input, world, status);
            var heroes = new LinkedHashSet<UUID>();
            for (int n = input.readUnsignedShort(); n > 0; n--) heroes.add(input.readUUID());
            int action = input.readUnsignedByte();
            if (action > 3 || (action == 0) != (player != null) || !Float.isFinite(health)) return "cancel";
            int reason = action == 2 ? input.readUnsignedByte() : -1;
            int leader = action == 3 ? input.readInt() : -1;
            var participants = new LinkedHashSet<Integer>();
            if (action == 1 || action == 3) {
                for (int n = input.readUnsignedShort(); n > 0; n--) participants.add(input.readInt());
            }
            var roster = new LinkedHashMap<Integer, Raider>();
            var raid = RustWorld.adapter(Raid.class, (proxy, method, args) -> switch (method.getName()) {
                case "getId" -> id;
                case "getBossBar" -> bar;
                case "getLocation" -> center.clone();
                case "isStarted" -> started;
                case "getActiveTicks" -> ticks;
                case "getBadOmenLevel" -> omen;
                case "getSpawnedGroups" -> groups;
                case "getTotalWaves" -> waves;
                case "getTotalGroups" -> waves + (omen > 1 ? 1 : 0);
                case "getTotalHealth" -> health;
                case "getStatus" -> status;
                case "getHeroes" -> Set.copyOf(heroes);
                case "getRaiders" -> List.copyOf(roster.values());
                default -> throw new UnsupportedOperationException(method.toString());
            });
            int count = input.readUnsignedShort();
            if (input.readableBytes() != count * (9 + MobSnapshot.LENGTH)) return "cancel";
            for (int n = 0; n < count; n++) {
                int wave = input.readInt();
                boolean captain = input.readBoolean();
                int actor = input.getInt(input.readerIndex());
                var mob = MobSnapshot.animal(host, input, method -> switch (method) {
                    case "getRaid" -> raid;
                    case "isPatrolLeader" -> captain;
                    case "getWave" -> wave;
                    case "isCanJoinRaid" -> true;
                    case "getCelebrationSound" -> org.bukkit.Registry.SOUND_EVENT.get(
                        org.bukkit.NamespacedKey.minecraft("entity." + roster.get(actor).getType().getKey().getKey() + ".celebrate"));
                    default -> throw new UnsupportedOperationException(method);
                });
                if (!(mob instanceof Raider raider) || roster.put(actor, raider) != null) return "cancel";
            }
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
            current.remove();
            input.release();
        }
    }
}
