import ca.spottedleaf.common.util.DecimalFormats;
import com.google.gson.Gson;
import com.google.gson.JsonParseException;
import io.papermc.paper.threadedregions.commands.CommandUtil;
import java.util.Arrays;
import java.util.Comparator;
import java.util.List;
import java.util.Locale;
import java.util.Map;
import java.util.function.Supplier;
import net.kyori.adventure.text.Component;
import net.kyori.adventure.text.TextComponent;
import net.kyori.adventure.text.event.ClickEvent;
import net.kyori.adventure.text.event.HoverEvent;
import net.kyori.adventure.text.format.NamedTextColor;
import net.kyori.adventure.text.format.TextColor;
import net.kyori.adventure.text.format.TextDecoration;
import net.kyori.adventure.util.HSVLike;
import org.bukkit.command.Command;
import org.bukkit.command.CommandSender;
import org.bukkit.entity.Player;

final class CanvasTpsCommand extends Command {
    static final String PERMISSION = "bukkit.command.tps";
    static final TextColor HEADER = TextColor.color(79, 164, 240);
    static final TextColor PRIMARY = TextColor.color(48, 145, 237);
    static final TextColor SECONDARY = TextColor.color(104, 177, 240);
    static final TextColor INFORMATION = TextColor.color(145, 198, 243);
    static final TextColor LIST = TextColor.color(33, 97, 188);
    private static final Gson GSON = new Gson();
    private static final Comparator<LocatedRegion> HIGHEST_UTIL = Comparator
        .comparingDouble((LocatedRegion entry) -> entry.region().util_15s()).reversed()
        .thenComparingDouble(entry -> entry.region().tps_15s());

    record Health(String scheduler_type, int workers, double target_tps, int online_players, double load_rate,
                  double gen_rate, Global global, Phases phases, List<WorldHealth> worlds,
                  Map<String, PlayerRegion> player_regions) {
        Health {
            if (!(target_tps > 0.0) || !Float.isFinite((float) target_tps)
                    || (float) target_tps == 0.0f || global == null || worlds == null) {
                throw new IllegalArgumentException("Incomplete live health snapshot");
            }
            worlds = worlds.stream().sorted(Comparator.comparing(WorldHealth::name)).toList();
            player_regions = player_regions == null ? Map.of() : Map.copyOf(player_regions);
        }

        List<LocatedRegion> regions() {
            return worlds.stream().flatMap(world -> world.regions().stream()
                .map(region -> new LocatedRegion(world, region))).toList();
        }
    }

    record Global(Double tps_5s, double mspt_5s, double util_5s, Double tps_15s, double mspt_15s,
                  double util_15s, Double tps_1m, double mspt_1m, double util_1m, boolean sprinting) {
        double tps15s(double target) {
            return tps_15s == null ? target : tps_15s;
        }
    }

    record Phases(long ticks, long region_ticks, double avg_total_ms, double max_total_ms, double avg_region_tasks_ms,
                  double avg_players_ms, double avg_chunks_ms, double avg_entities_ms,
                  double avg_block_entities_ms, double avg_autosave_ms, double avg_jvm_bridge_ms,
                  int stream_q_fg, int stream_q_bg, int gen_fg, int gen_bg) {}

    record WorldHealth(String name, String dimension, List<Region> regions) {
        WorldHealth {
            if (name == null || dimension == null) throw new IllegalArgumentException("Incomplete world snapshot");
            regions = List.copyOf(regions);
        }
    }

    record Region(long id, int center_chunk_x, int center_chunk_z, double util_15s, double mspt_15s,
                  double tps_15s, double util_1m, double mspt_1m, double tps_1m, double mspt_min,
                  double mspt_p50, double mspt_p95, double mspt_max, long chunks, long players, long entities,
                  boolean sprinting) {}

    record PlayerRegion(String world, String dimension, long region_id) {}

    record LocatedRegion(WorldHealth world, Region region) {
        int x() { return (region.center_chunk_x() << 4) + 8; }
        int z() { return (region.center_chunk_z() << 4) + 8; }
        String label() { return "[w:'" + world.name() + "'," + x() + ",80," + z() + "]"; }
    }

    private final Supplier<String> healthJson;
    private final ProfilerCommand profiler;

    CanvasTpsCommand(Supplier<String> healthJson, ProfilerCommand profiler) {
        super("tps", "Reports information about server health.",
            "/<command> [server/region] [lowest regions to display]", List.of("bukkit:tps", "paper:tps", "canvas:tps"));
        setPermission(PERMISSION);
        this.healthJson = healthJson;
        this.profiler = profiler;
    }

