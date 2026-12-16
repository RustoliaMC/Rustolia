import io.papermc.paper.adventure.PaperAdventure;
import java.nio.ByteBuffer;
import java.nio.charset.StandardCharsets;
import java.util.Set;
import java.util.concurrent.ThreadLocalRandom;
import net.kyori.adventure.sound.Sound;
import net.kyori.adventure.sound.SoundStop;
import net.minecraft.resources.Identifier;
import net.minecraft.sounds.SoundSource;
import net.minecraft.world.level.block.state.properties.NoteBlockInstrument;
import org.bukkit.Instrument;
import org.bukkit.Location;
import org.bukkit.Note;
import org.bukkit.SoundCategory;
import org.bukkit.World;
import org.bukkit.craftbukkit.block.data.CraftBlockData;
import org.bukkit.entity.Entity;
import org.bukkit.entity.Player;
import org.mockito.invocation.InvocationOnMock;
import org.mockito.stubbing.Answer;

import static org.mockito.Mockito.*;

/** Keep direct identifier sounds distinct from registry holders. Entity
 * emitters use their runtime ID, so the sound follows a moving actor. */
@SuppressWarnings({"deprecation", "removal"})
final class PlayerSounds {
    private final ComponentWriter writer;
    private final int id;

    PlayerSounds(ComponentWriter writer, int id) {
        this.writer = writer;
        this.id = id;
    }

    private static long seed() {
        return ThreadLocalRandom.current().nextLong();
    }

    private static ByteBuffer encode(Object origin, Identifier sound, boolean direct, SoundSource source,
                                     float volume, float pitch, long seed) {
        var name = sound.toString().getBytes(StandardCharsets.UTF_8);
        var data = ByteBuffer.allocate(42 + name.length);
        data.put((byte) source.ordinal()).put((byte) (direct ? 1 : 0));
        data.putFloat(volume).putFloat(pitch).putLong(seed);
        if (origin instanceof Entity actor) {
            data.putInt(actor.getEntityId()).put(name);
        } else {
            var where = (Location) origin;
            data.putDouble(where.getX()).putDouble(where.getY()).putDouble(where.getZ()).put(name);
        }
        return data;
    }

    private Void play(Object origin, Identifier sound, boolean direct, SoundSource source,
                      float volume, float pitch, long seed) {
        writer.sendBytes(id, origin instanceof Entity ? 9 : 8,
            encode(origin, sound, direct, source, volume, pitch, seed));
        return null;
    }

    private static Identifier bukkitKey(Object sound) {
        return Identifier.parse(sound instanceof String name ? name : ((org.bukkit.Sound) sound).getKey().toString());
    }

    static void playWorld(World world, ComponentWriter writer, Object[] args) {
        if (!org.bukkit.Bukkit.isPrimaryThread()) throw new IllegalStateException("Asynchronous play sound!");
        Object origin = args[0], sound = args[1];
        var category = (SoundCategory) args[2];
        if (origin == null || sound == null || category == null) return;
        if (origin instanceof Entity actor && !world.equals(actor.getWorld())) return;

        float volume = (float) args[3], pitch = (float) args[4];
        var data = encode(origin, bukkitKey(sound), sound instanceof String, SoundSource.valueOf(category.name()),
            volume, pitch, args.length == 6 ? (long) args[5] : seed());
        if (origin instanceof Entity actor) {
            Set<Player> tracking;
            try {
                tracking = actor.getTrackedBy();
            } catch (UnsupportedOperationException unavailable) {
                // Minimal entity handles may have no exposed tracker.
                tracking = Set.of();
            }
            for (var player : world.getPlayers()) {
                if (player.isOnline() && (player == actor || tracking.contains(player))) {
                    writer.sendBytes(player.getEntityId(), 9, data);
                }
            }
        } else {
            var where = (Location) origin;
            double range = volume > 1.0F ? 16.0F * volume : 16.0;
            for (var player : world.getPlayers()) {
                if (RustWorld.viewerDistanceSquared(world, player, where.getX(), where.getY(), where.getZ()) < range * range) {
                    writer.sendBytes(player.getEntityId(), 8, data);
                }
            }
        }
    }

    private Void bukkit(InvocationOnMock call) {
        Object target = call.getArgument(0), sound = call.getArgument(1);
        SoundCategory category = call.getArgument(2);
        if (target == null || sound == null || category == null) return null;
        long random = call.getArguments().length == 6 ? call.getArgument(5, Long.class) : seed();
        return play(target, bukkitKey(sound), sound instanceof String, SoundSource.valueOf(category.name()),
            call.getArgument(3), call.getArgument(4), random);
    }

    private Void adventure(Object origin, Sound sound) {
        return play(origin, PaperAdventure.asVanilla(sound.name()), false, PaperAdventure.asVanilla(sound.source()),
            sound.volume(), sound.pitch(), sound.seed().orElseGet(PlayerSounds::seed));
    }

    private Void stop(Identifier key, SoundSource category) {
        byte[] name = key == null ? new byte[0] : key.toString().getBytes(StandardCharsets.UTF_8);
        var bytes = ByteBuffer.allocate(1 + name.length);
        bytes.put((byte) (category == null ? -1 : category.ordinal())).put(name);
        writer.sendBytes(id, 10, bytes);
        return null;
    }

