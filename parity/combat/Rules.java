import io.canvasmc.canvas.WorldConfig;
import io.papermc.paper.configuration.WorldConfiguration;
import java.io.BufferedWriter;
import java.lang.reflect.Field;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.List;
import net.minecraft.SharedConstants;
import net.minecraft.core.component.DataComponents;
import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.network.protocol.game.ClientboundSoundPacket;
import net.minecraft.server.Bootstrap;
import net.minecraft.server.level.ServerLevel;
import net.minecraft.server.level.ServerPlayer;
import net.minecraft.server.network.ServerGamePacketListenerImpl;
import net.minecraft.sounds.SoundEvent;
import net.minecraft.sounds.SoundSource;
import net.minecraft.util.RandomSource;
import net.minecraft.world.damagesource.DamageSource;
import net.minecraft.world.entity.Entity;
import net.minecraft.world.entity.EquipmentSlot;
import net.minecraft.world.entity.LivingEntity;
import net.minecraft.world.entity.ai.attributes.Attributes;
import net.minecraft.world.entity.player.Player;
import net.minecraft.world.item.ItemStack;
import net.minecraft.world.item.Items;
import net.minecraft.world.item.component.ItemAttributeModifiers;
import net.minecraft.world.level.gamerules.GameRules;
import net.minecraft.world.phys.AABB;
import net.minecraft.world.phys.Vec3;
import org.bukkit.Bukkit;
import org.bukkit.craftbukkit.entity.CraftPlayer;
import org.bukkit.craftbukkit.scoreboard.CraftScoreboard;
import org.bukkit.plugin.PluginManager;
import org.bukkit.scoreboard.Team;
import static org.mockito.Mockito.*;

/** Pinned direct player attack decisions. Isolate the victim's canHarmPlayer
 * check from the attacker's charge, attempted damage and sound sequence. */
public final class Rules {
    private static final boolean[] BOTH = {false, true};
    private final List<String> broadcast = new ArrayList<>();
    private final List<String> received = new ArrayList<>();
    private final WorldConfig config = new WorldConfig();
    private final ServerLevel level = mock(ServerLevel.class, withSettings().stubOnly().defaultAnswer(call -> {
        if (call.getMethod().getName().equals("playSound")) {
            broadcast.add(sound(call.getArgument(4)));
        }
        return RETURNS_DEFAULTS.answer(call);
    }));
    private final ServerPlayer victim = mock(ServerPlayer.class, withSettings().stubOnly());
    private final ServerPlayer attacker = mock(ServerPlayer.class, withSettings().stubOnly().defaultAnswer(call ->
        call.getMethod().getName().equals("getEnchantedDamage") ? call.callRealMethod() : RETURNS_DEFAULTS.answer(call)));
    private final BufferedWriter out;

    private static String sound(SoundEvent event) {
        return BuiltInRegistries.SOUND_EVENT.getKey(event).toString();
    }

    private Rules(BufferedWriter out) {
        this.out = out;
        when(attacker.getBukkitEntity()).thenReturn(mock(CraftPlayer.class));
        when(victim.getBukkitEntity()).thenReturn(mock(CraftPlayer.class));
        when(attacker.level()).thenReturn(level);
        when(victim.level()).thenReturn(level);
        when(level.canvasConfig()).thenReturn(config);
    }

    @SuppressWarnings("deprecation")
    private void teams() throws Exception {
        var rules = mock(GameRules.class);
        when(level.getGameRules()).thenReturn(rules);
        when(level.isPvpAllowed()).thenCallRealMethod();
        when(victim.canHarmPlayer(attacker)).thenCallRealMethod();
        when(victim.doTeamsAllowDamage(attacker)).thenCallRealMethod();
        var board = mock(CraftScoreboard.class);
        var team = mock(Team.class);
        var from = attacker.getBukkitEntity();
        var to = victim.getBukkitEntity();
        when(from.getScoreboard()).thenReturn(board);
        for (boolean pvp : BOTH) for (boolean has : BOTH) for (boolean friendly : BOTH) for (boolean same : BOTH) {
            when(rules.get(GameRules.PVP)).thenReturn(pvp);
            when(board.getPlayerTeam(from)).thenReturn(has ? team : null);
            when(team.allowFriendlyFire()).thenReturn(friendly);
            when(team.hasPlayer(to)).thenReturn(same);
            out.write("team " + pvp + " " + has + " " + friendly + " " + same + " "
                + victim.canHarmPlayer(attacker) + "\n");
        }
    }

    private void reach() throws Exception {
        when(attacker.getEyePosition()).thenReturn(Vec3.ZERO);
        when(attacker.isWithinAttackRange(any(), any(), anyDouble())).thenCallRealMethod();
        when(attacker.getAttackRangeWith(any())).thenCallRealMethod();
        for (boolean creative : BOTH) {
            double range = Player.DEFAULT_ENTITY_INTERACTION_RANGE
                + (creative ? Player.CREATIVE_ENTITY_INTERACTION_RANGE_MODIFIER_VALUE : 0);
            when(attacker.isCreative()).thenReturn(creative);
            when(attacker.getAttributeValue(Attributes.ENTITY_INTERACTION_RANGE)).thenReturn(range);
            double limit = range + 3.0;
            for (double x : new double[]{0, Math.nextDown(limit), limit, Math.nextUp(limit), limit + 1}) {
                for (var box : List.of(new AABB(x, -1.62, -0.3, x + 0.6, 0.18, 0.3),
                        new AABB(-0.3, -0.1, -x - 0.6, 0.3, 1.7, -x),
                        new AABB(-0.3, x, -0.3, 0.3, x + 1.8, 0.3),
                        new AABB(x * 0.6, -0.3, x * 0.8, x * 0.6 + 0.6, 1.5, x * 0.8 + 0.6))) {
                    out.write("reach " + creative + " " + box.minX + " " + box.minY + " " + box.minZ + " "
                        + box.maxX + " " + box.maxY + " " + box.maxZ + " "
                        + attacker.isWithinAttackRange(ItemStack.EMPTY, box, 3.0) + "\n");
                }
            }
        }
    }

