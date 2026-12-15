import com.mojang.serialization.DynamicOps;
import java.nio.file.Path;
import net.minecraft.nbt.*;
import net.minecraft.world.level.block.Block;
import net.minecraft.world.level.block.Rotation;
import net.minecraft.world.level.block.state.BlockState;

/** Vanilla pools, including abandoned villages. No seed-specific data. */
public final class VillageDump {
    public static void main(String[] args) throws Exception {
        TemplateDump.bootstrap((manager, lookup) ->
            BastionDump.export(Path.of(args[0]), manager, lookup, "village"));
    }

    static void resolve(CompoundTag config, DynamicOps<Tag> ops) {
        // Encode full property maps through the server codec. Rust runs
        // the processor tests and applies the resulting state before rotation.
        for (var value : config.getListOrEmpty("processors")) {
            var processor = (CompoundTag)value;
            // Trail ruins use a single RuleProcessor inside each cap.
            if (processor.get("delegate") instanceof CompoundTag delegate) processor = delegate;
            for (var tag : processor.getListOrEmpty("rules")) {
                var rule = (CompoundTag)tag;
                var input = rule.getCompoundOrEmpty("input_predicate");
                if (input.contains("block_state")) {
                    input.putInt("state_id", state(ops, input.get("block_state")));
                }
                var output = BlockState.CODEC.parse(ops,rule.get("output_state")).getOrThrow();
                var ids = new int[4];
                for (var turn : Rotation.values()) ids[turn.ordinal()] = Block.getId(output.rotate(turn));
                rule.putIntArray("output_ids",ids);
            }
        }
    }

    private static int state(DynamicOps<Tag> ops, Tag value) {
        return Block.getId(BlockState.CODEC.parse(ops,value).getOrThrow());
    }
}
