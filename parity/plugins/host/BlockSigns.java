import net.minecraft.nbt.CompoundTag;
import net.minecraft.nbt.NbtOps;
import net.minecraft.world.level.block.SignBlock;
import net.minecraft.world.level.block.CeilingHangingSignBlock;
import net.minecraft.world.level.block.WallHangingSignBlock;
import net.minecraft.world.level.block.entity.SignText;
import net.minecraft.world.level.block.state.BlockState;
import org.bukkit.block.Block;
import org.bukkit.block.HangingSign;
import org.bukkit.block.Sign;
import org.bukkit.block.sign.Side;
import org.bukkit.block.sign.SignSide;
import org.bukkit.craftbukkit.CraftRegistry;
import org.bukkit.craftbukkit.block.sign.CraftSignSide;

/** A placed sign's editable Paper sides and captured block entity fields. */
final class BlockSigns {
    private final BlockTileData tile;
    private final CraftSignSide front, back;
    private final boolean detached;
    private boolean waxed;

    BlockSigns(RustApiBridge api, int dimension, Block block, BlockState initial, boolean detached) {
        this.detached = detached;
        tile = new BlockTileData(api, dimension, block, net.minecraft.world.level.block.Block.getId(initial), detached);
        var fields = tile.initialFields();
        front = new CraftSignSide(decode(fields, "front_text"));
        back = new CraftSignSide(decode(fields, "back_text"));
        waxed = fields.getBooleanOr("is_waxed", false);
    }

    static Class<? extends Sign> stateType(BlockState state) {
        var block = state.getBlock();
        if (block instanceof CeilingHangingSignBlock || block instanceof WallHangingSignBlock) {
            return HangingSign.class;
        }
        return block instanceof SignBlock ? Sign.class : null;
    }

    private static SignText decode(CompoundTag fields, String key) {
        return SignText.CODEC.parse(CraftRegistry.getMinecraftRegistry().createSerializationContext(NbtOps.INSTANCE),
            fields.get(key)).getOrThrow();
    }

    SignSide side(Side side) {
        if (side == null) throw new IllegalArgumentException("side == null");
        return switch (side) {
            case FRONT -> front;
            case BACK -> back;
        };
    }

    LivePersistentData persistentData() {
        return tile.persistentData;
    }

    boolean isWaxed() {
        return detached ? waxed : tile.read().getBooleanOr("is_waxed", false);
    }

    void setWaxed(boolean waxed) {
        if (detached) {
            this.waxed = waxed;
        } else {
            var fields = new CompoundTag();
            fields.putBoolean("is_waxed", waxed);
            tile.writeLive(fields);
        }
    }

    boolean update(boolean force, boolean physics, int stateId) {
        var ops = CraftRegistry.getMinecraftRegistry().createSerializationContext(NbtOps.INSTANCE);
        var fields = new CompoundTag();
        fields.put("front_text", SignText.CODEC.encodeStart(ops, front.applyLegacyStringToSignSide()).getOrThrow());
        fields.put("back_text", SignText.CODEC.encodeStart(ops, back.applyLegacyStringToSignSide()).getOrThrow());
        if (detached) fields.putBoolean("is_waxed", waxed);
        return tile.update(force, physics, fields, stateId);
    }
}