    static Health readHealth(Supplier<String> source) {
        try {
            String json = source.get();
            return json == null ? null : GSON.fromJson(json, Health.class);
        } catch (JsonParseException | IllegalStateException | IllegalArgumentException error) {
            return null;
        }
    }

    @Override public boolean execute(CommandSender sender, String label, String[] args) {
        if (!testPermission(sender)) return true;
        String type = args.length == 0 ? "server" : args[0].toLowerCase(Locale.ROOT);
        switch (type) {
            case "profile" -> {
                return profiler.execute(sender, label, Arrays.copyOfRange(args, 1, args.length));
            }
            case "server" -> {
                int lowest = lowest(args.length > 1 ? args[1] : null, sender);
                if (lowest >= 0) {
                    var health = readHealth(healthJson);
                    if (health == null) error(sender, "Rustolia health snapshot unavailable");
                    else sender.sendMessage(serverReport(health, lowest));
                }
            }
            case "region" -> {
                if (!(sender instanceof Player player)) {
                    error(sender, "Cannot see current region information as console");
                    return true;
                }
                var health = readHealth(healthJson);
                if (health == null) {
                    error(sender, "Rustolia health snapshot unavailable");
                    return true;
                }
                var owner = health.player_regions().get(Integer.toString(player.getEntityId()));
                if (owner != null) {
                    for (var world : health.worlds()) {
                        if (!world.name().equals(owner.world()) || !world.dimension().equals(owner.dimension())) continue;
                        for (var region : world.regions()) {
                            if (region.id() != owner.region_id()) continue;
                            sender.sendMessage(regionReport(new LocatedRegion(world, region), health.target_tps()));
                            return true;
                        }
                    }
                }
                error(sender, "You are not in a region currently");
            }
            case "world" -> {
                if (args.length < 2) {
                    error(sender, "Usage: /tps world <worldName> [lowest]");
                    return true;
                }
                var health = readHealth(healthJson);
                if (health == null) {
                    error(sender, "Rustolia health snapshot unavailable");
                    return true;
                }
                // The click command supplies the count last. World names may contain spaces.
                String name = String.join(" ", Arrays.copyOfRange(args, 1, args.length));
                var world = findWorld(health, name);
                int lowest = 3;
                if (args.length > 2) {
                    String nameWithCountRemoved = name.substring(0, name.length() - args[args.length - 1].length() - 1);
                    var worldWithCount = findWorld(health, nameWithCountRemoved);
                    if (worldWithCount != null || world == null) {
                        world = worldWithCount;
                        name = nameWithCountRemoved;
                        lowest = lowest(args[args.length - 1], sender);
                    }
                }
                if (lowest < 0) return true;
                if (world == null) error(sender, "Unknown world '" + name + "'");
                else {
                    var selectedWorld = world;
                    sender.sendMessage(regionList(world.regions().stream()
                        .map(region -> new LocatedRegion(selectedWorld, region)).toList(),
                        lowest, " in " + world.name(), health.target_tps()));
                }
            }
            default -> error(sender, "Type '" + args[0] + "' must be one of: [server, region]");
        }
        return true;
    }

    private static WorldHealth findWorld(Health health, String name) {
        return health.worlds().stream().filter(world -> world.name().equals(name)).findFirst().orElse(null);
    }

    private static int lowest(String arg, CommandSender sender) {
        if (arg == null) return 3;
        try {
            return Math.max(0, Integer.parseInt(arg));
        } catch (NumberFormatException error) {
            error(sender, "Highest utilisation count '" + arg + "' must be an integer");
            return -1;
        }
    }

    @Override public List<String> tabComplete(CommandSender sender, String label, String[] args) {
        if (args.length == 1) return matching(List.of("server", "region", "profile"), args[0]);
        if (args.length == 2 && args[0].equalsIgnoreCase("server")) return matching(List.of("3", "5", "10"), args[1]);
        if (args.length >= 2 && args[0].equalsIgnoreCase("profile")) {
            return profiler.tabComplete(sender, label, Arrays.copyOfRange(args, 1, args.length));
        }
        return List.of();
    }

    static List<String> matching(List<String> options, String prefix) {
        return options.stream().filter(option -> option.regionMatches(true, 0, prefix, 0, prefix.length())).toList();
    }

    static void error(CommandSender sender, String message) {
        sender.sendMessage(Component.text(message, NamedTextColor.RED));
    }

    static TextComponent.Builder bullet(TextComponent.Builder out, String label) {
        return out.append(Component.text(" - ", LIST, TextDecoration.BOLD)).append(Component.text(label, PRIMARY));
    }

