import io.canvasmc.canvas.region.RegionTickData.IRegionizedData.IRegionizedCallback;
import io.papermc.paper.threadedregions.ThreadedRegionizer;
import io.papermc.paper.threadedregions.ThreadedRegionizer.*;
import it.unimi.dsi.fastutil.longs.Long2ReferenceOpenHashMap;
import it.unimi.dsi.fastutil.objects.ReferenceOpenHashSet;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.Collections;
import java.util.List;

/** Exercise Canvas's actual topology and locks without loading a world or starting a server. */
public class RegionTrace implements RegionCallbacks<RegionTrace.Data, RegionTrace.Section> {
    interface Section extends ThreadedRegionSectionData {}
    record Deadline(int x, int z, long due) {}

    // Stand in for a tick handle and one registered key. Canvas decides when
    // to migrate data and which individual sections belong to each child.
    static class Data implements ThreadedRegionData<Data, Section>, IRegionizedCallback<Data> {
        long tick;
        final List<Deadline> deadlines = new ArrayList<>();

        @Override
        public void mergeInto(ThreadedRegion<Data, Section> region) {
            Data target = region.getData();
            merge(this, target, target.tick - tick);
        }

        @Override
        public void split(ThreadedRegionizer<Data, Section> map,
                          Long2ReferenceOpenHashMap<ThreadedRegion<Data, Section>> sections,
                          ReferenceOpenHashSet<ThreadedRegion<Data, Section>> children) {
            var bySection = new Long2ReferenceOpenHashMap<Data>();
            var values = new ReferenceOpenHashSet<Data>();
            for (var entry : sections.long2ReferenceEntrySet()) {
                bySection.put(entry.getLongKey(), entry.getValue().getData());
            }
            for (var child : children) {
                child.getData().tick = tick;
                values.add(child.getData());
            }
            split(this, map.sectionChunkShift, bySection, values);
        }

        @Override
        public void merge(Data from, Data to, long offset) {
            for (var item : from.deadlines) {
                to.deadlines.add(new Deadline(item.x, item.z, item.due + offset));
            }
        }

        @Override
        public void split(Data from, int shift, Long2ReferenceOpenHashMap<Data> sections,
                          ReferenceOpenHashSet<Data> children) {
            for (var item : from.deadlines) {
                Data target = sections.get(getRegionSectionCoordinates(item.x, item.z, shift));
                if (target != null) target.deadlines.add(item);
            }
        }

        String snapshot() {
            var items = new ArrayList<String>();
            for (var item : deadlines) items.add(item.x + "," + item.z + "=" + item.due);
            Collections.sort(items);
            return "/" + tick + "/" + items;
        }
    }

    private final boolean withData;
    private RegionTrace(boolean withData) { this.withData = withData; }

    public Section createNewSectionData(int x, int z, int shift) { return null; }
    public Data createNewData(ThreadedRegion<Data, Section> region) { return withData ? new Data() : null; }
    public void onRegionCreate(ThreadedRegion<Data, Section> region) {}
    public void onRegionDestroy(ThreadedRegion<Data, Section> region) {}
    public void onRegionActive(ThreadedRegion<Data, Section> region) {}
    public void onRegionInactive(ThreadedRegion<Data, Section> region) {}
    public void preMerge(ThreadedRegion<Data, Section> from, ThreadedRegion<Data, Section> into) {}
    public void preSplit(ThreadedRegion<Data, Section> from, List<ThreadedRegion<Data, Section>> into) {}

    private static ThreadedRegionizer<Data, Section> create(int shift, boolean withData) {
        // Same constructor parameters as ServerLevel, with an explicit grid exponent.
        return new ThreadedRegionizer<>(
            (int) Math.max(1L, (8L * 16 * 16) / (1L << (2 * shift))),
            1.0 / 6.0, Math.max(1, 8 / (1 << shift)), 1, shift, null, new RegionTrace(withData));
    }

    private static String snapshot(ThreadedRegion<Data, Section> region) {
        long[] chunks = region.getOwnedChunks().toLongArray();
        long[] sections = region.getOwnedSections().toLongArray();
        Arrays.sort(chunks);
        Arrays.sort(sections);
        var center = region.getCenterChunk();
        return Arrays.toString(chunks) + "/" + Arrays.toString(sections)
            + "/" + (center == null ? "-" : center.pack())
            + "/" + Double.doubleToLongBits(region.getDeadSectionPercent())
            + "/" + region.getState()
            + (region.getData() == null ? "" : region.getData().snapshot());
    }

    public static void main(String[] args) throws Exception {
        ThreadedRegionizer<Data, Section> map = null;
        for (String command : Files.readAllLines(Path.of(args[0]))) {
            String[] op = command.split(" ");
            String result = "";
            switch (op[0]) {
                case "grid", "data" -> map = create(Integer.parseInt(op[1]), op[0].equals("data"));
                case "seed" -> {
                    int x = Integer.parseInt(op[1]), z = Integer.parseInt(op[2]);
                    Data data = map.getRegionAtSynchronised(x, z).getData();
                    data.tick = Long.parseLong(op[3]);
                    data.deadlines.add(new Deadline(x, z, data.tick + Long.parseLong(op[4])));
                }
                case "load" -> map.addChunk(Integer.parseInt(op[1]), Integer.parseInt(op[2]));
                case "unload" -> map.removeChunk(Integer.parseInt(op[1]), Integer.parseInt(op[2]));
                case "begin", "finish" -> {
                    var owner = map.getRegionAtSynchronised(Integer.parseInt(op[1]), Integer.parseInt(op[2]));
                    if (op[0].equals("begin")) {
                        result = owner.tryMarkTicking(() -> false) + " ";
                    } else {
                        result = owner.markNotTicking() + " " + owner.getState() + " ";
                    }
                }
                case "release" -> {
                    // Collect first. tryMarkTicking takes the write lock.
                    var active = new ArrayList<ThreadedRegion<Data, Section>>();
                    map.computeForAllRegions(active::add);
                    for (var region : active) {
                        if (!region.tryMarkTicking(() -> false)) throw new AssertionError("Region not ready");
                        region.markNotTicking();
                    }
                }
                default -> throw new IllegalArgumentException(command);
            }
            var regions = new ArrayList<String>();
            map.computeForAllRegionsUnsynchronised(region -> regions.add(snapshot(region)));
            Collections.sort(regions);
            System.out.println("TRACE " + result + "[" + String.join("|", regions) + "]");
        }
    }
}