    void attach(Player player) {
        Answer<Void> sound = this::bukkit;
        doCallRealMethod().when(player).playSound(nullable(Location.class), nullable(org.bukkit.Sound.class), anyFloat(), anyFloat());
        doCallRealMethod().when(player).playSound(nullable(Location.class), nullable(String.class), anyFloat(), anyFloat());
        doCallRealMethod().when(player).playSound(nullable(Entity.class), nullable(org.bukkit.Sound.class), anyFloat(), anyFloat());
        doCallRealMethod().when(player).playSound(nullable(Entity.class), nullable(String.class), anyFloat(), anyFloat());
        doAnswer(sound).when(player).playSound(nullable(Location.class), nullable(org.bukkit.Sound.class),
            nullable(SoundCategory.class), anyFloat(), anyFloat());
        doAnswer(sound).when(player).playSound(nullable(Location.class), nullable(String.class),
            nullable(SoundCategory.class), anyFloat(), anyFloat());
        doAnswer(sound).when(player).playSound(nullable(Entity.class), nullable(org.bukkit.Sound.class),
            nullable(SoundCategory.class), anyFloat(), anyFloat());
        doAnswer(sound).when(player).playSound(nullable(Entity.class), nullable(String.class),
            nullable(SoundCategory.class), anyFloat(), anyFloat());
        doAnswer(sound).when(player).playSound(nullable(Location.class), nullable(org.bukkit.Sound.class),
            nullable(SoundCategory.class), anyFloat(), anyFloat(), anyLong());
        doAnswer(sound).when(player).playSound(nullable(Location.class), nullable(String.class),
            nullable(SoundCategory.class), anyFloat(), anyFloat(), anyLong());
        doAnswer(sound).when(player).playSound(nullable(Entity.class), nullable(org.bukkit.Sound.class),
            nullable(SoundCategory.class), anyFloat(), anyFloat(), anyLong());
        doAnswer(sound).when(player).playSound(nullable(Entity.class), nullable(String.class),
            nullable(SoundCategory.class), anyFloat(), anyFloat(), anyLong());
        doAnswer(c -> adventure(player.getLocation(), c.getArgument(0))).when(player).playSound(any(Sound.class));
        doCallRealMethod().when(player).playSound(any(Sound.class), any(io.papermc.paper.math.Position.class));
        doAnswer(c -> adventure(new Location(null, c.getArgument(1), c.getArgument(2), c.getArgument(3)),
            c.getArgument(0))).when(player).playSound(any(Sound.class), anyDouble(), anyDouble(), anyDouble());
        doAnswer(c -> {
            Sound.Emitter source = c.getArgument(1);
            if (source == Sound.Emitter.self()) return adventure(player, c.getArgument(0));
            if (!(source instanceof Entity actor)) throw new IllegalArgumentException("Sound emitter must be an Entity or self()");
            return adventure(actor, c.getArgument(0));
        }).when(player).playSound(any(Sound.class), any(Sound.Emitter.class));
        doCallRealMethod().when(player).stopSound(any(org.bukkit.Sound.class));
        doCallRealMethod().when(player).stopSound(any(String.class));
        doCallRealMethod().when(player).stopSound(any(org.bukkit.Sound.class), nullable(SoundCategory.class));
        doAnswer(c -> {
            String name = c.getArgument(0);
            SoundCategory category = c.getArgument(1);
            return stop(Identifier.parse(name), category == null ? SoundSource.MASTER : SoundSource.valueOf(category.name()));
        }).when(player).stopSound(any(String.class), nullable(SoundCategory.class));
        doAnswer(c -> stop(null, SoundSource.valueOf(c.getArgument(0, SoundCategory.class).name())))
            .when(player).stopSound(any(SoundCategory.class));
        doAnswer(c -> stop(null, null)).when(player).stopAllSounds();
        doAnswer(c -> {
            var selected = c.getArgument(0, SoundStop.class);
            return stop(PaperAdventure.asVanillaNullable(selected.sound()), PaperAdventure.asVanillaNullable(selected.source()));
        }).when(player).stopSound(any(SoundStop.class));
        doCallRealMethod().when(player).playNote(any(Location.class), anyByte(), anyByte());
        doAnswer(c -> {
            Location pos = c.getArgument(0);
            Instrument instrument = c.getArgument(1);
            Note note = c.getArgument(2);
            if (pos == null || instrument == null || note == null) throw new IllegalArgumentException("Note, instrument and location required");
            var key = instrument.getSound();
            if (key == null) return null;
            boolean tunable = CraftBlockData.toVanilla(instrument, NoteBlockInstrument.class).isTunable();
            return play(new Location(null, pos.getBlockX(), pos.getBlockY(), pos.getBlockZ()),
                Identifier.parse(key.getKey().toString()), false, SoundSource.RECORDS, 3.0F, tunable ? note.getPitch() : 1.0F, seed());
        }).when(player).playNote(nullable(Location.class), nullable(Instrument.class), nullable(Note.class));
    }
}
