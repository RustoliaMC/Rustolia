import ca.spottedleaf.concurrentutil.lock.ReentrantAreaLock;
import ca.spottedleaf.moonrise.patches.chunk_system.scheduling.ChunkHolderManager;
import ca.spottedleaf.moonrise.patches.chunk_system.scheduling.NewChunkHolder;
import ca.spottedleaf.moonrise.patches.chunk_system.scheduling.ThreadedTicketLevelPropagator;
import ca.spottedleaf.moonrise.patches.chunk_system.scheduling.task.ChunkProgressionTask;
import ca.spottedleaf.moonrise.patches.chunk_system.util.stream.TicketSet;
import it.unimi.dsi.fastutil.longs.Long2ByteLinkedOpenHashMap;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.List;
import java.util.Locale;
import java.util.Map;
import java.util.TreeMap;
import net.minecraft.SharedConstants;
import net.minecraft.server.Bootstrap;
import net.minecraft.server.level.ChunkLevel;
import net.minecraft.server.level.Ticket;
import net.minecraft.server.level.TicketType;
import net.minecraft.world.level.ChunkPos;

// Use the patched server's propagator, ticket comparator, expiry routine and
// generation pyramid. Stand in for the world's owner and chunk-holder callbacks.
public class TicketTrace extends ThreadedTicketLevelPropagator {
    private final ReentrantAreaLock tickets = new ReentrantAreaLock(SECTION_SHIFT);
    private final ReentrantAreaLock scheduling = new ReentrantAreaLock(SECTION_SHIFT);
    private final Map<Long, Integer> levels = new TreeMap<>();
    private final Map<Long, TicketSet> sources = new TreeMap<>();
    private final TicketType<Long> type = new TicketType<>(0, TicketType.FLAG_LOADING);

    TicketTrace() {
        type.moonrise$setIdentifierComparator(Long::compareTo);
    }

    @Override
    protected void processLevelUpdates(Long2ByteLinkedOpenHashMap updates) {
        for (var entry : updates.long2ByteEntrySet()) {
            int level = ChunkHolderManager.convertBetweenTicketLevels(entry.getByteValue());
            if (ChunkLevel.isLoaded(level)) levels.put(entry.getLongKey(), level);
            else levels.remove(entry.getLongKey());
        }
    }

    @Override
    protected void processSchedulingUpdates(Long2ByteLinkedOpenHashMap updates,
        List<ChunkProgressionTask> tasks, List<NewChunkHolder> changed) {}

    private static int minimum(TicketSet set) {
        return set.isEmpty() ? ChunkLevel.MAX_LEVEL + 1 : set.first().getTicketLevel();
    }

    private String run(String command) {
        String[] fields = command.split(" ");
        if (fields[0].equals("apply")) {
            performUpdates(tickets, scheduling, new ArrayList<>(), new ArrayList<>());
            return levels.toString();
        }
        int x = Integer.parseInt(fields[1]);
        int z = Integer.parseInt(fields[2]);
        var lock = tickets.lock(x, z);
        try {
            long key = ChunkPos.pack(x, z);
            TicketSet set = sources.computeIfAbsent(key, ignored -> new TicketSet(4));
            int old = minimum(set);
            String result;
            if (fields[0].equals("tick")) {
                result = Integer.toString(set.expireAndRemoveInto(new Ticket[set.size()]));
            } else {
                long id = Long.parseLong(fields[3]);
                int level = Integer.parseInt(fields[4]);
                if (!ChunkLevel.isLoaded(level)) return "false";
                long delay = fields[0].equals("add") ? Long.parseLong(fields[5]) : 0;
                Ticket<Long> ticket = new Ticket<>(type, level, delay == 0 ? Long.MIN_VALUE : delay);
                ticket.moonrise$setIdentifier(id);
                if (fields[0].equals("add")) {
                    result = Boolean.toString(set.replace(ticket) == ticket);
                } else {
                    result = Boolean.toString(set.removeAndGet(ticket) != null);
                    // Mirror ChunkHolderManager's explicit removal grace period.
                    if (fields[0].equals("remove") && old != minimum(set)) {
                        set.add(new Ticket<>(TicketType.UNKNOWN, level));
                    }
                }
            }
            if (old != minimum(set)) {
                if (set.isEmpty()) removeSource(x, z);
                else setSource(x, z, ChunkHolderManager.convertBetweenTicketLevels(minimum(set)));
            }
            if (set.isEmpty()) sources.remove(key);
            return result;
        } finally {
            tickets.unlock(lock);
        }
    }

    public static void main(String[] args) throws Exception {
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        for (int i = 0; i <= ChunkLevel.MAX_LEVEL + 1; i++) {
            String full = ChunkLevel.fullStatus(i).name().toLowerCase(Locale.ROOT).replace("_", "");
            var status = ChunkLevel.generationStatus(i);
            String generation = status == null ? "none" : status.getName().replace("minecraft:", "").replace("_", "");
            Bootstrap.realStdoutPrintln("TRACE " + i + " " + full + " " + generation);
        }
        TicketTrace driver = new TicketTrace();
        for (String command : Files.readAllLines(Path.of(args[0]))) {
            Bootstrap.realStdoutPrintln("TRACE " + driver.run(command));
        }
    }
}
