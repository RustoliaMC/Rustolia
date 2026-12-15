import java.nio.file.Files;
import java.nio.file.Path;
import net.minecraft.SharedConstants;
import net.minecraft.core.BlockPos;
import net.minecraft.server.Bootstrap;
import net.minecraft.server.level.ServerLevel;
import net.minecraft.world.entity.player.Abilities;
import net.minecraft.world.entity.player.Player;
import net.minecraft.world.flag.FeatureFlags;
import net.minecraft.world.level.block.NetherPortalBlock;
import net.minecraft.world.level.gamerules.GameRules;
import static org.mockito.Mockito.*;

/** Real Entity contact, cooldown, PortalProcessor and NetherPortalBlock delays.
 * Stop at portalAsync, as for a world without an available destination. */
public final class PortalTrace {
    public static void main(String[] args) throws Exception {
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        var level = mock(ServerLevel.class);
        var rules = new GameRules(FeatureFlags.DEFAULT_FLAGS);
        when(level.getGameRules()).thenReturn(rules);
        var player = mock(Player.class, CALLS_REAL_METHODS);
        var abilities = new Abilities();
        doReturn(level).when(player).level();
        doReturn(abilities).when(player).getAbilities();
        doReturn(false).when(player).isSleeping();
        doReturn(true).when(player).isAlive();
        var block = mock(NetherPortalBlock.class);
        when(block.getPortalTransitionTime(level, player)).thenCallRealMethod();
        int[] ready = {0};
        when(block.portalAsync(eq(level), eq(player), any())).thenAnswer(call -> {
            ready[0] = call.<BlockPos>getArgument(2).getX();
            return false;
        });
        try (var out = Files.newBufferedWriter(Path.of(args[0]))) {
            // Two contacted blocks in a tick. First contact wins, and entry may move next tick.
            String defaults = "S".repeat(83) + ".".repeat(22) + "SSSSSS.S..CC" + ".".repeat(10);
            String contacts = defaults + "CCC" + ".".repeat(10) + "SSSSSS";
            for (int i = 0; i < contacts.length(); ++i) {
                if (i == defaults.length()) {
                    rules.set(GameRules.PLAYERS_NETHER_PORTAL_DEFAULT_DELAY, 5, null);
                    rules.set(GameRules.PLAYERS_NETHER_PORTAL_CREATIVE_DELAY, 2, null);
                }
                char mode = contacts.charAt(i);
                abilities.invulnerable = mode == 'C';
                int x = mode == '.' ? 0 : (i % 2 == 0 ? 42 : 45);
                if (x != 0) {
                    player.setAsInsidePortal(block, new BlockPos(x, 64, 40));
                    player.setAsInsidePortal(block, new BlockPos(x + 1, 64, 40));
                }
                ready[0] = 0;
                player.handlePortal();
                var p = player.portalProcess;
                out.write(x + " " + (abilities.invulnerable ? 1 : 0) + " "
                    + rules.get(GameRules.PLAYERS_NETHER_PORTAL_DEFAULT_DELAY) + " "
                    + rules.get(GameRules.PLAYERS_NETHER_PORTAL_CREATIVE_DELAY) + " "
                    + player.getPortalCooldown() + " " + ready[0] + " "
                    + (p == null ? 0 : p.getPortalTime()) + " "
                    + (p == null ? 0 : p.getEntryPosition().getX()) + "\n");
            }
        }
    }
}
