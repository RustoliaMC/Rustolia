import net.minecraft.nbt.CompoundTag;
import org.bukkit.block.Block;

/** Captured or owner-backed persistent data for a placed tile. */
final class BlockTileData {
    private static final String PDC = "PublicBukkitValues";

    private final RustApiBridge api;
    private final int dimension, x, y, z, stateId;
    private final boolean detached;
    private final CompoundTag initial;
    private CompoundTag captured;
    final LivePersistentData persistentData;

    BlockTileData(RustApiBridge api, int dimension, Block block, int stateId, boolean detached) {
        this.api = api;
        this.dimension = dimension;
        this.x = block.getX();
        this.y = block.getY();
        this.z = block.getZ();
        this.stateId = stateId;
        this.detached = detached;
        initial = detached ? read() : null;
        if (detached) {
            captured = initial.getCompoundOrEmpty(PDC);
            persistentData = new LivePersistentData(() -> captured.copy(), data -> captured = data);
        } else {
            persistentData = new LivePersistentData(() -> read().getCompoundOrEmpty(PDC), this::writeData);
        }
    }

    CompoundTag initialFields() {
        return detached ? initial : read();
    }

    CompoundTag read() {
        return LivePersistentData.decode(api.tileData(dimension, x, y, z, stateId));
    }

    private void writeData(CompoundTag data) {
        var fields = new CompoundTag();
        fields.put(PDC, data);
        writeLive(fields);
    }

    void writeLive(CompoundTag fields) {
        if (!write(-1, fields)) throw new IllegalStateException("Live tile write rejected");
    }

    private boolean write(int mode, CompoundTag fields) {
        return write(mode, fields, stateId);
    }

    private boolean write(int mode, CompoundTag fields, int targetState) {
        return api.writeTile(dimension, x, y, z, targetState, mode, LivePersistentData.encode(fields));
    }

    boolean update(boolean force, boolean physics, CompoundTag fields, int targetState) {
        if (detached) fields.put(PDC, captured);
        return write((force ? 1 : 0) | (physics ? 0 : 2), fields, targetState);
    }
}
