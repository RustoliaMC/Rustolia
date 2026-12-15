import io.papermc.paper.configuration.GlobalConfiguration;
import com.mojang.authlib.GameProfile;
import io.netty.buffer.Unpooled;
import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.core.particles.ParticleTypes;
import java.io.DataOutputStream;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.Comparator;
import java.util.List;
import java.util.UUID;
import net.minecraft.SharedConstants;
import net.minecraft.network.RegistryFriendlyByteBuf;
import net.minecraft.network.protocol.Packet;
import net.minecraft.server.Bootstrap;
import net.minecraft.server.RegistryLayer;
import net.minecraft.server.level.ServerLevel;
import net.minecraft.server.level.ServerPlayer;
import net.minecraft.server.network.ServerGamePacketListenerImpl;
import net.minecraft.server.players.PlayerList;
import net.minecraft.network.protocol.game.*;
import net.minecraft.world.effect.MobEffectInstance;
import net.minecraft.world.effect.MobEffects;
import net.minecraft.world.entity.*;
import net.minecraft.world.entity.ai.attributes.Attributes;
import net.minecraft.world.entity.player.Player;
import net.minecraft.world.inventory.InventoryMenu;
import net.minecraft.world.level.gamerules.GameRules;
import org.bukkit.craftbukkit.entity.CraftPlayer;
import static org.mockito.Mockito.*;

/** ServerPlayer.refresh calls PlayerList.sendAllPlayerInfo after level info.
 * Use a constructed Player's real data and attributes, without server login. */
public class TransferTrace {
    private static void set(Class<?> type, Object object, String key, Object value) throws Exception {
        var field = type.getDeclaredField(key);
        field.setAccessible(true);
        field.set(object, value);
    }

