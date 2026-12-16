import java.io.ByteArrayInputStream;
import java.io.ByteArrayOutputStream;
import java.io.DataInputStream;
import java.io.DataOutputStream;
import java.io.IOException;
import java.io.OutputStream;
import java.util.Map;
import java.util.Set;
import java.util.function.Consumer;
import java.util.function.Supplier;
import net.minecraft.nbt.CompoundTag;
import net.minecraft.nbt.NbtAccounter;
import net.minecraft.nbt.NbtException;
import net.minecraft.nbt.NbtIo;
import net.minecraft.nbt.ReportedNbtException;
import net.minecraft.nbt.Tag;
import org.bukkit.NamespacedKey;
import org.bukkit.craftbukkit.persistence.CraftPersistentDataContainer;
import org.bukkit.craftbukkit.persistence.CraftPersistentDataTypeRegistry;
import org.bukkit.persistence.PersistentDataContainer;
import org.bukkit.persistence.PersistentDataType;

/** A CraftBukkit container view backed by a live holder or a captured compound. */
final class LivePersistentData extends CraftPersistentDataContainer {
    private static final CraftPersistentDataTypeRegistry REGISTRY = new CraftPersistentDataTypeRegistry();

    private final Supplier<CompoundTag> read;
    private final Consumer<CompoundTag> write;

    LivePersistentData(RustApiBridge api, RustApiBridge.PersistentHolder holder, int dimension, int x, int z) {
        this(() -> decode(api.persistentData(holder, dimension, x, z)),
            tag -> api.setPersistentData(holder, dimension, x, z, encode(tag)));
    }

    LivePersistentData(Supplier<CompoundTag> read, Consumer<CompoundTag> write) {
        super(REGISTRY);
        this.read = read;
        this.write = write;
    }

    @Override
    public CompoundTag toTagCompound() {
        return read.get();
    }

    static CompoundTag decode(byte[] bytes) {
        try (var input = new DataInputStream(new ByteArrayInputStream(bytes))) {
            if (NbtIo.readAnyTag(input, NbtAccounter.create(2L * RustApiBridge.PDC_LIMIT)) instanceof CompoundTag tag
                && input.read() == -1) {
                return tag;
            }
            throw new IOException("Expected one NBT compound");
        } catch (IOException | ReportedNbtException | NbtException error) {
            throw new IllegalStateException("Invalid live persistent data", error);
        }
    }

    static byte[] encode(CompoundTag tag) {
        var bytes = new ByteArrayOutputStream();
        try (var output = new DataOutputStream(new OutputStream() {
            private void check(int length) throws IOException {
                if (length > RustApiBridge.PDC_LIMIT - bytes.size()) {
                    throw new IOException("Persistent data exceeds the live payload limit");
                }
            }

            @Override
            public void write(int value) throws IOException {
                check(1);
                bytes.write(value);
            }

            @Override
            public void write(byte[] source, int offset, int length) throws IOException {
                check(length);
                bytes.write(source, offset, length);
            }
        })) {
            NbtIo.writeAnyTag(tag, output);
        } catch (IOException error) {
            throw new IllegalArgumentException("Cannot encode live persistent data", error);
        }
        return bytes.toByteArray();
    }

    private void commit(CraftPersistentDataContainer data) {
        write.accept(data.toTagCompound());
    }

    private CraftPersistentDataContainer snapshot() {
        var data = new CraftPersistentDataContainer(REGISTRY);
        data.putAll(toTagCompound());
        return data;
    }

    @Override
    public Tag getTag(String key) {
        return toTagCompound().get(key);
    }

    @Override
    public Map<String, Tag> getRaw() {
        return snapshot().getRaw();
    }

    @Override
    public Map<String, Tag> getTagsCloned() {
        return getRaw();
    }

    @Override
    public Set<NamespacedKey> getKeys() {
        return snapshot().getKeys();
    }

    @Override
    public int getSize() {
        return toTagCompound().size();
    }

    @Override
    public boolean isEmpty() {
        return toTagCompound().isEmpty();
    }

    @Override
    public <P, C> void set(NamespacedKey key, PersistentDataType<P, C> type, C value) {
        var edit = new CraftPersistentDataContainer(REGISTRY);
        // Custom adapters may call back into Bukkit. Convert before reading current state.
        edit.set(key, type, value);
        merge(edit, true);
    }

    @Override
    public void remove(NamespacedKey key) {
        var data = snapshot();
        data.remove(key);
        commit(data);
    }

    private void merge(CraftPersistentDataContainer source, boolean replace) {
        var data = snapshot();
        source.copyTo(data, replace);
        commit(data);
    }

    @Override
    public void copyTo(PersistentDataContainer other, boolean replace) {
        var data = snapshot();
        if (other instanceof LivePersistentData live) {
            live.merge(data, replace);
        } else {
            data.copyTo(other, replace);
        }
    }

    @Override
    public void readFromBytes(byte[] bytes, boolean clear) throws IOException {
        if (bytes.length > RustApiBridge.PDC_LIMIT) throw new IOException("Persistent data payload too large");
        var data = new CraftPersistentDataContainer(REGISTRY);
        try (var input = new DataInputStream(new ByteArrayInputStream(bytes))) {
            data.putAll(NbtIo.read(input, NbtAccounter.create(2L * RustApiBridge.PDC_LIMIT)));
        } catch (ReportedNbtException | NbtException error) {
            throw new IOException("Invalid persistent data", error);
        }
        if (clear) commit(data);
        else merge(data, true);
    }

    @Override
    public void clear() {
        commit(new CraftPersistentDataContainer(REGISTRY));
    }
}
