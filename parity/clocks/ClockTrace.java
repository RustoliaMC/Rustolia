import com.mojang.serialization.Lifecycle;
import io.netty.buffer.Unpooled;
import io.papermc.paper.threadedregions.RegionizedServer;
import io.papermc.paper.threadedregions.TickRegionScheduler;
import java.io.DataOutputStream;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import java.util.concurrent.FutureTask;
import net.minecraft.SharedConstants;
import net.minecraft.core.Holder;
import net.minecraft.core.MappedRegistry;
import net.minecraft.core.RegistrationInfo;
import net.minecraft.core.RegistryAccess;
import net.minecraft.core.registries.Registries;
import net.minecraft.data.registries.VanillaRegistries;
import net.minecraft.nbt.CompoundTag;
import net.minecraft.nbt.NbtAccounter;
import net.minecraft.nbt.NbtIo;
import net.minecraft.nbt.NbtOps;
import net.minecraft.nbt.NbtUtils;
import net.minecraft.network.ProtocolInfo;
import net.minecraft.network.RegistryFriendlyByteBuf;
import net.minecraft.network.protocol.game.ClientGamePacketListener;
import net.minecraft.network.protocol.game.ClientboundSetTimePacket;
import net.minecraft.network.protocol.game.GameProtocols;
import net.minecraft.resources.RegistryOps;
import net.minecraft.server.Bootstrap;
import net.minecraft.server.commands.TimeCommand;
import net.minecraft.world.clock.*;
import net.minecraft.world.timeline.Timelines;

/** The real tick method checks global ownership. Run it on a Canvas runner
 * without starting a world, a tick loop or a listening server. */
public class ClockTrace {
    public static void main(String[] args) throws Exception {
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        var task = new FutureTask<Void>(() -> {
            trace(Path.of(args[0]));
            return null;
        });
        var thread = new TickRegionScheduler.TickThreadRunner(
            Thread.currentThread().getThreadGroup(), task, "Clock fixture");
        thread.currentTickingTask = RegionizedServer.getGlobalTickData();
        thread.start();
        thread.join();
        task.get();
    }

    private static void packet(DataOutputStream out, ProtocolInfo<ClientGamePacketListener> protocol,
                               ClientboundSetTimePacket value) throws Exception {
        var buffer = Unpooled.buffer();
        try {
            protocol.codec().encode(buffer, value);
            out.writeInt(buffer.readableBytes());
            buffer.getBytes(buffer.readerIndex(), out, buffer.readableBytes());
            if (!protocol.codec().decode(buffer).equals(value) || buffer.isReadable()) {
                throw new AssertionError("time packet round trip");
            }
        } finally {
            buffer.release();
        }
    }

    private static Path file(Path root) {
        return ServerClockManager.TYPE.id().withSuffix(".dat").resolveAgainst(root.resolve("data"));
    }