    public static void main(String[] args) throws Exception {
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        var config = new GlobalConfiguration();
        config.anticheat = config.new Anticheat();
        var anti = config.anticheat;
        anti.obfuscation = anti.new Obfuscation();
        var obfuscation = anti.obfuscation;
        obfuscation.items = mock(GlobalConfiguration.Anticheat.Obfuscation.Items.class);
        obfuscation.items.binding = mock(io.papermc.paper.util.sanitizer.ItemObfuscationBinding.class);
        set(io.papermc.paper.util.sanitizer.ItemObfuscationBinding.class, obfuscation.items.binding, "level",
            io.papermc.paper.util.sanitizer.ItemObfuscationSession.ObfuscationLevel.OVERSIZED);
        set(GlobalConfiguration.class, null, "instance", config);
        var level = mock(ServerLevel.class, RETURNS_DEEP_STUBS);
        set(net.minecraft.world.level.Level.class, level, "spigotConfig", mock(org.spigotmc.SpigotWorldConfig.class));
        when(level.getGameRules().get(GameRules.REDUCED_DEBUG_INFO)).thenReturn(false);
        when(level.getGameRules().get(GameRules.IMMEDIATE_RESPAWN)).thenReturn(false);
        var profile = new GameProfile(new UUID(0, 1), "Transfer");
        var real = mock(Player.class, withSettings().useConstructor(level, profile).defaultAnswer(CALLS_REAL_METHODS));
        var player = mock(ServerPlayer.class);
        set(Entity.class, player, "entityData", real.getEntityData());
        set(Player.class, player, "inventoryMenu", mock(InventoryMenu.class));
        when(player.level()).thenReturn(level);
        when(player.getId()).thenReturn(Integer.parseInt(args[1]));
        doReturn(real.getInventory()).when(player).getInventory();
        doReturn(real.getAttributes()).when(player).getAttributes();
        when(player.getAttribute(any())).thenAnswer(call -> real.getAttribute(call.getArgument(0)));
        doCallRealMethod().when(player).refreshEntityData(player);
        var craft = mock(CraftPlayer.class);
        when(player.getBukkitEntity()).thenReturn(craft);
        when(craft.canSee((org.bukkit.entity.Entity)craft)).thenReturn(true);
        doReturn((double)real.getMaxHealth()).when(craft).getMaxHealth();
        doCallRealMethod().when(craft).injectScaledMaxHealth(anyCollection(), eq(true));
        doCallRealMethod().when(craft).getScaledMaxHealth();
        var update = ServerPlayer.class.getDeclaredMethod("updatePlayerAttributes");
        update.setAccessible(true);
        real.getAttribute(Attributes.MOVEMENT_SPEED);
        var list = mock(PlayerList.class, CALLS_REAL_METHODS);
        var registries = RegistryLayer.createRegistryAccess().compositeAccess();
        var protocol = GameProtocols.CLIENTBOUND_TEMPLATE.bind(RegistryFriendlyByteBuf.decorator(registries));
        player.connection = mock(ServerGamePacketListenerImpl.class);
        try (var out = new DataOutputStream(Files.newOutputStream(Path.of(args[0])))) {
            doAnswer(call -> {
                Packet<? super ClientGamePacketListener> packet = call.getArgument(0);
                if (packet instanceof ClientboundUpdateAttributesPacket attributes) {
                    // AttributeMap iterates in identity hash order.
                    var order = List.of(Attributes.BLOCK_INTERACTION_RANGE, Attributes.ENTITY_INTERACTION_RANGE,
                        Attributes.MOVEMENT_SPEED, Attributes.SAFE_FALL_DISTANCE, Attributes.MAX_ABSORPTION,
                        Attributes.LUCK, Attributes.MAX_HEALTH);
                    attributes.getValues().sort(Comparator.comparingInt(v -> order.indexOf(v.attribute())));
                }
                var buf = Unpooled.buffer();
                try {
                    protocol.codec().encode(buf, packet);
                    out.writeInt(buf.readableBytes());
                    buf.readBytes(out, buf.readableBytes());
                } finally {
                    buf.release();
                }
                return null;
            }).when(player.connection).send(any(Packet.class));
            when(player.isCreative()).thenReturn(true);
            update.invoke(player);
            list.sendAllPlayerInfo(player);

            when(player.isCreative()).thenReturn(false);
            update.invoke(player);
            real.setMainArm(HumanoidArm.LEFT);
            real.getEntityData().set(Avatar.DATA_PLAYER_MODE_CUSTOMISATION, (byte)113);
            real.setShiftKeyDown(true);
            real.generation = true; // Skip Bukkit pose callbacks.
            real.setPose(Pose.CROUCHING);
            real.setTicksFrozen(34);
            real.getEntityData().set(LivingEntity.DATA_HEALTH_ID, 13.25f);
            real.setScore(-3);
            var effect = new MobEffectInstance(MobEffects.SPEED, 120, 1, true, true, true);
            real.getActiveEffectsMap().put(MobEffects.SPEED, effect);
            MobEffects.SPEED.value().addAttributeModifiers(real.getAttributes(), 1);
            var particles = LivingEntity.class.getDeclaredMethod("updateSynchronizedMobEffectParticles");
            particles.setAccessible(true);
            particles.invoke(real);
            list.sendAllPlayerInfo(player);
            for (var effectType : BuiltInRegistries.MOB_EFFECT.listElements().toList()) {
                out.writeUTF(effectType.getRegisteredName());
                var buf = new RegistryFriendlyByteBuf(Unpooled.buffer(), registries);
                try {
                    for (boolean ambient : new boolean[]{false, true}) {
                        var instance = new MobEffectInstance(effectType, 100, 0, ambient, true, true);
                        ParticleTypes.STREAM_CODEC.encode(buf, instance.getParticleOptions());
                    }
                    out.writeInt(buf.readableBytes());
                    buf.readBytes(out, buf.readableBytes());
                } finally {
                    buf.release();
                }
            }
        }
    }
}
