// Source-file template for tests/tick_parity.rs. The test inserts the complete
// ScheduledHandleTickState class and TickRegionScheduler rate code from Canvas.
import java.util.List;
import java.util.concurrent.ConcurrentLinkedQueue;
import java.util.concurrent.TimeUnit;
import java.util.function.Consumer;

class TickOracle {
    static final RegionizedServer.GlobalTickTickHandle handle = new RegionizedServer.GlobalTickTickHandle();
    static int packets;
    static String overload;

    public static void main(String[] steps) {
        var state = handle.getTickManager();
        for (String step : steps) {
            String[] args = step.split(" ");
            packets = 0;
            overload = "-";
            switch (args[0]) {
                case "config" -> {
                    GlobalConfiguration.getInstance().defaultTickRate = Float.parseFloat(args[1]);
                    System.out.println(TickRegionScheduler.getDefaultTickTimeNanos());
                }
                case "rate" -> {
                    try {
                        TickRegionScheduler.setTickRate(Float.parseFloat(args[1]));
                        System.out.println(TickRegionScheduler.getTimeBetweenTicks());
                    } catch (IllegalStateException invalid) {
                        System.out.println("invalid");
                    }
                }
                case "tick" -> {
                    handle.tick = Long.parseLong(args[1]);
                    for (int i = 4; i < args.length; i++) {
                        state.postAction(switch (args[i]) {
                            case "pause" -> new ScheduledHandleTickState.Action.Pause();
                            case "play" -> new ScheduledHandleTickState.Action.Play();
                            case "walk" -> new ScheduledHandleTickState.Action.StopSprinting();
                            default -> new ScheduledHandleTickState.Action.StartSprinting(Long.parseLong(args[i]));
                        });
                    }
                    long interval = state.tickStart(Long.parseLong(args[2]));
                    System.out.printf("%d %d %s %b %b %b %b %b%n", interval, packets, overload,
                        state.doesRunGameElements(), state.isSprinting(), state.isEntityFrozen(new Player()),
                        state.isEntityFrozen(new Entity(0)), state.isEntityFrozen(new Entity(1)));
                    state.tickEnd(Long.parseLong(args[3]));
                }
                default -> throw new IllegalArgumentException(step);
            }
        }
    }
}

class TickRegionScheduler {
    // INSERT_RATE

    static final Logger LOGGER = new Logger();
    static class Logger {
        void warn(String format, Object... args) { TickOracle.overload = args[args.length - 1].toString(); }
        void info(String format, Object... args) {}
    }

    static class RegionScheduleHandle {
        long tick;
        long getCurrentTick() { return tick; }
        final ScheduledHandleTickState state = new ScheduledHandleTickState(this);
        ScheduledHandleTickState getTickManager() { return state; }
        // Unused region-local overload log arguments for this global handle.
        RegionScheduleHandle region, world;
        Object getCenterChunk() { throw new AssertionError(); }
        RegionScheduleHandle dimension() { throw new AssertionError(); }
        RegionScheduleHandle identifier() { throw new AssertionError(); }
        String getPath() { throw new AssertionError(); }
    }
}

class RegionizedServer {
    static class GlobalTickTickHandle extends TickRegionScheduler.RegionScheduleHandle {}
}
class TickRegions {
    static class ConcreteRegionTickHandle extends TickRegionScheduler.RegionScheduleHandle {}
}
class GlobalConfiguration {
    static final GlobalConfiguration INSTANCE = new GlobalConfiguration();
    static GlobalConfiguration getInstance() { return INSTANCE; }
    final GlobalConfiguration regionScheduler = this;
    long overloadedLogMillis = 5000;
    float defaultTickRate;
}
class Util {
    static String formatNanosToLargestDecimalUnit(long nanos) { return Long.toString(nanos); }
}
class Entity {
    final int passengers;
    Entity(int passengers) { this.passengers = passengers; }
    int countPlayerPassengers() { return passengers; }
}
class Player extends Entity {
    Player() { super(0); }
}

// One connected player, with synchronous task delivery and a packet counter.
class MinecraftServer {
    static MinecraftServer getServer() { return new MinecraftServer(); }
    MinecraftServer getPlayerList() { return this; }
    List<ServerPlayer> getPlayers() { return List.of(new ServerPlayer()); }
}
class ServerPlayer extends Player {
    final ServerPlayer taskScheduler = this, connection = this, regionData = this;
    ServerPlayer getBukkitEntity() { return this; }
    void scheduleOrExecute(Consumer<ServerPlayer> task) { task.accept(this); }
    ServerPlayer level() { return this; }
    ServerPlayer getCurrentWorldData() { return this; }
    TickRegionScheduler.RegionScheduleHandle getRegionSchedulingHandle() { return TickOracle.handle; }
    void send(ClientboundTickingStatePacket packet) { TickOracle.packets++; }
}
record ClientboundTickingStatePacket(float rate, boolean frozen) {}

// INSERT_STATE
