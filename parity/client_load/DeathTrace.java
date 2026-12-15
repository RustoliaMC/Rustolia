import io.netty.buffer.Unpooled;
import java.io.DataOutputStream;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.List;
import java.util.Set;
import net.minecraft.SharedConstants;
import net.minecraft.core.BlockPos;
import net.minecraft.core.registries.Registries;
import net.minecraft.network.RegistryFriendlyByteBuf;
import net.minecraft.network.chat.Component;
import net.minecraft.network.protocol.Packet;
import net.minecraft.network.protocol.game.*;
import net.minecraft.server.Bootstrap;
import net.minecraft.server.level.ServerLevel;
import net.minecraft.server.level.ServerPlayer;
import net.minecraft.server.network.ServerGamePacketListenerImpl;
import net.minecraft.world.damagesource.DamageSource;
import net.minecraft.world.damagesource.DamageTypes;
import net.minecraft.world.entity.player.Abilities;
import net.minecraft.world.entity.player.Player;
import net.minecraft.world.food.FoodData;
import net.minecraft.world.item.ItemStack;
import net.minecraft.world.level.Level;
import net.minecraft.world.level.gamerules.GameRules;
import org.bukkit.craftbukkit.entity.CraftPlayer;
import org.bukkit.craftbukkit.event.CraftEventFactory;
import org.bukkit.event.entity.EntityDamageEvent;
import org.bukkit.event.entity.PlayerDeathEvent;
import static org.mockito.Mockito.*;

/** Real doTick packet checks, hurtServer, die, damage and death broadcasts.
 * The player stays outside the world tick list. Health, Bukkit event
 * decisions and the single captured tracking recipient are controlled. */
public class DeathTrace {
    private static void setPlayerField(ServerPlayer player, String name, Object value) throws Exception {
        var field = Player.class.getDeclaredField(name);
        field.setAccessible(true);
        field.set(player, value);
    }

    public static void main(String[] args) throws Exception {
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        var access = RegistryDump.load().compositeAccess();
        org.bukkit.craftbukkit.CraftRegistry.setMinecraftRegistry(access);
        var source = new DamageSource(access.lookupOrThrow(Registries.DAMAGE_TYPE).getOrThrow(DamageTypes.FALL));
        var protocol = GameProtocols.CLIENTBOUND_TEMPLATE.bind(RegistryFriendlyByteBuf.decorator(access));
        var level = mock(ServerLevel.class, RETURNS_DEEP_STUBS);
        when(level.dimension()).thenReturn(Level.OVERWORLD);
        level.canvasConfig().disableCriterionTrigger = true;
        when(level.getGameRules().get(GameRules.SHOW_DEATH_MESSAGES)).thenReturn(true);
        when(level.getGameRules().get(GameRules.KEEP_INVENTORY)).thenReturn(false);
        when(level.getGameRules().get(GameRules.FORGIVE_DEAD_PLAYERS)).thenReturn(false);
        var hit = mock(EntityDamageEvent.class);
        when(hit.getFinalDamage()).thenReturn(40.);
        when(hit.getDamage(EntityDamageEvent.DamageModifier.BASE)).thenReturn(40.);
        var death = mock(PlayerDeathEvent.class);
        when(death.getKeepInventory()).thenReturn(true);
        when(death.getReviveHealth()).thenReturn(9.);
        when(death.getShowDeathMessages()).thenReturn(true);
        // Keep the broadcast text empty to avoid involving a server player list.
        when(death.deathScreenMessageOverride()).thenReturn(
            net.kyori.adventure.text.Component.text("Victim fell from a high place"));
        float[] health = {20};
        ServerPlayer player = mock(ServerPlayer.class, call -> {
            var p = (ServerPlayer)call.getMock();
            return switch (call.getMethod().getName()) {
                case "getHealth" -> health[0];
                case "isDeadOrDying" -> health[0] <= 0;
                case "actuallyHurt" -> {
                    p.setHealth(0);
                    yield true;
                }
                case "setHealth" -> {
                    if (!p.queueHealthUpdatePacket) throw new AssertionError("Unqueued health update");
                    health[0] = call.getArgument(0);
                    p.queuedHealthUpdatePacket = new ClientboundSetHealthPacket(health[0], 20, 5);
                    yield null;
                }
                default -> RETURNS_DEFAULTS.answer(call);
            };
        });
        setPlayerField(player, "abilities", new Abilities());
        setPlayerField(player, "foodData", new FoodData());
        setPlayerField(player, "subscribedMaps", Set.of());
        player.tickCount = 1;
        player.lastSentExp = -99999999;
        when(player.level()).thenReturn(level);
        when(player.getId()).thenReturn(Integer.parseInt(args[1]));
        when(player.blockPosition()).thenReturn(new BlockPos(40,64,40));
        when(player.getItemInHand(any())).thenReturn(ItemStack.EMPTY);
        when(player.getUseItem()).thenReturn(ItemStack.EMPTY);
        var craft = mock(CraftPlayer.class);
        when(craft.getScaledHealth()).thenAnswer(call -> health[0]);
        when(player.getBukkitEntity()).thenReturn(craft);
        var inventory = mock(net.minecraft.world.entity.player.Inventory.class);
        when(inventory.getContents()).thenReturn(List.of());
        when(player.getInventory()).thenReturn(inventory);
        var combat = mock(net.minecraft.world.damagesource.CombatTracker.class);
        when(combat.getDeathMessage()).thenReturn(Component.literal("fall"));
        when(player.getCombatTracker()).thenReturn(combat);
        doCallRealMethod().when(player).doTick();
        doCallRealMethod().when(player).hurtServer(level, source, 40);
        doCallRealMethod().when(player).die(source);
        doCallRealMethod().when(level).broadcastDamageEvent(player, source);
        doCallRealMethod().when(level).broadcastEntityEvent(eq(player), anyByte());
        try (var out = new DataOutputStream(Files.newOutputStream(Path.of(args[0])));
             var events = mockStatic(CraftEventFactory.class, call -> switch (call.getMethod().getName()) {
                 case "handleLivingEntityDamageEvent" -> hit;
                 case "callPlayerDeathEvent" -> death;
                 default -> RETURNS_DEFAULTS.answer(call);
             })) {
            player.connection = mock(ServerGamePacketListenerImpl.class, call -> {
                if (call.getMethod().getName().equals("send")) {
                    Packet<? super ClientGamePacketListener> packet = call.getArgument(0);
                    var bytes = Unpooled.buffer();
                    try {
                        protocol.codec().encode(bytes, packet);
                        out.writeInt(bytes.readableBytes());
                        bytes.readBytes(out, bytes.readableBytes());
                    } finally {
                        bytes.release();
                    }
                }
                return RETURNS_DEFAULTS.answer(call);
            });
            var chunks = level.getChunkSource();
            doAnswer(call -> {
                player.connection.send((Packet<?>)call.getArgument(1));
                return null;
            }).when(chunks).sendToTrackingPlayersAndSelf(eq(player), any(Packet.class));
            player.doTick();
            player.doTick();
            for (boolean cancel : new boolean[] {true, false}) {
                when(death.isCancelled()).thenReturn(cancel);
                player.damageCooldownTime = 0;
                if (!player.hurtServer(level, source, 40) || health[0] != (cancel ? 9 : 0)) {
                    throw new AssertionError("Incorrect Canvas death decision");
                }
            }
            // Placement resets the experience cache even if the total
            // matches the initial value. Check two stable ticks again.
            health[0] = 20;
            player.lastSentExp = -1;
            player.doTick();
            player.doTick();
        }
    }
}