    static String two(double value) { return DecimalFormats.TWO_DECIMAL_PLACES.get().format(value); }
    static String percent(double fraction) { return DecimalFormats.ONE_DECIMAL_PLACES.get().format(fraction * 100.0); }
    static String count(long value) { return DecimalFormats.NO_DECIMAL_PLACES.get().format(value); }

    static Component serverReport(Health health, int lowest) {
        double target = health.target_tps();
        var out = Component.text().append(Component.text("Server Health Report\n", HEADER, TextDecoration.BOLD));
        bullet(out, "Online Players: ").append(Component.text(health.online_players() + "\n", INFORMATION));
        bullet(out, "Scheduler Type: ").append(Component.text(health.scheduler_type() + "\n", INFORMATION));
        bullet(out, "Worlds: ").append(Component.text(health.worlds().size() + "\n", INFORMATION));
        double capacity = Math.max(1, health.workers());
        double totalUtil = health.global().util_15s();
        for (var world : health.worlds()) {
            int size = world.regions().size();
            double util = world.regions().stream().mapToDouble(Region::util_15s).sum();
            double avgTps = world.regions().stream().mapToDouble(Region::tps_15s).average().orElse(target);
            totalUtil += util;
            out.append(Component.text()
                .append(Component.text("   - ", LIST, TextDecoration.BOLD))
                .append(Component.text(world.name(), INFORMATION))
                .append(Component.text(": ", PRIMARY))
                .append(Component.text(size + " region" + (size == 1 ? "" : "s"), SECONDARY))
                .append(Component.text(", ", PRIMARY))
                .append(Component.text(two(avgTps), tpsColour(avgTps, target)))
                .append(Component.text(" average TPS", SECONDARY))
                .append(Component.text(", ", PRIMARY))
                .append(Component.text(percent(util), utilColour(util / capacity, target)))
                .append(Component.text("/", PRIMARY))
                .append(Component.text(percent(capacity), INFORMATION))
                .append(Component.text("% util\n", PRIMARY))
                .hoverEvent(HoverEvent.showText(Component.text(
                    "Click to view highest utilizing regions for \"" + world.name() + "\"", SECONDARY)))
                .clickEvent(ClickEvent.runCommand("/tps world " + world.name() + " " + lowest))
                .build());
        }
        var regions = health.regions();
        bullet(out, "Total regions: ").append(Component.text(regions.size() + "\n", INFORMATION));
        bullet(out, "Utilisation: ").append(Component.text(percent(totalUtil), utilColour(totalUtil / capacity, target)))
            .append(Component.text("% / ", PRIMARY)).append(Component.text(percent(capacity), INFORMATION))
            .append(Component.text("%\n", PRIMARY));
        bullet(out, "Load rate: ").append(Component.text(two(health.load_rate()) + ", ", INFORMATION))
            .append(Component.text("Gen rate: ", PRIMARY)).append(Component.text(two(health.gen_rate()) + "\n", INFORMATION));

        double[] tps = regions.stream().mapToDouble(entry -> entry.region().tps_15s()).sorted().toArray();
        if (tps.length == 0) tps = new double[] {health.global().tps15s(target)};
        int mid = tps.length / 2;
        double median = tps.length % 2 == 0 ? (tps[mid - 1] + tps[mid]) / 2 : tps[mid];
        bullet(out, "Min/Median/Max TPS: ").append(Component.text(two(tps[0]), tpsColour(tps[0], target)))
            .append(Component.text("/", LIST)).append(Component.text(two(median), tpsColour(median, target)))
            .append(Component.text("/", LIST))
            .append(Component.text(two(tps[tps.length - 1]) + "\n", tpsColour(tps[tps.length - 1], target)));
        if (regions.isEmpty()) {
            var global = health.global();
            metrics(bullet(out, "Global Region: "), global.util_15s(), global.mspt_15s(),
                global.tps15s(target), target, global.sprinting());
        }
        return out.append(regionList(regions, lowest, "", target)).build();
    }

