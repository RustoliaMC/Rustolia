import java.io.BufferedWriter;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.concurrent.atomic.AtomicBoolean;
import java.util.stream.Stream;
import net.minecraft.SharedConstants;
import net.minecraft.core.HolderLookup;
import net.minecraft.nbt.CompoundTag;
import net.minecraft.network.syncher.EntityDataAccessor;
import net.minecraft.network.syncher.EntityDataSerializers;
import net.minecraft.network.syncher.SynchedEntityData;
import net.minecraft.server.Bootstrap;
import net.minecraft.server.level.ServerLevel;
import net.minecraft.util.ProblemReporter;
import net.minecraft.world.entity.ConversionTracker;
import net.minecraft.world.entity.EntityTypes;
import net.minecraft.world.entity.Mob;
import net.minecraft.world.entity.monster.skeleton.Skeleton;
import net.minecraft.world.entity.monster.zombie.Husk;
import net.minecraft.world.entity.monster.zombie.Zombie;
import net.minecraft.world.level.storage.TagValueInput;
import net.minecraft.world.level.storage.TagValueOutput;
import static org.mockito.Mockito.*;

/** Real ConversionTracker tick and persistence. The mock supplies contact,
 * a boolean metadata cell and a failed conversion to exercise Paper's retry. */
public final class ConversionTrace {
    private static final HolderLookup.Provider EMPTY = HolderLookup.Provider.create(Stream.empty());

    private static CompoundTag saved(ConversionTracker<?> tracker) {
        var output = TagValueOutput.createWithoutContext(ProblemReporter.DISCARDING);
        tracker.addAdditionalSaveData(output);
        return output.buildResult();
    }

    @SuppressWarnings("unchecked")
    private static void trace(BufferedWriter out, boolean husk) throws Exception {
        var field = husk ? Zombie.class.getDeclaredField("DATA_DROWNED_CONVERSION_ID")
            : Skeleton.class.getDeclaredField("DATA_STRAY_CONVERSION_ID");
        field.setAccessible(true);
        var data = (EntityDataAccessor<Boolean>) field.get(null);
        var world = mock(ServerLevel.class);
        var flag = new AtomicBoolean();
        var attempts = new AtomicBoolean();
        var metadata = mock(SynchedEntityData.class);
        when(metadata.get(data)).thenAnswer(it -> flag.get());
        doAnswer(it -> {flag.set(it.getArgument(1)); return null;}).when(metadata).set(eq(data), anyBoolean());
        var contact = new AtomicBoolean();
        Class<? extends Mob> source = husk ? Husk.class : Skeleton.class;
        var mob = mock(source, withSettings().stubOnly().defaultAnswer(call -> switch(call.getMethod().getName()) {
            case "getEntityData" -> metadata;
            case "isAlive" -> true;
            case "level" -> world;
            case "convertTo" -> {attempts.set(true); yield null;}
            default -> RETURNS_DEFAULTS.answer(call);
        }));
        // Skeleton.freezingTracker and Zombie.drowningTracker. The latter
        // applies local spawn attributes only upon an accepted conversion.
        String affliction = husk ? "InWaterTime" : "FreezingTime";
        String countdown = husk ? "DrownedConversionTime" : "StrayConversionTime";
        int threshold = husk ? 600 : 140;
        var tracker = new ConversionTracker<Mob>(mob, data, () -> husk ? EntityTypes.ZOMBIE : EntityTypes.STRAY,
            () -> husk ? 1041 : 1048, contact::get, affliction, threshold, countdown, 300, null);
        out.write("metadata " + data.id() + " " + EntityDataSerializers.getSerializedId(data.serializer()) + "\n");
        for (int i = 0; i <= threshold + 307; i++) {
            // Hold through countdown zero, a veto and two retry ticks.
            if (i == threshold + 305) {
                var tag = saved(tracker);
                contact.set(false); // Entity contact is transient.
                flag.set(false);
                tracker.readAdditionalSaveData(TagValueInput.create(ProblemReporter.DISCARDING, EMPTY, tag));
            } else {
                // Zombie checks water after super.tick. Its first tick
                // after reloading can already have a fresh eye-fluid sample.
                contact.set(i > 0 && (husk ? i != threshold + 307 : i != threshold + 306));
                tracker.tick();
            }
            var tag = saved(tracker);
            out.write((i == threshold + 305 ? "load" : "tick") + " " + contact.get()
                + " " + attempts.getAndSet(false) + " " + flag.get()
                + " " + tracker.afflictionTime + " " + tag.getInt(affliction).orElseThrow()
                + " " + tag.getInt(countdown).orElseThrow() + "\n");
        }
    }

    public static void main(String[] args) throws Exception {
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        try (var out = Files.newBufferedWriter(Path.of(args[0]))) {
            trace(out, false);
            trace(out, true);
        }
    }
}

