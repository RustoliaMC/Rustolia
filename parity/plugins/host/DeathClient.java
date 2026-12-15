import java.net.Socket;
import net.minecraft.SharedConstants;
import net.minecraft.core.component.DataComponentPatch;
import net.minecraft.core.component.DataComponents;
import net.minecraft.network.protocol.game.ClientboundCommandsPacket;
import net.minecraft.network.protocol.game.ClientboundDamageEventPacket;
import net.minecraft.network.protocol.game.ClientboundSetHealthPacket;
import net.minecraft.network.protocol.game.ClientboundSetTimePacket;
import net.minecraft.network.protocol.game.ServerboundMovePlayerPacket;
import net.minecraft.server.Bootstrap;
import net.minecraft.world.damagesource.DamageTypes;
import net.minecraft.world.item.Items;
import net.minecraft.world.level.GameType;
import net.minecraft.world.phys.Vec3;

/** A single survival connection. Only the server process loads plugins. */
public final class DeathClient {
    private static final Vec3 LANDING = new Vec3(1576.5, 64, 40.5);

    private static void fall(LocalClient client, String trial, float health, String screen) throws Exception {
        client.command("garden death " + trial);
        client.message("Next death " + trial);
        fallAndCheck(client, health, screen);
    }

    static void fallAndCheck(LocalClient client, float health, String screen) throws Exception {
        client.command("tp ~ ~32 ~");
        client.accept(client.checkPosition(LANDING.add(0, 32, 0)));
        for (int y = 24; y >= 0; y -= 8) {
            client.send(client.server, new ServerboundMovePlayerPacket.PosRot(
                LANDING.add(0, y, 0), 0, 0, y == 0, false));
        }
        var hit = client.next(ClientboundDamageEventPacket.class);
        if (screen != null) {
            String actual = client.deathScreen();
            if (!actual.equals(screen)) throw new AssertionError("Wrong death message " + actual);
        }
        var state = client.next(ClientboundSetHealthPacket.class);
        if (!hit.sourceType().is(DamageTypes.FALL) || state.getHealth() != health) {
            throw new AssertionError("Wrong health after fall " + state);
        }
    }

    public static void main(String[] args) throws Exception {
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        try (var socket = new Socket()) {
            var client = new LocalClient(socket, Integer.parseInt(args[0]), "DeathTrial", null);
            client.accept(client.join(new Vec3(40.5, 64, 40.5)));
            client.initialView(false);
            client.next(ClientboundCommandsPacket.class);
            client.give(36, Items.DIAMOND_PICKAXE, 1, DataComponentPatch.builder().set(DataComponents.DAMAGE, 7).build());
            client.give(37, Items.APPLE, 3);
            client.command("gamerule natural_health_regeneration false");
            client.message(net.minecraft.network.chat.Component.translatable("commands.gamerule.set",
                "natural_health_regeneration", "false").getString());
            client.switchMode(GameType.SURVIVAL, "Survival", true);
            client.travelWithPostTeleport("tp 1576.5 64 40.5", LANDING, 2, 98);
            fall(client, "veto", 9, null);
            client.checkQuiet(201);
            // Expire the damage cooldown using two server clock updates.
            client.next(ClientboundSetTimePacket.class);
            client.next(ClientboundSetTimePacket.class);
            fall(client, "retain", 0, "Plant a new garden");
            var inventory = client.respawn(LANDING).items();
            if (!inventory.get(36).is(Items.DIAMOND_PICKAXE) || inventory.get(36).getDamageValue() != 7
                || !inventory.get(37).is(Items.EMERALD) || inventory.get(37).getCount() != 2
                || inventory.stream().filter(stack -> !stack.isEmpty()).count() != 2 || client.experience != 27) {
                throw new AssertionError("Incorrect respawn edits " + inventory + " " + client.experience);
            }
            // Level 2 plus 11 points becomes level 3. The vetoed death's
            // proposal never changed the observed level.
            client.message("Level 0 3 27");
            client.travelWithPostTeleport("tp 1576.5 64 40.5", LANDING, 2, 98);
            fall(client, "keep", 0, "");
            client.itemSpawn(Items.IRON_INGOT, 2);
            client.checkQuiet(202);
        }
        Bootstrap.realStdoutPrintln("CLIENT VERIFIED DEATH EVENTS");
    }
}
