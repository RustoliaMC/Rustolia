import java.net.Socket;
import net.minecraft.SharedConstants;
import net.minecraft.network.chat.Component;
import net.minecraft.network.protocol.Packet;
import net.minecraft.network.protocol.common.ClientboundKeepAlivePacket;
import net.minecraft.network.protocol.common.ServerboundKeepAlivePacket;
import net.minecraft.network.protocol.game.*;
import net.minecraft.server.Bootstrap;
import net.minecraft.world.damagesource.DamageTypes;
import net.minecraft.world.entity.EntityTypes;
import net.minecraft.world.level.GameType;
import net.minecraft.world.phys.Vec3;

/** Both clients finish loading at the same spawn before either strike. */
public final class CombatClient {
    private static final Vec3 SPAWN = new Vec3(40.5, 64, 40.5);

    private static int pair(LocalClient client, LocalClient other) throws Exception {
        client.checkTabEntry(other);
        var spawn = client.next(ClientboundAddEntityPacket.class);
        var sync = client.next(ClientboundEntityPositionSyncPacket.class);
        if (spawn.getType() != EntityTypes.PLAYER || spawn.getId() != sync.id()
            || !sync.position().endPosition().equals(SPAWN)) throw new AssertionError("Missing peer");
        return spawn.getId();
    }

    private static void rule(LocalClient client, String key, String value) throws Exception {
        client.command("gamerule " + key + " " + value);
        client.message(Component.translatable("commands.gamerule.set", key, value).getString());
    }

    private static void attack(LocalClient actor, int target, String... messages) throws Exception {
        actor.send(actor.server, new ServerboundAttackPacket(target));
        // The other client's mode update and combat effects can be in flight.
        long deadline = System.nanoTime() + 10_000_000_000L;
        for (int i = 0; i < messages.length;) {
            if (System.nanoTime() > deadline) throw new AssertionError("Missing " + messages[i]);
            var packet = actor.next(Packet.class);
            if (packet instanceof ClientboundKeepAlivePacket ping) {
                actor.send(actor.server, new ServerboundKeepAlivePacket(ping.getId()));
            } else if (packet instanceof ClientboundSystemChatPacket chat) {
                if (!chat.content().getString().equals(messages[i++])) throw new AssertionError("Attack order " + chat);
            }
        }
    }

    public static void main(String[] args) throws Exception {
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        int port = Integer.parseInt(args[0]);
        try (var first = new Socket(); var second = new Socket()) {
            var actor = new LocalClient(first, port, "MeleeA", null);
            var a = actor.join(SPAWN);
            actor.initialView(false);
            var victim = new LocalClient(second, port, "MeleeB", actor);
            var b = victim.join(SPAWN);
            victim.initialView(false);
            actor.accept(a);
            actor.next(ClientboundCommandsPacket.class);
            victim.accept(b);
            victim.next(ClientboundCommandsPacket.class);
            int target = pair(actor, victim), source = pair(victim, actor);
            actor.checkQuiet(581);
            // GardenGuard disables PvP while exercising nested rule changes.
            rule(victim, "pvp", "true");
            rule(victim, "natural_health_regeneration", "false");
            victim.switchMode(GameType.SURVIVAL, "Survival", true);
            victim.checkQuiet(583);

            attack(actor, target, "Pre 1 true");
            attack(actor, target, "Pre 2 false", "Reset 1 true");
            int step = 0;
            boolean damage = false, health = false;
            long deadline = System.nanoTime() + 12_000_000_000L;
            while (step != 3 || !damage || !health) {
                if (System.nanoTime() > deadline) throw new AssertionError("Incomplete melee step " + step);
                var packet = victim.next(Packet.class);
                if (packet instanceof ClientboundKeepAlivePacket ping) {
                    victim.send(victim.server, new ServerboundKeepAlivePacket(ping.getId()));
                } else if (packet instanceof ClientboundSystemChatPacket chat) {
                    var text = chat.content().getString();
                    if (step == 0 && text.equals("Melee veto")) {
                        attack(actor, target, "Pre 3 false", "Reset 2 false");
                    } else if (!(step == 1 && text.equals("Melee edit") || step == 2 && text.equals("Melee revive"))) {
                        throw new AssertionError("Unexpected melee message " + text);
                    }
                    step++;
                } else if (packet instanceof ClientboundDamageEventPacket hit) {
                    if (step < 2 || damage || hit.entityId() != target || !hit.sourceType().is(DamageTypes.PLAYER_ATTACK)
                        || hit.sourceCauseId() != source || hit.sourceDirectId() != source) throw new AssertionError(hit);
                    damage = true;
                } else if (packet instanceof ClientboundSetHealthPacket hp) {
                    if (step < 2 || hp.getHealth() != 7) throw new AssertionError("Wrong melee health " + hp);
                    health = true;
                } else if (packet instanceof ClientboundPlayerCombatKillPacket) {
                    throw new AssertionError("Vetoed death reached client");
                }
            }
            Bootstrap.realStdoutPrintln("CLIENT VERIFIED MELEE EVENTS");
        }
    }
}
