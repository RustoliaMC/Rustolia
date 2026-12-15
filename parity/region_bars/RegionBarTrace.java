package io.canvasmc.canvas.world;

import ca.spottedleaf.common.time.TickData;
import com.google.gson.Gson;
import com.mojang.datafixers.util.Pair;
import net.minecraft.core.RegistryAccess;
import net.minecraft.core.registries.BuiltInRegistries;
import org.bukkit.craftbukkit.CraftRegistry;
import io.canvasmc.canvas.WorldConfig;
import io.papermc.paper.adventure.PaperAdventure;
import io.papermc.paper.threadedregions.RegionizedWorldData;
import io.papermc.paper.threadedregions.TickRegionScheduler;
import io.papermc.paper.threadedregions.TickRegions;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.List;
import java.util.Locale;
import net.kyori.adventure.text.Component;
import net.minecraft.SharedConstants;
import net.minecraft.nbt.NbtIo;
import net.minecraft.nbt.NbtOps;
import net.minecraft.network.chat.ComponentSerialization;
import net.minecraft.server.Bootstrap;
import net.minecraft.server.level.ServerLevel;
import static org.mockito.Mockito.*;

/** Exercise both real buildComponent implementations. Only the world,
 * scheduler and five-second tick report are substituted. */
public final class RegionBarTrace {
    record Row(String raw, float rate, double tps, double mspt, double utilisation,
               int players, boolean sprinting, long used, long max, int progress) {}
    private static final ArrayList<String> rows = new ArrayList<>();
    private static final Gson json = new Gson();

    private static void emit(Path root, Row row, Pair<Component, Float> bar) throws Exception {
        var title = PaperAdventure.asVanillaNullToEmpty(bar.getFirst());
        var encoded = ComponentSerialization.CODEC.encodeStart(NbtOps.INSTANCE, title).getOrThrow();
        try (var out = new java.io.DataOutputStream(Files.newOutputStream(root.resolve(rows.size() + ".nbt")))) {
            NbtIo.writeAnyTag(encoded, out);
        }
        rows.add(json.toJson(row));
    }

    public static void main(String[] args) throws Exception {
        Locale.setDefault(Locale.US);
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        CraftRegistry.setMinecraftRegistry(RegistryAccess.fromRegistryOfRegistries(BuiltInRegistries.REGISTRY));
        var root = Path.of(args[0]);
        var level = mock(ServerLevel.class);
        var world = mock(RegionizedWorldData.class);
        var config = new WorldConfig();
        var region = mock(TickRegions.TickRegionData.class, RETURNS_DEEP_STUBS);
        var report = mock(TickData.TickReportData.class, RETURNS_DEEP_STUBS);
        for (String name : List.of("world", "regionData")) {
            var member = RegionizedWorldData.class.getDeclaredField(name);
            member.setAccessible(true);
            member.set(world, name.equals("world") ? level : region);
        }
        when(level.canvasConfig()).thenReturn(config);
        var handle = region.getRegionSchedulingHandle();
        when(handle.getTickReport5s(anyLong())).thenReturn(report);
        var tps = new RegionizedTpsBar();
        var ram = new RegionizedRamBar();
        try (var scheduler = mockStatic(TickRegionScheduler.class)) {
            scheduler.when(TickRegionScheduler::getCurrentRegionizedWorldData).thenReturn(world);
            record Sample(String raw, float rate, double tps, double mspt, double util, int players, boolean sprinting) {}
            String all = "%tps% / <mspt> / %util% / <players>";
            for (var sample : List.of(
                new Sample("", 20, 20, 0, 0, 7, false),
                new Sample("  ", 20, 18, 15, 0.3, 1234, false),
                new Sample(all, 20, 15, 25, 0.5, 0, false),
                new Sample(all, 20, 10, 35, 0.7, 45, false),
                new Sample(all, 20, 0, 40, 0.8, 1, false),
                new Sample(all, 20, 21.125, 50, 1, 90210, false),
                new Sample(all, 20, 4.875, 1234.125, 1.25, 1, false),
                new Sample(all, 40, 33.17, 11.7, 0.621, 48, false),
                new Sample("<gold>Speed</gold> %mspt%/ %players% <util><tps>", 20, 19.875, 39.5, 0.785, 1, true),
                new Sample("<tps><tps> %TPS% <xmx> <unknown>", 20, 19.995, 0, 0, 0, false),
                new Sample("<red>TPS:</red> <tps> <#12abcd><b>Live</b></#12abcd>", 20, 17.999, 0, 0, 0, false),
                new Sample("<tps>", 20, 20, 0, 0, 0, false),
                new Sample("<bold>tick <tps></bold>", 20, 20, 0, 0, 0, false),
                new Sample("<red><tps></red> <players>", 20, 17.5, 0, 0, 1, false),
                new Sample("<tps> <util> <mspt>", 17.5f, 16, 38.125, 0.875, 9, false),
                new Sample("<gradient:gold:red>Tick</gradient> %tps%", 20, 18.8, 0, 0, 0, false))) {
                var rate = sample.rate();
                scheduler.when(TickRegionScheduler::getTickRate).thenReturn(rate);
                scheduler.when(TickRegionScheduler::getTimeBetweenTicks).thenReturn((long)Math.round(1_000_000_000 / rate));
                config.regionBars.tpsBarFormat = sample.raw();
                when(handle.getTickManager().isSprinting()).thenReturn(sample.sprinting());
                when(report.tpsData().segmentAll().average()).thenReturn(sample.tps());
                when(report.timePerTickData().segmentAll().average()).thenReturn(sample.mspt() * 1.0E6);
                when(report.utilisation()).thenReturn(sample.util());
                when(world.getPlayerCount()).thenReturn(sample.players());
                var bar = tps.buildComponent();
                emit(root, new Row(sample.raw(), rate, sample.tps(), sample.mspt(), sample.util(),
                    sample.players(), sample.sprinting(), 0, 0, Float.floatToIntBits(bar.getSecond())), bar);
            }
            var runtime = Runtime.getRuntime();
            long max = runtime.maxMemory();
            for (String raw : List.of("", "%used% / %xmx% (%percent%%)", "<used><xmx> <percent> <players>")) {
                config.regionBars.ramBarFormat = raw;
                ram.buildComponent();
                for (int attempt = 0; ; attempt++) {
                    // The real bar reads Runtime first. Retry if a GC or
                    // allocation changed usage between these adjacent reads.
                    long used = runtime.totalMemory() - runtime.freeMemory();
                    var bar = ram.buildComponent();
                    if (bar.getSecond() == (float)((double)used / max)) {
                        emit(root, new Row(raw, 20, 0, 0, 0, 0, false, used, max,
                            Float.floatToIntBits(bar.getSecond())), bar);
                        break;
                    }
                    if (attempt >= 50) throw new AssertionError("unstable heap sample");
                }
            }
        }
        Files.write(root.resolve("bars.jsonl"), rows);
    }
}
