import java.io.BufferedWriter;
import java.nio.file.Files;
import java.nio.file.Path;
import net.minecraft.SharedConstants;
import net.minecraft.core.BlockPos;
import net.minecraft.core.Direction;
import net.minecraft.server.Bootstrap;
import net.minecraft.sounds.SoundEvents;
import net.minecraft.sounds.SoundSource;
import net.minecraft.world.InteractionHand;
import net.minecraft.world.InteractionResult;
import net.minecraft.world.entity.player.Player;
import net.minecraft.world.item.ItemStack;
import net.minecraft.world.item.Items;
import net.minecraft.world.level.Level;
import net.minecraft.world.level.block.Blocks;
import net.minecraft.world.level.block.RespawnAnchorBlock;
import net.minecraft.world.level.block.state.BlockState;
import net.minecraft.world.phys.BlockHitResult;
import net.minecraft.world.phys.Vec3;
import static org.mockito.Mockito.*;

/** Actual block dispatch and stack consumption. A non-server level distinguishes
 * consuming default use from fallback without executing a dimension's effect. */
public final class AnchorTrace {
    private static final BlockPos POS = new BlockPos(42, 64, 40);
    private static final BlockHitResult HIT = new BlockHitResult(Vec3.atCenterOf(POS), Direction.UP, POS, false);
    private final Level level = mock(Level.class);
    private final Player player = mock(Player.class);
    private BlockState state;

    private static ItemStack stack(int kind) {
        return kind == 0 ? ItemStack.EMPTY : new ItemStack(kind == 1 ? Items.STICK : Items.GLOWSTONE, 2);
    }

    private void run(BufferedWriter out) throws Exception {
        when(level.setBlockAndUpdate(eq(POS), any(BlockState.class))).thenAnswer(call -> {
            state = call.getArgument(1);
            return true;
        });
        for (int charge = 0; charge <= 4; charge++)
        for (var hand : InteractionHand.values())
        for (int first = 0; first < 3; first++)
        for (int second = 0; second < 3; second++)
        for (boolean creative : new boolean[]{false, true}) {
            clearInvocations(level);
            state = Blocks.RESPAWN_ANCHOR.defaultBlockState().setValue(RespawnAnchorBlock.CHARGE, charge);
            var main = stack(first);
            var off = stack(second);
            when(player.hasInfiniteMaterials()).thenReturn(creative);
            when(player.getItemInHand(InteractionHand.OFF_HAND)).thenReturn(off);
            var held = hand == InteractionHand.MAIN_HAND ? main : off;
            var result = state.useItemOn(held, level, player, hand, HIT);
            String action = result.consumesAction() ? "charge" : "pass";
            // ServerPlayerGameMode.useItemOn dispatches the empty-hand fallback only here.
            if (result instanceof InteractionResult.TryEmptyHandInteraction && hand == InteractionHand.MAIN_HAND
                && state.useWithoutItem(level, player, HIT).consumesAction()) action = "activate";
            verify(level, times(action.equals("charge") ? 1 : 0)).playSound(
                null, 42.5, 64.5, 40.5, SoundEvents.RESPAWN_ANCHOR_CHARGE, SoundSource.BLOCKS, 1F, 1F);
            out.write(charge + " " + hand.ordinal() + " " + first + " " + second + " " + creative + " "
                + action + " " + state.getValue(RespawnAnchorBlock.CHARGE) + " " + held.getCount() + "\n");
        }
    }

    public static void main(String[] args) throws Exception {
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        RegistryDump.load();
        try (var out = Files.newBufferedWriter(Path.of(args[0]))) {
            new AnchorTrace().run(out);
        }
    }
}
