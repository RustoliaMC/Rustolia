import com.mojang.authlib.GameProfile;
import io.papermc.paper.plugin.manager.PaperPluginManagerImpl;
import java.nio.ByteBuffer;
import java.nio.charset.StandardCharsets;
import java.util.HexFormat;
import java.util.List;
import java.util.UUID;
import java.util.concurrent.atomic.AtomicInteger;
import net.kyori.adventure.text.Component;
import net.kyori.adventure.text.format.NamedTextColor;
import net.minecraft.SharedConstants;
import net.minecraft.server.Bootstrap;
import net.minecraft.server.level.ServerLevel;
import org.bukkit.World;
import org.bukkit.craftbukkit.CraftRegistry;
import org.bukkit.craftbukkit.entity.CraftPlayer;
import org.bukkit.event.entity.PlayerDeathEvent;
import static org.mockito.Mockito.*;

final class DeathAttributionProbe {
    private static CraftPlayer player(LiveHost host, World world, int id) {
        var player = CraftHandles.player(id, new GameProfile(new UUID(0, id), "Player" + id));
        doReturn(world).when(player).getWorld();
        doReturn(20.0).when(player).getMaxHealth();
        var maxHealth = mock(org.bukkit.attribute.AttributeInstance.class);
        doReturn(20.0).when(maxHealth).getValue();
        doReturn(maxHealth).when(player).getAttribute(org.bukkit.attribute.Attribute.MAX_HEALTH);
        var handle = player.getHandle();
        doReturn(mock(ServerLevel.class)).when(handle).level();
        doReturn(true).when(host).ownsEntity(player);
        LifeEvents.attach(player);
        LiveGame.attachLivingMethods(host, player, null);
        return player;
    }

    public static void main(String[] args) throws Exception {
        var stderr = System.err;
        Thread.currentThread().setUncaughtExceptionHandler((thread, error) -> error.printStackTrace(stderr));
        CraftAliases.install();
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        CraftRegistry.setMinecraftRegistry(RegistryDump.load().compositeAccess());
        var host = mock(PluginLauncher.class);
        var manager = mock(PaperPluginManagerImpl.class);
        var field = LiveHost.class.getDeclaredField("manager");
        field.setAccessible(true);
        field.set(host, manager);
        var world = mock(World.class);
        var victim = player(host, world, 1);
        var attacker = player(host, world, 2);
        var remembered = player(host, world, 3);
        doReturn(List.of(victim, attacker, remembered)).when(host).onlinePlayers();
        victim.setKiller(remembered);
        if (victim.getKiller() != remembered || attacker.getKiller() != null) {
            throw new AssertionError("Native damage memory");
        }
        var seen = new AtomicInteger();
        doAnswer(call -> {
            var death = call.<PlayerDeathEvent>getArgument(0);
            var causing = seen.get() == 0 ? attacker : null;
            if (death.getEntity() != victim || death.getDamageSource().getCausingEntity() != causing
                || victim.getKiller() != attacker || attacker.getKiller() != null) {
                throw new AssertionError("Death callback attribution");
            }
            seen.incrementAndGet();
            death.setCancelled(true);
            death.setReviveHealth(9);
            return null;
        }).when(manager).callEvent(any(PlayerDeathEvent.class));
        byte[] cause = "player_attack".getBytes(StandardCharsets.US_ASCII);
        var payload = ByteBuffer.allocate(32).put((byte) cause.length).put(cause).putInt(2)
            .putInt(0).put((byte) 0).put((byte) 0).put((byte) 1).putShort((short) 0).putShort((short) 0);
        var reply = DeathEvents.dispatch(host, victim, payload.array(), payload.position());
        if (!reply.equals(List.of("cancel 9.0")) || seen.get() != 1 || victim.getKiller() != remembered) {
            throw new AssertionError("Death callback scope");
        }
        victim.setKiller(null);
        cause = "fall".getBytes(StandardCharsets.US_ASCII);
        var credit = attacker.getUniqueId();
        payload = ByteBuffer.allocate(40).put((byte) cause.length).put(cause).putInt(-1)
            .putInt(0).put((byte) 0).put((byte) 0).put((byte) 1).putShort((short) 0).putShort((short) 0)
            .putLong(credit.getMostSignificantBits()).putLong(credit.getLeastSignificantBits());
        reply = DeathEvents.dispatch(host, victim, payload.array(), payload.position());
        if (!reply.equals(List.of("cancel 9.0")) || seen.get() != 2) {
            throw new AssertionError("Native credit for an environmental death");
        }
        if (victim.getKiller() != null) throw new AssertionError("Clearing damage memory");
        componentMessages(host, manager, victim, cause);
        Bootstrap.realStdoutPrintln("DEATH_ATTRIBUTION_PROBE_OK");
    }

    private static void componentMessages(LiveHost host, PaperPluginManagerImpl manager, CraftPlayer victim, byte[] cause) {
        var original = Component.translatable("death.attack.fall", Component.text("Victim", NamedTextColor.AQUA));
        var broadcast = Component.translatable("death.attack.generic", NamedTextColor.GOLD)
            .append(Component.text("\nBroadcast", NamedTextColor.GREEN));
        var screen = Component.text("Screen", NamedTextColor.BLUE);
        doAnswer(call -> {
            var event = call.<PlayerDeathEvent>getArgument(0);
            if (!original.equals(event.deathMessage())) throw new AssertionError("Original death component");
            event.deathMessage(broadcast);
            event.deathScreenMessageOverride(screen);
            return null;
        }).when(manager).callEvent(any(PlayerDeathEvent.class));
        var bytes = HexFormat.of().parseHex(AdventureComponents.hex(original, 4000));
        var payload = ByteBuffer.allocate(32 + bytes.length).put((byte) cause.length).put(cause).putInt(-1)
            .putInt(0).put((byte) 0).put((byte) 0).put((byte) 1).putShort((short) 0xffff)
            .put(bytes).putShort((short) 0);
        var reply = DeathEvents.dispatch(host, victim, payload.array(), payload.position());
        if (!broadcast.equals(message(reply.get(0))) || !screen.equals(message(reply.get(1)))) {
            throw new AssertionError("Death component replies");
        }
    }

    private static Component message(String reply) {
        if (!reply.startsWith("component ")) throw new AssertionError("Missing death component");
        return AdventureComponents.read(HexFormat.of().parseHex(reply.substring("component ".length())));
    }
}