    private static Component regionList(List<LocatedRegion> regions, int lowest, String suffix, double target) {
        var shown = regions.stream().sorted(HIGHEST_UTIL).limit(lowest).toList();
        var out = Component.text().append(Component.text("Highest ", HEADER, TextDecoration.BOLD))
            .append(Component.text(shown.size(), INFORMATION, TextDecoration.BOLD))
            .append(Component.text(" utilisation regions" + suffix + "\n", HEADER, TextDecoration.BOLD))
            .append(Component.text(" Click to teleport\n", SECONDARY));
        for (int i = 0; i < shown.size(); ++i) {
            var entry = shown.get(i);
            var region = entry.region();
            var line = bullet(Component.text(), "Region around block ")
                .append(Component.text(entry.label(), INFORMATION)).append(Component.text(":\n", PRIMARY))
                .append(Component.text("   "));
            metrics(line, region.util_15s(), region.mspt_15s(), region.tps_15s(), target, region.sprinting());
            stats(line.append(Component.text("   ")), region);
            if (i + 1 < shown.size()) line.append(Component.newline());
            out.append(line.clickEvent(ClickEvent.runCommand("/minecraft:execute as @s in " + entry.world().dimension()
                    + " run minecraft:tp " + entry.x() + ".5 80 " + entry.z() + ".5"))
                .hoverEvent(HoverEvent.showText(Component.text("Click to teleport to " + entry.label(), SECONDARY)))
                .build());
        }
        return out.build();
    }

    private static Component regionReport(LocatedRegion entry, double target) {
        var region = entry.region();
        var out = Component.text().append(Component.text("Region around block ", PRIMARY))
            .append(Component.text(entry.label(), INFORMATION)).append(Component.text(":\n", PRIMARY));
        metrics(out.append(Component.text("15s: ", PRIMARY, TextDecoration.BOLD)),
            region.util_15s(), region.mspt_15s(), region.tps_15s(), target, region.sprinting());
        metrics(out.append(Component.text("1m: ", PRIMARY, TextDecoration.BOLD)),
            region.util_1m(), region.mspt_1m(), region.tps_1m(), target, region.sprinting());
        return stats(out, region).build();
    }

    static TextComponent.Builder stats(TextComponent.Builder out, Region region) {
        return out.append(Component.text("Chunks: ", PRIMARY)).append(Component.text(count(region.chunks()), INFORMATION))
            .append(Component.text(" Players: ", PRIMARY)).append(Component.text(count(region.players()), INFORMATION))
            .append(Component.text(" Entities: ", PRIMARY)).append(Component.text(count(region.entities()), INFORMATION));
    }

    static void metrics(TextComponent.Builder out, double util, double mspt, double tps, double target, boolean sprinting) {
        var sprint = CommandUtil.SPRINTING_COLOR;
        out.append(Component.text(percent(util), sprinting ? sprint : utilColour(util, target)))
            .append(Component.text("% util at ", PRIMARY))
            .append(Component.text(two(mspt), sprinting ? sprint : msptColour(mspt, target)))
            .append(Component.text(" MSPT at ", PRIMARY))
            .append(Component.text(two(tps), sprinting ? sprint : tpsColour(tps, target)))
            .append(Component.text(" TPS\n", PRIMARY));
    }

    // CommandUtil's TPS and MSPT ramps read TickRegionScheduler, whose class initializer
    // starts Canvas's watchdog. Use its float tick rate and interpolation with Rust's rate.
    static TextColor tpsColour(double tps, double target) {
        double rate = (float) target;
        double distance = Math.min(Math.abs(rate - tps), rate);
        if (distance <= rate * 0.10) return ramp(distance, 0, rate * 0.10, 140, 70);
        if (distance <= rate * 0.25) return ramp(distance, rate * 0.10, rate * 0.25, 70, 30);
        if (distance <= rate * 0.50) return ramp(distance, rate * 0.25, rate * 0.50, 30, 10);
        return ramp(distance, rate * 0.50, rate, 10, 0);
    }

    static TextColor msptColour(double mspt, double target) {
        double budget = 1000.0f / (float) target;
        double duration = Math.min(Math.abs(mspt), budget);
        if (duration <= budget * 0.30) return ramp(duration, 0, budget * 0.30, 140, 130);
        if (duration <= budget * 0.50) return ramp(duration, budget * 0.30, budget * 0.50, 130, 90);
        if (duration <= budget * 0.70) return ramp(duration, budget * 0.50, budget * 0.70, 90, 30);
        if (duration <= budget * 0.80) return ramp(duration, budget * 0.70, budget * 0.80, 30, 15);
        return ramp(duration, budget * 0.80, budget, 15, 0);
    }

    static TextColor utilColour(double util, double target) {
        long intervalNs = (long) (1_000_000_000.0f / (float) target);
        return msptColour(util * (intervalNs / 1_000_000.0f), target);
    }

    private static TextColor ramp(double value, double lower, double upper, double highHue, double lowHue) {
        double hue = lowHue + (highHue - lowHue) / (lower - upper) * (value - upper);
        return TextColor.color(HSVLike.hsvLike((float) (hue / 360.0), 0.85f, 0.8f));
    }
}