    private static void trace(Path root) throws Exception {
        var keys = new MappedRegistry<WorldClock>(Registries.WORLD_CLOCK, Lifecycle.stable());
        keys.register(WorldClocks.OVERWORLD, new WorldClock(), RegistrationInfo.BUILT_IN);
        keys.register(WorldClocks.THE_END, new WorldClock(), RegistrationInfo.BUILT_IN);
        var access = new RegistryAccess.ImmutableRegistryAccess(List.of(keys)).freeze();
        var protocol = GameProtocols.CLIENTBOUND_TEMPLATE.bind(RegistryFriendlyByteBuf.decorator(access));
        var ops = RegistryOps.create(NbtOps.INSTANCE, access);
        var loaded = NbtIo.readCompressed(file(root), NbtAccounter.uncompressedQuota());
        var states = PackedClockStates.CODEC.parse(ops, loaded.getCompoundOrEmpty("data")).getOrThrow().clocks();
        var overworld = keys.getOrThrow(WorldClocks.OVERWORLD);
        var end = keys.getOrThrow(WorldClocks.THE_END);
        if (!states.equals(Map.of(overworld, new ClockState(42424, 0.125F, 2.125F, false),
                                  end, new ClockState(-129, 0F, 1.25F, true)))) {
            throw new AssertionError("Rust saved states: " + states);
        }

        var timelines = VanillaRegistries.createWorldLookup().lookupOrThrow(Registries.TIMELINE);
        var day = timelines.getOrThrow(Timelines.OVERWORLD_DAY).value();
        var markers = new LinkedHashMap<String, ClockTimeMarker>();
        day.registerTimeMarkers((key, value) -> markers.put(key.identifier().toString(), value));
        var dayClock = new ServerClockManager.ServerClockInstance();
        var endClock = new ServerClockManager.ServerClockInstance();
        dayClock.loadFrom(states.get(overworld));
        endClock.loadFrom(states.get(end));
        ClockManager clocks = holder -> holder.is(WorldClocks.OVERWORLD) ? dayClock : endClock;
        var wrap = TimeCommand.class.getDeclaredMethod("wrapTime", long.class);
        wrap.setAccessible(true);
        long gameTime = 1;
        try (var out = new DataOutputStream(Files.newOutputStream(root.resolve("java.trace")))) {
            for (var row : Files.readAllLines(root.resolve("cases"))) {
                String[] fields = row.split(" ");
                long initial = Long.parseLong(fields[0]);
                float rate = Float.parseFloat(fields[1]);
                boolean paused = Boolean.parseBoolean(fields[2]);
                boolean advance = Boolean.parseBoolean(fields[3]);
                int steps = Integer.parseInt(fields[4]);
                dayClock.loadFrom(new ClockState(initial, 0F, rate, paused));
                for (int tick = 0; tick < steps; tick++) {
                    gameTime++;
                    if (advance) {
                        dayClock.tick();
                        endClock.tick();
                    }
                }
                long total = dayClock.totalTicks();
                out.writeLong(total);
                out.writeFloat(dayClock.partialTick());
                for (var key : List.of(Timelines.OVERWORLD_DAY, Timelines.MOON, Timelines.VILLAGER_SCHEDULE, Timelines.EARLY_GAME)) {
                    var timeline = timelines.getOrThrow(key).value();
                    out.writeLong(timeline.getCurrentTicks(clocks));
                    out.writeInt(timeline.getPeriodCount(clocks));
                }
                for (long value : new long[]{gameTime, total, day.getCurrentTicks(clocks), day.getPeriodCount(clocks)}) {
                    out.writeInt((int)wrap.invoke(null, value));
                }
                out.writeInt(markers.size());
                for (String key : markers.keySet().stream().sorted().toList()) {
                    var marker = markers.get(key);
                    out.writeUTF(key);
                    out.writeBoolean(marker.showInCommands());
                    out.writeBoolean(marker.occursAt(total));
                    out.writeLong(marker.getRepetitionCount(total));
                    out.writeLong(marker.resolveTimeToMoveTo(total));
                }
                var updates = new LinkedHashMap<Holder<WorldClock>, ClockNetworkState>();
                updates.put(overworld, dayClock.packNetworkState(advance));
                updates.put(end, endClock.packNetworkState(advance));
                packet(out, protocol, new ClientboundSetTimePacket(gameTime, updates));
                packet(out, protocol, new ClientboundSetTimePacket(gameTime, Map.of(overworld, updates.get(overworld))));
                packet(out, protocol, new ClientboundSetTimePacket(gameTime, Map.of()));
            }
        }
        var packed = new PackedClockStates(Map.of(overworld, dayClock.packState(), end, endClock.packState()));
        var tag = NbtUtils.addCurrentDataVersion(new CompoundTag());
        tag.put("data", PackedClockStates.CODEC.encodeStart(ops, packed).getOrThrow());
        var path = file(root.resolve("java"));
        Files.createDirectories(path.getParent());
        NbtIo.writeCompressed(tag, path);
    }
}