    private float damage;
    private boolean hurt;

    private void attacks() throws Exception {
        var paper = mock(WorldConfiguration.class);
        paper.entities = paper.new Entities();
        paper.entities.behavior = paper.entities.new Behavior();
        when(level.paperConfig()).thenReturn(paper);
        when(attacker.isCreative()).thenReturn(false);
        when(attacker.getSoundSource()).thenReturn(SoundSource.PLAYERS);
        when(attacker.getKnownMovement()).thenReturn(new Vec3(0.5, 0, 0)); // moving too fast to sweep
        when(attacker.getSpeed()).thenReturn(0.1f);
        when(attacker.createDamageSource()).thenReturn(mock(DamageSource.class));
        when(attacker.canCriticalAttack(victim)).thenCallRealMethod();
        when(attacker.getCurrentItemAttackStrengthDelay()).thenCallRealMethod();
        when(attacker.getAttackStrengthScale(anyFloat())).thenCallRealMethod();
        when(attacker.cannotAttackWithItem(any(), anyInt())).thenCallRealMethod();
        doCallRealMethod().when(attacker).attack(victim);
        doCallRealMethod().when(attacker).onAttack(victim);
        doCallRealMethod().when(attacker).resetOnlyAttackStrengthTicker();
        when(victim.isAttackable()).thenReturn(true);
        when(victim.hurtOrSimulate(any(), anyFloat())).thenAnswer(call -> {
            damage = call.getArgument(1);
            return hurt;
        });
        // End successful attacks immediately after attackVisualEffects,
        // before inventory, statistics, exhaustion and packet flushing.
        var finished = new RuntimeException();
        doThrow(finished).when(attacker).setLastHurtMob(victim);
        Field ticker = LivingEntity.class.getDeclaredField("attackStrengthTicker");
        ticker.setAccessible(true);
        Field random = Entity.class.getDeclaredField("random");
        random.setAccessible(true);
        random.set(attacker, RandomSource.create(42));
        attacker.connection = mock(ServerGamePacketListenerImpl.class);
        doAnswer(call -> {
            ClientboundSoundPacket packet = call.getArgument(0);
            if (packet.getSource() != SoundSource.PLAYERS || packet.getVolume() != 1 || packet.getPitch() != 1)
                throw new AssertionError("unexpected sound parameters");
            received.add(sound(packet.getSound().value()));
            return null;
        }).when(attacker.connection).send(any(ClientboundSoundPacket.class));
        for (var stack : List.of(ItemStack.EMPTY, new ItemStack(Items.IRON_SWORD), new ItemStack(Items.IRON_AXE))) {
            var mods = stack.getOrDefault(DataComponents.ATTRIBUTE_MODIFIERS, ItemAttributeModifiers.EMPTY);
            double base = mods.compute(Attributes.ATTACK_DAMAGE, 1, EquipmentSlot.MAINHAND);
            double speed = mods.compute(Attributes.ATTACK_SPEED, 4, EquipmentSlot.MAINHAND);
            when(attacker.getAttributeValue(Attributes.ATTACK_DAMAGE)).thenReturn(base);
            when(attacker.getAttributeValue(Attributes.ATTACK_SPEED)).thenReturn(speed);
            when(attacker.getWeaponItem()).thenReturn(stack);
            String id = BuiltInRegistries.ITEM.getKey(stack.getItem()).toString();
            for (int ticks : new int[]{0, 1, 4, 5, 10, 11, 12, 19, 20, 23})
            for (boolean legacy : BOTH) for (boolean sprint : BOTH) for (boolean falling : BOTH) for (boolean accepted : BOTH) {
                ticker.setInt(attacker, ticks);
                config.combat.restoreOldAttackDelayMechanics = legacy;
                when(attacker.isSprinting()).thenReturn(sprint);
                when(attacker.onGround()).thenReturn(!falling);
                attacker.fallDistance = falling ? 1.0 : 0.0;
                hurt = accepted;
                damage = Float.NaN;
                broadcast.clear();
                received.clear();
                if (attacker.cannotAttackWithItem(stack, 5)) throw new AssertionError(id);
                float scale = attacker.getAttackStrengthScale(0.5f);
                try {
                    attacker.attack(victim);
                    if (accepted) throw new AssertionError("no successful attack");
                } catch (RuntimeException ex) {
                    if (ex != finished || !accepted) throw ex;
                }
                if (!Float.isFinite(damage) || damage <= 0 || received.isEmpty() || !received.equals(broadcast))
                    throw new AssertionError(id + " " + damage + " " + broadcast + " " + received);
                out.write("attack " + id + " " + ticks + " " + legacy + " " + sprint + " " + falling + " " + hurt
                    + " " + Float.floatToRawIntBits(scale) + " " + Float.floatToRawIntBits(damage)
                    + " " + ticker.getInt(attacker) + " " + String.join(",", received) + "\n");
            }
        }
    }

    public static void main(String[] args) throws Exception {
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        RegistryDump.load();
        try (var out = Files.newBufferedWriter(Path.of(args[0])); var bukkit = mockStatic(Bukkit.class)) {
            bukkit.when(Bukkit::getPluginManager).thenReturn(mock(PluginManager.class));
            var trace = new Rules(out);
            trace.teams();
            trace.reach();
            trace.attacks();
        }
    }
}
