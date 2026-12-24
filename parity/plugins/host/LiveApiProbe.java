import io.papermc.paper.datacomponent.DataComponentTypes;
import io.papermc.paper.datacomponent.item.UseCooldown;
import io.papermc.paper.event.player.PlayerItemCooldownEvent;
import io.papermc.paper.event.player.PlayerItemGroupCooldownEvent;
import net.kyori.adventure.key.Key;
import net.minecraft.network.protocol.game.ClientboundCooldownPacket;
import org.bukkit.block.Biome;
import io.canvasmc.canvas.WorldUnloadResult;
import io.canvasmc.canvas.event.world.WorldUnloadAsyncEvent;
import io.netty.buffer.Unpooled;
import io.papermc.paper.scoreboard.numbers.NumberFormat;
import java.lang.foreign.Arena;
import java.lang.foreign.SymbolLookup;
import java.net.Socket;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.HashSet;
import java.util.List;
import java.util.Objects;
import java.util.Set;
import java.util.concurrent.CompletableFuture;
import net.kyori.adventure.text.Component;
import net.kyori.adventure.text.serializer.legacy.LegacyComponentSerializer;
import net.minecraft.core.BlockPos;
import net.minecraft.core.Direction;
import net.minecraft.core.component.DataComponents;
import net.minecraft.core.particles.DustParticleOptions;
import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.nbt.NbtIo;
import net.minecraft.network.chat.numbers.BlankFormat;
import net.minecraft.network.protocol.Packet;
import net.minecraft.network.protocol.game.ClientboundAddEntityPacket;
import net.minecraft.network.protocol.game.ClientboundEntityPositionSyncPacket;
import net.minecraft.network.protocol.game.ClientboundSetEquipmentPacket;
import net.minecraft.network.protocol.game.ClientboundBlockChangedAckPacket;
import net.minecraft.network.protocol.game.ClientboundBlockUpdatePacket;
import net.minecraft.network.protocol.game.ClientboundBossEventPacket;
import net.minecraft.network.protocol.game.ClientboundChangeDifficultyPacket;
import net.minecraft.network.protocol.game.ClientboundContainerClosePacket;
import net.minecraft.network.protocol.game.ClientboundContainerSetContentPacket;
import net.minecraft.network.protocol.game.ClientboundContainerSetSlotPacket;
import net.minecraft.network.protocol.game.ClientboundOpenScreenPacket;
import net.minecraft.network.protocol.game.ClientboundDamageEventPacket;
import net.minecraft.network.protocol.game.ClientboundExplodePacket;
import net.minecraft.network.protocol.game.ClientboundHurtAnimationPacket;
import net.minecraft.network.protocol.game.ClientboundGameEventPacket;
import net.minecraft.network.protocol.game.ClientboundLevelParticlesPacket;
import net.minecraft.network.protocol.game.ClientboundPlayerAbilitiesPacket;
import net.minecraft.network.protocol.game.ClientboundPlayerCombatKillPacket;
import net.minecraft.network.protocol.game.ClientboundRemoveEntitiesPacket;
import net.minecraft.network.protocol.game.ClientboundRemoveMobEffectPacket;
import net.minecraft.network.protocol.game.ClientboundResetScorePacket;
import net.minecraft.network.protocol.game.ClientboundSetDefaultSpawnPositionPacket;
import net.minecraft.network.protocol.game.ClientboundSetDisplayObjectivePacket;
import net.minecraft.network.protocol.game.ClientboundSetExperiencePacket;
import net.minecraft.network.protocol.game.ClientboundSetEntityDataPacket;
import net.minecraft.network.protocol.game.ClientboundSetEntityMotionPacket;
import net.minecraft.network.protocol.game.ClientboundSetHealthPacket;
import net.minecraft.network.protocol.game.ClientboundSetObjectivePacket;
import net.minecraft.network.protocol.game.ClientboundSetPlayerInventoryPacket;
import net.minecraft.network.protocol.game.ClientboundSetPlayerTeamPacket;
import net.minecraft.network.protocol.game.ClientboundSetScorePacket;
import net.minecraft.network.protocol.game.ClientboundSoundEntityPacket;
import net.minecraft.network.protocol.game.ClientboundSoundPacket;
import net.minecraft.network.protocol.game.ClientboundSwingAnimationPacket;
import net.minecraft.network.protocol.game.ClientboundSystemChatPacket;
import net.minecraft.network.protocol.game.ClientboundUpdateAttributesPacket;
import net.minecraft.network.protocol.game.ClientboundUpdateMobEffectPacket;
import net.minecraft.network.protocol.game.ServerboundContainerClosePacket;
import net.minecraft.network.protocol.game.ServerboundUseItemOnPacket;
import net.minecraft.world.BossEvent.BossBarColor;
import net.minecraft.world.BossEvent.BossBarOverlay;
import net.minecraft.sounds.SoundEvents;
import net.minecraft.sounds.SoundSource;
import net.minecraft.util.SimpleBitStorage;
import net.minecraft.world.InteractionHand;
import net.minecraft.world.damagesource.DamageTypes;
import net.minecraft.world.effect.MobEffects;
import net.minecraft.world.entity.EntityTypes;
import net.minecraft.world.inventory.ContainerInput;
import net.minecraft.world.entity.ai.attributes.Attributes;
import net.minecraft.world.item.Items;
import net.minecraft.world.item.SwingAnimationType;
import net.minecraft.world.item.component.SwingAnimation;
import net.minecraft.world.item.enchantment.Enchantments;
import net.minecraft.world.scores.TeamColor;
import net.minecraft.world.level.ChunkPos;
import net.minecraft.world.level.Level;
import net.minecraft.world.level.block.Block;
import net.minecraft.world.level.block.Blocks;
import net.minecraft.world.level.chunk.storage.RegionFile;
import net.minecraft.world.level.chunk.storage.RegionStorageInfo;
import net.minecraft.world.level.storage.LevelData;
import net.minecraft.world.phys.BlockHitResult;
import net.minecraft.world.phys.Vec3;
import org.bukkit.Difficulty;
import org.bukkit.ChatColor;
import org.bukkit.Color;
import org.bukkit.ExplosionResult;
import org.bukkit.FluidCollisionMode;
import org.bukkit.GameRules;
import org.bukkit.Bukkit;
import org.bukkit.boss.BarColor;
import org.bukkit.boss.BarFlag;
import org.bukkit.boss.BarStyle;
import org.bukkit.GameMode;
import org.bukkit.Location;
import org.bukkit.Material;
import org.bukkit.NamespacedKey;
import org.bukkit.Particle;
import org.bukkit.Server;
import org.bukkit.Sound;
import org.bukkit.SoundCategory;
import org.bukkit.World;
import org.bukkit.block.BlockFace;
import org.bukkit.block.Furnace;
import org.bukkit.command.Command;
import org.bukkit.command.CommandSender;
import org.bukkit.command.PluginCommand;
import org.bukkit.command.PluginIdentifiableCommand;
import org.bukkit.craftbukkit.inventory.CraftItemStack;
import org.bukkit.plugin.Plugin;
import org.bukkit.entity.EntityType;
import org.bukkit.entity.LightningStrike;
import org.bukkit.entity.Player;
import org.bukkit.enchantments.Enchantment;
import org.bukkit.event.EventPriority;
import org.bukkit.event.HandlerList;
import org.bukkit.event.Listener;
import org.bukkit.event.block.BlockExplodeEvent;
import org.bukkit.entity.Cow;
import org.bukkit.entity.Entity;
import org.bukkit.event.entity.EntityDamageByEntityEvent;
import org.bukkit.event.entity.EntityDamageEvent;
import org.bukkit.event.entity.EntityDamageEvent.DamageCause;
import org.bukkit.event.entity.EntityDeathEvent;
import org.bukkit.event.entity.EntityPotionEffectEvent;
import org.bukkit.event.entity.EntityTeleportEvent;
import org.bukkit.event.inventory.ClickType;
import org.bukkit.event.inventory.InventoryAction;
import org.bukkit.event.inventory.InventoryClickEvent;
import org.bukkit.event.inventory.InventoryCloseEvent;
import org.bukkit.event.inventory.InventoryCloseEvent.Reason;
import org.bukkit.event.inventory.InventoryOpenEvent;
import org.bukkit.event.inventory.InventoryType;
import org.bukkit.event.player.AsyncPlayerPreLoginEvent;
import org.bukkit.event.player.PlayerJoinEvent;
import org.bukkit.event.player.PlayerLoginEvent;
import org.bukkit.event.player.PlayerQuitEvent;
import org.bukkit.event.player.PlayerVelocityEvent;
import org.bukkit.inventory.Inventory;
import org.bukkit.inventory.InventoryView;
import org.bukkit.event.entity.EntityPotionEffectEvent.Action;
import org.bukkit.event.weather.LightningStrikeEvent;
import org.bukkit.event.world.SpawnChangeEvent;
import org.bukkit.inventory.ItemStack;
import org.bukkit.inventory.meta.Damageable;
import org.bukkit.persistence.PersistentDataType;
import org.bukkit.potion.PotionEffect;
import org.bukkit.potion.PotionEffectType;
import org.bukkit.scoreboard.Criteria;
import org.bukkit.scoreboard.DisplaySlot;
import org.bukkit.scoreboard.RenderType;
import org.bukkit.scoreboard.Scoreboard;
import org.bukkit.util.Vector;

final class LiveApiProbe {
    private static final BlockPos FURNACE = new BlockPos(41, 64, 40);
    private static final BlockPos EDIT = new BlockPos(42, 63, 40);
    private static final BlockPos BLAST = new BlockPos(40, 90, 40);
    private static final int SLOT = 40;
    private static final NamespacedKey QUEST = new NamespacedKey("rustolia", "quest_id");
    private static final List<Component> SWORD_LORE = List.of(Component.text("Forged in Rust"), Component.text("Tier 1"));

    private static ItemStack excalibur() {
        var sword = new ItemStack(Material.DIAMOND_SWORD);
        sword.editMeta(Damageable.class, meta -> {
            meta.displayName(Component.text("Excalibur"));
            meta.lore(SWORD_LORE);
            meta.addEnchant(Enchantment.SHARPNESS, 5, true);
            meta.setUnbreakable(true);
            meta.setDamage(12);
            meta.itemName(Component.text("Quest reward"));
            meta.setEnchantmentGlintOverride(false);
            var model = meta.getCustomModelDataComponent();
            model.setFloats(List.of(12.5f));
            model.setFlags(List.of(true, false));
            model.setStrings(List.of("quest"));
            model.setColors(List.of(Color.fromRGB(0x336699)));
            meta.setCustomModelDataComponent(model);
            meta.getPersistentDataContainer().set(QUEST, PersistentDataType.STRING, "dragon_slayer");
        });
        sword.unsetData(io.papermc.paper.datacomponent.DataComponentTypes.REPAIR_COST);
        return sword;
    }

    private static void verifyExcalibur(ItemStack stack) {
        if (stack == null || stack.getType() != Material.DIAMOND_SWORD || stack.getAmount() != 1
            || !(stack.getItemMeta() instanceof Damageable meta)
            || !Component.text("Excalibur").equals(meta.displayName()) || !SWORD_LORE.equals(meta.lore())
            || !meta.getEnchants().equals(java.util.Map.of(Enchantment.SHARPNESS, 5))
            || !meta.isUnbreakable() || meta.getDamage() != 12
            || !Component.text("Quest reward").equals(meta.itemName())
            || !meta.hasEnchantmentGlintOverride() || meta.getEnchantmentGlintOverride()
            || stack.hasData(io.papermc.paper.datacomponent.DataComponentTypes.REPAIR_COST)
            || !"dragon_slayer".equals(meta.getPersistentDataContainer().get(QUEST, PersistentDataType.STRING))) {
            throw new AssertionError("Bukkit returned an unexpected sword: " + stack);
        }
        var model = meta.getCustomModelDataComponent();
        if (!model.getFloats().equals(List.of(12.5f)) || !model.getFlags().equals(List.of(true, false))
            || !model.getStrings().equals(List.of("quest")) || !model.getColors().equals(List.of(Color.fromRGB(0x336699)))) {
            throw new AssertionError("Bukkit returned unexpected custom model data");
        }
    }

    private static void verifyExcalibur(net.minecraft.world.item.ItemStack stack) {
        var name = stack.get(DataComponents.CUSTOM_NAME);
        var lore = stack.get(DataComponents.LORE);
        var enchants = stack.get(DataComponents.ENCHANTMENTS);
        var custom = stack.get(DataComponents.CUSTOM_DATA);
        var itemName = stack.get(DataComponents.ITEM_NAME);
        var model = stack.get(DataComponents.CUSTOM_MODEL_DATA);
        if (!stack.is(Items.DIAMOND_SWORD) || stack.getCount() != 1
            || name == null || !name.getString().equals("Excalibur")
            || lore == null || !lore.lines().stream().map(line -> line.getString()).toList()
                .equals(List.of("Forged in Rust", "Tier 1"))
            || enchants == null || enchants.entrySet().size() != 1
            || enchants.entrySet().stream().noneMatch(
                entry -> entry.getKey().is(Enchantments.SHARPNESS) && entry.getIntValue() == 5)
            || !stack.has(DataComponents.UNBREAKABLE) || !Objects.equals(stack.get(DataComponents.DAMAGE), 12)
            || itemName == null || !itemName.getString().equals("Quest reward")
            || !Boolean.FALSE.equals(stack.get(DataComponents.ENCHANTMENT_GLINT_OVERRIDE))
            || stack.has(DataComponents.REPAIR_COST)
            || !new net.minecraft.world.item.component.CustomModelData(
                List.of(12.5f), List.of(true, false), List.of("quest"), List.of(0x336699)).equals(model)
            || custom == null || !custom.copyTag().getCompoundOrEmpty("PublicBukkitValues")
                .getStringOr(QUEST.toString(), "").equals("dragon_slayer")) {
            throw new AssertionError("TCP returned an unexpected sword: " + stack.getComponentsPatch());
        }
    }
    private static final String MESSAGE = "Rust bridge says héllo";
    private static final String VIRTUAL_PACKET = "Rust bridge virtual packet";
    private static final String BROADCAST = "Rust bridge user broadcast";
    private static final String COMPONENT_BROADCAST = "Rust bridge component broadcast";
    private static final String PERMITTED_BROADCAST = "Rust bridge permitted broadcast";
    private static final String LEGACY_BROADCAST = "Rust bridge legacy broadcast";
    private static final String CONSOLE_BROADCAST = "Rust bridge console broadcast";
    private static final String DENIED_BROADCAST = "Rust bridge denied broadcast";
    private static final String PLAYER_STATE_COMMAND = "bridgeplayerstate";
    private static final Vec3 APPLIED_VELOCITY = new Vec3(0.5, 0.75, -0.25);
    private static final String POTION_VERIFIED = "Rust bridge potion effects verified";
    private static final String WORLD_EFFECTS_END = "Rust bridge world effects end";
    private static final String SCOREBOARDS_END = "Rust bridge scoreboards end";
    private static final String BOSS_BARS_END = "Rust bridge boss bars end";
    private static final String DIRECT_WORLD_SOUND = "probe:world_sound";
    private static final String COMMAND_ERROR = "An internal error occurred while attempting to perform this command";
    private static volatile boolean previewVerified;

    private static final class SpawnProbe {
        private static final List<LevelData.RespawnData> EXPECTED = List.of(
            LevelData.RespawnData.of(Level.OVERWORLD, new BlockPos(41, 64, 40), -31.5f, 12.25f),
            LevelData.RespawnData.of(Level.OVERWORLD, new BlockPos(42, 64, 40), 67.5f, 0),
            LevelData.RespawnData.of(Level.OVERWORLD, new BlockPos(43, 64, 40), 0, 0));
    }

    private static RuntimeException expectFailure(Class<? extends RuntimeException> expected, Runnable write) {
        try {
            write.run();
        } catch (RuntimeException failure) {
            if (expected.isInstance(failure)) return failure;
            throw new AssertionError("Expected " + expected.getSimpleName(), failure);
        }
        throw new AssertionError("Expected " + expected.getSimpleName());
    }

    static void verifyZeroHealth(Player player) {
        player.setHealth(0.0);
        if (!player.isDead() || player.getHealth() != 0.0) {
            throw new AssertionError("Zero health did not start the death transition");
        }
    }

    private static void verifyFlightAndExposure(Player player) {
        CompletableFuture.runAsync(() -> {
            expectFailure(IllegalStateException.class, () -> player.setAllowFlight(true));
            expectFailure(IllegalStateException.class, () -> player.setFlying(true));
            expectFailure(IllegalStateException.class, () -> player.setFireTicks(19));
            expectFailure(IllegalStateException.class, () -> player.setRemainingAir(410));
        }).join();

        player.setAllowFlight(false);
        if (player.getAllowFlight() || player.isFlying() || player.getMaximumAir() != 300) {
            throw new AssertionError("Unexpected initial player flight or maximum air");
        }
        var denied = expectFailure(IllegalArgumentException.class, () -> player.setFlying(true));
        if (!"Player is not allowed to fly (check #getAllowFlight())".equals(denied.getMessage())) {
            throw new AssertionError("Unexpected flight rejection", denied);
        }
        player.setAllowFlight(true);
        if (!player.getAllowFlight() || player.isFlying()) throw new AssertionError("Flight permission did not update");
        player.setFlying(true);
        if (!player.isFlying()) throw new AssertionError("Flying did not update");
        player.setAllowFlight(false);
        if (player.isFlying() || player.getAllowFlight()) throw new AssertionError("Revoking flight did not stop flying");
        player.setFlying(false);
        player.setFireTicks(19);
        if (player.getFireTicks() != 19) throw new AssertionError("Positive fire ticks did not round-trip");
        player.setFireTicks(-2);
        if (player.getFireTicks() != -2) throw new AssertionError("Signed fire ticks did not round-trip");
        player.setRemainingAir(-2);
        if (player.getRemainingAir() != -2) throw new AssertionError("Signed air supply did not round-trip");
        player.setRemainingAir(410);
        if (player.getRemainingAir() != 410 || player.getMaximumAir() != 300) {
            throw new AssertionError("Remaining air above maximum did not round-trip");
        }
    }

    private static void expectFailureMessage(Class<? extends RuntimeException> type, String message, Runnable write) {
        var failure = expectFailure(type, write);
        if (!message.equals(failure.getMessage())) throw new AssertionError("Unexpected player state rejection", failure);
    }

    private static void verifyVelocityAndSwing(LiveHost host, Plugin plugin, Player player) {
        var zero = new Vector();
        var returned = player.getVelocity();
        if (!returned.equals(zero)) throw new AssertionError("Default player velocity " + returned);
        returned.setX(2);
        if (!player.getVelocity().equals(zero)) throw new AssertionError("Player velocity leaked its backing state");

        var cancelled = new Vector(1, 0, 0);
        var invalid = new Vector(0, 1, 0);
        var proposed = new Vector(0, 0, 1);
        var applied = new Vector(APPLIED_VELOCITY.x, APPLIED_VELOCITY.y, APPLIED_VELOCITY.z);
        var listener = new Listener() {};
        var seen = new ArrayList<Vector>();
        var current = new ArrayList<Vector>();
        host.manager.registerEvent(PlayerVelocityEvent.class, listener, EventPriority.NORMAL, (ignored, raw) -> {
            var event = (PlayerVelocityEvent) raw;
            if (event.getPlayer() != player) return;
            var velocity = event.getVelocity();
            seen.add(velocity.clone());
            current.add(player.getVelocity());
            if (velocity.equals(cancelled)) {
                velocity.setX(3);
                event.setCancelled(true);
            } else if (velocity.equals(invalid)) {
                event.setVelocity(new Vector(0, 0, Double.NEGATIVE_INFINITY));
            } else {
                event.setVelocity(applied);
            }
        }, plugin, false);
        try {
            expectFailureMessage(IllegalArgumentException.class, "velocity", () -> player.setVelocity(null));
            expectFailure(IllegalArgumentException.class, () -> player.setVelocity(new Vector(Double.NaN, 0, 0)));
            expectFailure(IllegalArgumentException.class,
                () -> player.setVelocity(new Vector(Double.POSITIVE_INFINITY, 0, 0)));
            CompletableFuture.runAsync(() -> {
                expectFailureMessage(IllegalStateException.class, "Not on player owner", () -> player.setVelocity(proposed));
                expectFailureMessage(IllegalStateException.class, "Not on player owner", player::swingMainHand);
                expectFailureMessage(IllegalStateException.class, "Not on player owner", player::swingOffHand);
            }).join();
            player.setVelocity(cancelled);
            if (!player.getVelocity().equals(zero) || cancelled.getX() != 1) {
                throw new AssertionError("Cancelled velocity changed the player or the calling vector");
            }
            expectFailure(IllegalArgumentException.class, () -> player.setVelocity(invalid));
            if (!player.getVelocity().equals(zero)) throw new AssertionError("Invalid listener velocity was applied");
            player.setVelocity(proposed);
            if (!seen.equals(List.of(cancelled, invalid, proposed)) || !current.equals(List.of(zero, zero, zero))) {
                throw new AssertionError("Unexpected PlayerVelocityEvent sequence " + seen + ", live state " + current);
            }
            if (!player.getVelocity().equals(applied)) throw new AssertionError("Listener velocity was not applied");
            applied.setY(4);
            if (!player.getVelocity().equals(new Vector(0.5, 0.75, -0.25))) {
                throw new AssertionError("Player velocity changed with the event vector");
            }
        } finally {
            HandlerList.unregisterAll(listener);
        }
        if (host.api.playerSetItem(player.getEntityId(), 40, "minecraft:wooden_spear", 1) != 1) {
            throw new AssertionError("Could not equip an offhand spear");
        }
        player.swingMainHand();
        player.getScheduler().runDelayed(plugin, task -> {
            if (!player.getVelocity().equals(new Vector(0.5, 0.75, -0.25))) {
                throw new AssertionError("Applied velocity was lost when the mailbox drained");
            }
            player.swingOffHand();
        }, null, 8);
    }

    private static void verifyVelocityAndSwingPackets(LocalClient client, int id) throws Exception {
        // Compare the decoded value at the protocol's LP vector precision.
        var buffer = Unpooled.buffer();
        Vec3 expected;
        try {
            ClientboundSetEntityMotionPacket.STREAM_CODEC.encode(buffer, new ClientboundSetEntityMotionPacket(id, APPLIED_VELOCITY));
            expected = ClientboundSetEntityMotionPacket.STREAM_CODEC.decode(buffer).movement();
        } finally {
            buffer.release();
        }
        boolean sawMotion = false;
        boolean sawMainHand = false;
        while (true) {
            var packet = client.receivePlayPacket();
            if (packet instanceof ClientboundSetEntityMotionPacket motion && motion.id() == id) {
                if (sawMotion || !motion.movement().equals(expected)) {
                    throw new AssertionError("Unexpected player motion packet " + motion);
                }
                sawMotion = true;
            }
            if (packet instanceof ClientboundSwingAnimationPacket swing && swing.entityId() == id) {
                if (!sawMotion) throw new AssertionError("Missing approved motion packet before " + swing);
                if (!sawMainHand && swing.hand() == InteractionHand.MAIN_HAND && swing.animation().equals(SwingAnimation.DEFAULT)) {
                    sawMainHand = true;
                } else if (sawMainHand && swing.hand() == InteractionHand.OFF_HAND
                    && swing.animation().equals(new SwingAnimation(SwingAnimationType.STAB, 13))) {
                    return;
                } else {
                    throw new AssertionError("Unexpected player swing packet " + swing);
                }
            }
        }
    }

    private static void sendWorldEffects(LiveHost host, Player player) {
        var near = player.getLocation();
        var world = near.getWorld();
        var soundFar = near.clone().add(40, 0, 0);
        var pickup = Sound.ENTITY_EXPERIENCE_ORB_PICKUP;
        var chime = Sound.BLOCK_AMETHYST_BLOCK_CHIME;
        var players = SoundCategory.PLAYERS;
        var blocks = SoundCategory.BLOCKS;
        world.playSound(near, pickup, players, 1.0f, 1.25f, 42L);
        world.playSound(soundFar, pickup, players, 1.0f, 1.25f, 43L);
        world.playSound(soundFar, pickup, players, 3.0f, 1.25f, 44L);
        world.playSound(player, chime, blocks, 0.75f, 1.0f, 99L);
        var worldless = near.clone();
        worldless.setWorld(null);
        world.playSound(worldless, DIRECT_WORLD_SOUND, 0.5f, 0.75f);
        world.playSound((Location) null, pickup, 1.0f, 1.0f);
        world.playSound((org.bukkit.entity.Entity) null, "minecraft:block.amethyst_block.chime", blocks, 1.0f, 1.0f);
        world.playSound(near, (String) null, players, 1.0f, 1.0f);
        world.playSound(player, chime, null, 1.0f, 1.0f);
        CompletableFuture.runAsync(() -> expectFailureMessage(IllegalStateException.class, "Asynchronous play sound!",
            () -> world.playSound(near, pickup, players, 1.0f, 1.0f))).join();

        var dust = new Particle.DustOptions(Color.RED, 1.5f);
        var far = near.clone().add(60, 0, 0);
        world.spawnParticle(Particle.DUST, near, 3, 0.25, 0.5, 0.75, 0.0, dust, false);
        expectFailureMessage(IllegalArgumentException.class,
            "data (class java.lang.String) should be class org.bukkit.Particle$DustOptions",
            () -> world.spawnParticle(Particle.DUST, near, 1, "bad"));
        expectFailure(IllegalArgumentException.class, () -> world.spawnParticle(null, near, 1));
        expectFailure(NullPointerException.class, () -> world.spawnParticle(Particle.DUST, (Location) null, 1));
        world.spawnParticle(Particle.DUST, far, 11, 0, 0, 0, 0, dust, false);
        world.spawnParticle(Particle.DUST, far, 12, 0, 0, 0, 0, dust, true);
        world.spawnParticle(Particle.DUST, List.of(), null, near.getX(), near.getY(), near.getZ(),
            13, 0, 0, 0, 0, dust, false);
        world.spawnParticle(Particle.DUST, List.of(player), player, near.getX(), near.getY(), near.getZ(),
            14, 0, 0, 0, 0, dust, false);
        CompletableFuture.runAsync(() -> world.spawnParticle(Particle.DUST, null, player,
            far.getX(), far.getY(), far.getZ(), 16, 0, 0, 0, 0, dust, false)).join();
        world.spawnParticle(Particle.DUST, null, player, near.getX(), near.getY(), near.getZ(),
            17, 0, 0, 0, 0, dust, false);
        player.spawnParticle(Particle.DUST, near, 18, dust);
        player.spawnParticle(Particle.DUST, near.getX(), near.getY(), near.getZ(), 19,
            0.25, 0.5, 0.75, 1.25, 1.5, 1.75, dust, true, Particle.RandomizationType.ALTERNATIVE_WITH_SPEED);
        expectFailure(IllegalArgumentException.class, () -> player.spawnParticle(null, near, 1));
        expectFailure(NullPointerException.class, () -> player.spawnParticle(Particle.DUST, (Location) null, 1));
        for (var otherWorld : host.worlds.list()) {
            if (otherWorld == world) continue;
            otherWorld.playSound(near, pickup, players, 1.0f, 1.25f, 45L);
            otherWorld.playSound(player, chime, blocks, 0.75f, 1.0f, 100L);
            otherWorld.spawnParticle(Particle.DUST, List.of(player), null, near.getX(), near.getY(), near.getZ(),
                15, 0, 0, 0, 0, dust, true);
        }
        for (var viewer : world.getPlayers()) {
            viewer.sendMessage(Component.text(WORLD_EFFECTS_END));
        }
    }

    private static final class WorldEffectsPackets {
        private final Set<Long> sounds = new HashSet<>();
        private final Set<Integer> particles = new HashSet<>();
        private boolean directSound, complete;

        void read(Object packet, int playerId, boolean self) {
            if (packet instanceof ClientboundSoundPacket sound
                && sound.getSound().value().equals(SoundEvents.EXPERIENCE_ORB_PICKUP)) {
                long seed = sound.getSeed();
                if ((seed != 42 && seed != 44) || !sounds.add(seed) || sound.getSource() != SoundSource.PLAYERS
                    || sound.getVolume() != (seed == 42 ? 1.0f : 3.0f) || sound.getPitch() != 1.25f) {
                    throw new AssertionError("Unexpected world positional sound with seed " + seed);
                }
            } else if (packet instanceof ClientboundSoundPacket sound
                && sound.getSound().value().location().toString().equals(DIRECT_WORLD_SOUND)) {
                if (directSound || sound.getSound().unwrapKey().isPresent() || sound.getSource() != SoundSource.MASTER
                    || sound.getVolume() != 0.5f || sound.getPitch() != 0.75f) {
                    throw new AssertionError("Unexpected direct world sound");
                }
                directSound = true;
            } else if (packet instanceof ClientboundSoundEntityPacket sound
                && sound.getSound().value().equals(SoundEvents.AMETHYST_BLOCK_CHIME)) {
                if (sound.getId() != playerId || sound.getSeed() != 99L || !sounds.add(sound.getSeed())
                    || sound.getSource() != SoundSource.BLOCKS || sound.getVolume() != 0.75f || sound.getPitch() != 1.0f) {
                    throw new AssertionError("Unexpected world entity sound");
                }
            } else if (packet instanceof ClientboundLevelParticlesPacket dust && dust.particle() instanceof DustParticleOptions options) {
                int count = dust.count();
                boolean offset = count == 3 || count == 19;
                var randomization = count == 19 ? ClientboundLevelParticlesPacket.RandomizationType.ALTERNATIVE_WITH_SPEED
                    : ClientboundLevelParticlesPacket.RandomizationType.DEFAULT;
                if ((count != 3 && count != 12 && count != 17 && !(self && (count == 14 || count == 18 || count == 19)))
                    || !particles.add(count) || dust.overrideLimiter() != (count == 12 || count == 19) || dust.alwaysShow()
                    || dust.xDist() != (offset ? 0.25f : 0) || dust.yDist() != (offset ? 0.5f : 0)
                    || dust.zDist() != (offset ? 0.75f : 0)
                    || dust.xMaxSpeed() != (count == 19 ? 1.25f : count == 18 ? 1 : 0)
                    || dust.yMaxSpeed() != (count == 19 ? 1.5f : count == 18 ? 1 : 0)
                    || dust.zMaxSpeed() != (count == 19 ? 1.75f : count == 18 ? 1 : 0)
                    || dust.randomizationType() != randomization
                    || !options.getColor().equals(new org.joml.Vector3f(1, 0, 0)) || options.getScale() != 1.5f) {
                    throw new AssertionError("Unexpected world dust packet " + dust);
                }
            } else if (packet instanceof ClientboundSystemChatPacket chat && chat.content().getString().equals(WORLD_EFFECTS_END)) {
                var expectedParticles = self ? Set.of(3, 12, 14, 17, 18, 19) : Set.of(3, 12, 17);
                if (!directSound || !sounds.equals(Set.of(42L, 44L, 99L)) || !particles.equals(expectedParticles)) {
                    throw new AssertionError("Missing world effects, received sounds " + sounds + " and particles " + particles);
                }
                complete = true;
            }
        }
    }

    private static final BlockPos FAKE_SINGLE = new BlockPos(40, 80, 40);
    private static final BlockPos FAKE_COLLECTION = FAKE_SINGLE.east();
    private static final BlockPos FAKE_DEPRECATED = FAKE_COLLECTION.east();
    private static final BlockPos FAKE_FOREIGN = FAKE_DEPRECATED.east();
    private static final BlockPos COMPASS_TARGET = new BlockPos(-23, 78, 114);
    private static final String PRESENTATION_END = "private player presentation complete";
    private static final float XP_PROGRESS = ((0.5f + 15f / 17f) - 1f) * 17f / 19f;

    @SuppressWarnings({"deprecation", "removal"})
    private static void verifyPrivatePlayerState(Player player) {
        var world = player.getWorld();
        var spawn = world.getSpawnLocation();
        var compass = player.getCompassTarget();
        if (!spawn.equals(compass) || player.getPing() < 0) {
            throw new AssertionError("Unexpected initial compass target or latency");
        }

        var single = new Location(world, FAKE_SINGLE.getX(), FAKE_SINGLE.getY(), FAKE_SINGLE.getZ());
        var gold = Blocks.GOLD_BLOCK.defaultBlockState().asBlockData();
        var collection = world.getBlockAt(FAKE_COLLECTION.getX(), FAKE_COLLECTION.getY(), FAKE_COLLECTION.getZ());
        var deprecated = world.getBlockAt(FAKE_DEPRECATED.getX(), FAKE_DEPRECATED.getY(), FAKE_DEPRECATED.getZ());
        var otherWorld = org.mockito.Mockito.mock(World.class);
        var foreign = org.mockito.Mockito.mock(org.bukkit.block.BlockState.class);
        org.mockito.Mockito.when(foreign.isPlaced()).thenReturn(true);
        org.mockito.Mockito.when(foreign.getWorld()).thenReturn(otherWorld);
        expectFailure(IllegalArgumentException.class, () -> player.sendBlockChange(null, gold));
        expectFailure(IllegalArgumentException.class, () -> player.sendBlockChange(single, null));
        expectFailure(IllegalArgumentException.class, () -> player.sendBlockChanges(null));
        expectFailure(IllegalArgumentException.class, () -> player.sendBlockChanges(Arrays.asList(foreign, null)));
        var collectionState = collection.getState();
        var deprecatedState = deprecated.getState();
        CompletableFuture.runAsync(() -> {
            player.sendBlockChange(single, gold);
            player.sendBlockChange(new Location(otherWorld, FAKE_FOREIGN.getX(), FAKE_FOREIGN.getY(), FAKE_FOREIGN.getZ()), gold);
            player.sendBlockChanges(List.of(foreign, collectionState));
            player.sendBlockChanges(List.of(deprecatedState), true);
        }).join();
        if (!world.getBlockAt(single).getType().isAir() || !collection.getType().isAir()
            || !deprecated.getType().isAir()) {
            throw new AssertionError("Fake block update modified the world");
        }

        expectFailure(IllegalArgumentException.class, () -> player.setCompassTarget(null));
        player.setCompassTarget(new Location(world, COMPASS_TARGET.getX() + 0.5, COMPASS_TARGET.getY(),
            COMPASS_TARGET.getZ(), 35f, -10f));
        if (!player.getCompassTarget().equals(new Location(world, COMPASS_TARGET.getX(), COMPASS_TARGET.getY(),
            COMPASS_TARGET.getZ())) || !spawn.equals(world.getSpawnLocation())) {
            throw new AssertionError("Private compass change lost its target or changed the world spawn");
        }

        var name = Component.text(player.getName());
        if (!player.displayName().equals(name) || !player.getDisplayName().equals(player.getName())) {
            throw new AssertionError("Display name did not default to the account name");
        }
        var hero = Component.text("Hero");
        player.displayName(hero);
        if (!hero.equals(player.displayName()) || !"Hero".equals(player.getDisplayName())) {
            throw new AssertionError("Adventure display name did not round-trip");
        }
        var serializer = LegacyComponentSerializer.legacySection();
        String legacyName = ChatColor.GOLD + "Champion" + ChatColor.RED;
        var legacyComponent = serializer.deserialize(legacyName);
        player.setDisplayName(legacyName);
        if (!legacyComponent.equals(player.displayName())
            || !(serializer.serialize(legacyComponent) + ChatColor.getLastColors(legacyName)).equals(player.getDisplayName())) {
            throw new AssertionError("Legacy display name lost its trailing color");
        }
        player.displayName(null);
        if (!name.equals(player.displayName())) throw new AssertionError("Adventure display name did not reset");
        player.displayName(hero);
        player.setDisplayName(null);
        if (!name.equals(player.displayName()) || !player.getName().equals(player.getDisplayName())) {
            throw new AssertionError("Legacy display name did not reset");
        }

        CompletableFuture.runAsync(() -> {
            for (Runnable write : List.<Runnable>of(() -> player.setLevel(5), () -> player.setExp(0.5f),
                () -> player.giveExp(15), () -> player.giveExpLevels(2), () -> player.setTotalExperience(301))) {
                expectFailureMessage(IllegalStateException.class, "Not on player owner", write);
            }
        }).join();
        expectFailure(IllegalArgumentException.class, () -> player.setExp(-0.1f));
        expectFailure(IllegalArgumentException.class, () -> player.setExp(1.1f));
        expectFailure(IllegalArgumentException.class, () -> player.setExp(Float.NaN));
        expectFailure(IllegalArgumentException.class, () -> player.setLevel(-1));
        expectFailure(IllegalArgumentException.class, () -> player.setTotalExperience(-1));
        player.setLevel(5);
        player.setExp(0.5f);
        if (player.getLevel() != 5 || player.getExp() != 0.5f || player.getExpToLevel() != 17) {
            throw new AssertionError("XP level and progress edits were not visible on the owner");
        }
        player.giveExp(15);
        if (player.getLevel() != 6 || player.getExp() != XP_PROGRESS || player.getTotalExperience() != 15) {
            throw new AssertionError("XP point grant did not cross the level boundary");
        }
        player.giveExpLevels(2);
        player.setTotalExperience(301);
        if (player.getLevel() != 8 || player.getExpToLevel() != 23 || player.getExp() != XP_PROGRESS
            || player.getTotalExperience() != 301) {
            throw new AssertionError("XP level grant and earned total were not independent");
        }
        var marker = Component.text(PRESENTATION_END);
        player.sendMessage(marker);
        Objects.requireNonNull(Bukkit.getPlayerExact("BridgeObserver")).sendMessage(marker);
    }

    private static void verifyPrivatePlayerPackets(LocalClient client, boolean recipient) throws Exception {
        var blocks = new HashSet<BlockPos>();
        boolean compass = false, xp = false, done = false;
        while (!done || recipient && (blocks.size() != 3 || !compass || !xp)) {
            var packet = client.receivePlayPacket();
            if (packet instanceof ClientboundBlockUpdatePacket block) {
                var pos = block.getPos();
                if (pos.equals(FAKE_FOREIGN)) throw new AssertionError("Received a foreign world's fake block");
                if (Set.of(FAKE_SINGLE, FAKE_COLLECTION, FAKE_DEPRECATED).contains(pos)) {
                    var expected = pos.equals(FAKE_SINGLE) ? Blocks.GOLD_BLOCK : Blocks.AIR;
                    if (!recipient || !block.getBlockState().is(expected) || !blocks.add(pos)) {
                        throw new AssertionError("Unexpected fake block update " + pos);
                    }
                }
            } else if (packet instanceof ClientboundSetDefaultSpawnPositionPacket change
                && change.respawnData().pos().equals(COMPASS_TARGET)) {
                var data = change.respawnData();
                if (!recipient || compass || !data.dimension().equals(Level.OVERWORLD)
                    || data.yaw() != 35f || data.pitch() != -10f) {
                    throw new AssertionError("Unexpected private compass packet " + data);
                }
                compass = true;
            } else if (packet instanceof ClientboundSetExperiencePacket change && change.getTotalExperience() == 301) {
                if (!recipient || xp || change.getExperienceProgress() != XP_PROGRESS || change.getExperienceLevel() != 8) {
                    throw new AssertionError("Unexpected private experience packet");
                }
                xp = true;
            } else if (packet instanceof ClientboundSystemChatPacket chat && chat.content().getString().equals(PRESENTATION_END)) {
                done = true;
            }
        }
    }

    private static void verifyMotionAndVisualMutators(Player player) {
        if (player.getFlySpeed() != 0.1f || player.getWalkSpeed() != 0.2f
            || player.getMaxFreezeTicks() != 140 || player.getFreezeTicks() != 0 || player.isFrozen()
            || player.isGlowing() || player.isInvisible()) {
            throw new AssertionError("Unexpected default player speed, freeze ticks or visual flags");
        }
        expectFailureMessage(IllegalArgumentException.class, "Speed value (1.5) need to be between -1 and 1",
            () -> player.setFlySpeed(1.5f));
        expectFailureMessage(IllegalArgumentException.class, "Speed value (-1.5) need to be between -1 and 1",
            () -> player.setWalkSpeed(-1.5f));
        expectFailureMessage(IllegalArgumentException.class, "Speed value (NaN) need to be between -1 and 1",
            () -> player.setFlySpeed(Float.NaN));
        expectFailureMessage(IllegalArgumentException.class, "Ticks (-1) cannot be less than 0",
            () -> player.setFreezeTicks(-1));

        CompletableFuture.runAsync(() -> {
            for (Runnable write : java.util.List.<Runnable>of(
                () -> player.setFlySpeed(0.4f), () -> player.setWalkSpeed(0.3f),
                () -> player.setFreezeTicks(140), () -> player.setGlowing(true), () -> player.setInvisible(true))) {
                expectFailureMessage(IllegalStateException.class, "Not on player owner", write);
            }
        }).join();

        player.setFlySpeed(0.4f);
        player.setWalkSpeed(0.3f);
        if (player.getFlySpeed() != 0.4f || player.getWalkSpeed() != 0.3f) {
            throw new AssertionError("Player speeds did not round-trip");
        }
        player.setFreezeTicks(140);
        if (player.getFreezeTicks() != 140 || !player.isFrozen()) throw new AssertionError("Player did not freeze");
        player.setFreezeTicks(20);
        if (player.getFreezeTicks() != 20 || player.isFrozen()) throw new AssertionError("Player did not thaw");

        player.setGlowing(true);
        if (!player.isGlowing() || player.isInvisible()) throw new AssertionError("Glowing did not set");
        player.setInvisible(true);
        if (!player.isGlowing() || !player.isInvisible()) throw new AssertionError("Invisible did not set");
        player.setGlowing(false);
        if (player.isGlowing() || !player.isInvisible()) throw new AssertionError("Glowing did not clear");
        player.setInvisible(false);
        if (player.isGlowing() || player.isInvisible()) throw new AssertionError("Invisible did not clear");
    }

    @SuppressWarnings("deprecation")
    private static void verifyPotionEffects(LiveHost host, Plugin plugin, Player player) {
        var speedType = PotionEffectType.SPEED;
        var speed = new PotionEffect(speedType, 200, 1, false, true, true);
        var strongerSpeed = new PotionEffect(speedType, 240, 2, true, false, false);
        var nightVision = new PotionEffect(PotionEffectType.NIGHT_VISION, -1, 0, true, false, true);
        var glowing = new PotionEffect(PotionEffectType.GLOWING, 200, 0, false, false, false);
        var invisible = new PotionEffect(PotionEffectType.INVISIBILITY, 200, 0, false, false, true);
        var rejected = new PotionEffect(PotionEffectType.LUCK, 200, 0);
        if (player.hasPotionEffect(speedType) || player.getPotionEffect(speedType) != null
            || !player.getActivePotionEffects().isEmpty() || player.clearActivePotionEffects()) {
            throw new AssertionError("Expected an empty initial potion snapshot");
        }
        for (Runnable write : List.<Runnable>of(
            () -> player.addPotionEffect(null), () -> player.addPotionEffect(null, true),
            () -> player.addPotionEffects(null), () -> player.hasPotionEffect(null),
            () -> player.getPotionEffect(null), () -> player.removePotionEffect(null))) {
            expectFailure(IllegalArgumentException.class, write);
        }
        CompletableFuture.runAsync(() -> {
            for (Runnable write : List.<Runnable>of(() -> player.addPotionEffect(speed),
                () -> player.removePotionEffect(speedType), player::clearActivePotionEffects)) {
                expectFailureMessage(IllegalStateException.class, "Not on player owner", write);
            }
        }).join();

        var listener = new Listener() {};
        var actions = new ArrayList<Action>();
        var causes = new HashSet<EntityPotionEffectEvent.Cause>();
        var removals = new ArrayList<PotionEffectType>();
        host.manager.registerEvent(EntityPotionEffectEvent.class, listener, EventPriority.NORMAL, (ignored, raw) -> {
            var event = (EntityPotionEffectEvent) raw;
            if (event.getEntity() != player) return;
            var action = event.getAction();
            var type = event.getModifiedType();
            actions.add(action);
            causes.add(event.getCause());
            if (type == PotionEffectType.LUCK) event.setCancelled(true);
            if (action == Action.CHANGED && event.getNewEffect().getDuration() == 300) event.setOverride(false);
            if (action == Action.REMOVED) {
                removals.add(type);
                if (removals.size() == 1) event.setCancelled(true);
            }
        }, plugin, false);
        try {
            if (!player.addPotionEffect(speed) || !player.hasPotionEffect(speedType)
                || !speed.equals(player.getPotionEffect(speedType))) {
                throw new AssertionError("Speed didn't round-trip");
            }
            var original = player.getActivePotionEffects();
            if (!original.equals(List.of(speed))
                || player.addPotionEffect(new PotionEffect(speedType, 300, 2), true)
                || !speed.equals(player.getPotionEffect(speedType))
                || !player.addPotionEffect(strongerSpeed)
                || !strongerSpeed.equals(player.getPotionEffect(speedType))
                || !original.equals(List.of(speed))) {
                throw new AssertionError("Speed snapshot or event override is incorrect");
            }
            if (!player.addPotionEffects(List.of(nightVision, glowing))
                || player.addPotionEffects(List.of(rejected, invisible))
                || player.hasPotionEffect(PotionEffectType.LUCK)
                || !player.isGlowing() || !player.isInvisible()
                || !Set.copyOf(player.getActivePotionEffects()).equals(Set.of(strongerSpeed, nightVision, glowing, invisible))) {
                throw new AssertionError("Potion batch or shared flags are incorrect");
            }
            original.clear();
            if (!strongerSpeed.equals(player.getPotionEffect(speedType))) {
                throw new AssertionError("Changing a snapshot modified the player");
            }
            player.removePotionEffect(speedType);
            if (!player.hasPotionEffect(speedType)) throw new AssertionError("Removal cancellation failed");
            player.removePotionEffect(speedType);
            if (player.getPotionEffect(speedType) != null
                || !Set.copyOf(player.getActivePotionEffects()).equals(Set.of(nightVision, glowing, invisible))) {
                throw new AssertionError("Removal changed the wrong effects");
            }
            if (!player.clearActivePotionEffects() || !player.getActivePotionEffects().isEmpty()
                || player.clearActivePotionEffects() || player.isGlowing() || player.isInvisible()) {
                throw new AssertionError("Potion clear didn't restore the initial state");
            }
            if (!causes.equals(Set.of(EntityPotionEffectEvent.Cause.PLUGIN))
                || !actions.equals(List.of(Action.ADDED, Action.CHANGED, Action.CHANGED, Action.ADDED, Action.ADDED,
                    Action.ADDED, Action.ADDED, Action.REMOVED, Action.REMOVED, Action.CLEARED, Action.CLEARED, Action.CLEARED))) {
                throw new AssertionError("Unexpected potion effect events " + actions + " " + causes);
            }
        } finally {
            HandlerList.unregisterAll(listener);
        }
    }

    private static void verifySpawnedMetadata(org.bukkit.entity.Entity cow) {
        cow.setCustomName("Temporary Name");
        if (!"Temporary Name".equals(cow.getCustomName())) throw new AssertionError("Legacy name setter failed");
        cow.customName(null);
        if (cow.customName() != null) throw new AssertionError("Name clear failed");
        var bossName = Component.text("Arena Boss");
        cow.customName(bossName);
        cow.setCustomNameVisible(true);
        cow.setGlowing(true);
        cow.setSilent(true);
        cow.setInvulnerable(true);
        CompletableFuture.runAsync(() -> {
            expectFailureMessage(IllegalStateException.class, "Not on entity owner", () -> cow.setGlowing(false));
            expectFailureMessage(IllegalStateException.class, "Not on entity owner", () -> cow.setCustomName("Wrong owner"));
        }).join();
        if (!bossName.equals(cow.customName()) || !"Arena Boss".equals(cow.getCustomName())
            || !cow.isCustomNameVisible() || !cow.isGlowing() || !cow.isSilent() || !cow.isInvulnerable()) {
            throw new AssertionError("Live entity metadata read-back failed");
        }
    }

    private static final class SpawnedMetadata {
        private int seen;

        void read(ClientboundSetEntityDataPacket data) {
            for (var field : data.packedItems()) {
                if (field.id() == 0 && field.value() instanceof Byte flags && (flags & 0x40) != 0) seen |= 1;
                if (field.id() == 2 && field.value() instanceof java.util.Optional<?> name
                    && name.orElse(null) instanceof net.minecraft.network.chat.Component component
                    && component.getString().equals("Arena Boss")) seen |= 2;
                if (field.id() == 3 && Boolean.TRUE.equals(field.value())) seen |= 4;
                if (field.id() == 4 && Boolean.TRUE.equals(field.value())) seen |= 8;
            }
        }

        boolean complete() { return seen == 15; }
    }

    private static final class PotionMetadata {
        private static final int[] FLAGS = {0x40, 0x60, 0x20, 0};
        private int flags;
        private boolean colored, cleared;

        void read(ClientboundSetEntityDataPacket data) {
            for (var field : data.packedItems()) {
                if (field.id() == 0 && field.value() instanceof Byte value
                    && flags < FLAGS.length && (value & 0x60) == FLAGS[flags]) {
                    flags++;
                }
                if (field.id() == 10 && field.value() instanceof List<?> particles) {
                    if (particles.size() == 1
                        && particles.getFirst() instanceof net.minecraft.core.particles.ColorParticleOption color
                        && color.getAlpha() == 1 && color.getRed() == 0x33 / 255F
                        && color.getGreen() == 0xeb / 255F && color.getBlue() == 1) {
                        colored = true;
                    } else if (colored && particles.isEmpty()) {
                        cleared = true;
                    }
                }
            }
        }

        boolean flagsComplete() { return flags == FLAGS.length; }
        boolean particlesComplete() { return colored && cleared; }
    }

    private static final class MotionMetadata {
        private static final int[] FREEZE_TICKS = {140, 20};
        private static final int[] VISUAL_FLAGS = {0x40, 0x60, 0x20, 0};
        private int freeze, flags;

        void read(ClientboundSetEntityDataPacket data) {
            for (var field : data.packedItems()) {
                if (field.id() == 7 && field.value() instanceof Integer ticks
                    && freeze < FREEZE_TICKS.length && ticks == FREEZE_TICKS[freeze]) {
                    freeze++;
                }
                if (field.id() == 0 && field.value() instanceof Byte value
                    && flags < VISUAL_FLAGS.length && (value & 0x60) == VISUAL_FLAGS[flags]) {
                    flags++;
                }
            }
        }

        boolean complete() {
            return freeze == FREEZE_TICKS.length && flags == VISUAL_FLAGS.length;
        }
    }

    static void verifyPreview(LiveHost host, Player player, BlockPos pos, int proposed) {
        if (!pos.equals(FURNACE)) return;
        var api = host.api;
        int dimension = host.worlds.index(player.getWorld());
        int stone = api.blockStateId("stone");
        if (stone < 0 || api.blockStateAt(dimension, pos.getX(), pos.getY(), pos.getZ()) != proposed
            || api.blockSet(dimension, EDIT.getX(), EDIT.getY(), EDIT.getZ(), stone) != -1
            || api.removeEntity(dimension, Integer.MAX_VALUE) != -1) {
            throw new AssertionError("Live block placement preview must be read-only");
        }
        expectFailure(UnsupportedOperationException.class, () -> player.getWorld()
            .getBlockAt(EDIT.getX(), EDIT.getY(), EDIT.getZ()).setType(Material.STONE, false));
        expectFailure(UnsupportedOperationException.class, () -> player.getWorld()
            .spawnEntity(player.getLocation(), EntityType.SHEEP));
        expectFailure(IllegalStateException.class, () -> player.getWorld()
            .spawnEntity(player.getLocation().add(50_000, 0, 0), EntityType.SHEEP));
        var world = player.getWorld();
        var stack = new ItemStack(Material.EMERALD, 2);
        expectFailure(UnsupportedOperationException.class, () -> world.dropItem(player.getLocation(), stack));
        expectFailure(UnsupportedOperationException.class, () -> world.dropItemNaturally(player.getLocation(), stack));
        expectFailure(IllegalStateException.class, () -> world.dropItem(player.getLocation().add(50_000, 0, 0), stack));
        expectFailure(UnsupportedOperationException.class, () -> world.strikeLightningEffect(player.getLocation()));
        if (world.createExplosion(player.getLocation(), 0, false, false)) {
            throw new AssertionError("A placement preview accepted a reentrant explosion");
        }
        previewVerified = true;
    }

    @SuppressWarnings("deprecation")
    private static void verifyBroadcasts(Player player) {
        var permission = "bridge.paper";
        var admin = Server.BROADCAST_CHANNEL_ADMINISTRATIVE;
        var online = Bukkit.getOnlinePlayers();
        var console = Bukkit.getConsoleSender();
        int users = (int) online.stream().filter(p -> p.hasPermission(Server.BROADCAST_CHANNEL_USERS)).count();
        int permitted = (int) online.stream().filter(p -> p.hasPermission(permission)).count();
        if (!player.hasPermission(permission) || player.hasPermission(admin)
            || !console.hasPermission(Server.BROADCAST_CHANNEL_USERS) || !console.hasPermission(admin)) {
            throw new AssertionError("Unexpected broadcast fixture permissions");
        }
        var counts = java.util.List.of(
            Bukkit.broadcastMessage(BROADCAST),
            Bukkit.broadcast(Component.text(COMPONENT_BROADCAST)),
            Bukkit.broadcast(Component.text(PERMITTED_BROADCAST), permission),
            Bukkit.broadcast("§a" + LEGACY_BROADCAST, permission),
            Bukkit.broadcast(Component.text(CONSOLE_BROADCAST), admin),
            Bukkit.broadcast(Component.text(DENIED_BROADCAST), "bridge.missing"));
        var expected = java.util.List.of(users + 1, users + 1, permitted + 1, permitted + 1, 1, 0);
        if (!counts.equals(expected)) {
            throw new AssertionError("Broadcast counts " + counts + " expected " + expected);
        }
    }

    private static int[] verifyLightning(LiveHost host, Location at) {
        var world = at.getWorld();
        expectFailure(IllegalArgumentException.class, () -> world.strikeLightning(null));
        expectFailure(IllegalArgumentException.class, () -> world.strikeLightningEffect(new Location(null, 0, 64, 0)));
        CompletableFuture.runAsync(() -> {
            expectFailure(IllegalStateException.class, () -> world.strikeLightning(at));
            expectFailure(IllegalStateException.class, () -> world.strikeLightningEffect(at));
        }).join();

        var plugin = host.manager.getPlugin("BridgePaper");
        var listener = new Listener() {};
        var events = new java.util.HashMap<Integer, Boolean>();
        var cancelledAt = at.clone().add(0, 18, 0);
        var cancelledUuids = new HashSet<java.util.UUID>();
        host.manager.registerEvent(LightningStrikeEvent.class, listener, EventPriority.NORMAL, (ignored, event) -> {
            var strike = (LightningStrikeEvent) event;
            if (strike.getCause() == LightningStrikeEvent.Cause.CUSTOM && strike.getWorld() == world) {
                var bolt = strike.getLightning();
                events.put(bolt.getEntityId(), bolt.isEffect());
                if (bolt.getLocation().equals(cancelledAt)) {
                    cancelledUuids.add(bolt.getUniqueId());
                    strike.setCancelled(true);
                }
            }
        }, plugin);
        try {
            var realAt = at.clone().add(0, 14, 0);
            var effect = world.strikeLightningEffect(at);
            var real = world.strikeLightning(realAt);
            checkLightning(effect, at, true);
            checkLightning(real, realAt, false);
            if (effect.isDead() || !effect.isValid() || world.getEntity(effect.getUniqueId()) != effect
                || world.getEntity(real.getUniqueId()) != real) {
                throw new AssertionError("Missing live lightning identity");
            }
            var cancelled = world.strikeLightningEffect(cancelledAt);
            checkLightning(cancelled, cancelledAt, true);
            if (!cancelledUuids.contains(cancelled.getUniqueId()) || cancelled.isValid()
                || !cancelled.isDead() || world.getEntity(cancelled.getUniqueId()) != null) {
                throw new AssertionError("Cancelled lightning became live or lost its identity");
            }
            if (effect.getEntityId() == real.getEntityId()
                || !Boolean.TRUE.equals(events.get(effect.getEntityId()))
                || !Boolean.FALSE.equals(events.get(real.getEntityId()))) {
                throw new AssertionError("Missing custom lightning events");
            }
            return new int[]{effect.getEntityId(), real.getEntityId()};
        } finally {
            HandlerList.unregisterAll(listener);
        }
    }

    private static void checkLightning(LightningStrike bolt, Location at, boolean effect) {
        if (bolt.getEntityId() <= 0 || bolt.isEffect() != effect || bolt.getWorld() != at.getWorld()
            || bolt.getType() != EntityType.LIGHTNING_BOLT
            || !bolt.getLocation().toVector().equals(at.toVector())) {
            throw new AssertionError("Unexpected lightning view");
        }
    }

    private static void verifyExplosions(LiveHost host, Location location) {
        var world = location.getWorld();
        var center = Vec3.atCenterOf(BLAST);
        var at = new Location(world, center.x, center.y, center.z);
        var origin = world.getBlockAt(at);
        var dirt = world.getBlockAt(at.clone().add(1, 0, 0));
        if (!Boolean.TRUE.equals(world.getGameRuleValue(GameRules.BLOCK_EXPLOSION_DROP_DECAY))) {
            throw new AssertionError("The explosion probe requires block drop decay to be enabled");
        }
        origin.setType(Material.STONE, false);
        dirt.setType(Material.DIRT, false);
        world.getBlockAt(at.clone().add(0, -1, 0)).setType(Material.BEDROCK, false);

        expectFailure(IllegalArgumentException.class, () -> world.createExplosion((Location) null, 4));
        expectFailure(IllegalArgumentException.class, () -> world.createExplosion(new Location(null, 0, 90, 0), 4));
        expectFailure(IllegalArgumentException.class, () -> world.createExplosion(at, Float.NaN));
        expectFailure(IllegalArgumentException.class, () -> world.createExplosion(at, -1));
        expectFailure(IllegalArgumentException.class, () -> world.createExplosion(at, Float.POSITIVE_INFINITY));
        if (world.createExplosion(at.getX(), world.getMaxHeight(), at.getZ(), 4)) {
            throw new AssertionError("Accepted an out-of-range explosion");
        }
        expectFailure(IllegalArgumentException.class, () -> world.createExplosion(Double.POSITIVE_INFINITY, 90, 0, 4));
        CompletableFuture.runAsync(() -> expectFailure(IllegalStateException.class,
            () -> world.createExplosion(at, 4))).join();
        expectFailure(IllegalStateException.class, () -> world.createExplosion(at.clone().add(50_000, 0, 0), 4));

        // The remaining convenience overloads use a separate, empty origin.
        var empty = at.clone().add(0, 8, 0);
        if (!world.createExplosion(empty, 0)
            || !world.createExplosion(empty, 0, false)
            || !world.createExplosion(empty.getX(), empty.getY(), empty.getZ(), 0, false)) {
            throw new AssertionError("A convenience overload rejected an owner-local explosion");
        }

        var listener = new Listener() {};
        var plugin = host.manager.getPlugin("BridgePaper");
        int[] calls = {0};
        var originLocation = origin.getLocation();
        var dirtLocation = dirt.getLocation();
        host.manager.registerEvent(BlockExplodeEvent.class, listener, EventPriority.NORMAL, (ignored, event) -> {
            var blast = (BlockExplodeEvent) event;
            if (!blast.getBlock().getLocation().equals(originLocation)) return;
            var targets = blast.blockList().stream().map(org.bukkit.block.Block::getLocation).toList();
            if (blast.getExplosionResult() != ExplosionResult.DESTROY || blast.getYield() != 1.0f
                || blast.getExplodedBlockState().getType() != Material.STONE
                || !targets.contains(originLocation) || !targets.contains(dirtLocation)) {
                throw new AssertionError("Unexpected block explosion snapshot or targets");
            }
            if (world.createExplosion(at, 0, false, false)) {
                throw new AssertionError("A block explosion event accepted a reentrant explosion");
            }
            blast.setCancelled(++calls[0] == 1);
        }, plugin);
        try {
            if (!world.createExplosion(at.getX(), at.getY(), at.getZ(), 4, false, false)
                || origin.getType() != Material.STONE || dirt.getType() != Material.DIRT || calls[0] != 0) {
                throw new AssertionError("A non-destructive explosion changed blocks or dispatched BlockExplodeEvent");
            }
            if (world.createExplosion(at, 4, false, true)
                || origin.getType() != Material.STONE || dirt.getType() != Material.DIRT || calls[0] != 1) {
                throw new AssertionError("A cancelled explosion changed blocks or returned success");
            }
            if (!world.createExplosion(at.getX(), at.getY(), at.getZ(), 4)
                || !origin.getType().isAir() || !dirt.getType().isAir() || calls[0] != 2) {
                throw new AssertionError("The approved explosion did not remove both targets");
            }
        } finally {
            HandlerList.unregisterAll(listener);
        }
    }

    private static void verifyCommandDispatch(LiveHost host, Plugin plugin, Player player) {
        var console = Bukkit.getConsoleSender();
        expectFailureMessage(IllegalArgumentException.class, "sender cannot be null",
            () -> Bukkit.dispatchCommand(null, "probe-cmd"));
        expectFailureMessage(IllegalArgumentException.class, "commandLine cannot be null",
            () -> Bukkit.dispatchCommand(console, null));
        expectFailureMessage(IllegalArgumentException.class, "command cannot be null",
            () -> player.performCommand(null));
        CompletableFuture.runAsync(() -> expectFailureMessage(IllegalStateException.class, "Dispatching command async",
            () -> player.performCommand("probe-cmd"))).join();
        expectFailureMessage(IllegalStateException.class, "Dispatching command async",
            () -> Bukkit.dispatchCommand(console, "probe-cmd"));
        var unsupported = org.mockito.Mockito.mock(CommandSender.class);
        expectFailureMessage(UnsupportedOperationException.class, "Dispatching command for " + unsupported,
            () -> Bukkit.dispatchCommand(unsupported, "probe-cmd"));

        PluginCommand probe;
        try {
            var constructor = PluginCommand.class.getDeclaredConstructor(String.class, Plugin.class);
            constructor.setAccessible(true);
            probe = constructor.newInstance("probe-cmd", plugin);
        } catch (ReflectiveOperationException failure) {
            throw new AssertionError("Could not create the plugin command probe", failure);
        }
        var runs = new ArrayList<CommandSender>();
        probe.setExecutor((sender, command, label, args) -> {
            if (List.of(args).equals(List.of("fail"))) throw new IllegalStateException("Probe command failure");
            if (!label.equals("probe-cmd") || !List.of(args).equals(List.of("one", "two"))) {
                throw new AssertionError("Dispatch received unexpected label or arguments");
            }
            runs.add(sender);
            return true;
        });
        Bukkit.getCommandMap().register("rustoliaprobe", probe);
        probe.setPermission("bridge.missing");
        if (!player.performCommand("probe-cmd one two") || !runs.isEmpty()) {
            throw new AssertionError("PluginCommand permission check failed");
        }
        probe.setPermission(null);
        if (!player.performCommand(" /probe-cmd\t one   two ") || !player.performCommand("probe-cmd fail")
            || !runs.equals(List.of(player))
            || player.performCommand("probe-unknown") || player.performCommand(" //probe-cmd one two")
            || player.performCommand(" /   ")) {
            throw new AssertionError("Player command dispatch did not match the registered plugin command");
        }

        var world = player.getWorld();
        expectFailureMessage(IllegalArgumentException.class, "location", () -> world.setSpawnLocation((Location) null));
        expectFailureMessage(IllegalStateException.class, "World spawn changes require the global region",
            () -> world.setSpawnLocation(41, 64, 40));
        Bukkit.getGlobalRegionScheduler().execute(plugin, () -> {
            try {
                if (!Bukkit.dispatchCommand(console, " PROBE-CMD   one\t two ") || !runs.equals(List.of(player, console))
                    || Bukkit.dispatchCommand(console, "probe-unknown") || Bukkit.dispatchCommand(console, "  ")) {
                    throw new AssertionError("Global console command dispatch failed");
                }
                verifySpawnLocations(host, plugin, world);
            } finally {
                probe.unregister(Bukkit.getCommandMap());
                Bukkit.getCommandMap().getKnownCommands().values().removeIf(command -> command == probe);
            }
        });
    }

    private static void verifySpawnLocations(LiveHost host, Plugin plugin, World world) {
        var listener = new Listener() {};
        var previous = new ArrayList<Location>();
        host.manager.registerEvent(SpawnChangeEvent.class, listener, EventPriority.NORMAL, (ignored, raw) -> {
            var event = (SpawnChangeEvent) raw;
            if (event.getWorld() != world || !Bukkit.isGlobalTickThread()) {
                throw new AssertionError("Spawn change event used the wrong world or owner");
            }
            previous.add(event.getPreviousLocation());
        }, plugin, false);
        try {
            var prior = world.getSpawnLocation();
            var other = host.worlds.list().stream().filter(level -> level != world).findFirst()
                .orElseGet(() -> org.mockito.Mockito.mock(World.class));
            if (world.setSpawnLocation(new Location(other, 41, 64, 40))
                || !previous.isEmpty() || !world.getSpawnLocation().equals(prior)) {
                throw new AssertionError("Foreign-world spawn location changed the world");
            }
            for (int i = 0; i < SpawnProbe.EXPECTED.size(); i++) {
                var spawn = SpawnProbe.EXPECTED.get(i);
                var pos = spawn.pos();
                boolean accepted = switch (i) {
                    case 0 -> world.setSpawnLocation(new Location(world, pos.getX() + 0.75,
                        pos.getY() + 0.25, pos.getZ() + 0.5, spawn.yaw(), spawn.pitch()));
                    case 1 -> world.setSpawnLocation(pos.getX(), pos.getY(), pos.getZ(), spawn.yaw());
                    default -> world.setSpawnLocation(pos.getX(), pos.getY(), pos.getZ());
                };
                var expected = new Location(world, pos.getX(), pos.getY(), pos.getZ(), spawn.yaw(), spawn.pitch());
                if (!accepted || !expected.equals(world.getSpawnLocation()) || previous.size() != i + 1
                    || !prior.equals(previous.get(i))) {
                    throw new AssertionError("Spawn update or previous location differed for overload " + i);
                }
                prior = expected;
            }
        } finally {
            HandlerList.unregisterAll(listener);
        }
    }

    private static final class MenuProbe extends Command implements PluginIdentifiableCommand, Listener {
        private static final String COMMAND = "bridgemenu";
        private static final String MARKER = "Custom menu probe ";
        private static final Component TITLE = Component.text("Plugin Shop")
            .decorate(net.kyori.adventure.text.format.TextDecoration.BOLD);
        private final LiveHost host;
        private final Plugin plugin;
        private final Player player;
        private final Inventory inventory;
        private final InventoryView crafting;
        private final List<Reason> closes = new ArrayList<>();
        private boolean cancelOpen = true, cancelClick = true, disconnect;
        private int opens, clicks, drags, singleSlotDrags;
        private Inventory small;
        private Reason smallClose;

        MenuProbe(LiveHost host, Plugin plugin, Player player) {
            super(COMMAND);
            this.host = host;
            this.plugin = plugin;
            this.player = player;
            expectFailureMessage(IllegalArgumentException.class,
                "Size for custom inventory must be a multiple of 9 between 9 and 54 slots (got 5)",
                () -> Bukkit.createInventory(null, 5));
            expectFailureMessage(IllegalArgumentException.class, "InventoryType cannot be null",
                () -> Bukkit.createInventory(null, (InventoryType) null));
            expectFailure(IllegalArgumentException.class,
                () -> Bukkit.createInventory(null, InventoryType.CHEST, (String) null));
            for (var chest : List.of(Bukkit.createInventory(null, 27), Bukkit.createInventory(null, 27, "Legacy"),
                Bukkit.createInventory(null, InventoryType.CHEST),
                Bukkit.createInventory(null, InventoryType.CHEST, "Legacy"),
                Bukkit.createInventory(null, InventoryType.CHEST, TITLE))) {
                if (chest.getSize() != 27 || chest.getType() != InventoryType.CHEST) {
                    throw new AssertionError("Unexpected custom chest overload result");
                }
            }
            for (var type : List.of(InventoryType.HOPPER, InventoryType.DISPENSER, InventoryType.DROPPER)) {
                for (var custom : List.of(Bukkit.createInventory(null, type),
                    Bukkit.createInventory(player, type, "Legacy"), Bukkit.createInventory(player, type, TITLE))) {
                    if (custom.getType() != type || custom.getSize() != type.getDefaultSize()) {
                        throw new AssertionError("Unexpected inventory factory layout for " + type);
                    }
                }
            }
            inventory = Bukkit.createInventory(null, 27, TITLE);
            inventory.setItem(0, new ItemStack(Material.DIAMOND, 3));
            inventory.setItem(1, excalibur());
            crafting = player.getOpenInventory();
            if (crafting.getType() != InventoryType.CRAFTING) throw new AssertionError("Missing crafting view");
            expectFailure(IllegalArgumentException.class, () -> player.openInventory((Inventory) null));
            CompletableFuture.runAsync(() -> {
                expectFailureMessage(IllegalStateException.class, "Not on player owner", () -> player.openInventory(inventory));
                expectFailureMessage(IllegalStateException.class, "Not on player owner", player::closeInventory);
            }).join();
            host.manager.registerEvent(InventoryOpenEvent.class, this, EventPriority.NORMAL, (ignored, raw) -> {
                var event = (InventoryOpenEvent) raw;
                if (event.getPlayer() != player || small != null) return;
                var view = event.getView();
                if (!host.ownsEntity(player) || view.getTopInventory() != inventory
                    || view.getBottomInventory() != player.getInventory() || !view.title().equals(TITLE)) {
                    throw new AssertionError("Unexpected open event view or owner");
                }
                opens++;
                event.setCancelled(cancelOpen);
            }, plugin);
            host.manager.registerEvent(InventoryClickEvent.class, this, EventPriority.NORMAL, (ignored, raw) -> {
                var event = (InventoryClickEvent) raw;
                if (event.getWhoClicked() != player) return;
                if (small != null) {
                    if (event.getRawSlot() == 3 && event.getClick() == ClickType.RIGHT
                        && event.getAction() == InventoryAction.PLACE_ONE && event.getView().getTopInventory() == small) {
                        singleSlotDrags++;
                    }
                    return;
                }
                boolean bottom = clicks == 2;
                if (!host.ownsEntity(player) || event.getView() != player.getOpenInventory()
                    || event.getInventory() != inventory || event.getRawSlot() != (bottom ? 56 : 0)
                    || event.getSlotType() != (bottom ? InventoryType.SlotType.QUICKBAR : InventoryType.SlotType.CONTAINER)
                    || event.getClick() != ClickType.LEFT
                    || event.getAction() != (bottom ? InventoryAction.PLACE_ALL : InventoryAction.PICKUP_ALL)
                    || !(bottom ? diamonds(event.getCursor()) && event.getCurrentItem() == null
                        : diamonds(event.getCurrentItem()) && event.getCursor().isEmpty())) {
                    throw new AssertionError("Unexpected custom menu click event");
                }
                clicks++;
                event.setCancelled(cancelClick);
            }, plugin);
            host.manager.registerEvent(org.bukkit.event.inventory.InventoryDragEvent.class, this, EventPriority.NORMAL, (ignored, raw) -> {
                var event = (org.bukkit.event.inventory.InventoryDragEvent) raw;
                if (event.getWhoClicked() != player) return;
                if (drags == 2) {
                    int bottom = small.getSize() + 23;
                    if (!host.ownsEntity(player) || event.getView() != player.getOpenInventory()
                        || event.getType() != org.bukkit.event.inventory.DragType.EVEN
                        || !event.getRawSlots().equals(java.util.Set.of(3, bottom))
                        || !stack(event.getOldCursor(), Material.EMERALD, 1)
                        || !stack(event.getNewItems().get(3), Material.EMERALD, 2)
                        || !stack(event.getNewItems().get(bottom), Material.EMERALD, 64)
                        || event.getCursor() == null || !event.getCursor().isEmpty()) {
                        throw new AssertionError("Unexpected creative drag event");
                    }
                    drags++;
                    return;
                }
                boolean right = drags == 1;
                int bottom = small.getSize() + 25;
                if (!host.ownsEntity(player) || event.getView() != player.getOpenInventory()
                    || event.getInventory() != small
                    || event.getType() != (right ? org.bukkit.event.inventory.DragType.SINGLE : org.bukkit.event.inventory.DragType.EVEN)
                    || !event.getRawSlots().equals(java.util.Set.of(1, bottom))
                    || !event.getInventorySlots().equals(java.util.Set.of(1, 34))
                    || !event.getNewItems().keySet().equals(event.getRawSlots())
                    || !stack(event.getNewItems().get(1), Material.DIAMOND, 2)
                    || !stack(event.getNewItems().get(bottom), Material.DIAMOND, right ? 1 : 3)
                    || !stack(event.getOldCursor(), Material.DIAMOND, 6)
                    || !stack(event.getCursor(), Material.DIAMOND, right ? 4 : 2)
                    || !stack(player.getItemOnCursor(), Material.DIAMOND, right ? 4 : 2)
                    || !stack(small.getItem(1), Material.DIAMOND, 1) || event.getView().getItem(bottom) != null) {
                    throw new AssertionError("Unexpected drag event " + event.getNewItems());
                }
                drags++;
                if (right) {
                    event.setCursor(new ItemStack(Material.EMERALD, 2));
                } else {
                    event.setCursor(new ItemStack(Material.GOLD_INGOT));
                    event.setCancelled(true);
                }
            }, plugin);
            host.manager.registerEvent(InventoryCloseEvent.class, this, EventPriority.NORMAL, (ignored, raw) -> {
                var event = (InventoryCloseEvent) raw;
                if (event.getPlayer() != player) return;
                if (small != null) {
                    if (!host.ownsEntity(player) || event.getView().getTopInventory() != small) {
                        throw new AssertionError("Unexpected small menu close");
                    }
                    smallClose = event.getReason();
                    return;
                }
                if (!host.ownsEntity(player) || event.getView() != player.getOpenInventory()
                    || event.getView().getTopInventory() != inventory) {
                    throw new AssertionError("Unexpected close event view or owner");
                }
                closes.add(event.getReason());
            }, plugin);
            host.manager.registerEvent(PlayerQuitEvent.class, this, EventPriority.NORMAL, (ignored, raw) -> {
                if (((PlayerQuitEvent) raw).getPlayer() != player) return;
                if (disconnect && (!closes.equals(List.of(Reason.PLUGIN, Reason.PLAYER, Reason.DISCONNECT))
                    || player.getOpenInventory() != crafting)) {
                    host.failure.compareAndSet(null, new AssertionError("Missing disconnect close event " + closes));
                } else if (disconnect) {
                    var observer = Bukkit.getPlayerExact("BridgeObserver");
                    if (observer == null || host.api.playerSendMessage(observer.getEntityId(), MARKER + "disconnected") != 1) {
                        host.failure.compareAndSet(null, new AssertionError("Could not report the disconnect close"));
                    }
                }
                HandlerList.unregisterAll(this);
                unregister(Bukkit.getCommandMap());
                Bukkit.getCommandMap().getKnownCommands().values().removeIf(command -> command == this);
            }, plugin);
        }

        @Override public Plugin getPlugin() { return plugin; }

        private static boolean stack(ItemStack item, Material material, int count) {
            return item != null && item.getType() == material && item.getAmount() == count;
        }

        private static boolean diamonds(ItemStack item) {
            return stack(item, Material.DIAMOND, 3);
        }

        private void openSmall(InventoryType type) {
            small = switch (type) {
                case HOPPER -> Bukkit.createInventory(player, type, TITLE);
                case DISPENSER -> Bukkit.createInventory(null, type, "Legacy");
                case DROPPER -> Bukkit.createInventory(null, type);
                default -> throw new AssertionError(type);
            };
            smallClose = null;
            if (type == InventoryType.HOPPER) {
                small.setItem(0, new ItemStack(Material.DIAMOND, 6));
                small.setItem(1, new ItemStack(Material.DIAMOND));
                small.setItem(2, excalibur());
                small.setMaxStackSize(2);
            } else {
                small.setItem(0, new ItemStack(Material.DIAMOND, 3));
            }
            var menu = type == InventoryType.HOPPER ? org.bukkit.inventory.MenuType.HOPPER
                : org.bukkit.inventory.MenuType.GENERIC_3X3;
            var view = player.openInventory(small);
            if (view == null || player.getOpenInventory() != view || view.getTopInventory() != small
                || view.getType() != type || view.getMenuType() != menu) {
                throw new AssertionError("Unexpected small menu view");
            }
        }

        private void open(int count) {
            var view = player.openInventory(inventory);
            if (view == null || player.getOpenInventory() != view || view.getTopInventory() != inventory || opens != count) {
                throw new AssertionError("Custom chest did not become the open view");
            }
        }

        @Override public boolean execute(CommandSender sender, String label, String[] args) {
            if (sender != player || !host.ownsEntity(player) || args.length != 1) {
                throw new AssertionError("Unexpected custom menu probe command");
            }
            switch (args[0]) {
                case "cancel" -> {
                    if (player.openInventory(inventory) != null || opens != 1 || player.getOpenInventory() != crafting) {
                        throw new AssertionError("Cancelled open did not preserve the crafting view");
                    }
                    cancelOpen = false;
                }
                case "barrier" -> { }
                case "open" -> open(2);
                case "allow" -> {
                    if (clicks != 1 || !diamonds(inventory.getItem(0))) {
                        throw new AssertionError("Cancelled click changed the plugin chest");
                    }
                    cancelClick = false;
                }
                case "close" -> {
                    if (clicks != 3 || inventory.getItem(0) != null
                        || !diamonds(player.getInventory().getItem(2)) || !player.getItemOnCursor().isEmpty()) {
                        throw new AssertionError("Allowed clicks did not synchronize the chest, cursor and player inventory");
                    }
                    player.closeInventory();
                    if (!closes.equals(List.of(Reason.PLUGIN)) || player.getOpenInventory() != crafting) {
                        throw new AssertionError("Plugin close did not restore the crafting view");
                    }
                }
                case "reopen" -> open(3);
                case "player-close" -> {
                    if (!closes.equals(List.of(Reason.PLUGIN, Reason.PLAYER)) || player.getOpenInventory() != crafting) {
                        throw new AssertionError("Client close did not restore the crafting view");
                    }
                }
                case "HOPPER", "DISPENSER", "DROPPER" -> openSmall(InventoryType.valueOf(args[0]));
                case "drag-veto" -> {
                    if (drags != 1 || !stack(small.getItem(1), Material.DIAMOND, 1)
                        || player.getInventory().getItem(34) != null
                        || !stack(player.getItemOnCursor(), Material.DIAMOND, 6)) {
                        throw new AssertionError("Cancelled drag changed authoritative Bukkit state");
                    }
                }
                case "drag-commit" -> {
                    if (drags != 2 || !stack(small.getItem(1), Material.DIAMOND, 2)
                        || !stack(player.getInventory().getItem(34), Material.DIAMOND, 1)
                        || !stack(player.getItemOnCursor(), Material.EMERALD, 2)) {
                        throw new AssertionError("Allowed drag did not commit both inventories and the event cursor");
                    }
                    verifyExcalibur(small.getItem(2));
                }
                case "drag-pickup" -> {
                    if (drags != 2 || singleSlotDrags != 1
                        || !stack(small.getItem(3), Material.EMERALD, 1)
                        || !stack(player.getItemOnCursor(), Material.EMERALD, 1)) {
                        throw new AssertionError("One-slot Quick Craft did not use the normal click event");
                    }
                }
                case "drag-creative" -> player.setGameMode(GameMode.CREATIVE);
                case "drag-clone-report" -> {
                    if (drags != 3 || !stack(small.getItem(3), Material.EMERALD, 2)
                        || !stack(player.getInventory().getItem(32), Material.EMERALD, 64)
                        || !player.getItemOnCursor().isEmpty()) {
                        throw new AssertionError("Creative drag did not synchronize both inventories");
                    }
                    player.setGameMode(GameMode.ADVENTURE);
                }
                case "small-close" -> {
                    if (smallClose != Reason.PLAYER || player.getOpenInventory() != crafting) {
                        throw new AssertionError("Client close did not restore the crafting view");
                    }
                    small = null;
                }
                case "disconnect" -> {
                    open(4);
                    disconnect = true;
                }
                default -> throw new AssertionError("Unknown custom menu phase");
            }
            if (host.api.playerSendMessage(player.getEntityId(), MARKER + args[0]) != 1) {
                throw new AssertionError("Could not report the custom menu phase");
            }
            return true;
        }

        private static void phase(LocalClient client, String phase, boolean rejectOpen) throws Exception {
            client.command(COMMAND + " " + phase);
            while (true) {
                var packet = client.receivePlayPacket();
                if (rejectOpen && packet instanceof ClientboundOpenScreenPacket) {
                    throw new AssertionError("Cancelled open emitted an open screen");
                }
                if (packet instanceof ClientboundSystemChatPacket chat && chat.content().getString().equals(MARKER + phase)) return;
            }
        }

        private static ClientboundContainerSetContentPacket openPacket(LocalClient client, String phase) throws Exception {
            client.command(COMMAND + " " + phase);
            var screen = next(client, ClientboundOpenScreenPacket.class);
            if (screen.getType() != net.minecraft.world.inventory.MenuType.GENERIC_9x3
                || !screen.getTitle().getString().equals("Plugin Shop") || !screen.getTitle().getStyle().isBold()) {
                throw new AssertionError("Unexpected custom open screen packet");
            }
            return content(client, screen.getContainerId());
        }

        private static ClientboundContainerSetContentPacket content(LocalClient client, int id) throws Exception {
            while (true) {
                var contents = next(client, ClientboundContainerSetContentPacket.class);
                if (contents.containerId() == id) return contents;
            }
        }

        static void verifyPackets(LocalClient client) throws Exception {
            phase(client, "cancel", true);
            phase(client, "barrier", true);
            var opened = openPacket(client, "open");
            int id = opened.containerId();
            if (!opened.items().getFirst().is(Items.DIAMOND) || opened.items().getFirst().getCount() != 3
                || !opened.carriedItem().isEmpty()) {
                throw new AssertionError("Unexpected initial custom container content");
            }
            verifyExcalibur(opened.items().get(1));
            client.click(id, opened.stateId(), 0, 0, ContainerInput.PICKUP);
            var reverted = content(client, id);
            if (!reverted.items().getFirst().is(Items.DIAMOND) || reverted.items().getFirst().getCount() != 3
                || !reverted.carriedItem().isEmpty()) {
                throw new AssertionError("Cancelled click did not restore the authoritative menu");
            }
            phase(client, "allow", false);
            // Use a stale state ID to exercise full synchronization after the allowed clicks.
            client.click(id, opened.stateId(), 0, 0, ContainerInput.PICKUP);
            var picked = content(client, id);
            if (!picked.items().getFirst().isEmpty() || !picked.carriedItem().is(Items.DIAMOND)
                || picked.carriedItem().getCount() != 3) {
                throw new AssertionError("Allowed click did not pick up the plugin stack");
            }
            client.click(id, reverted.stateId(), 56, 0, ContainerInput.PICKUP);
            var placed = content(client, id);
            if (!placed.items().get(56).is(Items.DIAMOND) || placed.items().get(56).getCount() != 3
                || !placed.carriedItem().isEmpty()) {
                throw new AssertionError("Allowed click did not put the stack in the player hotbar");
            }
            client.command(COMMAND + " close");
            if (next(client, ClientboundContainerClosePacket.class).getContainerId() != id) {
                throw new AssertionError("Plugin closed the wrong menu");
            }
            var reopened = openPacket(client, "reopen");
            if (!reopened.items().get(56).is(Items.DIAMOND) || reopened.items().get(56).getCount() != 3) {
                throw new AssertionError("Reopen did not include the player's updated hotbar");
            }
            client.send(client.server, new ServerboundContainerClosePacket(reopened.containerId()));
            phase(client, "player-close", true);
            verifySmallPackets(client);
            openPacket(client, "disconnect");
        }

        private static void verifySmallPackets(LocalClient client) throws Exception {
            for (var type : List.of(InventoryType.HOPPER, InventoryType.DISPENSER, InventoryType.DROPPER)) {
                boolean hopper = type == InventoryType.HOPPER;
                int size = type.getDefaultSize();
                client.command(COMMAND + " " + type.name());
                var screen = next(client, ClientboundOpenScreenPacket.class);
                var menu = hopper ? net.minecraft.world.inventory.MenuType.HOPPER
                    : net.minecraft.world.inventory.MenuType.GENERIC_3x3;
                if (screen.getType() != menu
                    || hopper && (!screen.getTitle().getString().equals("Plugin Shop") || !screen.getTitle().getStyle().isBold())
                    || type == InventoryType.DISPENSER && !screen.getTitle().getString().equals("Legacy")) {
                    throw new AssertionError("Unexpected small menu screen " + screen.getType() + " " + screen.getTitle());
                }
                int id = screen.getContainerId();
                var initial = content(client, id);
                if (initial.items().size() != size + 36 || !initial.items().getFirst().is(Items.DIAMOND)) {
                    throw new AssertionError("Unexpected small menu contents");
                }
                client.click(id, 32767, 0, 0, ContainerInput.PICKUP);
                var picked = content(client, id);
                if (!picked.items().getFirst().isEmpty() || !picked.carriedItem().is(Items.DIAMOND)
                    || picked.carriedItem().getCount() != (hopper ? 6 : 3)) {
                    throw new AssertionError("Small menu pickup did not reach the cursor");
                }
                if (hopper) {
                    int bottom = size + 25;
                    drag(client, id, picked.stateId(), 0, bottom);
                    var denied = content(client, id);
                    if (denied.items().get(1).getCount() != 1 || !denied.items().get(bottom).isEmpty()
                        || !denied.carriedItem().is(Items.DIAMOND) || denied.carriedItem().getCount() != 6) {
                        throw new AssertionError("Drag veto did not resynchronize the authoritative stacks");
                    }
                    phase(client, "drag-veto", true);
                    drag(client, id, denied.stateId(), 4, bottom);
                    var allowed = content(client, id);
                    if (!allowed.items().get(1).is(Items.DIAMOND) || allowed.items().get(1).getCount() != 2
                        || !allowed.items().get(bottom).is(Items.DIAMOND) || allowed.items().get(bottom).getCount() != 1
                        || !allowed.carriedItem().is(Items.EMERALD) || allowed.carriedItem().getCount() != 2) {
                        throw new AssertionError("Allowed drag did not sync slots and cursor override");
                    }
                    phase(client, "drag-commit", true);
                    client.click(id, allowed.stateId(), -999, 4, ContainerInput.QUICK_CRAFT);
                    client.click(id, allowed.stateId(), 3, 5, ContainerInput.QUICK_CRAFT);
                    client.click(id, 32767, -999, 6, ContainerInput.QUICK_CRAFT);
                    var single = content(client, id);
                    if (!single.items().get(3).is(Items.EMERALD) || single.items().get(3).getCount() != 1
                        || !single.carriedItem().is(Items.EMERALD) || single.carriedItem().getCount() != 1) {
                        throw new AssertionError("One-slot drag did not place one emerald");
                    }
                    phase(client, "drag-pickup", true);
                    client.command(COMMAND + " drag-creative");
                    ClientboundGameEventPacket gameMode;
                    do {
                        gameMode = next(client, ClientboundGameEventPacket.class);
                    } while (gameMode.getEvent() != ClientboundGameEventPacket.CHANGE_GAME_MODE || gameMode.getParam() != 1);
                    int creativeBottom = size + 23;
                    client.click(id, single.stateId(), -999, 8, ContainerInput.QUICK_CRAFT);
                    client.click(id, single.stateId(), 3, 9, ContainerInput.QUICK_CRAFT);
                    client.click(id, single.stateId(), creativeBottom, 9, ContainerInput.QUICK_CRAFT);
                    client.click(id, single.stateId(), -999, 10, ContainerInput.QUICK_CRAFT);
                    var cloned = content(client, id);
                    if (!cloned.items().get(3).is(Items.EMERALD) || cloned.items().get(3).getCount() != 2
                        || !cloned.items().get(creativeBottom).is(Items.EMERALD)
                        || cloned.items().get(creativeBottom).getCount() != 64 || !cloned.carriedItem().isEmpty()) {
                        throw new AssertionError("Unexpected creative drag packet state");
                    }
                    phase(client, "drag-clone-report", true);
                } else {
                    int bottom = size + 24;
                    client.click(id, 32767, bottom, 0, ContainerInput.PICKUP);
                    var placed = content(client, id);
                    if (!placed.items().get(bottom).is(Items.DIAMOND) || !placed.carriedItem().isEmpty()) {
                        throw new AssertionError("Grid menu placement missed the bottom inventory");
                    }
                    // Free the same bottom slot for the next grid menu.
                    client.click(id, placed.stateId(), bottom, 0, ContainerInput.PICKUP);
                }
                client.send(client.server, new ServerboundContainerClosePacket(id));
                phase(client, "small-close", true);
            }
        }

        private static void drag(LocalClient client, int id, int state, int mode, int bottom) throws Exception {
            client.click(id, state, -999, mode, ContainerInput.QUICK_CRAFT);
            for (int slot : new int[] {1, 2, bottom, bottom}) {
                client.click(id, state, slot, mode + 1, ContainerInput.QUICK_CRAFT);
            }
            client.click(id, state, -999, mode + 2, ContainerInput.QUICK_CRAFT);
        }

        private static <T extends net.minecraft.network.protocol.Packet<?>> T next(LocalClient client, Class<T> type)
                throws Exception {
            while (true) {
                var packet = client.receivePlayPacket();
                if (type.isInstance(packet)) return type.cast(packet);
                if (packet instanceof ClientboundSystemChatPacket chat
                    && chat.content().getString().contains("An internal error occurred")) {
                    throw new AssertionError("Custom menu command failed: " + chat.content().getString());
                }
            }
        }

        static void awaitDisconnect(LocalClient observer) throws Exception {
            while (true) {
                var packet = next(observer, ClientboundSystemChatPacket.class);
                if (packet.content().getString().equals(MARKER + "disconnected")) return;
            }
        }
    }

    private static void sendBossBars(Player player) {
        expectFailureMessage(IllegalArgumentException.class, "color",
            () -> Bukkit.createBossBar("Arena", null, BarStyle.SOLID));
        expectFailureMessage(IllegalArgumentException.class, "style",
            () -> Bukkit.createBossBar("Arena", BarColor.BLUE, null));
        var bar = Bukkit.createBossBar("Arena", BarColor.BLUE, BarStyle.SEGMENTED_10, BarFlag.CREATE_FOG);
        expectFailureMessage(IllegalArgumentException.class, "Progress must be between 0.0 and 1.0 (1.5)",
            () -> bar.setProgress(1.5));
        expectFailureMessage(IllegalArgumentException.class, "Progress must be between 0.0 and 1.0 (NaN)",
            () -> bar.setProgress(Double.NaN));
        expectFailureMessage(IllegalArgumentException.class, "player == null", () -> bar.addPlayer(null));
        expectFailureMessage(IllegalArgumentException.class, "player == null", () -> bar.removePlayer(null));
        bar.addPlayer(player);
        bar.addPlayer(player);
        bar.setTitle("Boss Phase 2");
        bar.setProgress(0.5);
        bar.setColor(BarColor.RED);
        bar.setStyle(BarStyle.SOLID);
        bar.addFlag(BarFlag.DARKEN_SKY);
        bar.addFlag(BarFlag.DARKEN_SKY);
        if (!bar.getPlayers().equals(List.of(player)) || !bar.getTitle().equals("Boss Phase 2")
            || bar.getProgress() != 0.5 || bar.getColor() != BarColor.RED || bar.getStyle() != BarStyle.SOLID
            || !bar.hasFlag(BarFlag.DARKEN_SKY) || !bar.hasFlag(BarFlag.CREATE_FOG)) {
            throw new AssertionError("Unexpected Bukkit boss bar state");
        }
        bar.setVisible(false);
        bar.setVisible(false);
        bar.removeFlag(BarFlag.CREATE_FOG);
        if (bar.isVisible() || !bar.getPlayers().equals(List.of(player)) || bar.hasFlag(BarFlag.CREATE_FOG)) {
            throw new AssertionError("Unexpected hidden Bukkit boss bar state");
        }
        bar.setVisible(true);
        bar.removeAll();
        if (!bar.isVisible() || !bar.getPlayers().isEmpty()) throw new AssertionError("Bukkit boss bar removal failed");

        var adv = net.kyori.adventure.bossbar.BossBar.bossBar(Component.text("Quest"), 0.25f,
            net.kyori.adventure.bossbar.BossBar.Color.GREEN, net.kyori.adventure.bossbar.BossBar.Overlay.PROGRESS);
        player.showBossBar(adv);
        player.showBossBar(adv);
        var active = player.activeBossBars().iterator();
        if (!active.hasNext() || active.next() != adv || active.hasNext()) {
            throw new AssertionError("Adventure boss bar membership failed");
        }
        adv.progress(0.75f);
        adv.name(Component.text("Quest Done"));
        adv.color(net.kyori.adventure.bossbar.BossBar.Color.PURPLE);
        adv.overlay(net.kyori.adventure.bossbar.BossBar.Overlay.NOTCHED_12);
        adv.addFlag(net.kyori.adventure.bossbar.BossBar.Flag.PLAY_BOSS_MUSIC);
        player.hideBossBar(adv);
        player.hideBossBar(adv);
        if (player.activeBossBars().iterator().hasNext()) throw new AssertionError("Adventure boss bar removal failed");
        adv.progress(1.0f);
        player.sendMessage(Component.text(BOSS_BARS_END));
    }

    private static final class BossPackets implements ClientboundBossEventPacket.Handler {
        private record Update(java.util.UUID id, String action, List<?> fields) {}

        private final List<Update> updates = new ArrayList<>();

        @Override public void add(java.util.UUID id, net.minecraft.network.chat.Component name, float progress,
                                  BossBarColor color, BossBarOverlay overlay, boolean darken, boolean music, boolean fog) {
            updates.add(new Update(id, "add", List.of(name.getString(), progress, color, overlay, darken, music, fog)));
        }

        @Override public void remove(java.util.UUID id) {
            updates.add(new Update(id, "remove", List.of()));
        }

        @Override public void updateProgress(java.util.UUID id, float progress) {
            updates.add(new Update(id, "progress", List.of(progress)));
        }

        @Override public void updateName(java.util.UUID id, net.minecraft.network.chat.Component name) {
            updates.add(new Update(id, "name", List.of(name.getString())));
        }

        @Override public void updateStyle(java.util.UUID id, BossBarColor color, BossBarOverlay overlay) {
            updates.add(new Update(id, "style", List.of(color, overlay)));
        }

        @Override public void updateProperties(java.util.UUID id, boolean darken, boolean music, boolean fog) {
            updates.add(new Update(id, "properties", List.of(darken, music, fog)));
        }

        void verify() {
            if (updates.size() != 16) throw new AssertionError("Unexpected boss event packets " + updates);
            var bukkit = updates.getFirst().id();
            var adventure = updates.get(9).id();
            var expected = List.of(
                new Update(bukkit, "add", List.of("Arena", 1.0f, BossBarColor.BLUE, BossBarOverlay.NOTCHED_10, false, false, true)),
                new Update(bukkit, "name", List.of("Boss Phase 2")),
                new Update(bukkit, "progress", List.of(0.5f)),
                new Update(bukkit, "style", List.of(BossBarColor.RED, BossBarOverlay.NOTCHED_10)),
                new Update(bukkit, "style", List.of(BossBarColor.RED, BossBarOverlay.PROGRESS)),
                new Update(bukkit, "properties", List.of(true, false, true)),
                new Update(bukkit, "remove", List.of()),
                new Update(bukkit, "add", List.of("Boss Phase 2", 0.5f, BossBarColor.RED, BossBarOverlay.PROGRESS, true, false, false)),
                new Update(bukkit, "remove", List.of()),
                new Update(adventure, "add", List.of("Quest", 0.25f, BossBarColor.GREEN, BossBarOverlay.PROGRESS, false, false, false)),
                new Update(adventure, "progress", List.of(0.75f)),
                new Update(adventure, "name", List.of("Quest Done")),
                new Update(adventure, "style", List.of(BossBarColor.PURPLE, BossBarOverlay.PROGRESS)),
                new Update(adventure, "style", List.of(BossBarColor.PURPLE, BossBarOverlay.NOTCHED_12)),
                new Update(adventure, "properties", List.of(false, true, false)),
                new Update(adventure, "remove", List.of()));
            if (bukkit.equals(adventure) || !updates.equals(expected)) {
                throw new AssertionError("Unexpected boss event sequence " + updates);
            }
        }
    }

    private static void sendScoreboards(Player player) {
        var manager = Objects.requireNonNull(Bukkit.getScoreboardManager());
        var main = Objects.requireNonNull(manager.getMainScoreboard());
        var custom = Objects.requireNonNull(manager.getNewScoreboard());
        if (player.getScoreboard() != main || custom == main || custom == manager.getNewScoreboard()) {
            throw new AssertionError("Unexpected scoreboard identity");
        }
        expectFailureMessage(IllegalArgumentException.class, "Scoreboard cannot be null",
            () -> player.setScoreboard(null));
        var foreign = org.mockito.Mockito.mock(Scoreboard.class);
        expectFailureMessage(IllegalArgumentException.class, "Cannot set player scoreboard to an unregistered Scoreboard",
            () -> player.setScoreboard(foreign));
        CompletableFuture.runAsync(() ->
            expectFailureMessage(IllegalStateException.class, "Not on player owner", () -> player.setScoreboard(custom))).join();

        var objective = custom.registerNewObjective("sidebar", Criteria.DUMMY, Component.text("Rustolia Stats"));
        objective.setDisplaySlot(DisplaySlot.SIDEBAR);
        var alice = objective.getScore("Alice");
        alice.setScore(42);
        var vip = custom.registerNewTeam("vip");
        vip.prefix(Component.text("[VIP] "));
        vip.addEntry("Alice");

        player.setScoreboard(custom);
        if (player.getScoreboard() != custom) throw new AssertionError("Custom scoreboard was not assigned");
        player.setScoreboard(custom);
        alice.setScore(99);
        vip.addEntry("Bob");
        alice.resetScore();
        objective.displayName(Component.text("Updated Stats"));
        objective.setRenderType(RenderType.HEARTS);
        objective.numberFormat(NumberFormat.blank());
        vip.suffix(Component.text("!"));
        vip.setColor(ChatColor.GOLD);
        if (!vip.removeEntry("Bob")) throw new AssertionError("Bob was missing from vip");
        objective.getScore("Bob").setScore(3);
        custom.resetScores("Bob");
        custom.registerNewTeam("temporary").unregister();
        var temporary = custom.registerNewObjective("temporary", Criteria.DUMMY, Component.text("Temporary"));
        temporary.setDisplaySlot(DisplaySlot.PLAYER_LIST);
        temporary.unregister();

        player.setScoreboard(main);
        if (player.getScoreboard() != main) throw new AssertionError("Main scoreboard was not restored");
        alice.setScore(100);
        vip.addEntry("Charlie");
        objective.displayName(Component.text("Detached"));
        objective.unregister();
        vip.unregister();
        player.sendMessage(Component.text(SCOREBOARDS_END));
    }

    private static final class ScoreboardPackets {
        private final List<List<?>> updates = new ArrayList<>();

        void read(Packet<?> packet) {
            switch (packet) {
                case ClientboundSetObjectivePacket objective -> updates.add(List.of("objective",
                    objective.getObjectiveName(), objective.getMethod(), objective.getDisplayName().getString(),
                    objective.getRenderType().name(),
                    objective.getNumberFormat().orElse(null) instanceof BlankFormat));
                case ClientboundSetDisplayObjectivePacket display -> updates.add(List.of("display",
                    display.getSlot().id(), Objects.toString(display.getObjectiveName(), "")));
                case ClientboundSetScorePacket score ->
                    updates.add(List.of("score", score.objectiveName(), score.owner(), score.score()));
                case ClientboundResetScorePacket reset ->
                    updates.add(List.of("reset", reset.owner(), Objects.toString(reset.objectiveName(), "")));
                case ClientboundSetPlayerTeamPacket team -> {
                    var params = team.getParameters();
                    updates.add(List.of("team", team.getName(),
                        Objects.toString(team.getTeamAction(), ""), Objects.toString(team.getPlayerAction(), ""),
                        params.map(p -> p.playerPrefix().getString()).orElse(""),
                        params.map(p -> p.playerSuffix().getString()).orElse(""),
                        params.flatMap(ClientboundSetPlayerTeamPacket.Parameters::color).map(TeamColor::name).orElse(""),
                        List.copyOf(team.getPlayers())));
                }
                default -> {}
            }
        }

        void verify() {
            var expected = List.of(
                List.of("team", "vip", "ADD", "ADD", "[VIP] ", "", "", List.of("Alice")),
                List.of("objective", "sidebar", 0, "Rustolia Stats", "INTEGER", false),
                List.of("display", 1, "sidebar"),
                List.of("score", "sidebar", "Alice", 42),
                List.of("score", "sidebar", "Alice", 99),
                List.of("team", "vip", "", "ADD", "", "", "", List.of("Bob")),
                List.of("reset", "Alice", ""),
                List.of("objective", "sidebar", 2, "Updated Stats", "INTEGER", false),
                List.of("objective", "sidebar", 2, "Updated Stats", "HEARTS", false),
                List.of("objective", "sidebar", 2, "Updated Stats", "HEARTS", true),
                List.of("team", "vip", "", "", "[VIP] ", "!", "", List.of()),
                List.of("team", "vip", "", "", "[VIP] ", "!", "GOLD", List.of()),
                List.of("team", "vip", "", "REMOVE", "", "", "", List.of("Bob")),
                List.of("score", "sidebar", "Bob", 3),
                List.of("reset", "Bob", ""),
                List.of("team", "temporary", "ADD", "ADD", "", "", "", List.of()),
                List.of("team", "temporary", "REMOVE", "", "", "", "", List.of()),
                List.of("objective", "temporary", 0, "Temporary", "INTEGER", false),
                List.of("display", 0, "temporary"),
                List.of("objective", "temporary", 1, "", "INTEGER", false),
                List.of("display", 1, ""),
                List.of("objective", "sidebar", 1, "", "INTEGER", false),
                List.of("team", "vip", "REMOVE", "", "", "", "", List.of()));
            if (!updates.equals(expected)) throw new AssertionError("Unexpected scoreboard packets " + updates);
        }
    }

    private static void verifyBlockContainers(World world, int flags) {
        boolean configuredSnapshot = (flags & RustApiBridge.TILE_ENTITY_SNAPSHOTS) != 0;
        for (var material : List.of(Material.CHEST, Material.TRAPPED_CHEST)) {
            var block = world.getBlockAt(material == Material.CHEST ? 40 : 42, 85, 44);
            block.setType(material);
            var live = (org.bukkit.block.Chest) block.getState(false);
            var captured = (org.bukkit.block.Chest) block.getState(true);
            var inventory = live.getBlockInventory();
            if (((org.bukkit.block.Chest) block.getState()).isSnapshot() != configuredSnapshot
                || live.isSnapshot() || !captured.isSnapshot() || !inventory.isEmpty()
                || inventory.getSize() != 27 || inventory.getType() != InventoryType.CHEST
                || inventory.getHolder() != live || !block.getLocation().equals(inventory.getLocation())) {
                throw new AssertionError("Unexpected chest state or inventory for " + material);
            }
            var sword = excalibur();
            inventory.setItem(0, sword);
            verifyExcalibur(live.getInventory().getItem(0));
            verifyExcalibur(((org.bukkit.block.Chest) block.getState(false)).getInventory().getItem(0));
            verifyExcalibur(captured.getInventory().getItem(0));
            verifyExcalibur(live.getSnapshotInventory().getItem(0));
            if (!captured.getSnapshotInventory().isEmpty()) {
                throw new AssertionError("Chest snapshot changed after a live edit");
            }
            CompletableFuture.runAsync(() -> {
                expectFailureMessage(IllegalStateException.class, "Wrong block owner", inventory::getContents);
                expectFailureMessage(IllegalStateException.class, "Wrong block owner", () -> inventory.setItem(0, null));
            }).join();
            if (!sword.equals(inventory.getContents()[0])) throw new AssertionError("Chest item changed");
        }

        var block = world.getBlockAt(44, 85, 44);
        block.setType(Material.BARREL);
        var live = (org.bukkit.block.Barrel) block.getState(false);
        var snap = (org.bukkit.block.Barrel) block.getState(true);
        var inventory = live.getInventory();
        if (((org.bukkit.block.Barrel) block.getState()).isSnapshot() != configuredSnapshot
            || live.isSnapshot() || !snap.isSnapshot()
            || inventory.getSize() != 27 || inventory.getType() != InventoryType.BARREL
            || inventory.getHolder() != live || !block.getLocation().equals(inventory.getLocation())) {
            throw new AssertionError("Unexpected barrel state or inventory");
        }
        var emeralds = new ItemStack(Material.EMERALD, 7);
        snap.getSnapshotInventory().setItem(4, emeralds);
        if (!snap.getInventory().isEmpty() || inventory.getItem(4) != null || !snap.update()
            || !emeralds.equals(((org.bukkit.block.Barrel) block.getState(false)).getInventory().getItem(4))) {
            throw new AssertionError("Barrel snapshot did not commit correctly");
        }

        LaneCRegression.blockStack(inventory, ((org.bukkit.block.Barrel) block.getState(false)).getInventory());
        inventory.setContents(new ItemStack[] { emeralds });
        if (inventory.getItem(4) != null
            || !inventory.addItem(new ItemStack(Material.EMERALD, 2)).isEmpty()
            || inventory.getItem(0).getAmount() != 9) {
            throw new AssertionError("Barrel bulk edit or stacking failed");
        }
        inventory.clear(0);
        if (!inventory.isEmpty()) throw new AssertionError("Barrel slot did not clear");
        inventory.setItem(26, emeralds);
        inventory.clear();
        if (!inventory.isEmpty()) throw new AssertionError("Barrel inventory did not clear");

        block.setType(Material.STONE, false);
        if (snap.update(false) || block.getType() != Material.STONE || !snap.update(true, false)
            || block.getType() != Material.BARREL || !emeralds.equals(inventory.getItem(4))) {
            throw new AssertionError("Barrel snapshot force update behaved incorrectly");
        }
    }

    private static void verifySmallBlockContainers(World world, int flags) {
        boolean configuredSnapshot = (flags & RustApiBridge.TILE_ENTITY_SNAPSHOTS) != 0;
        int x = 40;
        for (var material : List.of(Material.HOPPER, Material.DISPENSER, Material.DROPPER)) {
            var block = world.getBlockAt(x++, 88, 44);
            block.setType(material, false);
            var type = BlockContainers.stateType(material);
            var live = type.cast(block.getState(false));
            var snapshot = type.cast(block.getState(true));
            var inventory = live.getInventory();
            int size = material == Material.HOPPER ? 5 : 9;
            if (type.cast(block.getState()).isSnapshot() != configuredSnapshot || live.isSnapshot()
                || !snapshot.isSnapshot() || inventory.getSize() != size
                || snapshot.getSnapshotInventory().getSize() != size
                || !inventory.getType().name().equals(material.name()) || inventory.getHolder() != live) {
                throw new AssertionError("Unexpected " + material + " state or inventory");
            }
            var sword = excalibur();
            inventory.setItem(size - 1, sword);
            verifyExcalibur(live.getSnapshotInventory().getItem(size - 1));
            verifyExcalibur(snapshot.getInventory().getItem(size - 1));
            if (!snapshot.getSnapshotInventory().isEmpty()) {
                throw new AssertionError("Live inventory leaked into the captured " + material);
            }
            snapshot.getSnapshotInventory().setItem(size - 1, sword);
            inventory.clear(size - 1);
            if (!inventory.isEmpty() || !snapshot.update()) {
                throw new AssertionError("Snapshot update failed for " + material);
            }
            verifyExcalibur(type.cast(block.getState(false)).getInventory().getItem(size - 1));
            CompletableFuture.runAsync(() -> {
                expectFailureMessage(IllegalStateException.class, "Wrong block owner", inventory::getContents);
                expectFailureMessage(IllegalStateException.class, "Wrong block owner", () -> inventory.setItem(0, null));
            }).join();
            block.setType(Material.STONE, false);
            if (snapshot.update(false) || !snapshot.update(true) || block.getType() != material) {
                throw new AssertionError("Force update failed for " + material);
            }
            verifyExcalibur(type.cast(block.getState(false)).getInventory().getItem(size - 1));
        }
    }

    private static final BlockPos TILE_SIGN = new BlockPos(40, 86, 42);

    private static void verifyTileDataAndSigns(World world, int flags) {
        var key = new org.bukkit.NamespacedKey("fixture", "tile");
        var removed = new org.bukkit.NamespacedKey("fixture", "removed");
        var integer = org.bukkit.persistence.PersistentDataType.INTEGER;
        var materials = List.of(Material.CHEST, Material.TRAPPED_CHEST, Material.BARREL,
            Material.HOPPER, Material.DISPENSER, Material.DROPPER);
        for (int index = 0; index < materials.size(); index++) {
            var block = world.getBlockAt(40 + index, 86, 43);
            var material = materials.get(index);
            block.setType(material, false);
            var live = (org.bukkit.block.Container) block.getState(false);
            var item = new ItemStack(Material.DIAMOND, 3);
            live.getInventory().setItem(0, item);
            var captured = (org.bukkit.block.Container) block.getState(true);
            var data = captured.getPersistentDataContainer();
            data.set(key, integer, 94);
            data.set(removed, integer, 1);
            data.remove(removed);
            var direct = live.getPersistentDataContainer();
            if (direct.has(key) || data.has(removed) || !data.has(key, integer)) {
                throw new AssertionError("Detached PDC leaked or removal failed for " + material);
            }
            CompletableFuture.runAsync(() -> {
                expectFailureMessage(IllegalStateException.class, "Wrong block owner", captured::update);
                expectFailureMessage(IllegalStateException.class, "Wrong block owner", () -> direct.set(key, integer, 1));
            }).join();
            if (!captured.update() || direct.get(key, integer) != 94 || !item.equals(live.getInventory().getItem(0))) {
                throw new AssertionError("Tile update failed for " + material);
            }
            direct.set(key, integer, 95);
            if (captured.getPersistentDataContainer().get(key, integer) != 94
                || ((org.bukkit.block.TileState) block.getState(true)).getPersistentDataContainer().get(key, integer) != 95) {
                throw new AssertionError("Live and captured PDC did not stay independent for " + material);
            }
            direct.remove(key);
            if (direct.has(key) || !item.equals(live.getInventory().getItem(0))) {
                throw new AssertionError("Live PDC removal disturbed items for " + material);
            }
            direct.set(key, integer, 94);
        }

        var block = world.getBlockAt(TILE_SIGN.getX(), TILE_SIGN.getY(), TILE_SIGN.getZ());
        block.setType(Material.OAK_SIGN, false);
        var sign = (org.bukkit.block.Sign) block.getState(true);
        var live = (org.bukkit.block.Sign) block.getState(false);
        if (!sign.isSnapshot() || live.isSnapshot()
            || ((org.bukkit.block.Sign) block.getState()).isSnapshot()
                != ((flags & RustApiBridge.TILE_ENTITY_SNAPSHOTS) != 0)) {
            throw new AssertionError("Unexpected sign snapshot mode");
        }
        var front = sign.getSide(org.bukkit.block.sign.Side.FRONT);
        var back = sign.getSide(org.bukkit.block.sign.Side.BACK);
        var decorated = net.kyori.adventure.text.Component.text("front", net.kyori.adventure.text.format.NamedTextColor.GOLD);
        sign.line(0, decorated);
        front.setLine(1, "§llegacy front");
        back.line(0, net.kyori.adventure.text.Component.text("Adventure back"));
        back.setLine(1, "legacy back");
        sign.setColor(org.bukkit.DyeColor.BLUE);
        sign.setGlowingText(true);
        sign.setWaxed(true);
        sign.getPersistentDataContainer().set(key, integer, 94);
        if (!decorated.equals(sign.line(0)) || !sign.lines().equals(front.lines())
            || !sign.getLine(1).equals(front.getLine(1)) || !java.util.Arrays.equals(sign.getLines(), front.getLines())
            || !sign.isGlowingText() || sign.getColor() != org.bukkit.DyeColor.BLUE
            || live.isWaxed() || live.getPersistentDataContainer().has(key)) {
            throw new AssertionError("Sign front delegation or snapshot isolation failed");
        }
        expectFailure(IndexOutOfBoundsException.class, () -> back.getLine(4));
        expectFailure(IllegalArgumentException.class, () -> sign.getSide(null));
        CompletableFuture.runAsync(() ->
            expectFailureMessage(IllegalStateException.class, "Wrong block owner", () -> sign.update(true))
        ).join();
        if (!sign.update()) throw new AssertionError("Sign update failed");
        var fresh = (org.bukkit.block.Sign) block.getState();
        if (!fresh.isWaxed() || !fresh.isGlowingText() || fresh.getColor() != org.bukkit.DyeColor.BLUE
            || !decorated.equals(fresh.line(0)) || !front.lines().equals(fresh.lines())
            || !back.lines().equals(fresh.getSide(org.bukkit.block.sign.Side.BACK).lines())
            || fresh.getPersistentDataContainer().get(key, integer) != 94) {
            throw new AssertionError("Updated sign text or tile data was lost");
        }

        for (var material : List.of(Material.OAK_WALL_SIGN, Material.OAK_HANGING_SIGN, Material.OAK_WALL_HANGING_SIGN)) {
            var other = world.getBlockAt(46, 86, 43);
            other.setType(material, false);
            var otherSign = (org.bukkit.block.Sign) other.getState(false);
            if ((otherSign instanceof org.bukkit.block.HangingSign) != material.name().contains("HANGING")) {
                throw new AssertionError("Wrong sign type for " + material);
            }
            otherSign.getPersistentDataContainer().set(key, integer, 1);
            otherSign.setLine(0, "live");
            otherSign.setWaxed(true);
            if (!((org.bukkit.block.Sign) other.getState(true)).isWaxed() || !otherSign.update(true, false)
                || ((org.bukkit.block.Sign) other.getState()).getLine(0).isEmpty()) {
                throw new AssertionError("Live sign update failed for " + material);
            }
            other.setType(Material.STONE, false);
            if (otherSign.update() || otherSign.update(true) || other.getType() != Material.STONE) {
                throw new AssertionError("Stale sign overwrote a changed block");
            }
        }
    }

    private static boolean tileSignPacket(Packet<?> packet) {
        if (!(packet instanceof net.minecraft.network.protocol.game.ClientboundBlockEntityDataPacket data)
            || !data.getPos().equals(TILE_SIGN) || !data.getTag().getBooleanOr("is_waxed", false)) return false;
        var tag = data.getTag();
        var front = net.minecraft.world.level.block.entity.SignText.CODEC.parse(net.minecraft.nbt.NbtOps.INSTANCE,
            tag.get("front_text")).getOrThrow();
        var back = net.minecraft.world.level.block.entity.SignText.CODEC.parse(net.minecraft.nbt.NbtOps.INSTANCE,
            tag.get("back_text")).getOrThrow();
        if (data.getType() != net.minecraft.world.level.block.entity.BlockEntityTypes.SIGN
            || tag.contains("PublicBukkitValues") || !front.hasGlowingText()
            || front.getColor() != net.minecraft.world.item.DyeColor.BLUE
            || !front.getMessages(false).get(0).getString().equals("front")
            || !front.getMessages(false).get(1).getString().equals("legacy front")
            || !back.getMessages(false).get(0).getString().equals("Adventure back")
            || !back.getMessages(false).get(1).getString().equals("legacy back")) {
            throw new AssertionError("Invalid live sign packet " + tag);
        }
        return true;
    }

    private static void verifyRayTraces(Player player) {
        var world = player.getWorld();
        var start = new Location(world, 40.5, 96.25, 46.5);
        var east = new Vector(2, 0, 0);
        var wall = world.getBlockAt(44, 96, 46);
        var obstacle = world.getBlockAt(42, 96, 46);
        var wallBefore = wall.getBlockData();
        var obstacleBefore = obstacle.getBlockData();
        try {
            wall.setType(Material.STONE, false);
            obstacle.setType(Material.AIR, false);
            var hit = world.rayTraceBlocks(start, east, 7);
            if (hit == null || !wall.equals(hit.getHitBlock()) || hit.getHitBlockFace() != BlockFace.WEST
                || !hit.getHitPosition().equals(new Vector(44, 96.25, 46.5))) {
                throw new AssertionError("Wrong solid block intersection " + hit);
            }
            obstacle.setType(Material.WATER, false);
            for (var mode : FluidCollisionMode.values()) {
                var expected = mode == FluidCollisionMode.NEVER ? wall : obstacle;
                if (!expected.equals(world.rayTraceBlocks(start, east, 7, mode).getHitBlock())) {
                    throw new AssertionError("Wrong source water intersection " + mode);
                }
            }
            var flowing = (org.bukkit.block.data.Levelled) obstacle.getBlockData();
            flowing.setLevel(1);
            obstacle.setBlockData(flowing, false);
            if (!wall.equals(world.rayTraceBlocks(start, east, 7, FluidCollisionMode.SOURCE_ONLY).getHitBlock())
                || !obstacle.equals(world.rayTraceBlocks(start, east, 7, FluidCollisionMode.ALWAYS, true).getHitBlock())) {
                throw new AssertionError("Wrong flowing water intersection");
            }
            obstacle.setType(Material.TORCH, false);
            if (!obstacle.equals(world.rayTraceBlocks(start, east, 7, FluidCollisionMode.NEVER, false).getHitBlock())
                || !wall.equals(world.rayTraceBlocks(start, east, 7, FluidCollisionMode.NEVER, true).getHitBlock())) {
                throw new AssertionError("Wrong passable block intersection");
            }
            var position = io.papermc.paper.math.Position.fine(start.getX(), start.getY(), start.getZ());
            if (!wall.equals(world.rayTraceBlocks(position, east, 7, FluidCollisionMode.NEVER, false,
                block -> !block.equals(obstacle)).getHitBlock())) {
                throw new AssertionError("Paper block predicate did not exclude the torch");
            }
            obstacle.setType(Material.AIR, false);
            var behind = world.spawnEntity(new Location(world, 46.5, 96, 46.5), EntityType.COW);
            var front = world.spawnEntity(new Location(world, 42.5, 96, 46.5), EntityType.COW);
            try {
                var first = world.rayTraceEntities(start, east, 7);
                double minX = front.getBoundingBox().getMinX();
                if (first == null || first.getHitEntity() != front || first.getHitBlockFace() != BlockFace.WEST
                    || first.getHitPosition().distance(new Vector(minX, 96.25, 46.5)) > 1e-9
                    || world.rayTraceEntities(start, east, 7, entity -> entity == behind).getHitEntity() != behind
                    || world.rayTraceEntities(start, east, 7, entity -> false) != null) {
                    throw new AssertionError("Wrong live entity intersection " + first);
                }
                var offset = start.clone().add(0, 0, 0.6);
                if (world.rayTraceEntities(offset, east, 7) != null
                    || world.rayTraceEntities(offset, east, 7, 0.25).getHitEntity() != front
                    || world.rayTraceEntities(offset, east, 7, 0.25, entity -> entity == behind).getHitEntity() != behind) {
                    throw new AssertionError("Wrong expanded entity intersection");
                }
                if (!wall.equals(world.rayTrace(start, east, 7, FluidCollisionMode.NEVER, false,
                    0, entity -> entity == behind).getHitBlock())
                    || world.rayTrace(start, east, 7, FluidCollisionMode.NEVER, false,
                        0, null).getHitEntity() != front) {
                    throw new AssertionError("Wrong wall occlusion");
                }
            } finally {
                front.remove();
                behind.remove();
            }
            var feet = player.getLocation();
            var acrossPlayer = feet.clone().add(-2, 0.4, 0);
            if (world.rayTraceEntities(acrossPlayer, east, 4, entity -> entity == player).getHitEntity() != player) {
                throw new AssertionError("Ray missed resident player");
            }
            if (world.rayTraceBlocks(start, east, -1) != null || world.rayTraceEntities(start, east, -1) != null
                || world.rayTrace(start, east, -1, FluidCollisionMode.NEVER, false, 0, null) != null) {
                throw new AssertionError("Negative ray distance returned a hit");
            }
            expectFailure(IllegalArgumentException.class, () -> world.rayTraceBlocks(null, east, 7));
            expectFailure(IllegalArgumentException.class, () -> world.rayTraceBlocks(start, east, -1, null));
            expectFailure(IllegalArgumentException.class, () -> world.rayTraceEntities(start, null, 7));
            expectFailure(IllegalArgumentException.class, () -> world.rayTraceEntities(start, new Vector(), 7));
            expectFailure(IllegalArgumentException.class, () -> world.rayTraceBlocks(start, new Vector(Double.NaN, 0, 0), 7));
            expectFailure(IllegalArgumentException.class, () -> world.rayTraceEntities(
                new Location(world, Double.POSITIVE_INFINITY, 96, 46), east, 7));
            expectFailure(IllegalArgumentException.class, () -> world.rayTraceEntities(
                new Location(null, 40, 96, 46), east, 7));
        } finally {
            obstacle.setBlockData(obstacleBefore, false);
            wall.setBlockData(wallBefore, false);
        }
    }

    private static final NamespacedKey PDC_STRING = new NamespacedKey("rustoliaprobe", "live_string");
    private static final NamespacedKey PDC_INT = new NamespacedKey("rustoliaprobe", "live_int");
    private static final NamespacedKey PDC_NESTED = new NamespacedKey("rustoliaprobe", "live_nested");
    private static final NamespacedKey PDC_BYTES = new NamespacedKey("rustoliaprobe", "live_bytes");
    private static final NamespacedKey PDC_LIST = new NamespacedKey("rustoliaprobe", "live_list");

    private static void verifyPersistentData(org.bukkit.persistence.PersistentDataHolder holder) {
        var first = holder.getPersistentDataContainer();
        var second = holder.getPersistentDataContainer();
        if (first == second || !second.isEmpty()) throw new AssertionError("Expected two empty PDC views");
        var nested = first.getAdapterContext().newPersistentDataContainer();
        nested.set(PDC_STRING, PersistentDataType.STRING, "nested");
        first.set(PDC_STRING, PersistentDataType.STRING, "first");
        first.set(PDC_INT, PersistentDataType.INTEGER, 93);
        first.set(PDC_NESTED, PersistentDataType.TAG_CONTAINER, nested);
        first.set(PDC_BYTES, PersistentDataType.BYTE_ARRAY, new byte[] {0, -1, 42});
        first.set(PDC_LIST, PersistentDataType.LIST.strings(), List.of("first", "second"));
        if (!second.has(PDC_INT) || second.has(PDC_INT, PersistentDataType.STRING)
            || !second.has(PDC_NESTED, PersistentDataType.TAG_CONTAINER)
            || !second.getKeys().equals(Set.of(PDC_STRING, PDC_INT, PDC_NESTED, PDC_BYTES, PDC_LIST))
            || !Objects.equals(93, second.get(PDC_INT, PersistentDataType.INTEGER))
            || !"first".equals(second.get(PDC_STRING, PersistentDataType.STRING))
            || !"nested".equals(second.get(PDC_NESTED, PersistentDataType.TAG_CONTAINER)
                .get(PDC_STRING, PersistentDataType.STRING))
            || !Arrays.equals(new byte[] {0, -1, 42}, second.get(PDC_BYTES, PersistentDataType.BYTE_ARRAY))
            || !List.of("first", "second").equals(second.get(PDC_LIST, PersistentDataType.LIST.strings()))) {
            throw new AssertionError("Live PDC did not round-trip its keys on " + holder);
        }
        second.set(PDC_STRING, PersistentDataType.STRING, "overwritten");
        second.remove(PDC_INT);
        CompletableFuture.runAsync(() -> {
            expectFailureMessage(IllegalStateException.class, "Wrong persistent data owner",
                () -> first.set(PDC_STRING, PersistentDataType.STRING, "off-owner"));
            expectFailureMessage(IllegalStateException.class, "Wrong persistent data owner",
                () -> first.remove(PDC_BYTES));
            expectFailureMessage(IllegalStateException.class, "Wrong persistent data owner",
                () -> first.copyTo(second, true));
        }).join();
        var copy = first.getAdapterContext().newPersistentDataContainer();
        copy.set(PDC_STRING, PersistentDataType.STRING, "kept");
        first.copyTo(copy, false);
        if (!"kept".equals(copy.get(PDC_STRING, PersistentDataType.STRING))) {
            throw new AssertionError("copyTo(false) overwrote a key");
        }
        second.copyTo(copy, true);
        first.copyTo(second, false);
        if (first.has(PDC_INT) || first.isEmpty() || !first.has(PDC_BYTES)
            || !"overwritten".equals(first.get(PDC_STRING, PersistentDataType.STRING))
            || !"overwritten".equals(copy.get(PDC_STRING, PersistentDataType.STRING))
            || !copy.getKeys().equals(first.getKeys())) {
            throw new AssertionError("Live PDC lost an overwrite, removal or copy");
        }
    }

    private static void verifyPlayerTargets(Player player) {
        var eye = player.getEyeLocation();
        var world = eye.getWorld();
        var direction = eye.getDirection();
        var wall = eye.clone().add(direction.clone().multiply(3)).getBlock();
        var water = eye.clone().add(direction.clone().multiply(2)).getBlock();
        var wallBefore = wall.getBlockData();
        var waterBefore = water.getBlockData();
        var behind = world.spawnEntity(eye.clone().add(direction.clone().multiply(5)).subtract(0, 0.5, 0),
            EntityType.COW);
        try {
            wall.setType(Material.STONE, false);
            water.setType(Material.WATER, false);
            if (!wall.equals(player.getTargetBlockExact(10))
                || !water.equals(player.getTargetBlockExact(10, FluidCollisionMode.SOURCE_ONLY))
                || player.getTargetBlockExact(0) != null || player.getTargetBlockExact(-1) != null
                || player.getTargetEntity(10) != null || player.getTargetEntity(10, false) != null
                || player.getTargetEntity(10, true) != behind) {
                throw new AssertionError("Wrong live player gaze intersection at " + eye);
            }
            expectFailure(IllegalArgumentException.class, () -> player.getTargetBlockExact(-1, null));
            expectFailure(IllegalArgumentException.class, () -> player.getTargetEntity(0));
            expectFailure(IllegalArgumentException.class, () -> player.getTargetEntity(121, true));
            behind.remove();
            if (player.getTargetEntity(10, true) != null) {
                throw new AssertionError("Player gaze hit the caller or a removed entity");
            }
        } finally {
            behind.remove();
            water.setBlockData(waterBefore, false);
            wall.setBlockData(wallBefore, false);
        }
    }

    private static final class DamageProbe {
        private final LiveHost host;
        private final Plugin plugin;
        private final Player player;
        private Cow cow;
        private Cow combatCow;
        private EntityDeathEvent combatDeath;
        private Listener combatListener;

        DamageProbe(LiveHost host, Plugin plugin, Player player) {
            this.host = host;
            this.plugin = plugin;
            this.player = player;
        }

        @SuppressWarnings("removal")
        void run(String step) {
            var world = player.getWorld();
            switch (step) {
                case "spawn" -> {
                    expectFailureMessage(UnsupportedOperationException.class, "Unsupported in region threading",
                        () -> Bukkit.unloadWorld("fixture", false));
                    expectFailureMessage(UnsupportedOperationException.class, "Unsupported in region threading",
                        () -> Bukkit.unloadWorld(world, false));
                    cow = (Cow) world.spawnEntity(player.getLocation().add(5, 0, 5), EntityType.COW);
                    if (cow.getMaxHealth() != 10.0 || cow.getHealth() != 10.0) {
                        throw new AssertionError("Unexpected spawned cow health");
                    }
                    player.sendMessage("Damage cow " + cow.getEntityId());
                }
                case "health" -> {
                    for (double invalid : new double[] {-1.0, 999.0, Double.NaN}) {
                        expectFailureMessage(IllegalArgumentException.class,
                            "Health value (" + invalid + ") must be between 0 and 10.0. (attribute base value: 10.0)",
                            () -> cow.setHealth(invalid));
                    }
                    CompletableFuture.runAsync(() -> expectFailureMessage(IllegalStateException.class,
                        "Not on entity owner", () -> cow.setHealth(5.0))).join();
                    cow.setHealth(8.0);
                    if (cow.getHealth() != 8.0) throw new AssertionError("Cow health did not update immediately");
                }
                case "hit" -> verifyDamageEvents();
                case "rays" -> {
                    verifyRayTraces(player);
                    verifyPlayerTargets(player);
                    verifyPersistentData(player);
                    verifyPersistentData(player.getLocation().getChunk());
                    var sheep = world.spawnEntity(player.getLocation().add(-3, 0, 0), EntityType.SHEEP);
                    verifyPersistentData(sheep);
                    host.scheduler.execute(plugin, () -> {
                        verifyPersistentData(world);
                        player.sendMessage("Ray traces and persistent data verified");
                    });
                }
                case "kill" -> verifyDeathEvents();
                case "combat" -> {
                    combatCow = (Cow) world.spawnEntity(player.getLocation().add(1.5, 0, 0), EntityType.COW);
                    combatCow.setHealth(0.1);
                    combatListener = new Listener() {};
                    host.manager.registerEvent(EntityDeathEvent.class, combatListener, EventPriority.NORMAL, (ignored, raw) -> {
                        var event = (EntityDeathEvent) raw;
                        if (event.getEntity() == combatCow) {
                            combatDeath = event;
                            event.getDrops().clear();
                            event.setDroppedExp(0);
                        }
                    }, plugin);
                    player.sendMessage("Combat cow " + combatCow.getEntityId());
                }
                case "combatcheck" -> {
                    HandlerList.unregisterAll(combatListener);
                    verifyDeadCow(combatCow);
                    if (combatDeath == null || combatDeath.getDamageSource().getCausingEntity() != player
                        || combatDeath.getDamageSource().getDamageType() != org.bukkit.damage.DamageType.PLAYER_ATTACK) {
                        throw new AssertionError("Combat did not deliver the live mob death source");
                    }
                    player.sendMessage("Combat death verified");
                }
                default -> throw new AssertionError("Unknown damage probe step " + step);
            }
        }

        private void verifyDeathEvents() {
            var world = cow.getWorld();
            var direct = (Cow) world.spawnEntity(cow.getLocation(), EntityType.COW);
            var listener = new Listener() {};
            var events = new ArrayList<EntityDeathEvent>();
            var vanillaExperience = new ArrayList<Integer>();
            var vanillaDrops = new ArrayList<List<ItemStack>>();
            host.manager.registerEvent(EntityDeathEvent.class, listener, EventPriority.NORMAL, (ignored, raw) -> {
                var event = (EntityDeathEvent) raw;
                if (event.getEntity() != cow && event.getEntity() != direct) return;
                events.add(event);
                vanillaExperience.add(event.getDroppedExp());
                vanillaDrops.add(List.copyOf(event.getDrops()));
                if (event.getEntity() == direct) {
                    event.getDrops().clear();
                } else if (events.size() == 1) {
                    event.setReviveHealth(4.25);
                    event.setCancelled(true);
                    event.getDrops().add(excalibur());
                    event.setDroppedExp(17);
                } else {
                    event.getDrops().clear();
                    event.getDrops().add(excalibur());
                    event.setDroppedExp(17);
                }
            }, plugin);
            try {
                var bounds = org.bukkit.util.BoundingBox.of(cow.getLocation(), 2, 2, 2);
                java.util.function.Supplier<Set<Entity>> rewards = () -> new HashSet<>(world.getNearbyEntities(bounds,
                    entity -> entity.getType() == EntityType.ITEM || entity.getType() == EntityType.EXPERIENCE_ORB));
                var before = rewards.get();
                cow.damage(50.0, player);
                if (events.size() != 1 || cow.isDead() || cow.getHealth() != 4.25 || !before.equals(rewards.get())
                    || vanillaExperience.getFirst() < 1 || vanillaExperience.getFirst() > 3
                    || vanillaDrops.getFirst().isEmpty() || vanillaDrops.getFirst().stream().anyMatch(stack -> stack.getType() != Material.BEEF
                        && stack.getType() != Material.LEATHER)
                    || events.getFirst().getDamageSource().getCausingEntity() != player
                    || events.getFirst().getDamageSource().getDirectEntity() != player) {
                    throw new AssertionError("Cancelled mob death altered rewards or failed to revive");
                }
                cow.damage(50.0);
                verifyDeadCow(cow);
                direct.setHealth(0.0);
                verifyDeadCow(direct);
                if (events.size() != 3 || events.get(1).getEntity() != cow || events.get(2).getEntity() != direct
                    || events.get(1).getDamageSource().getDamageType() != org.bukkit.damage.DamageType.GENERIC
                    || events.get(2).getDamageSource().getDamageType() != org.bukkit.damage.DamageType.GENERIC) {
                    throw new AssertionError("Missing or incorrectly sourced mob death event");
                }
                var added = rewards.get();
                added.removeAll(before);
                var item = added.stream().filter(org.bukkit.entity.Item.class::isInstance).findFirst().orElseThrow();
                if (added.size() != 2 || !world.getEntities().contains(item)
                    || added.stream().noneMatch(entity -> entity.getType() == EntityType.EXPERIENCE_ORB)) {
                    throw new AssertionError("Unexpected published mob rewards " + added);
                }
                verifyExcalibur(((org.bukkit.entity.Item) item).getItemStack());
                player.sendMessage("Damage killed");
            } finally {
                HandlerList.unregisterAll(listener);
            }
        }

        @SuppressWarnings("removal")
        private void verifyDamageEvents() {
            var events = new ArrayList<EntityDamageEvent>();
            var listener = new Listener() {};
            host.manager.registerEvent(EntityDamageEvent.class, listener, EventPriority.NORMAL, (ignored, raw) -> {
                var event = (EntityDamageEvent) raw;
                if (event.getEntity() != player && event.getEntity() != cow) return;
                events.add(event);
                if (event.getCause() == DamageCause.CUSTOM && event.getDamage() == 2.0) event.setCancelled(true);
                if (event.getDamage() == 1.0) event.setDamage(0.0);
                if (event.getEntity() == cow && event instanceof EntityDamageByEntityEvent) event.setDamage(3.0);
            }, plugin);
            try {
                double health = player.getHealth();
                var lastPlayer = player.getLastDamageCause();
                var lastCow = cow.getLastDamageCause();
                CompletableFuture.runAsync(() -> {
                    expectFailureMessage(IllegalStateException.class, "Not on player owner", () -> player.damage(2.0));
                    expectFailureMessage(IllegalStateException.class, "Not on player owner", () -> player.damage(3.0, cow));
                    expectFailureMessage(IllegalStateException.class, "Not on entity owner", () -> cow.damage(2.0));
                    expectFailureMessage(IllegalStateException.class, "Not on entity owner", () -> cow.damage(3.0, player));
                }).join();
                expectFailure(IllegalArgumentException.class, () -> player.damage(Double.NaN));
                expectFailure(IllegalArgumentException.class, () -> cow.damage(Double.POSITIVE_INFINITY));
                if (!events.isEmpty()) throw new AssertionError("Invalid damage reached listeners");
                player.damage(2.0);
                cow.damage(2.0);
                player.damage(1.0, (Entity) null);
                if (events.size() != 3 || events.stream().anyMatch(event ->
                    event.getCause() != DamageCause.CUSTOM || event instanceof EntityDamageByEntityEvent)
                    || player.getHealth() != health || cow.getHealth() != 8.0
                    || player.getLastDamageCause() != lastPlayer || cow.getLastDamageCause() != lastCow) {
                    throw new AssertionError("Cancelled or zero damage changed live state");
                }

                player.damage(3.0, cow);
                cow.damage(4.0, player);
                if (events.size() != 5 || !attackFrom(events.get(3), cow) || !attackFrom(events.get(4), player)
                    || player.getHealth() != health - 3.0 || cow.getHealth() != 5.0
                    || player.getLastDamageCause() != events.get(3) || cow.getLastDamageCause() != events.get(4)) {
                    throw new AssertionError("Accepted damage did not reach the live entities");
                }
                player.sendMessage("Damage health " + (health - 3.0));
            } finally {
                HandlerList.unregisterAll(listener);
            }
        }

        private static boolean attackFrom(EntityDamageEvent event, Entity source) {
            return event instanceof EntityDamageByEntityEvent attack
                && attack.getDamager() == source && attack.getCause() == DamageCause.ENTITY_ATTACK
                && attack.getFinalDamage() == 3.0;
        }

        private static void verifyDeadCow(Cow cow) {
            if (!cow.isDead() || cow.isValid() || cow.getHealth() != 0.0
                || cow.getWorld().getEntitiesByClass(Cow.class).contains(cow)) {
                throw new AssertionError("Dead cow remained live in world queries");
            }
        }
    }

    private static boolean mobHealth(Packet<?> packet, int id, float health) {
        return packet instanceof ClientboundSetEntityDataPacket data && data.id() == id
            && data.packedItems().stream().anyMatch(field -> field.id() == 9 && field.value().equals(health));
    }

    private static final class SpawnedEntityProbe {
        private final LiveHost host;
        private final Plugin plugin;
        private final Player player;
        private org.bukkit.entity.Zombie zombie;

        SpawnedEntityProbe(LiveHost host, Plugin plugin, Player player) {
            this.host = host;
            this.plugin = plugin;
            this.player = player;
        }

        void run(String step) {
            var world = player.getWorld();
            switch (step) {
                case "spawn" -> {
                    var at = player.getLocation();
                    var spawn = world.getChunkAt(at);
                    var unloaded = world.getChunkAt(1000, 1000, false);
                    expectFailure(IllegalStateException.class, () -> world.getChunkAt(1000, 1000));
                    zombie = (org.bukkit.entity.Zombie) world.spawnEntity(at.clone().add(0, 2, 0), EntityType.ZOMBIE);
                    var entities = Arrays.asList(spawn.getEntities());
                    if (Bukkit.getEntity(zombie.getUniqueId()) != zombie) {
                        throw new AssertionError("Server UUID lookup did not find a live non-player entity");
                    }
                    var nearby = player.getNearbyEntities(2, 2, 2);
                    if (!nearby.contains(zombie) || nearby.contains(player)) {
                        throw new AssertionError("Player nearby-entity query did not use the live body and exclude itself");
                    }
                    var snapshot = spawn.getChunkSnapshot();
                    var block = spawn.getBlock(0, 64, 0);
                    var saved = block.getBlockData();
                    var replacement = saved.getMaterial() == Material.GLASS ? Material.STONE : Material.GLASS;
                    block.setType(replacement, false);
                    try {
                        if (snapshot.getX() != spawn.getX() || snapshot.getZ() != spawn.getZ()
                            || !snapshot.getBlockData(0, 64, 0).equals(saved)
                            || snapshot.getBlockType(0, 64, 0) == replacement) {
                            throw new AssertionError("Chunk snapshot changed with the world");
                        }
                    } finally {
                        block.setBlockData(saved, false);
                    }
                    if (!world.isChunkLoaded(spawn.getX(), spawn.getZ()) || !world.isChunkLoaded(spawn) || !spawn.isLoaded()
                        || world.isChunkLoaded(1000, 1000) || world.isChunkLoaded(unloaded) || unloaded.isLoaded()
                        || unloaded.getEntities().length != 0 || unloaded.isLoaded()
                        || !entities.contains(player) || !entities.contains(zombie) || !world.getEntities().contains(zombie)) {
                        throw new AssertionError("Live chunk membership or loaded status is wrong");
                    }
                    expectFailureMessage(IllegalArgumentException.class, "null chunk", () -> world.isChunkLoaded(null));
                    for (var other : Bukkit.getWorlds()) {
                        if (other != world && world.isChunkLoaded(other.getChunkAt(spawn.getX(), spawn.getZ(), false))) {
                            throw new AssertionError("World accepted a chunk from another dimension");
                        }
                    }
                    player.sendMessage("Spawned zombie " + zombie.getEntityId());
                }
                case "equip" -> {
                    var gear = zombie.getEquipment();
                    var helmet = new ItemStack(Material.IRON_HELMET);
                    helmet.addEnchantment(Enchantment.PROTECTION, 2);
                    gear.setItemInMainHand(excalibur(), true);
                    gear.setArmorContents(new ItemStack[] { null, null, null, helmet });
                    verifyExcalibur(gear.getItemInMainHand());
                    verifyExcalibur(gear.getItemInHand());
                    verifyExcalibur(gear.getItem(org.bukkit.inventory.EquipmentSlot.HAND));
                    var armor = gear.getArmorContents();
                    if (gear.getHolder() != zombie || !helmet.equals(gear.getHelmet()) || armor.length != 4
                        || !helmet.equals(armor[3]) || !armor[0].isEmpty() || !armor[1].isEmpty() || !armor[2].isEmpty()) {
                        throw new AssertionError("Wrong entity equipment holder or armor order");
                    }
                    expectFailureMessage(IllegalArgumentException.class, "slot must not be null", () -> gear.getItem(null));
                    expectFailure(UnsupportedOperationException.class, () -> gear.setItem(org.bukkit.inventory.EquipmentSlot.BODY, helmet));
                    CompletableFuture.runAsync(() -> expectFailureMessage(IllegalStateException.class,
                        "Not on entity owner", gear::clear)).join();
                }
                case "move" -> move(world);
                case "remote" -> {
                    var origin = zombie.getLocation();
                    var remote = origin.clone().add(2048, 0, 2048);
                    zombie.teleportAsync(remote).thenCompose(moved -> {
                        verifyPlacement(moved, remote);
                        return zombie.teleportAsync(origin);
                    }).whenComplete((moved, failure) -> {
                        if (failure == null) {
                            try {
                                verifyPlacement(moved, origin);
                                player.sendMessage("Spawned zombie returned");
                                return;
                            } catch (Throwable error) {
                                failure = error;
                            }
                        }
                        player.sendMessage("Spawned zombie transfer failed " + failure);
                    });
                }
                case "clear" -> {
                    var gear = zombie.getEquipment();
                    verifyExcalibur(gear.getItemInMainHand());
                    gear.clear();
                    if (!gear.getItemInMainHand().isEmpty() || !gear.getItemInOffHand().isEmpty()
                        || Arrays.stream(gear.getArmorContents()).anyMatch(item -> !item.isEmpty())) {
                        throw new AssertionError("Cleared equipment remained in the simulation");
                    }
                }
                case "remove" -> {
                    var at = zombie.getLocation();
                    zombie.remove();
                    zombie.teleportAsync(at).whenComplete((moved, failure) ->
                        player.sendMessage(failure == null && !moved
                            ? "Spawned zombie removed" : "Spawned zombie transferred after retirement"));
                }
                default -> throw new AssertionError("Unknown spawned-entity step " + step);
            }
        }

        private void verifyPlacement(boolean moved, Location target) {
            var actual = zombie.getLocation();
            if (!moved || actual.getWorld() != target.getWorld() || actual.distanceSquared(target) > 4
                || !zombie.isValid() || Bukkit.getEntity(zombie.getUniqueId()) != zombie) {
                throw new AssertionError("Mob transfer completed before destination publication: " + actual);
            }
        }

        private void move(World world) {
            var from = zombie.getLocation();
            var source = world.getChunkAt(from);
            var requested = from.clone().add(1, 0, 0);
            var target = new Location(world, (source.getX() + 1) * 16 + 1.5, from.getY(), from.getZ(), 90, 15);
            var destination = world.getChunkAt(target.getBlockX() >> 4, target.getBlockZ() >> 4, false);
            if (!destination.isLoaded()) throw new AssertionError("Adjacent teleport chunk is unavailable");
            var cause = org.bukkit.event.player.PlayerTeleportEvent.TeleportCause.PLUGIN;
            expectFailureMessage(UnsupportedOperationException.class, "Use teleportAsync for region-threaded worlds",
                () -> zombie.teleport(requested));
            expectFailureMessage(UnsupportedOperationException.class, "Use teleportAsync for region-threaded worlds",
                () -> zombie.teleport(requested, cause));
            expectFailureMessage(UnsupportedOperationException.class, "Use teleportAsync for region-threaded worlds",
                () -> zombie.teleport(player));
            expectFailureMessage(UnsupportedOperationException.class, "Use teleportAsync for region-threaded worlds",
                () -> zombie.teleport(player, cause));
            expectFailureMessage(IllegalArgumentException.class, "location cannot be null", () -> zombie.teleportAsync(null));
            expectFailureMessage(IllegalArgumentException.class, "Target world cannot be null",
                () -> zombie.teleportAsync(new Location(null, 0, 0, 0)));
            var events = new ArrayList<EntityTeleportEvent>();
            var listener = new Listener() {};
            host.manager.registerEvent(EntityTeleportEvent.class, listener, EventPriority.NORMAL, (ignored, raw) -> {
                var event = (EntityTeleportEvent) raw;
                if (event.getEntity() != zombie) return;
                events.add(event);
                switch (events.size()) {
                    case 1 -> event.setCancelled(true);
                    case 2 -> event.setTo(null);
                    default -> event.setTo(target);
                }
            }, plugin);
            @SuppressWarnings("removal")
            var flag = io.papermc.paper.entity.TeleportFlag.EntityState.RETAIN_PASSENGERS;
            zombie.teleportAsync(requested).thenCompose(cancelled -> {
                if (cancelled) throw new AssertionError("Vetoed mob teleport succeeded");
                return zombie.teleportAsync(requested, flag);
            }).thenCompose(cancelled -> {
                if (cancelled) throw new AssertionError("Mob teleported without a destination");
                return zombie.teleportAsync(requested, cause, flag);
            }).whenComplete((moved, failure) -> {
                HandlerList.unregisterAll(listener);
                if (failure != null || !moved || events.size() != 3
                    || zombie.getLocation().distanceSquared(target) > 4 || Bukkit.getEntity(zombie.getUniqueId()) != zombie
                    || Arrays.asList(source.getEntities()).contains(zombie)
                    || !Arrays.asList(destination.getEntities()).contains(zombie)) {
                    player.sendMessage("Spawned zombie transfer failed " + failure);
                    return;
                }
                player.sendMessage("Spawned zombie moved " + target.getX());
            });

        }
    }

    private static void verifySpawnedEntityPackets(LocalClient client) throws Exception {
        String command = PLAYER_STATE_COMMAND + " spawned ";
        client.command(command + "spawn");
        int id;
        while (true) {
            if (client.receivePlayPacket() instanceof ClientboundSystemChatPacket chat
                && chat.content().getString().startsWith("Spawned zombie ")) {
                id = Integer.parseInt(chat.content().getString().substring("Spawned zombie ".length()));
                break;
            }
        }
        client.command(command + "equip");
        verifyMobEquipmentPackets(client, id, false);
        client.command(command + "move");
        Double targetX = null;
        var positions = new ArrayList<Double>();
        while (targetX == null || !positions.contains(targetX)) {
            var packet = client.receivePlayPacket();
            if (packet instanceof ClientboundSystemChatPacket chat) {
                var message = chat.content().getString();
                if (message.startsWith("Spawned zombie moved ")) {
                    targetX = Double.parseDouble(message.substring("Spawned zombie moved ".length()));
                }
                if (message.startsWith("Spawned zombie transfer failed")) throw new AssertionError(message);
            }
            if (packet instanceof ClientboundEntityPositionSyncPacket position && position.id() == id) {
                positions.add(position.position().endPosition().x);
            }
        }
        client.command(command + "clear");
        verifyMobEquipmentPackets(client, id, true);
        client.command(command + "remote");
        while (true) {
            if (client.receivePlayPacket() instanceof ClientboundSystemChatPacket chat) {
                var message = chat.content().getString();
                if (message.equals("Spawned zombie returned")) break;
                if (message.startsWith("Spawned zombie transfer failed")) throw new AssertionError(message);
            }
        }
        client.command(command + "remove");
        while (!(client.receivePlayPacket() instanceof ClientboundSystemChatPacket chat
            && chat.content().getString().equals("Spawned zombie removed"))) {
            // The owner also verifies teleport returns false after removal.
        }
    }

    private static void verifyMobEquipmentPackets(LocalClient client, int id, boolean cleared) throws Exception {
        boolean hand = false, head = false;
        while (!hand || !head) {
            if (!(client.receivePlayPacket() instanceof ClientboundSetEquipmentPacket packet) || packet.getEntity() != id) continue;
            for (var entry : packet.getSlots()) {
                var item = entry.getSecond();
                switch (entry.getFirst()) {
                    case MAINHAND -> {
                        if (cleared ? !item.isEmpty() : !item.is(Items.DIAMOND_SWORD)) continue;
                        if (!cleared) verifyExcalibur(item);
                        hand = true;
                    }
                    case HEAD -> {
                        if (cleared ? !item.isEmpty() : !item.is(Items.IRON_HELMET)) continue;
                        if (!cleared && item.get(DataComponents.ENCHANTMENTS).entrySet().stream().noneMatch(
                            enchant -> enchant.getKey().is(Enchantments.PROTECTION) && enchant.getIntValue() == 2)) {
                            throw new AssertionError("Helmet packet dropped its enchantment");
                        }
                        head = true;
                    }
                }
            }
        }
    }

    private static void verifyDamagePackets(LocalClient client, LocalClient observer, int playerId) throws Exception {
        String command = PLAYER_STATE_COMMAND + " damage ";
        client.command(command + "spawn");
        int cowId;
        while (true) {
            var packet = client.receivePlayPacket();
            if (packet instanceof ClientboundSystemChatPacket chat && chat.content().getString().startsWith("Damage cow ")) {
                cowId = Integer.parseInt(chat.content().getString().substring("Damage cow ".length()));
                break;
            }
        }
        while (!(observer.receivePlayPacket() instanceof ClientboundAddEntityPacket add && add.getId() == cowId)) {
            // Wait for the tracking viewer to pair the cow before changing health.
        }
        client.command(command + "health");
        for (var viewer : List.of(client, observer)) {
            while (!mobHealth(viewer.receivePlayPacket(), cowId, 8.0f)) {
                // Observe the owner-written health before the next damage command.
            }
        }

        client.command(command + "hit");
        for (var viewer : List.of(client, observer)) {
            boolean playerDamage = false, animation = false, cowDamage = false, cowHealth = false;
            Float expectedHealth = null, actualHealth = null;
            while (!playerDamage || !animation || !cowDamage || !cowHealth
                || (viewer == client && (expectedHealth == null || actualHealth == null))) {
                var packet = viewer.receivePlayPacket();
                if (packet instanceof ClientboundDamageEventPacket hit) {
                    if (hit.entityId() == playerId) {
                        if (playerDamage || !hit.sourceType().is(DamageTypes.MOB_ATTACK)
                            || hit.sourceCauseId() != cowId || hit.sourceDirectId() != cowId) throw new AssertionError(hit);
                        playerDamage = true;
                    } else if (hit.entityId() == cowId) {
                        if (cowDamage || !hit.sourceType().is(DamageTypes.PLAYER_ATTACK)
                            || hit.sourceCauseId() != playerId || hit.sourceDirectId() != playerId) throw new AssertionError(hit);
                        cowDamage = true;
                    }
                }
                if (packet instanceof ClientboundHurtAnimationPacket hurt && hurt.id() == playerId) animation = true;
                if (packet instanceof ClientboundSetHealthPacket health && playerDamage) actualHealth = health.getHealth();
                if (packet instanceof ClientboundSystemChatPacket chat && chat.content().getString().startsWith("Damage health ")) {
                    expectedHealth = Float.parseFloat(chat.content().getString().substring("Damage health ".length()));
                }
                cowHealth |= mobHealth(packet, cowId, 5.0f);
            }
            if (viewer == client && !expectedHealth.equals(actualHealth)) {
                throw new AssertionError("Wrong damage health packet " + actualHealth);
            }
        }

        client.command(command + "rays");
        while (!(client.receivePlayPacket() instanceof ClientboundSystemChatPacket rayReply
            && rayReply.content().getString().equals("Ray traces and persistent data verified"))) {
            // The owner verifies the API on the live world.
        }

        client.command(command + "kill");
        for (var viewer : List.of(client, observer)) {
            boolean killed = false, removed = false, verified = viewer != client, xp = false;
            var orbs = new HashSet<Integer>();
            while (!removed || !verified || !xp) {
                var packet = viewer.receivePlayPacket();
                if (packet instanceof ClientboundAddEntityPacket orb && orb.getType() == EntityTypes.EXPERIENCE_ORB) {
                    orbs.add(orb.getId());
                }
                if (packet instanceof ClientboundSetEntityDataPacket data && orbs.contains(data.id())) {
                    xp |= data.packedItems().stream().anyMatch(field -> field.id() == 8 && field.value().equals(17));
                }
                killed |= packet instanceof ClientboundDamageEventPacket hit && hit.entityId() == cowId
                    && hit.sourceType().is(DamageTypes.GENERIC);
                if (packet instanceof ClientboundRemoveEntitiesPacket gone && gone.entityIds().contains(cowId)) {
                    if (!killed) throw new AssertionError("Cow removed without lethal damage packet");
                    removed = true;
                }
                if (packet instanceof ClientboundSystemChatPacket chat && chat.content().getString().equals("Damage killed")) {
                    verified = true;
                }
            }
        }
        client.command(command + "combat");
        int target;
        while (true) {
            var packet = client.receivePlayPacket();
            if (packet instanceof ClientboundSystemChatPacket reply && reply.content().getString().startsWith("Combat cow ")) {
                target = Integer.parseInt(reply.content().getString().substring("Combat cow ".length()));
                break;
            }
        }
        client.send(client.server, new net.minecraft.network.protocol.game.ServerboundAttackPacket(target));
        while (!(client.receivePlayPacket() instanceof ClientboundDamageEventPacket hit
            && hit.entityId() == target && hit.sourceType().is(DamageTypes.PLAYER_ATTACK))) {
            // Wait for the melee hit to commit before checking the captured event.
        }
        client.command(command + "combatcheck");
        while (!(client.receivePlayPacket() instanceof ClientboundSystemChatPacket reply
            && reply.content().getString().equals("Combat death verified"))) {
            // The owner verifies the death handle and damage source.
        }

    }

    static final String ADMISSION_PLAYER = "AdmissionProbe";

    static void verifyAdmissionPlayer(Player player, boolean whitelisted) {
        var server = org.bukkit.Bukkit.getServer();
        var handle = ((org.bukkit.craftbukkit.entity.CraftPlayer) player).getHandle();
        if (handle.getBukkitEntity() != player || !player.getUniqueId().equals(handle.getUUID())
            || !player.getUniqueId().equals(handle.getGameProfile().id())
            || !player.getName().equals(handle.getGameProfile().name())
            || !player.getName().equals(handle.getScoreboardName())) {
            throw new AssertionError("Inconsistent CraftPlayer identity");
        }
        if (server.getOfflinePlayer(player.getUniqueId()) != player
            || server.getOfflinePlayer(player.getName()) != player
            || !player.hasPlayedBefore() || player.getLastPlayed() <= 0
            || player.isWhitelisted() != whitelisted || player.isBanned()) {
            throw new AssertionError("Invalid online admission player");
        }
    }

    @SuppressWarnings("deprecation")
    static void verifyAdmission(LiveHost host, int port) throws Exception {
        var server = org.bukkit.Bukkit.getServer();
        expectAdmissionArgument(() -> server.getOfflinePlayer((java.util.UUID) null), "UUID cannot be null");
        expectAdmissionArgument(() -> server.getOfflinePlayer((String) null), "Name cannot be null");
        expectAdmissionArgument(() -> server.getBanList((org.bukkit.BanList.Type) null), "BanList.Type cannot be null");
        expectAdmissionArgument(() -> server.getBanList((io.papermc.paper.ban.BanListType<org.bukkit.ban.IpBanList>) null),
            "BanList.BanType cannot be null");
        var unknown = server.getOfflinePlayer(java.util.UUID.randomUUID());
        if (unknown.hasPlayedBefore() || unknown.getLastPlayed() != 0) {
            throw new AssertionError("Unknown player has a play history");
        }
        var offline = server.getOfflinePlayer(ADMISSION_PLAYER);
        if (offline.isOnline() || offline.getPlayer() != null || !offline.getName().equals(ADMISSION_PLAYER)
            || !server.getOfflinePlayer(offline.getUniqueId()).equals(offline)) {
            throw new AssertionError("Invalid offline identity");
        }
        var names = (org.bukkit.ban.ProfileBanList) server.getBanList(org.bukkit.BanList.Type.NAME);
        var profiles = server.getBanList(io.papermc.paper.ban.BanListType.PROFILE);
        var ips = server.getBanList(io.papermc.paper.ban.BanListType.IP);
        if (host.api.admissionControl(RustApiBridge.AdmissionControl.AVAILABLE, false)
                == RustApiBridge.ADMISSION_UNAVAILABLE) {
            offline.setWhitelisted(true);
            if (port != 0) throw new AssertionError("Configured host did not mount admission");
            if (offline.isWhitelisted() || offline.isBanned() || server.hasWhitelist() || !server.getWhitelistedPlayers().isEmpty()
                || !names.getEntries().isEmpty() || !profiles.getEntries().isEmpty() || !ips.getEntries().isEmpty()) {
                throw new AssertionError("Bare host published admission changes");
            }
            return;
        }

        if (port != 0) verifyLoginEvents(host, port);

        boolean whitelist = server.hasWhitelist();
        boolean enforced = server.isWhitelistEnforced();
        var date = new java.util.Date(System.currentTimeMillis() + 60_123);
        var profile = offline.getPlayerProfile();
        String testIp = "192.0.2.158";
        try {
            server.setWhitelistEnforced(false);
            org.bukkit.Bukkit.setWhitelist(true);
            if (port != 0) verifyAdmissionDenied(port, "You are not whitelisted");
            offline.setWhitelisted(true);
            if (!org.bukkit.Bukkit.hasWhitelist() || !offline.isWhitelisted()
                || !server.getWhitelistedPlayers().contains(offline)) {
                throw new AssertionError("Live whitelist did not publish");
            }
            server.reloadWhitelist();
            var entry = names.addBan(offline.getName(), "probe reason", date, "probe source");
            if (!names.isBanned(offline.getName()) || !profiles.isBanned(profile) || !offline.isBanned()
                || !server.getBannedPlayers().contains(offline)) {
                throw new AssertionError("NAME and PROFILE did not share player bans");
            }
            var stored = profiles.getBanEntry(profile);
            if (!stored.getReason().equals("probe reason") || !stored.getSource().equals("probe source")
                || !stored.getExpiration().equals(date) || !stored.getCreated().equals(entry.getCreated())
                || !stored.getBanTarget().getId().equals(profile.getId())) {
                throw new AssertionError("Player ban metadata did not round-trip");
            }
            stored.setReason("edited reason");
            stored.setSource("edited source");
            stored.setExpiration(null);
            stored.save();
            var edited = names.getBanEntry(offline.getName());
            if (edited.getExpiration() != null || !edited.getCreated().equals(entry.getCreated())
                || !edited.getReason().equals("edited reason") || !edited.getSource().equals("edited source")) {
                throw new AssertionError("Player ban entry save did not persist");
            }
            if (port != 0) verifyAdmissionDenied(port, "edited reason");
            profiles.pardon(profile);
            if (names.isBanned(offline.getName()) || offline.isBanned()) {
                throw new AssertionError("Player pardon did not publish");
            }

            var legacyIps = (org.bukkit.ban.IpBanList) server.getBanList(org.bukkit.BanList.Type.IP);
            legacyIps.addBan(testIp, "IP reason", date, "IP source");
            var ip = com.google.common.net.InetAddresses.forString(testIp);
            var ipEntry = ips.getBanEntry(ip);
            if (!ips.isBanned(ip) || !legacyIps.isBanned(testIp) || !server.getIPBans().contains(testIp)
                || !ipEntry.getBanTarget().equals(ip) || !ipEntry.getReason().equals("IP reason")
                || !ipEntry.getSource().equals("IP source") || !ipEntry.getExpiration().equals(date)) {
                throw new AssertionError("IP ban metadata did not round-trip");
            }
            ipEntry.remove();
            if (ips.isBanned(ip)) throw new AssertionError("IP removal did not publish");
            var until = date.toInstant();
            ips.addBan(ip, "Instant", until, null);
            if (!ips.getBanEntry(ip).getExpiration().equals(date)) throw new AssertionError("Instant ban lost its expiration");
            ips.addBan(ip, "Duration", java.time.Duration.ofMinutes(1), null);
            if (!ips.isBanned(ip) || ips.getEntries().size() != 1 || ips.getBanEntries().size() != 1) {
                throw new AssertionError("Duration ban did not replace the IP entry");
            }
            server.banIP(testIp);
            server.unbanIP(testIp);
            if (ips.isBanned(ip)) throw new AssertionError("Server IP pardon did not publish");

            if (port != 0) {
                server.banIP("127.0.0.1");
                try {
                    verifyAdmissionDenied(port, "Your IP address is banned");
                } finally {
                    server.unbanIP("127.0.0.1");
                }
                try (var socket = new Socket()) {
                    verifyAdmissionAccepted(socket, port, ADMISSION_PLAYER);
                    Player player = null;
                    long deadline = System.nanoTime() + java.util.concurrent.TimeUnit.SECONDS.toNanos(10);
                    while (player == null && System.nanoTime() < deadline && host.failure.get() == null) {
                        player = server.getPlayer(offline.getUniqueId());
                        if (player == null) Thread.sleep(10);
                    }
                    if (player == null) throw new AssertionError("TCP login did not reach the Bukkit roster", host.failure.get());
                    verifyAdmissionPlayer(player, true);
                    player.setWhitelisted(false);
                    verifyAdmissionPlayer(player, false);
                    player.setWhitelisted(true);
                }
            }
        } finally {
            ips.pardon(testIp);
            profiles.pardon(profile);
            offline.setWhitelisted(false);
            server.setWhitelist(whitelist);
            server.setWhitelistEnforced(enforced);
        }
    }

    private static void verifyLoginEvents(LiveHost host, int port) throws Exception {
        var playerName = "LoginEventProbe";
        var uuid = net.minecraft.core.UUIDUtil.createOfflinePlayerUUID(playerName);
        var server = org.bukkit.Bukkit.getServer();
        var profiles = server.getBanList(io.papermc.paper.ban.BanListType.PROFILE);
        var profile = server.getOfflinePlayer(uuid).getPlayerProfile();
        var before = Component.text("Pre-login veto ✓", net.kyori.adventure.text.format.NamedTextColor.RED);
        var during = Component.text("Login veto ✓", net.kyori.adventure.text.format.NamedTextColor.BLUE);
        var sequence = new java.util.concurrent.CopyOnWriteArrayList<String>();
        var attempt = new java.util.concurrent.atomic.AtomicInteger();
        var listener = new org.bukkit.event.Listener() {};
        var plugin = host.manager.getPlugin("BridgePaper");
        boolean whitelist = server.hasWhitelist();
        int maxPlayers = server.getMaxPlayers();
        host.manager.registerEvent(AsyncPlayerPreLoginEvent.class, listener, EventPriority.NORMAL, (ignored, raw) -> {
            var event = (AsyncPlayerPreLoginEvent) raw;
            if (!event.getName().equals(playerName)) return;
            if (!event.isAsynchronous() || host.isPrimaryThread() || !event.getUniqueId().equals(uuid)
                || !event.getAddress().isLoopbackAddress() || !event.getRawAddress().equals(event.getAddress())
                || !event.getHostname().equals("localhost:" + port)
                || !event.getConnection().getAuthenticatedProfile().getId().equals(uuid)
                || server.getPlayer(uuid) != null || host.scheduler.findEntity(uuid) >= 0) {
                throw new AssertionError("Incorrect asynchronous login identity or thread");
            }
            var expected = switch (attempt.get()) {
                case 2 -> AsyncPlayerPreLoginEvent.Result.KICK_WHITELIST;
                case 5 -> AsyncPlayerPreLoginEvent.Result.KICK_FULL;
                default -> AsyncPlayerPreLoginEvent.Result.ALLOWED;
            };
            if (event.getLoginResult() != expected) throw new AssertionError("Incorrect initial pre-login result");
            sequence.add("pre");
            switch (attempt.get()) {
                case 0 -> event.disallow(AsyncPlayerPreLoginEvent.Result.KICK_OTHER, before);
                // Publish a new policy between the two dispatches. The owner
                // event must see it and be able to override it.
                case 4 -> profiles.addBan(profile, "New login ban", (java.util.Date) null, "login probe");
                case 2, 5 -> event.allow();
                case 1, 3 -> {}
                default -> throw new AssertionError("Unplanned pre-login attempt");
            }
        }, plugin);
        host.manager.registerEvent(PlayerLoginEvent.class, listener, EventPriority.NORMAL, (ignored, raw) -> {
            var event = (PlayerLoginEvent) raw;
            var player = event.getPlayer();
            if (!player.getName().equals(playerName)) return;
            if (event.isAsynchronous() || !host.isPrimaryThread() || !host.scheduler.ownsEntity(player.getEntityId())
                || !player.getUniqueId().equals(uuid) || !event.getHostname().equals("localhost:" + port)
                || !event.getAddress().isLoopbackAddress() || !event.getRealAddress().equals(event.getAddress())
                || server.getPlayer(uuid) != null) {
                throw new AssertionError("Incorrect owner login identity or thread");
            }
            sequence.add("login");
            if (attempt.get() == 4) {
                if (event.getResult() != PlayerLoginEvent.Result.KICK_BANNED
                    || !event.kickMessage().toString().contains("New login ban")) {
                    throw new AssertionError("Owner login did not see the newly published ban");
                }
                event.allow();
            } else {
                if (attempt.get() == 0 || event.getResult() != PlayerLoginEvent.Result.ALLOWED) {
                    throw new AssertionError("Incorrect initial owner login result");
                }
                if (attempt.get() == 1) event.disallow(PlayerLoginEvent.Result.KICK_OTHER, during);
            }
        }, plugin);
        host.manager.registerEvent(PlayerJoinEvent.class, listener, EventPriority.NORMAL, (ignored, raw) -> {
            var event = (PlayerJoinEvent) raw;
            if (!event.getPlayer().getName().equals(playerName)) return;
            sequence.add("join");
        }, plugin);

        try {
            server.setWhitelist(false);
            verifyLoginVeto(port, playerName, before);
            if (!sequence.equals(List.of("pre"))) throw new AssertionError("Pre-login veto order: " + sequence);
            attempt.incrementAndGet();
            verifyLoginVeto(port, playerName, during);
            if (!sequence.equals(List.of("pre", "pre", "login"))) throw new AssertionError("Login veto order: " + sequence);
            profiles.pardon(profile);
            for (int phase = 2; phase <= 5; phase++) {
                server.setWhitelist(phase == 2);
                if (phase == 5) {
                    profiles.pardon(profile);
                    server.setMaxPlayers(0);
                }
                attempt.set(phase);
                sequence.clear();
                try (var socket = new Socket()) {
                    verifyAdmissionAccepted(socket, port, playerName);
                    awaitWorldState(() -> sequence.contains("join"), "Allowed login did not reach join");
                    if (!sequence.equals(List.of("pre", "login", "join"))) {
                        throw new AssertionError("Allowed login order: " + sequence);
                    }
                }
                awaitWorldState(() -> host.scheduler.findEntity(uuid) < 0, "Login probe player did not leave");
            }
            net.minecraft.server.Bootstrap.realStdoutPrintln("RUSTOLIA LIVE LOGIN EVENTS VERIFIED");
        } finally {
            org.bukkit.event.HandlerList.unregisterAll(listener);
            profiles.pardon(profile);
            server.setWhitelist(whitelist);
            server.setMaxPlayers(maxPlayers);
        }
    }

    private static void verifyLoginVeto(int port, String name, Component expected) throws Exception {
        try (var socket = new Socket()) {
            var in = openAdmissionLogin(socket, port, name);
            byte[] response = readAdmissionFrame(in);
            if (response[0] != 0 || response[1] != 2) throw new AssertionError("Missing login event disconnect");
            var input = new net.minecraft.network.RegistryFriendlyByteBuf(
                io.netty.buffer.Unpooled.wrappedBuffer(response, 2, response.length - 2),
                org.bukkit.craftbukkit.CraftRegistry.getMinecraftRegistry());
            try {
                var received = io.papermc.paper.adventure.PaperAdventure.asAdventure(
                    net.minecraft.network.chat.ComponentSerialization.TRUSTED_STREAM_CODEC.decode(input));
                if (!expected.equals(received) || input.isReadable() || in.read() != -1) {
                    throw new AssertionError("Unexpected login event kick component: " + received);
                }
            } finally {
                input.release();
            }
        }
    }

    private static void expectAdmissionArgument(Runnable call, String message) {
        try {
            call.run();
        } catch (IllegalArgumentException expected) {
            if (message.equals(expected.getMessage())) return;
            throw expected;
        }
        throw new AssertionError("Missing admission argument validation: " + message);
    }

    private static void verifyAdmissionDenied(int port, String reason) throws Exception {
        try (var socket = new Socket()) {
            var in = openAdmissionLogin(socket, port, ADMISSION_PLAYER);
            byte[] response = readAdmissionFrame(in);
            if (response[0] != 0 || response[1] != 2
                || !new String(response, java.nio.charset.StandardCharsets.UTF_8).contains(reason)) {
                throw new AssertionError("Missing TCP admission denial: " + reason);
            }
        }
    }

    private static void verifyAdmissionAccepted(Socket socket, int port, String name) throws Exception {
        var in = openAdmissionLogin(socket, port, name);
        var out = new java.io.DataOutputStream(socket.getOutputStream());
        byte[] brand = readAdmissionFrame(in);
        if (brand[0] != 0 || brand[1] != 1
            || !new String(brand, java.nio.charset.StandardCharsets.UTF_8).contains("Rustolia")) {
            throw new AssertionError("Admitted client did not receive the configuration brand");
        }
        awaitAdmissionPacket(in, 15); // ClientboundSelectKnownPacks
        out.write(new byte[] { 3, 0, 7, 0 });
        awaitAdmissionPacket(in, 3); // ClientboundFinishConfiguration
        out.write(new byte[] { 2, 0, 3 });
        byte[] teleport = awaitAdmissionPacket(in, 73);
        // Echo teleport ID, position and rotation. Skip the velocity and relative flags.
        out.writeByte(35);
        out.writeByte(0);
        out.writeByte(0);
        out.write(teleport, 2, 25);
        out.write(teleport, 51, 8);
        out.write(new byte[] { 2, 0, 44 }); // ServerboundPlayerLoaded
    }

    private static java.io.DataInputStream openAdmissionLogin(Socket socket, int port, String name) throws Exception {
        socket.connect(new java.net.InetSocketAddress("127.0.0.1", port), 3000);
        socket.setSoTimeout(10_000);
        var in = new java.io.DataInputStream(new java.io.BufferedInputStream(socket.getInputStream()));
        var out = new java.io.DataOutputStream(socket.getOutputStream());
        // Protocol 777 handshake and login.
        out.write(new byte[] { 16, 0, (byte) 0x89, 6, 9 });
        out.writeBytes("localhost");
        out.writeShort(port);
        out.writeByte(2);
        out.writeByte(18 + name.length());
        out.writeByte(0);
        out.writeByte(name.length());
        out.writeBytes(name);
        out.write(new byte[16]);
        if (readAdmissionFrame(in)[0] != 3) throw new AssertionError("Missing login compression");
        byte[] login = readAdmissionFrame(in);
        if (login[0] != 0 || login[1] != 2) throw new AssertionError("Missing login success");
        out.write(new byte[] { 2, 0, 3 });
        return in;
    }

    private static byte[] awaitAdmissionPacket(java.io.DataInputStream in, int id) throws Exception {
        while (true) {
            byte[] frame = readAdmissionFrame(in);
            // The registry dumps may be compressed. Each barrier and the initial teleport fit in an uncompressed frame.
            if (frame[0] == 0 && frame[1] == id) return frame;
        }
    }

    private static byte[] readAdmissionFrame(java.io.DataInputStream in) throws Exception {
        int size = 0;
        for (int shift = 0; shift < 21; shift += 7) {
            int part = in.readUnsignedByte();
            size |= (part & 127) << shift;
            if (part < 128) {
                var frame = new byte[size];
                in.readFully(frame);
                return frame;
            }
        }
        throw new AssertionError("Invalid admission frame length");
    }

    static void runConfiguredAdmission(String[] args, Path workspace) throws Exception {
        Path root = java.nio.file.Files.createTempDirectory("rustolia-admission-probe-");
        try {
            String javaExecutable = Path.of(System.getProperty("java.home"), "bin", "java").toString();
            var command = new ArrayList<>(List.of(javaExecutable, "--enable-native-access=ALL-UNNAMED", "-cp",
                System.getProperty("java.class.path"), "PluginLauncher"));
            command.addAll(List.of(args));
            Path target = java.nio.file.Files.createDirectory(root.resolve("target"));
            java.nio.file.Files.createSymbolicLink(target.resolve("registry"), workspace.resolve("target/registry").toAbsolutePath());
            var launcher = new ProcessBuilder(command).directory(root.toFile()).inheritIO();
            launcher.environment().put("RUSTOLIA_PLUGIN_API_PROBE", "admission");
            launcher.environment().put("RUSTOLIA_PLUGIN_SEED", "-123456789");
            launcher.environment().put("RUSTOLIA_PLUGIN_SAVE", root.resolve("world").toString());
            launcher.environment().put("RUSTOLIA_PLUGIN_CONFIG", root.toString());
            var process = launcher.start();
            try {
                if (!process.waitFor(90, java.util.concurrent.TimeUnit.SECONDS) || process.exitValue() != 0) {
                    throw new AssertionError("Configured JVM admission probe failed");
                }
            } finally {
                if (process.isAlive()) process.destroyForcibly().waitFor();
            }
        } finally {
            try (var paths = java.nio.file.Files.walk(root)) {
                for (var path : paths.sorted(java.util.Comparator.reverseOrder()).toList()) {
                    java.nio.file.Files.delete(path);
                }
            }
        }
    }

    private static void awaitWorldState(java.util.function.BooleanSupplier condition, String failure) throws Exception {
        long deadline = System.nanoTime() + java.util.concurrent.TimeUnit.SECONDS.toNanos(30);
        while (!condition.getAsBoolean()) {
            if (System.nanoTime() >= deadline) throw new AssertionError(failure);
            Thread.sleep(25);
        }
    }

    private static void onGlobal(LiveHost host, Plugin plugin, Runnable check) throws Exception {
        var done = new CompletableFuture<Void>();
        host.scheduler.execute(plugin, () -> {
            try {
                check.run();
                done.complete(null);
            } catch (Throwable error) {
                done.completeExceptionally(error);
            }
        });
        done.get(15, java.util.concurrent.TimeUnit.SECONDS);
    }

    private static void onPlayer(Player player, Plugin plugin, Runnable check) throws Exception {
        var done = new CompletableFuture<Void>();
        player.getScheduler().run(plugin, task -> {
            try {
                check.run();
                done.complete(null);
            } catch (Throwable error) {
                done.completeExceptionally(error);
            }
        }, () -> done.completeExceptionally(new AssertionError("Player retired")));
        done.get(15, java.util.concurrent.TimeUnit.SECONDS);
    }

    private static void expectUnload(WorldUnloadResult expected, java.util.function.Consumer<java.util.function.Consumer<WorldUnloadResult>> unload) {
        var results = new ArrayList<WorldUnloadResult>();
        unload.accept(results::add);
        if (!results.equals(List.of(expected))) throw new AssertionError("World unload results " + results + ", expected " + expected);
    }

    @SuppressWarnings("deprecation")
    static void verifyMountedWorlds(LiveHost host, int port) throws Exception {
        var server = Bukkit.getServer();
        var overworld = host.worlds.world(0);
        var nether = host.worlds.world(1);
        var end = host.worlds.world(2);
        var plugin = host.manager.getPlugin("BridgePaper");
        var base = host.manager.getPlugin("BridgeBase");
        var endId = end.getUID();
        var endName = end.getName();
        expectFailureMessage(NullPointerException.class, "Unknown world with name missing",
            () -> server.unloadWorldAsync("missing", true, ignored -> {}));
        expectFailureMessage(IllegalStateException.class, "Can only unload worlds on global tick",
            () -> server.unloadWorldAsync(end, true, ignored -> {}));
        expectFailureMessage(IllegalStateException.class, "Cannot read force-loaded chunk off global region",
            () -> end.isChunkForceLoaded(20, 20));
        expectFailureMessage(IllegalStateException.class, "Cannot modify force-loaded chunks off global region",
            () -> end.setChunkForceLoaded(20, 20, true));

        // Start a real login in the Nether without routing a player through another world.
        String name = "BridgeWorlds";
        var uuid = java.util.UUID.nameUUIDFromBytes(("OfflinePlayer:" + name).getBytes(java.nio.charset.StandardCharsets.UTF_8));
        long hi = uuid.getMostSignificantBits(), lo = uuid.getLeastSignificantBits();
        var profile = new net.minecraft.nbt.CompoundTag();
        profile.putInt("DataVersion", net.minecraft.SharedConstants.getCurrentVersion().dataVersion().version());
        profile.putIntArray("UUID", new int[]{(int) (hi >>> 32), (int) hi, (int) (lo >>> 32), (int) lo});
        profile.putString("Dimension", "minecraft:the_nether");
        profile.putInt("playerGameType", 1);
        var position = new net.minecraft.nbt.ListTag();
        for (double axis : new double[]{0.5, 126, 0.5}) position.add(net.minecraft.nbt.DoubleTag.valueOf(axis));
        profile.put("Pos", position);
        var rotation = new net.minecraft.nbt.ListTag();
        rotation.add(net.minecraft.nbt.FloatTag.valueOf(0));
        rotation.add(net.minecraft.nbt.FloatTag.valueOf(0));
        profile.put("Rotation", rotation);
        var profiles = Path.of(System.getenv("RUSTOLIA_PLUGIN_SAVE"), "players", "data");
        java.nio.file.Files.createDirectories(profiles);
        NbtIo.writeCompressed(profile, profiles.resolve(uuid + ".dat"));
        onGlobal(host, plugin, () -> server.setWhitelist(false));

        var executable = Path.of(System.getProperty("java.home"), "bin", "java").toString();
        var client = new ProcessBuilder(executable, "--enable-native-access=ALL-UNNAMED", "-cp",
            System.getProperty("java.class.path"), LiveApiProbe.class.getName(), Integer.toString(port), "worlds")
            .inheritIO().start();
        try {
            awaitWorldState(() -> !client.isAlive() || nether.getPlayers().stream().anyMatch(player -> player.getName().equals(name)),
                "Nether player never appeared");
            if (!client.isAlive()) throw new AssertionError("Mounted-world client exited during login");
            var player = nether.getPlayers().stream().filter(candidate -> candidate.getName().equals(name)).findFirst().orElseThrow();
            var spawned = new CompletableFuture<Entity>();
            onPlayer(player, plugin, () -> spawned.complete(nether.spawnEntity(
                player.getLocation().add(0, 3, 0), EntityType.ARMOR_STAND)));
            var stand = spawned.get(10, java.util.concurrent.TimeUnit.SECONDS);
            var oldLocation = stand.getLocation();
            var standId = stand.getUniqueId();
            var endTarget = new Location(end, 103.5, 65, 3.5, 45, 10);
            if (Bukkit.getEntity(standId) != stand
                || !stand.teleportAsync(endTarget).get(30, java.util.concurrent.TimeUnit.SECONDS)
                || Bukkit.getEntity(standId) != stand || end.getEntity(standId) != stand
                || nether.getEntity(standId) != null || stand.getWorld() != end
                || stand.getLocation().distanceSquared(endTarget) > 4
                || !stand.teleportAsync(oldLocation).get(30, java.util.concurrent.TimeUnit.SECONDS)) {
                throw new AssertionError("Non-player teleport did not publish and preserve UUID across dimensions");
            }
            onPlayer(player, plugin, stand::remove);
            var remoteSpawn = new Location(end, -3100, 72, 1100, 123F, -32F);
            onPlayer(player, plugin, () -> {
                player.setBedSpawnLocation(remoteSpawn, true);
                if (!remoteSpawn.equals(player.getRespawnLocation(true))
                    || !remoteSpawn.equals(player.getPotentialRespawnLocation())
                    || !host.api.playerRespawn(player.getEntityId()).forced()
                    || end.isChunkLoaded(remoteSpawn.getBlockX() >> 4, remoteSpawn.getBlockZ() >> 4)) {
                    throw new AssertionError("Cross-dimension spawn did not preserve the point without loading terrain");
                }
            });
            var listener = new Listener() {};
            var events = new java.util.concurrent.atomic.AtomicInteger();
            host.manager.registerEvent(WorldUnloadAsyncEvent.class, listener, EventPriority.NORMAL, (ignored, raw) -> {
                var event = (WorldUnloadAsyncEvent) raw;
                if (event.getWorld() != end || !Bukkit.isGlobalTickThread() || event.isAsynchronous()) {
                    throw new AssertionError("Unexpected unload event owner or world");
                }
                event.setCancelled(events.incrementAndGet() == 1);
            }, plugin);
            try {
                var chunk = end.getChunkAt(20, 20, false);
                var cleanup = end.getChunkAt(26, 26, false);
                var second = end.getChunkAt(32, 32, false);
                var unloaded = new CompletableFuture<WorldUnloadResult>();
                var callbacks = new java.util.concurrent.atomic.AtomicInteger();
                onGlobal(host, plugin, () -> {
                    expectFailure(NullPointerException.class, () -> server.unloadWorldAsync((World) null, true, ignored -> {}));
                    expectFailure(NullPointerException.class, () -> server.unloadWorldAsync(end, true, null));
                    expectUnload(WorldUnloadResult.FAIL_IS_OVERWORLD, cb -> server.unloadWorldAsync(overworld, true, cb));
                    expectUnload(WorldUnloadResult.FAIL_PLAYERS_PRESENT, cb -> server.unloadWorldAsync(nether, false, cb));
                    expectUnload(WorldUnloadResult.FAIL_UNLOAD_EVENT, cb -> server.unloadWorldAsync(endName, true, cb));
                    if (events.get() != 1 || server.getWorld(endName) != end || server.getWorld(endId) != end
                        || !server.getWorlds().contains(end)) throw new AssertionError("Vetoed world was removed");

                    expectFailureMessage(IllegalArgumentException.class, "null plugin", () -> chunk.addPluginChunkTicket(null));
                    expectFailureMessage(NullPointerException.class, "null plugin", () -> chunk.removePluginChunkTicket(null));
                    expectFailureMessage(NullPointerException.class, "null plugin", () -> end.removePluginChunkTickets(null));
                    if (chunk.isLoaded() || !end.addPluginChunkTicket(20, 20, plugin) || chunk.addPluginChunkTicket(plugin)
                        || !chunk.addPluginChunkTicket(base) || !cleanup.addPluginChunkTicket(base)
                        || !second.addPluginChunkTicket(plugin)
                        || !Set.copyOf(end.getPluginChunkTickets(20, 20)).equals(Set.of(plugin, base))
                        || !Set.copyOf(chunk.getPluginChunkTickets()).equals(Set.of(plugin, base))
                        || !end.getPluginChunkTickets().get(plugin).containsAll(List.of(chunk, second))
                        || !nether.getPluginChunkTickets(20, 20).isEmpty()) {
                        throw new AssertionError("Plugin ticket state is inconsistent");
                    }
                    chunk.setForceLoaded(true);
                    if (!chunk.isForceLoaded() || !end.isChunkForceLoaded(20, 20)
                        || !end.getForceLoadedChunks().equals(Set.of(chunk))) {
                        throw new AssertionError("Missing force-loaded chunk");
                    }
                });
                awaitWorldState(() -> chunk.isLoaded() && end.isChunkLoaded(20, 20)
                    && cleanup.isLoaded() && second.isLoaded(), "Tickets did not publish their chunks");
                onGlobal(host, plugin, () -> {
                    if (!chunk.removePluginChunkTicket(plugin) || end.removePluginChunkTicket(20, 20, plugin)) {
                        throw new AssertionError("Plugin ticket removal did not report the change");
                    }
                    end.removePluginChunkTickets(plugin);
                    host.manager.disablePlugin(base);
                    expectFailureMessage(IllegalArgumentException.class, "plugin is not enabled", () -> chunk.addPluginChunkTicket(base));
                    if (!end.getPluginChunkTickets().isEmpty() || !cleanup.getPluginChunkTickets().isEmpty()
                        || !chunk.getPluginChunkTickets().isEmpty() || !chunk.isLoaded() || !chunk.isForceLoaded()) {
                        throw new AssertionError("Disable or bulk ticket cleanup did not preserve the independent force-load");
                    }
                });
                awaitWorldState(() -> !cleanup.isLoaded() && !second.isLoaded(), "Released plugin chunks stayed loaded");
                onGlobal(host, plugin, () -> {
                    end.setChunkForceLoaded(20, 20, false);
                    if (chunk.isForceLoaded() || !end.getForceLoadedChunks().isEmpty()) {
                        throw new AssertionError("Force-loaded chunk remained listed");
                    }
                });
                awaitWorldState(() -> !chunk.isLoaded(), "Released forced chunk stayed loaded");
                onGlobal(host, plugin, () -> server.unloadWorldAsync(end, true, result -> {
                    callbacks.incrementAndGet();
                    if (!Bukkit.isGlobalTickThread()) {
                        unloaded.completeExceptionally(new AssertionError("Unload completion was off the global tick"));
                    } else {
                        unloaded.complete(result);
                    }
                }));
                if (unloaded.get(30, java.util.concurrent.TimeUnit.SECONDS) != WorldUnloadResult.SUCCESS
                    || callbacks.get() != 1 || events.get() != 2 || server.getWorld(endName) != null
                    || server.getWorld(endId) != null || server.getWorlds().contains(end)) {
                    throw new AssertionError("Successful unload did not retire the world");
                }
                if (end.getChunkAtAsync(20, 20, true).get(15, java.util.concurrent.TimeUnit.SECONDS) != null
                    || end.isChunkGenerated(20, 20)) {
                    throw new AssertionError("The retired world exposed terrain through a retained API handle");
                }
                expectFailureMessage(NullPointerException.class, "Unknown world with name " + endName,
                    () -> server.unloadWorldAsync(endName, true, ignored -> {}));
            } finally {
                HandlerList.unregisterAll(listener);
            }
            onPlayer(player, plugin, () -> {
                if (player.getRespawnLocation(false) != null || player.getPotentialRespawnLocation() != null) {
                    throw new AssertionError("Respawn getters exposed a point in an unloaded world");
                }
                expectFailure(IllegalArgumentException.class, () -> player.setRespawnLocation(remoteSpawn));
                var foreign = org.mockito.Mockito.mock(World.class);
                expectFailure(IllegalArgumentException.class,
                    () -> player.setRespawnLocation(new Location(foreign, 0, 64, 0), false));
                player.setBedSpawnLocation(null);
            });
            if (host.api.playerSendMessage(player.getEntityId(), "mounted world probe complete") != 1
                || !client.waitFor(20, java.util.concurrent.TimeUnit.SECONDS) || client.exitValue() != 0) {
                throw new AssertionError("Mounted-world client did not receive completion");
            }
        } finally {
            if (client.isAlive()) client.destroyForcibly().waitFor();
        }
    }

    private static void joinMountedWorld(int port) throws Exception {
        try (var socket = new Socket()) {
            var client = new LocalClient(socket, port, "BridgeWorlds", null);
            var login = client.next(net.minecraft.network.protocol.game.ClientboundLoginPacket.class);
            if (login.commonPlayerSpawnInfo().dimension() != Level.NETHER) throw new AssertionError("Nether login failed");
            while (true) {
                if (client.receivePlayPacket() instanceof net.minecraft.network.protocol.game.ClientboundPlayerPositionPacket position) {
                    if (!position.change().position().equals(new Vec3(0.5, 126, 0.5))) {
                        throw new AssertionError("Unexpected Nether login position");
                    }
                    client.accept(position);
                    break;
                }
            }
            while (true) {
                if (client.receivePlayPacket() instanceof ClientboundSystemChatPacket chat
                    && chat.content().getString().equals("mounted world probe complete")) return;
            }
        }
    }

    private static final NamespacedKey COOLDOWN_GROUP = new NamespacedKey("probe", "shared");
    private static final NamespacedKey SHORT_COOLDOWN = new NamespacedKey("probe", "short");

    @SuppressWarnings("removal")
    private static void verifyBiomes(Player player) {
        var world = player.getWorld();
        var at = new Location(world, 40.75, 80.25, 40.5);
        org.bukkit.RegionAccessor region = world;
        var block = world.getBlockAt(at);
        Biome original = region.getBiome(at);
        Biome adjacent = world.getBiome(44, 80, 40);
        var changed = original == Biome.BADLANDS ? Biome.CHERRY_GROVE : Biome.BADLANDS;
        region.setBiome(at, changed);
        if (block.getBiome() != changed || world.getBiome(43, 83, 43) != changed
            || world.getBiome(44, 80, 40) != adjacent) {
            throw new AssertionError("Live biome edit did not stay in its quart");
        }
        block.setBiome(original);
        if (region.getBiome(40, 80, 40) != original) throw new AssertionError("Block biome edit was not visible");
        var column = new ArrayList<Biome>();
        for (int y = world.getMinHeight(); y < world.getMaxHeight(); y += 4) {
            column.add(world.getBiome(40, y, 40));
        }
        var legacy = world.getBiome(40, 40);
        world.setBiome(40, 40, changed);
        if (world.getBiome(40, 40) != changed || world.getBiome(40, Integer.MIN_VALUE, 40) != changed
            || world.getBiome(40, Integer.MAX_VALUE, 40) != changed) {
            throw new AssertionError("Legacy biome column edit or height clamping failed");
        }
        for (int i = 0; i < column.size(); i++) {
            world.setBiome(40, world.getMinHeight() + i * 4, 40, column.get(i));
        }
        if (world.getBiome(40, 40) != legacy) throw new AssertionError("Legacy biome read did not use Y=0");
        world.setBiome(40, 80, 40, changed);
        expectFailure(IllegalArgumentException.class, () -> region.setBiome(at, null));
        expectFailure(IllegalArgumentException.class, () -> block.setBiome(Biome.CUSTOM));
        CompletableFuture.runAsync(() -> {
            expectFailure(IllegalStateException.class, () -> region.getBiome(at));
            expectFailure(IllegalStateException.class, () -> region.setBiome(at, original));
            expectFailure(IllegalStateException.class, block::getBiome);
            expectFailure(IllegalStateException.class, () -> block.setBiome(original));
        }).join();
    }

    private static void startLiveItemApis(LiveHost host, Plugin plugin, Player player) {
        var apple = new ItemStack(Material.APPLE);
        apple.setData(DataComponentTypes.USE_COOLDOWN, UseCooldown.useCooldown(1).cooldownGroup(COOLDOWN_GROUP));
        expectFailure(IllegalArgumentException.class, () -> player.getCooldown((Material) null));
        expectFailure(IllegalArgumentException.class, () -> player.hasCooldown((ItemStack) null));
        expectFailure(IllegalArgumentException.class, () -> player.getCooldown((Key) null));
        expectFailure(IllegalArgumentException.class, () -> player.setCooldown((Material) null, 1));
        expectFailure(IllegalArgumentException.class, () -> player.setCooldown((ItemStack) null, 1));
        expectFailure(IllegalArgumentException.class, () -> player.setCooldown((Key) null, 1));
        expectFailure(IllegalArgumentException.class, () -> player.getCooldown(Material.WATER));
        expectFailure(IllegalArgumentException.class, () -> player.setCooldown(Material.WATER, 1));
        expectFailure(IllegalArgumentException.class, () -> player.setCooldown(apple, -1));
        expectFailure(IllegalArgumentException.class, () -> player.setCooldown(COOLDOWN_GROUP, -1));
        CompletableFuture.runAsync(() -> {
            expectFailure(IllegalStateException.class, () -> player.hasCooldown(Material.SHIELD));
            expectFailure(IllegalStateException.class, () -> player.getCooldown(apple));
            expectFailure(IllegalStateException.class, () -> player.getCooldown(COOLDOWN_GROUP));
            expectFailure(IllegalStateException.class, () -> player.setCooldown(Material.SHIELD, 2));
            expectFailure(IllegalStateException.class, () -> player.setCooldown(COOLDOWN_GROUP, 2));
            expectFailure(IllegalStateException.class, player::updateInventory);
        }).join();
        var events = new ArrayList<String>();
        var listener = new Listener() {};
        host.manager.registerEvent(PlayerItemGroupCooldownEvent.class, listener, EventPriority.NORMAL, (ignored, raw) -> {
            var event = (PlayerItemGroupCooldownEvent) raw;
            if (event.getPlayer() != player || !host.ownsEntity(player)) throw new AssertionError("Cooldown event owner");
            var group = event.getCooldownGroup();
            if (event instanceof PlayerItemCooldownEvent item && item.getType() == Material.SHIELD) {
                events.add("cancel");
                event.setCancelled(true);
            } else if (event instanceof PlayerItemCooldownEvent item && item.getType() == Material.APPLE
                && group.equals(COOLDOWN_GROUP) && event.getCooldown() == 160) {
                events.add("edit");
                event.setCooldown(120);
            } else if (!(event instanceof PlayerItemCooldownEvent) && group.equals(SHORT_COOLDOWN)) {
                events.add("group");
            } else {
                throw new AssertionError("Unexpected cooldown event " + group);
            }
        }, plugin, false);
        try {
            player.setCooldown(Material.SHIELD, 40);
            if (player.hasCooldown(Material.SHIELD)) throw new AssertionError("Cancelled cooldown took effect");
            player.setCooldown(apple, 160);
            if (!player.hasCooldown(apple) || player.getCooldown(apple) != 120
                || player.getCooldown(COOLDOWN_GROUP) != 120 || player.hasCooldown(Material.APPLE)) {
                throw new AssertionError("Edited item cooldown group was not visible");
            }
            player.setCooldown(SHORT_COOLDOWN, 3);
            if (player.getCooldown(SHORT_COOLDOWN) != 3 || !events.equals(List.of("cancel", "edit", "group"))) {
                throw new AssertionError("Unexpected cooldown event ordering " + events);
            }
        } finally {
            HandlerList.unregisterAll(listener);
        }
        player.getInventory().setItem(7, new ItemStack(Material.DIAMOND, 5));
        player.getInventory().setItem(8, new ItemStack(Material.EMERALD, 2));
        player.updateInventory();
    }

    private static void clearLiveCooldown(Player player) {
        int remaining = player.getCooldown(COOLDOWN_GROUP);
        if (remaining <= 0 || remaining >= 120 || player.getCooldown(SHORT_COOLDOWN) != 0) {
            throw new AssertionError("Cooldown ticking or expiry failed " + remaining);
        }
        player.setCooldown(COOLDOWN_GROUP, 0);
        if (player.getCooldown(COOLDOWN_GROUP) != 0) throw new AssertionError("Cooldown clear failed");
        player.updateInventory();
    }

    private static void expectCooldown(LocalClient client, String group, int duration) throws Exception {
        var packet = MenuProbe.next(client, ClientboundCooldownPacket.class);
        if (!packet.cooldownGroup().toString().equals(group) || packet.duration() != duration) {
            throw new AssertionError("Unexpected cooldown packet " + packet);
        }
    }

    private static void verifyLiveItemApiPackets(LocalClient client) throws Exception {
        client.command(PLAYER_STATE_COMMAND + " liveitems");
        expectCooldown(client, "minecraft:shield", 0);
        expectCooldown(client, COOLDOWN_GROUP.asString(), 120);
        expectCooldown(client, SHORT_COOLDOWN.asString(), 3);
        ClientboundContainerSetContentPacket before = null;
        boolean shortExpired = false;
        while (before == null || !shortExpired) {
            // The short cooldown may expire before the inventory mailbox is drained.
            var packet = client.receivePlayPacket();
            if (packet instanceof ClientboundCooldownPacket cooldown) {
                if (!cooldown.cooldownGroup().toString().equals(SHORT_COOLDOWN.asString()) || cooldown.duration() != 0) {
                    throw new AssertionError("Unexpected cooldown expiry " + cooldown);
                }
                shortExpired = true;
            } else if (packet instanceof ClientboundContainerSetContentPacket content && content.containerId() == 0
                && content.items().get(43).is(Items.DIAMOND) && content.items().get(43).getCount() == 5) {
                before = content;
            }
        }
        if (before.items().size() != 46 || !before.items().get(44).is(Items.EMERALD)
            || before.items().get(44).getCount() != 2 || !before.carriedItem().isEmpty()) {
            throw new AssertionError("Inventory refresh did not send the current slots");
        }
        client.click(0, 32767, 44, 0, ContainerInput.PICKUP);
        var picked = MenuProbe.content(client, 0);
        client.command(PLAYER_STATE_COMMAND + " clearliveitems");
        expectCooldown(client, COOLDOWN_GROUP.asString(), 0);
        var refreshed = MenuProbe.content(client, 0);
        if (refreshed.stateId() != ((picked.stateId() + 1) & 32767) || !refreshed.items().get(44).isEmpty()
            || !refreshed.carriedItem().is(Items.EMERALD) || refreshed.carriedItem().getCount() != 2
            || !refreshed.items().get(43).is(Items.DIAMOND) || refreshed.items().get(43).getCount() != 5) {
            throw new AssertionError("Inventory refresh did not preserve the cursor, slots and state ID");
        }
        client.click(0, refreshed.stateId(), 44, 0, ContainerInput.PICKUP);
    }

    private static final NamespacedKey ADVANCEMENT_ROOT = NamespacedKey.minecraft("story/root");
    private static final NamespacedKey ADVANCEMENT_CHILD = NamespacedKey.minecraft("story/mine_stone");

    private static final NamespacedKey STORAGE_KEPT = NamespacedKey.minecraft("oak_planks");
    private static final NamespacedKey STORAGE_REMOVED = NamespacedKey.minecraft("map_cloning");
    private static final NamespacedKey STORAGE_VETOED = NamespacedKey.minecraft("birch_planks");
    private static final int STORAGE_KEPT_DISPLAY = 1012;
    private static final Set<Integer> STORAGE_REMOVED_DISPLAYS = Set.of(936, 937, 938, 939, 940, 941, 942, 943);
    private static final String STORAGE_PLAYER = "PlayerStorage";

    @SuppressWarnings("deprecation")
    static void verifyRecipeBookAndRespawn(LiveHost host, int port, int phase) throws Exception {
        var plugin = host.manager.getPlugin("BridgePaper");
        var executable = Path.of(System.getProperty("java.home"), "bin", "java").toString();
        var client = new ProcessBuilder(executable, "-cp", System.getProperty("java.class.path"),
            LiveApiProbe.class.getName(), Integer.toString(port), "player-storage", Integer.toString(phase))
            .inheritIO().start();
        var listeners = new Listener() {};
        try {
            awaitWorldState(() -> Bukkit.getOnlinePlayers().stream().anyMatch(p -> p.getName().equals(STORAGE_PLAYER)),
                "Storage player did not join");
            var player = Bukkit.getOnlinePlayers().stream().filter(p -> p.getName().equals(STORAGE_PLAYER))
                .findFirst().orElseThrow();
            var world = host.worlds.world(0);
            var proposed = new Location(world, 3100.9, 70.5, -210.3, 397F, -108F);
            var edited = new Location(world, -3000.2, 82.9, 220.1, -73.5F, 26.5F);
            var saved = new Location(world, -3001, 82, 220, -73.5F, 26.5F);
            for (Runnable call : List.<Runnable>of(
                () -> player.discoverRecipe(STORAGE_KEPT), () -> player.discoverRecipes(List.of(STORAGE_KEPT)),
                () -> player.undiscoverRecipe(STORAGE_KEPT), () -> player.undiscoverRecipes(List.of(STORAGE_KEPT)),
                () -> player.hasDiscoveredRecipe(STORAGE_KEPT), player::getDiscoveredRecipes,
                player::getRespawnLocation, () -> player.getRespawnLocation(false),
                player::getBedSpawnLocation, player::getPotentialRespawnLocation,
                () -> player.setRespawnLocation(null), () -> player.setRespawnLocation(proposed, true),
                () -> player.setBedSpawnLocation(null), () -> player.setBedSpawnLocation(proposed, true))) {
                expectFailureMessage(IllegalStateException.class, "Not on player owner", call);
            }

            var recipes = new ArrayList<NamespacedKey>();
            host.manager.registerEvent(org.bukkit.event.player.PlayerRecipeDiscoverEvent.class, listeners,
                EventPriority.NORMAL, (ignore, raw) -> {
                    var event = (org.bukkit.event.player.PlayerRecipeDiscoverEvent) raw;
                    var key = event.getRecipe();
                    if (event.getPlayer() != player || !Bukkit.isOwnedByCurrentRegion(player)
                        || player.hasDiscoveredRecipe(key) || player.discoverRecipe(key)) {
                        throw new AssertionError("Incorrect discovery event owner or reentrant state");
                    }
                    recipes.add(key);
                    event.setCancelled(key.equals(STORAGE_VETOED));
                    event.shouldShowNotification(key.equals(STORAGE_KEPT));
                }, plugin);

            var spawnEvents = new ArrayList<Boolean>();
            host.manager.registerEvent(com.destroystokyo.paper.event.player.PlayerSetSpawnEvent.class, listeners,
                EventPriority.NORMAL, (ignore, raw) -> {
                    var event = (com.destroystokyo.paper.event.player.PlayerSetSpawnEvent) raw;
                    boolean clear = event.getLocation() == null;
                    if (event.getPlayer() != player || !Bukkit.isOwnedByCurrentRegion(player)
                        || event.getCause() != com.destroystokyo.paper.event.player.PlayerSetSpawnEvent.Cause.PLUGIN
                        || event.willNotifyPlayer() || event.getNotification() != null
                        || (!clear && !event.getLocation().equals(new Location(world, 3100, 70, -211, 37F, -90F)))) {
                        throw new AssertionError("Incorrect spawn proposal or owner");
                    }
                    spawnEvents.add(clear);
                    if (phase == 0 && spawnEvents.size() == 1) {
                        if (!event.isForced()) throw new AssertionError("Explicit force was lost");
                        event.setCancelled(true);
                    } else if (!clear) {
                        if (event.isForced()) throw new AssertionError("Default spawn was forced");
                        event.setLocation(edited);
                        event.setForced(true);
                        boolean notify = spawnEvents.size() == 2;
                        event.setNotification(Component.text(notify ? "storage spawn notice" : "storage suppressed notice"));
                        event.setNotifyPlayer(notify);
                    }
                }, plugin);

            var checked = new CompletableFuture<Void>();
            player.getScheduler().run(plugin, task -> {
                try {
                    var before = player.getDiscoveredRecipes();
                    var point = phase == 1 ? saved : null;
                    if (!Objects.equals(player.getRespawnLocation(false), point)
                        || !Objects.equals(player.getRespawnLocation(true), point)
                        || !Objects.equals(player.getRespawnLocation(), point)
                        || !Objects.equals(player.getBedSpawnLocation(), point)
                        || !Objects.equals(player.getPotentialRespawnLocation(), point)
                        || !before.equals(phase == 0 ? Set.of() : Set.of(STORAGE_KEPT))) {
                        throw new AssertionError("Unexpected initial or reopened storage " + before);
                    }
                    expectFailure(UnsupportedOperationException.class, () -> before.add(STORAGE_VETOED));
                    if (phase == 0) {
                        expectFailure(NullPointerException.class, () -> player.discoverRecipe(null));
                        expectFailure(NullPointerException.class, () -> player.undiscoverRecipe(null));
                        expectFailure(NullPointerException.class, () -> player.discoverRecipes(null));
                        expectFailure(NullPointerException.class, () -> player.undiscoverRecipes(null));
                        expectFailure(NullPointerException.class,
                            () -> player.discoverRecipes(java.util.Arrays.asList(STORAGE_KEPT, null)));
                        expectFailure(IllegalArgumentException.class, () -> player.hasDiscoveredRecipe(null));
                        expectFailure(IllegalArgumentException.class, () -> player.setRespawnLocation(new Location(null, 0, 64, 0)));
                        var missing = new NamespacedKey("probe", "missing");
                        if (player.discoverRecipe(STORAGE_VETOED) || !player.discoverRecipe(STORAGE_KEPT)
                            || player.discoverRecipe(STORAGE_KEPT)
                            || player.discoverRecipes(List.of(STORAGE_REMOVED, STORAGE_KEPT, STORAGE_REMOVED, missing)) != 1
                            || !player.getDiscoveredRecipes().equals(Set.of(STORAGE_KEPT, STORAGE_REMOVED))
                            || player.undiscoverRecipes(List.of(STORAGE_REMOVED, STORAGE_REMOVED, missing)) != 1
                            || player.undiscoverRecipe(STORAGE_REMOVED) || player.hasDiscoveredRecipe(STORAGE_REMOVED)
                            || !player.hasDiscoveredRecipe(STORAGE_KEPT) || !before.isEmpty()
                            || !recipes.equals(List.of(STORAGE_VETOED, STORAGE_KEPT, STORAGE_REMOVED))) {
                            throw new AssertionError("Unexpected discovery counts, state or events " + recipes);
                        }
                        player.setRespawnLocation(proposed, true);
                        if (player.getRespawnLocation() != null) throw new AssertionError("Spawn veto was ignored");
                        player.setBedSpawnLocation(proposed);
                        player.setRespawnLocation(proposed);
                        if (!saved.equals(player.getRespawnLocation()) || !saved.equals(player.getPotentialRespawnLocation())
                            || !host.api.playerRespawn(player.getEntityId()).forced()
                            || !spawnEvents.equals(List.of(false, false, false))) {
                            throw new AssertionError("Spawn event edit was not applied");
                        }
                        player.getBedSpawnLocation().setX(0);
                        if (!saved.equals(player.getBedSpawnLocation())) throw new AssertionError("Getter exposed a mutable view");
                    } else if (phase == 1) {
                        if (!host.api.playerRespawn(player.getEntityId()).forced()) throw new AssertionError("Force was lost on reopen");
                        player.setRespawnLocation(null, true);
                        if (player.getRespawnLocation() != null || !spawnEvents.equals(List.of(true))) {
                            throw new AssertionError("Null spawn was not cleared");
                        }
                    } else {
                        player.setRespawnLocation(null);
                        if (player.getPotentialRespawnLocation() != null || !spawnEvents.equals(List.of(true))) {
                            throw new AssertionError("Null overload changed a cleared spawn");
                        }
                    }
                    player.sendMessage(Component.text("storage checks complete"));
                    checked.complete(null);
                } catch (Throwable error) {
                    checked.completeExceptionally(error);
                }
            }, () -> checked.completeExceptionally(new AssertionError("Storage player retired")));
            checked.get(15, java.util.concurrent.TimeUnit.SECONDS);
            if (!client.waitFor(20, java.util.concurrent.TimeUnit.SECONDS) || client.exitValue() != 0) {
                throw new AssertionError("Recipe book or spawn notification TCP verification failed");
            }
        } finally {
            HandlerList.unregisterAll(listeners);
            if (client.isAlive()) client.destroyForcibly().waitFor();
        }
    }

    private static void joinPlayerStorageProbe(int port, int phase) throws Exception {
        try (var socket = new Socket()) {
            var client = new LocalClient(socket, port, STORAGE_PLAYER, null);
            client.accept(client.join(new Vec3(40.5, 64, 40.5)));
            var initial = client.initialRecipeBook();
            if (initial == null || !initial.replace()
                || !initial.entries().stream().map(e -> e.contents().id().index()).toList()
                    .equals(phase == 0 ? List.of() : List.of(STORAGE_KEPT_DISPLAY))) {
                throw new AssertionError("Unexpected initial recipe replacement " + initial);
            }
            var added = new java.util.HashSet<Integer>();
            var removed = new java.util.HashSet<Integer>();
            boolean notice = false, done = false;
            while (!done || (phase == 0 && (added.size() != 9 || removed.size() != 8 || !notice))) {
                var packet = client.receivePlayPacket();
                if (packet instanceof net.minecraft.network.protocol.game.ClientboundRecipeBookAddPacket add) {
                    for (var entry : add.entries()) {
                        int display = entry.contents().id().index();
                        boolean kept = display == STORAGE_KEPT_DISPLAY;
                        if (phase != 0 || add.replace() || !added.add(display) || !entry.highlight()
                            || entry.notification() != kept || (!kept && !STORAGE_REMOVED_DISPLAYS.contains(display))) {
                            throw new AssertionError("Unexpected recipe add " + entry);
                        }
                    }
                } else if (packet instanceof net.minecraft.network.protocol.game.ClientboundRecipeBookRemovePacket remove) {
                    for (var display : remove.recipes()) {
                        if (!STORAGE_REMOVED_DISPLAYS.contains(display.index()) || !added.contains(display.index())
                            || !removed.add(display.index())) throw new AssertionError("Unexpected recipe removal " + display);
                    }
                } else if (packet instanceof ClientboundSystemChatPacket chat && !chat.overlay()) {
                    String text = chat.content().getString();
                    if (text.equals("storage spawn notice")) {
                        if (notice || phase != 0) throw new AssertionError("Unexpected spawn notification");
                        notice = true;
                    }
                    if (text.equals("storage suppressed notice")) throw new AssertionError("Disabled spawn notice reached the client");
                    if (text.equals("storage checks complete")) done = true;
                }
            }
        }
    }

    private static final int ASYNC_CHUNK_X = -48;
    private static final int ASYNC_CHUNK_Z = 65;

    static org.bukkit.Chunk verifyAsyncChunkLoads(LiveHost host, boolean reopen) throws Exception {
        var server = Bukkit.getServer();
        var world = host.worlds.world(0);
        var plugin = host.manager.getPlugin("BridgePaper");
        int x = ASYNC_CHUNK_X, z = ASYNC_CHUNK_Z, missing = 78;
        if (world.isChunkGenerated(x, z) != reopen || world.isChunkLoaded(x, z)
            || world.isChunkGenerated(missing, z)) throw new AssertionError("Incorrect initial chunk state");
        var absent = new CompletableFuture<org.bukkit.Chunk>();
        onGlobal(host, plugin, () -> world.getChunkAtAsync(missing, z, false)
            .whenComplete((chunk, error) -> {
                if (error == null) absent.complete(chunk);
                else absent.completeExceptionally(error);
            }));
        if (absent.get(15, java.util.concurrent.TimeUnit.SECONDS) != null || world.isChunkGenerated(missing, z)) {
            throw new AssertionError("Non-generating request created a chunk");
        }
        var generated = new CompletableFuture<org.bukkit.Chunk>();
        server.getAsyncScheduler().runNow(plugin, task -> {
            try {
                if (Bukkit.isOwnedByCurrentRegion(world, x, z)) throw new AssertionError("Async caller owned target");
                world.getChunkAtAsync(x, z, !reopen, true, chunk -> {
                    try {
                        if (chunk == null || !Bukkit.isOwnedByCurrentRegion(world, x, z) || !chunk.isLoaded()
                            || chunk.getX() != x || chunk.getZ() != z || chunk.getWorld() != world
                            || !world.isChunkGenerated(x, z)
                            || chunk.getBlock(0, 63, 0).getType().isAir()) {
                            throw new AssertionError("Async region callback did not expose a live generated chunk " + chunk);
                        }
                        generated.complete(chunk);
                    } catch (Throwable error) {
                        generated.completeExceptionally(error);
                    }
                });
            } catch (Throwable error) {
                generated.completeExceptionally(error);
            }
        });
        var chunk = generated.get(15, java.util.concurrent.TimeUnit.SECONDS);
        var location = new Location(world, (x << 4) + 0.5, 64, (z << 4) + 0.5);
        var block = location.getBlock();
        for (var future : List.of(world.getChunkAtAsync(x, z), world.getChunkAtAsync(x, z, false),
            world.getChunkAtAsync(x, z, false, true), world.getChunkAtAsyncUrgently(x, z),
            world.getChunkAtAsync(location), world.getChunkAtAsync(location, false),
            world.getChunkAtAsyncUrgently(location), world.getChunkAtAsyncUrgently(location, false),
            world.getChunkAtAsync(block), world.getChunkAtAsync(block, false),
            world.getChunkAtAsyncUrgently(block), world.getChunkAtAsyncUrgently(block, false))) {
            if (!chunk.equals(future.get(15, java.util.concurrent.TimeUnit.SECONDS))) {
                throw new AssertionError("Chunk overload targeted a different column");
            }
        }
        List<java.util.function.Consumer<java.util.function.Consumer<org.bukkit.Chunk>>> requests = List.of(
            done -> world.getChunkAtAsync(x, z, done),
            done -> world.getChunkAtAsync(x, z, false, done),
            done -> world.getChunkAtAsync(location, done),
            done -> world.getChunkAtAsync(location, false, done),
            done -> world.getChunkAtAsync(block, done),
            done -> world.getChunkAtAsync(block, false, done),
            done -> world.getChunkAtAsync(x, z, (World.ChunkLoadCallback) done::accept),
            done -> world.getChunkAtAsync(location, (World.ChunkLoadCallback) done::accept),
            done -> world.getChunkAtAsync(block, (World.ChunkLoadCallback) done::accept)
        );
        for (var request : requests) {
            var callback = new CompletableFuture<org.bukkit.Chunk>();
            request.accept(loaded -> {
                if (Bukkit.isOwnedByCurrentRegion(world, x, z)) callback.complete(loaded);
                else callback.completeExceptionally(new AssertionError("Chunk callback ran off owner"));
            });
            if (!chunk.equals(callback.get(15, java.util.concurrent.TimeUnit.SECONDS))) {
                throw new AssertionError("Chunk callback targeted a different column");
            }
        }
        return chunk;
    }

    static void verifyAdvancementsAndAsyncChunks(LiveHost host, int port, boolean reopen) throws Exception {
        var server = Bukkit.getServer();
        var world = host.worlds.world(0);
        var plugin = host.manager.getPlugin("BridgePaper");
        var root = server.getAdvancement(ADVANCEMENT_ROOT);
        var child = server.getAdvancement(ADVANCEMENT_CHILD);
        expectFailure(IllegalArgumentException.class, () -> server.getAdvancement(null));
        if (root == null || child == null || server.getAdvancement(NamespacedKey.minecraft("missing/probe")) != null
            || !child.getKey().equals(ADVANCEMENT_CHILD) || !child.getCriteria().equals(List.of("get_stone"))
            || !child.getParent().getKey().equals(ADVANCEMENT_ROOT) || !child.getRoot().getKey().equals(ADVANCEMENT_ROOT)
            || root.getParent() != null || child.getDisplay() == null || !child.getDisplay().doesAnnounceToChat()
            || child.getDisplay().icon().getType() != Material.WOODEN_PICKAXE) {
            throw new AssertionError("Live advancement tree and display mismatch");
        }
        var iterator = server.advancementIterator();
        boolean found = false;
        while (iterator.hasNext()) found |= iterator.next().getKey().equals(ADVANCEMENT_CHILD);
        if (!found) throw new AssertionError("Live advancement missing from iterator");
        expectFailure(UnsupportedOperationException.class, iterator::remove);

        var chunk = verifyAsyncChunkLoads(host, reopen);
        int x = ASYNC_CHUNK_X, z = ASYNC_CHUNK_Z;

        // The client has its own JVM because Paper's delayed registries
        // can only be published once in each process.
        var probe = java.nio.file.Files.createTempDirectory("rustolia-advancement-client");
        var received = probe.resolve("received");
        var executable = Path.of(System.getProperty("java.home"), "bin", "java").toString();
        var client = new ProcessBuilder(executable, "-cp", System.getProperty("java.class.path"),
            LiveApiProbe.class.getName(), Integer.toString(port), reopen ? "advancements-reopen" : "advancements",
            received.toString()).inheritIO().start();
        try {
            awaitWorldState(() -> server.getOnlinePlayers().stream().anyMatch(p -> p.getName().equals("AdvancementApi")),
                "Advancement player did not join");
            var player = server.getOnlinePlayers().stream().filter(p -> p.getName().equals("AdvancementApi")).findFirst().orElseThrow();
            expectFailure(IllegalStateException.class, () -> player.getAdvancementProgress(child));
            if (!world.isChunkLoaded(2, 2) || !world.isChunkGenerated(2, 2)
                || world.getChunkAtAsync(2, 2, false).get(15, java.util.concurrent.TimeUnit.SECONDS) == null) {
                throw new AssertionError("The player's loaded chunk was unavailable to the async API");
            }
            var progress = new CompletableFuture<org.bukkit.advancement.AdvancementProgress>();
            var foreign = new CompletableFuture<org.bukkit.Chunk>();
            var listener = new Listener() {};
            var calls = new ArrayList<String>();
            host.manager.registerEvent(com.destroystokyo.paper.event.player.PlayerAdvancementCriterionGrantEvent.class,
                listener, EventPriority.NORMAL, (ignored, raw) -> {
                    var event = (com.destroystokyo.paper.event.player.PlayerAdvancementCriterionGrantEvent) raw;
                    if (!event.getAdvancement().getKey().equals(ADVANCEMENT_CHILD)) return;
                    if (event.getPlayer() != player || !Bukkit.isOwnedByCurrentRegion(player)
                        || !event.getCriterion().equals("get_stone")
                        || event.getAdvancementProgress().getDateAwarded("get_stone") == null) {
                        throw new AssertionError("Criterion event was not on the player owner");
                    }
                    event.setCancelled(calls.isEmpty());
                    calls.add("grant");
                }, plugin);
            host.manager.registerEvent(org.bukkit.event.player.PlayerAdvancementDoneEvent.class, listener,
                EventPriority.NORMAL, (ignored, raw) -> {
                    var event = (org.bukkit.event.player.PlayerAdvancementDoneEvent) raw;
                    if (!event.getAdvancement().getKey().equals(ADVANCEMENT_CHILD)) return;
                    if (event.getPlayer() != player || event.message() == null
                        || !player.getAdvancementProgress(event.getAdvancement()).isDone()) {
                        throw new AssertionError("Done event did not expose completed live progress");
                    }
                    calls.add("done");
                }, plugin);
            try {
                player.getScheduler().run(plugin, task -> {
                    try {
                        if (Bukkit.isOwnedByCurrentRegion(world, x, z)) throw new AssertionError("Expected a foreign region");
                        world.getChunkAtAsync(x, z, false, foreign::complete);
                        expectFailure(IllegalArgumentException.class, () -> player.getAdvancementProgress(null));
                        var state = player.getAdvancementProgress(child);
                        var rootState = player.getAdvancementProgress(root);
                        if (state.getAdvancement() != child || state.isDone() || rootState.isDone() != reopen
                            || !state.getRemainingCriteria().equals(List.of("get_stone"))
                            || state.getDateAwarded(null) != null || state.getDateAwarded("missing") != null
                            || state.awardCriteria(null) || state.revokeCriteria(null) || state.awardCriteria("missing")) {
                            throw new AssertionError("Initial or reopened progress mismatch");
                        }
                        if (!reopen && (state.awardCriteria("get_stone") || state.isDone()
                            || !state.awardCriteria("get_stone") || !state.isDone() || state.awardCriteria("get_stone")
                            || !rootState.awardCriteria("crafting_table")
                            || !state.getAwardedCriteria().equals(List.of("get_stone"))
                            || state.getDateAwarded("get_stone") == null || !state.getRemainingCriteria().isEmpty()
                            || !calls.equals(List.of("grant", "grant", "done")))) {
                            throw new AssertionError("Cancelled or completed advancement progress mismatch " + calls);
                        }
                        progress.complete(state);
                    } catch (Throwable error) {
                        progress.completeExceptionally(error);
                    }
                }, () -> progress.completeExceptionally(new AssertionError("Player retired")));
                var state = progress.get(15, java.util.concurrent.TimeUnit.SECONDS);
                if (!chunk.equals(foreign.get(15, java.util.concurrent.TimeUnit.SECONDS))) {
                    throw new AssertionError("Foreign region did not get the target chunk");
                }
                expectFailure(IllegalStateException.class, state::isDone);
                expectFailure(IllegalStateException.class, () -> state.awardCriteria("get_stone"));
                expectFailure(IllegalStateException.class, () -> state.revokeCriteria("get_stone"));
                awaitWorldState(() -> java.nio.file.Files.isRegularFile(received) || !client.isAlive(),
                    "Advancement packet did not reach the TCP client");
                if (!client.isAlive()) throw new AssertionError("Advancement client stopped before revocation check");
                if (!reopen) {
                    var revoked = new CompletableFuture<Void>();
                    player.getScheduler().run(plugin, task -> {
                        try {
                            if (!state.revokeCriteria("get_stone") || state.revokeCriteria("get_stone")
                                || state.isDone() || state.getDateAwarded("get_stone") != null) {
                                throw new AssertionError("Live advancement revocation failed");
                            }
                            revoked.complete(null);
                        } catch (Throwable error) {
                            revoked.completeExceptionally(error);
                        }
                    }, () -> revoked.completeExceptionally(new AssertionError("Player retired")));
                    revoked.get(15, java.util.concurrent.TimeUnit.SECONDS);
                } else if (host.api.playerSendMessage(player.getEntityId(), "advancement reopen complete") != 1) {
                    throw new AssertionError("Could not signal the reopened client");
                }
                if (!client.waitFor(20, java.util.concurrent.TimeUnit.SECONDS) || client.exitValue() != 0) {
                    throw new AssertionError("Advancement TCP client did not verify the update");
                }
            } finally {
                HandlerList.unregisterAll(listener);
            }
        } finally {
            if (client.isAlive()) client.destroyForcibly().waitFor();
            java.nio.file.Files.deleteIfExists(received);
            java.nio.file.Files.delete(probe);
        }
    }

    private static void joinAdvancementProbe(int port, boolean reopen, Path received) throws Exception {
        try (var socket = new Socket()) {
            var client = new LocalClient(socket, port, "AdvancementApi", null);
            client.accept(client.join(new Vec3(40.5, 64, 40.5)));
            awaitAdvancementPacket(client, reopen ? ADVANCEMENT_ROOT : ADVANCEMENT_CHILD,
                reopen ? "crafting_table" : "get_stone", true);
            java.nio.file.Files.createFile(received);
            if (!reopen) {
                awaitAdvancementPacket(client, ADVANCEMENT_CHILD, "get_stone", false);
            } else {
                while (true) {
                    if (client.receivePlayPacket() instanceof ClientboundSystemChatPacket chat
                        && chat.content().getString().equals("advancement reopen complete")) break;
                }
            }
        }
    }

    private static void awaitAdvancementPacket(LocalClient client, NamespacedKey key, String criterion, boolean granted)
            throws Exception {
        var id = net.minecraft.resources.Identifier.parse(key.asString());
        while (true) {
            if (!(client.receivePlayPacket() instanceof net.minecraft.network.protocol.game.ClientboundUpdateAdvancementsPacket update)) continue;
            if (!granted && update.removed().contains(id)) return;
            var progress = update.progress().get(id);
            if (progress != null && progress.getCriterion(criterion) != null
                && progress.getCriterion(criterion).isDone() == granted) return;
        }
    }

    private static void verifyPluginQueries(LiveHost host, Player player, org.bukkit.Location location) {
        if (Bukkit.getScheduler() == null) throw new AssertionError("Missing legacy scheduler");
        var world = location.getWorld();
        var loaded = new HashSet<org.bukkit.Chunk>();
        for (var chunk : world.getLoadedChunks()) {
            if (chunk.getWorld() != world || !loaded.add(chunk)) {
                throw new AssertionError("Invalid loaded chunk snapshot");
            }
        }
        if (!loaded.contains(world.getChunkAt(location))) {
            throw new AssertionError("Player's loaded chunk missing from snapshot");
        }
        var tps = Bukkit.getTPS();
        var times = Bukkit.getTickTimes();
        double mspt = Bukkit.getAverageTickTime();
        if (tps.length != 3 || java.util.Arrays.stream(tps).anyMatch(rate -> !Double.isFinite(rate) || rate < 0 || rate > 20)
            || times.length != 100 || java.util.Arrays.stream(times).anyMatch(time -> time < 0)
            || !Double.isFinite(mspt) || mspt < 0) {
            throw new AssertionError("Invalid live tick metrics");
        }
        var plugins = Bukkit.getPluginsFolder().toPath();
        for (String name : List.of("BridgeBase", "BridgePaper")) {
            var plugin = host.manager.getPlugin(name);
            if (!plugin.getDataFolder().toPath().equals(plugins.resolve(name))) {
                throw new AssertionError("Unexpected plugin data folder for " + name);
            }
        }
        var seen = new ArrayList<String>();
        var command = new Command("rustolia-runtime-command-probe") {
            @Override public boolean execute(CommandSender sender, String label, String[] args) {
                seen.add(label);
                seen.addAll(List.of(args));
                return true;
            }
        };
        var map = Bukkit.getCommandMap();
        map.register("rustoliaprobe", command);
        try {
            if (!Bukkit.dispatchCommand(player, "RUSTOLIAPROBE:RUSTOLIA-RUNTIME-COMMAND-PROBE test")
                || !seen.equals(List.of("rustoliaprobe:rustolia-runtime-command-probe", "test"))) {
                throw new AssertionError("Runtime command did not dispatch through the live command map");
            }
        } finally {
            command.unregister(map);
            map.getKnownCommands().values().removeIf(registered -> registered == command);
        }
    }

    private static void verifyVirtualPacket(Player player) {
        var craft = (org.bukkit.craftbukkit.entity.CraftPlayer) player;
        var server = ((org.bukkit.craftbukkit.CraftServer) Bukkit.getServer()).getServer();
        var game = craft.getHandle().connection;
        var connection = game.connection;
        var channel = connection.channel;
        if (!channel.isActive() || !server.getConnection().getConnections().contains(connection)
            || channel.pipeline().get(net.minecraft.network.HandlerNames.PACKET_HANDLER) != connection
            || !player.getAddress().equals(channel.remoteAddress())) {
            throw new AssertionError("Missing player virtual connection");
        }
        channel.eventLoop().submit(() -> {
            var pipeline = channel.pipeline();
            pipeline.addLast("virtual_packet_probe", new io.netty.channel.ChannelOutboundHandlerAdapter() {
                @Override public void write(io.netty.channel.ChannelHandlerContext ctx, Object message,
                                            io.netty.channel.ChannelPromise promise) {
                    if (message instanceof ClientboundSystemChatPacket) {
                        message = new ClientboundSystemChatPacket(net.minecraft.network.chat.Component.literal(VIRTUAL_PACKET), false);
                    }
                    ctx.write(message, promise);
                }
            });
            try {
                channel.writeAndFlush(new ClientboundSystemChatPacket(net.minecraft.network.chat.Component.empty(), false))
                    .syncUninterruptibly();
            } finally {
                pipeline.remove("virtual_packet_probe");
            }
        }).syncUninterruptibly();
    }

    private static final String PERMISSION_NODE = "rustolia.probe.injected";
    private static final String PERMISSION_RETIRED = "Reflected permissions retired";

    private static void injectPermissions(LiveHost host, Player player, Plugin plugin) throws ReflectiveOperationException {
        var field = org.bukkit.craftbukkit.entity.CraftHumanEntity.class.getDeclaredField("perm");
        field.setAccessible(true);
        var original = (org.bukkit.permissions.PermissibleBase) field.get(player);
        original.clearPermissions();
        var replacement = new org.bukkit.permissions.PermissibleBase(player) {
            @Override public boolean hasPermission(String node) {
                return node.equals(PERMISSION_NODE) || super.hasPermission(node);
            }
        };
        field.set(player, replacement);
        if (!player.hasPermission(PERMISSION_NODE) || original.hasPermission(PERMISSION_NODE)
            || !org.mockito.Mockito.mockingDetails(player).getMockCreationSettings().isStubOnly()) {
            throw new AssertionError("Live permission checks bypassed the reflected permissible");
        }
        var attachment = player.addAttachment(plugin, PERMISSION_NODE, true);
        if (!player.isPermissionSet(PERMISSION_NODE) || !replacement.isPermissionSet(PERMISSION_NODE)
            || player.getEffectivePermissions().stream().noneMatch(info -> info.getAttachment() == attachment)) {
            throw new AssertionError("Attachment bypassed the reflected permissible");
        }
        var listener = new Listener() {};
        host.manager.registerEvent(PlayerQuitEvent.class, listener, EventPriority.MONITOR, (ignored, raw) -> {
            if (((PlayerQuitEvent) raw).getPlayer() != player) return;
            HandlerList.unregisterAll(listener);
            var scheduler = Bukkit.getAsyncScheduler();
            scheduler.runAtFixedRate(plugin, task -> {
                if (replacement.isPermissionSet(PERMISSION_NODE)) return;
                task.cancel();
                var observer = Bukkit.getPlayerExact("BridgeObserver");
                if (observer != null) observer.sendMessage(PERMISSION_RETIRED);
            }, 20, 20, java.util.concurrent.TimeUnit.MILLISECONDS);
        }, plugin);
    }

    private static void packetPipeline(Player player, boolean install) {
        var channel = (VirtualPlayerChannel) ((org.bukkit.craftbukkit.entity.CraftPlayer) player)
            .getHandle().connection.connection.channel;
        var pipeline = channel.pipeline();
        channel.eventLoop().submit(() -> {
            if (!install) {
                pipeline.remove("probe_wire_in");
                pipeline.remove("probe_wire_out");
                return;
            }
            if (channel.isIntercepting()) throw new AssertionError("Standard play pipeline enabled interception");
            pipeline.addBefore(net.minecraft.network.HandlerNames.DECODER, "probe_wire_in",
                new io.netty.channel.ChannelInboundHandlerAdapter() {
                    @Override public void channelRead(io.netty.channel.ChannelHandlerContext ctx, Object message) {
                        if (message instanceof io.netty.buffer.ByteBuf data && ping(data, 38, 9001)) {
                            data.setLong(data.writerIndex() - Long.BYTES, 9002);
                        } else if (message instanceof io.netty.buffer.ByteBuf data && ping(data, 38, 9004)) {
                            data.release();
                            return;
                        }
                        ctx.fireChannelRead(message);
                    }
                });
            pipeline.addBefore(net.minecraft.network.HandlerNames.ENCODER, "probe_wire_out",
                new io.netty.channel.ChannelOutboundHandlerAdapter() {
                    @Override public void write(io.netty.channel.ChannelHandlerContext ctx, Object message,
                                                io.netty.channel.ChannelPromise promise) {
                        if (message instanceof io.netty.buffer.ByteBuf data && ping(data, 63, 9002)) {
                            data.setLong(data.writerIndex() - Long.BYTES, 9003);
                        } else if (message instanceof io.netty.buffer.ByteBuf data && ping(data, 63, 9005)) {
                            data.release();
                            promise.setSuccess();
                            return;
                        }
                        ctx.write(message, promise);
                    }
                });
        }).syncUninterruptibly();
        channel.eventLoop().schedule(() -> {
            if (channel.isIntercepting() != install) throw new AssertionError("Virtual packet handler flag failed");
            player.sendMessage("Virtual interception " + install);
        }, 50, java.util.concurrent.TimeUnit.MILLISECONDS);
    }

    private static boolean ping(io.netty.buffer.ByteBuf data, int packetId, long stamp) {
        return data.readableBytes() == 1 + Long.BYTES && data.getUnsignedByte(data.readerIndex()) == packetId
            && data.getLong(data.readerIndex() + 1) == stamp;
    }

    private static void verifyInterceptedPackets(LocalClient client) throws Exception {
        client.send(client.server, new net.minecraft.network.protocol.ping.ServerboundPingRequestPacket(9000));
        if (client.next(net.minecraft.network.protocol.ping.ClientboundPongResponsePacket.class).time() != 9000) {
            throw new AssertionError("Direct play pong failed");
        }
        client.command(PLAYER_STATE_COMMAND + " wire on");
        awaitWireMarker(client, true);
        for (long ping : new long[] { 9001, 9004, 9005, 9006 }) {
            client.send(client.server, new net.minecraft.network.protocol.ping.ServerboundPingRequestPacket(ping));
        }
        for (long expected : new long[] { 9003, 9006 }) {
            var response = client.next(net.minecraft.network.protocol.ping.ClientboundPongResponsePacket.class);
            if (response.time() != expected) throw new AssertionError("Unexpected intercepted pong " + response.time());
        }
        client.command(PLAYER_STATE_COMMAND + " wire off");
        awaitWireMarker(client, false);
        client.send(client.server, new net.minecraft.network.protocol.ping.ServerboundPingRequestPacket(9001));
        if (client.next(net.minecraft.network.protocol.ping.ClientboundPongResponsePacket.class).time() != 9001) {
            throw new AssertionError("Play pong remained intercepted after handler removal");
        }
    }

    private static void awaitWireMarker(LocalClient client, boolean enabled) throws Exception {
        while (!client.next(ClientboundSystemChatPacket.class).content().getString().equals("Virtual interception " + enabled)) {
            // Drain unrelated play packets until the event loop confirms pipeline state.
        }
    }

    static void verify(LiveHost host, Player player) {
        if (!previewVerified) throw new AssertionError("Missing live block placement preview");
        verifyAdmissionPlayer(player, false);
        verifyVirtualPacket(player);
        try {
            verifyAdmission(host, 0);
        } catch (Exception error) {
            throw new AssertionError("Bare host admission probe failed", error);
        }
        sendBossBars(player);
        var api = host.api;
        var worlds = host.worlds;
        var location = player.getLocation();
        verifyPluginQueries(host, player, location);
        int dimension = worlds.index(location.getWorld());
        int x = location.getBlockX(), y = location.getBlockY(), z = location.getBlockZ();
        int state = api.blockStateId("minecraft:oak_log[axis=y]");
        int block = api.blockStateAt(dimension, x, y, z);
        int registry = api.registryId("minecraft:block", "minecraft:stone");
        double health = api.playerHealth(player.getEntityId());
        if (state != Block.getId(Blocks.OAK_LOG.defaultBlockState())
            || block != worlds.level(dimension).stateIdAt(x, y, z)
            || registry != BuiltInRegistries.BLOCK.getId(Blocks.STONE)
            || !Double.isFinite(health) || health != player.getHealth()) {
            throw new AssertionError("Live Rust plugin API mismatch " + state + "/" + block + "/" + registry + "/" + health);
        }
        int flags = api.configFlags();
        if (flags != Integer.getInteger("rustolia.probe.configFlags", RustApiBridge.CACHE_ENTITY_TYPES)) {
            throw new AssertionError("Unexpected live Canvas config flags " + flags);
        }
        int before = host.entityTypes.lookups();
        var first = host.entityTypes.toBukkit(EntityTypes.COW);
        var second = host.entityTypes.toBukkit(EntityTypes.COW);
        int expectedLookups = (flags & RustApiBridge.CACHE_ENTITY_TYPES) != 0 ? 1 : 2;
        if (first != EntityType.COW || first != second || host.entityTypes.lookups() - before != expectedLookups) {
            throw new AssertionError("Entity type lookup did not honor the live cache setting");
        }

        var world = location.getWorld();
        if (!world.getNearbyEntities(location, 4, 4, 4).contains(player)
            || !world.getNearbyPlayers(location.clone().add(4, 0, 0), 4, 1, 1).contains(player)
            || world.getNearbyPlayers(location.clone().add(0, 7, 0), 4, 4, 4).contains(player)) {
            throw new AssertionError("Unexpected nearby player results");
        }
        expectFailure(IllegalArgumentException.class, () -> world.getNearbyEntities(null, 4, 4, 4));
        expectFailure(IllegalArgumentException.class, () -> world.getNearbyPlayers(location, 4, Double.NaN, 4));
        expectFailure(IllegalArgumentException.class, () -> world.getNearbyEntities(location, -1, 4, 4));
        if (!world.getNearbyPlayers(location, 4, 4, 4, p -> p == player).contains(player)
            || world.getNearbyPlayers(location, 4, p -> false).contains(player)) {
            throw new AssertionError("Nearby player filter was ignored");
        }
        for (var otherWorld : worlds.list()) {
            if (otherWorld == world) continue;
            var otherLocation = new org.bukkit.Location(otherWorld, location.getX(), location.getY(), location.getZ());
            if (otherWorld.getNearbyPlayers(otherLocation, 4, 4, 4).contains(player)) {
                throw new AssertionError("Nearby player query crossed dimensions");
            }
            expectFailure(IllegalArgumentException.class, () -> world.getNearbyEntities(otherLocation, 4, 4, 4));
            expectFailure(IllegalStateException.class, () -> otherWorld.getHighestBlockYAt(otherLocation));
            expectFailure(IllegalStateException.class, () -> otherWorld.getBlockAt(otherLocation).setType(Material.STONE, false));
            expectFailure(IllegalStateException.class, () -> otherWorld.dropItem(otherLocation, new ItemStack(Material.DIAMOND)));
            expectFailure(IllegalStateException.class, () -> otherWorld.strikeLightningEffect(otherLocation));
            expectFailure(IllegalStateException.class, () -> otherWorld.setDifficulty(Difficulty.HARD));
        }
        var spawnLocation = location.clone().add(1, 2, 0);
        int[] bolts = verifyLightning(host, spawnLocation);
        verifyBroadcasts(player);
        CompletableFuture.runAsync(() -> expectFailure(IllegalStateException.class,
            () -> world.spawnEntity(spawnLocation, EntityType.SHEEP))).join();
        var cow = world.spawnEntity(spawnLocation, EntityType.COW);
        var uuid = cow.getUniqueId();
        if (!(cow instanceof org.bukkit.entity.Cow) || !(cow instanceof org.bukkit.entity.LivingEntity)
            || ((org.bukkit.entity.LivingEntity) cow).getHealth() <= 0
            || uuid == null || world.getEntity(uuid) != cow
            || cow.getEntityId() <= 0 || cow.getType() != EntityType.COW
            || cow.getWorld() != world || !spawnLocation.equals(cow.getLocation())) {
            throw new AssertionError("Unexpected live cow handle");
        }
        if (cow.isDead() || !cow.isValid()) throw new AssertionError("New cow is not live");
        CompletableFuture.runAsync(() -> expectFailure(IllegalStateException.class, cow::remove)).join();
        if (cow.isDead() || !cow.isValid()) throw new AssertionError("Off-owner removal changed the cow");

        var emeralds = new ItemStack(Material.EMERALD, 2);
        expectFailure(IllegalArgumentException.class, () -> world.dropItem(null, emeralds));
        expectFailure(IllegalArgumentException.class, () -> world.dropItem(spawnLocation, null));
        expectFailure(IllegalArgumentException.class, () -> world.dropItem(spawnLocation, new ItemStack(Material.AIR)));
        expectFailure(IllegalArgumentException.class, () -> world.dropItem(new Location(null, x, y, z), emeralds));
        var sword = excalibur();
        CompletableFuture.runAsync(() -> {
            expectFailure(IllegalStateException.class, () -> world.dropItem(spawnLocation, sword));
            expectFailure(IllegalStateException.class, () -> world.dropItemNaturally(spawnLocation, sword));
        }).join();
        var dropped = world.dropItem(spawnLocation, sword);
        if (dropped.getEntityId() <= 0 || dropped.getType() != EntityType.ITEM || dropped.getWorld() != world
            || !spawnLocation.equals(dropped.getLocation()) || !sword.equals(dropped.getItemStack())) {
            throw new AssertionError("Unexpected live item handle");
        }
        dropped.getItemStack().setAmount(0);
        verifyExcalibur(dropped.getItemStack());
        expectFailure(UnsupportedOperationException.class, () -> dropped.setItemStack(emeralds));
        var nearby = org.bukkit.util.BoundingBox.of(spawnLocation, 2, 2, 2);
        var selected = world.getEntitiesByClasses(Player.class, org.bukkit.entity.Item.class);
        var chunkEntities = List.of(spawnLocation.getChunk().getEntities());
        if (dropped.getUniqueId() == null || world.getEntity(dropped.getUniqueId()) != dropped
            || !chunkEntities.containsAll(List.of(player, cow, dropped))
            || !world.getEntities().containsAll(List.of(player, cow, dropped))
            || !world.getLivingEntities().containsAll(List.of(player, cow))
            || world.getLivingEntities().contains(dropped)
            || !List.copyOf(world.getEntitiesByClass(org.bukkit.entity.Cow.class)).equals(List.of(cow))
            || !selected.containsAll(List.of(player, dropped)) || selected.contains(cow)
            || !world.getNearbyEntities(nearby).containsAll(List.of(player, cow, dropped))
            || !List.copyOf(world.getNearbyEntities(nearby, e -> e == dropped)).equals(List.of(dropped))
            || !List.copyOf(world.getNearbyEntities(spawnLocation, 2, 2, 2, e -> e == cow)).equals(List.of(cow))
            || !world.getNearbyLivingEntities(spawnLocation, 2, e -> e == cow).contains(cow)
            || !world.getNearbyEntities(nearby.clone().shift(50_000, 0, 0)).isEmpty()) {
            throw new AssertionError("Unexpected live world entity queries");
        }
        expectFailure(IllegalArgumentException.class, () -> world.getEntitiesByClass((Class<org.bukkit.entity.Entity>) null));
        for (var otherWorld : worlds.list()) {
            if (otherWorld == world) continue;
            if (otherWorld.getEntity(uuid) != null || otherWorld.getEntities().contains(cow)
                || otherWorld.getNearbyEntities(nearby).contains(cow)) {
                throw new AssertionError("Entity query crossed dimensions");
            }
        }
        var natural = world.dropItemNaturally(spawnLocation, sword);
        verifyExcalibur(natural.getItemStack());
        var scattered = natural.getLocation().subtract(spawnLocation);
        if (natural.getEntityId() <= 0 || natural.getEntityId() == dropped.getEntityId()
            || Math.abs(scattered.getX()) > 0.25 || Math.abs(scattered.getY() + 0.125) > 0.25
            || Math.abs(scattered.getZ()) > 0.25 || scattered.lengthSquared() == 0) {
            throw new AssertionError("Unexpected natural item drop " + scattered);
        }

        var furnace = world.getBlockAt(FURNACE.getX(), FURNACE.getY(), FURNACE.getZ());
        var configured = (Furnace) furnace.getState();
        var captured = (Furnace) furnace.getState(true);
        var live = (Furnace) furnace.getState(false);
        if (configured.isSnapshot() != ((flags & RustApiBridge.TILE_ENTITY_SNAPSHOTS) != 0)
            || !captured.isSnapshot() || live.isSnapshot() || captured.getCookTime() != live.getCookTime()) {
            throw new AssertionError("Furnace state did not honor snapshot defaults and overrides");
        }

        verifyBlockContainers(world, flags);
        verifySmallBlockContainers(world, flags);
        verifyTileDataAndSigns(world, flags);

        int editX = EDIT.getX(), editY = EDIT.getY(), editZ = EDIT.getZ();
        var editLocation = new Location(world, editX, editY, editZ);
        CompletableFuture.runAsync(() -> {
            var chest = player.getEnderChest();
            var contents = chest.getContents();
            var iterator = chest.iterator();
            for (var item : contents) {
                if (!iterator.hasNext() || !java.util.Objects.equals(item, iterator.next())) {
                    throw new AssertionError("Ender chest iterator disagrees with its contents");
                }
            }
            if (iterator.hasNext() || chest.iterator(-1).nextIndex() != contents.length) {
                throw new AssertionError("Unexpected ender chest iterator bounds");
            }
            expectFailure(IllegalStateException.class, () -> chest.setItem(0, null));
        }).join();
        CompletableFuture.runAsync(() -> {
            expectFailure(IllegalStateException.class, () -> world.getHighestBlockYAt(editX, editZ));
            expectFailure(IllegalStateException.class, () -> world.getHighestBlockAt(editLocation));
        }).join();
        expectFailure(IllegalArgumentException.class, () -> world.getHighestBlockYAt((Location) null));
        expectFailure(IllegalArgumentException.class, () -> world.getHighestBlockAt(new Location(null, editX, editY, editZ)));
        if (world.getHighestBlockYAt(editX, editZ) != editY || world.getHighestBlockYAt(editLocation) != editY
            || world.getHighestBlockAt(editX, editZ).getY() != editY
            || world.getHighestBlockAt(editLocation).getType() != Material.GRASS_BLOCK) {
            throw new AssertionError("Unexpected highest block in the flat world");
        }
        var surface = org.bukkit.HeightMap.WORLD_SURFACE;
        var motion = org.bukkit.HeightMap.MOTION_BLOCKING_NO_LEAVES;
        if (world.getHighestBlockYAt(editX, editZ, motion) != editY
            || world.getHighestBlockYAt(editLocation, motion) != editY
            || world.getHighestBlockAt(editX, editZ, surface).getType() != Material.GRASS_BLOCK
            || world.getHighestBlockAt(editLocation, surface).getType() != Material.GRASS_BLOCK) {
            throw new AssertionError("Unexpected block from explicit heightmaps");
        }
        expectFailure(IllegalArgumentException.class, () -> world.getHighestBlockYAt(editX, editZ, null));
        expectFailure(IllegalArgumentException.class, () -> world.getHighestBlockYAt(editLocation, null));
        expectFailure(IllegalArgumentException.class, () -> world.getHighestBlockAt(editX, editZ, null));
        expectFailure(IllegalArgumentException.class, () -> world.getHighestBlockAt(editLocation, null));
        int offOwner = CompletableFuture.supplyAsync(() -> api.blockSet(dimension, editX, editY, editZ, state)).join();
        CompletableFuture.runAsync(() -> expectFailure(IllegalStateException.class,
            () -> world.getBlockAt(editX, editY, editZ).setType(Material.OAK_LOG, false))).join();
        var edit = (org.bukkit.craftbukkit.block.CraftBlock) world.getBlockAt(editX, editY, editZ);
        CompletableFuture.runAsync(() -> {
            expectFailure(IllegalStateException.class, edit::getBlockState);
            expectFailure(IllegalStateException.class, () -> world.getBlockData(editLocation));
        }).join();
        expectFailure(UnsupportedOperationException.class, edit::getLevel);
        var handle = CompletableFuture.supplyAsync(() -> {
            var craft = edit.getCraftWorld();
            var level = craft.getHandle();
            if (level == null || level.getWorld() != craft || level.dimension() == null
                || level.dimensionTypeRegistration().value() != level.dimensionType() || level.registryAccess() == null
                || !level.players().contains(((org.bukkit.craftbukkit.entity.CraftPlayer) player).getHandle())
                || level.getMinY() != world.getMinHeight()
                || level.getMaxY() != world.getMaxHeight() - 1 || level.getSeed() != world.getSeed()
                || level.getWorldBorder().getSize() != world.getWorldBorder().getSize()
                || level.getChunkSource().getLevel() != level
                || !(level.getLevelData() instanceof net.minecraft.world.level.storage.ServerLevelData data)
                || !data.getLevelName().equals(world.getName()) || data.getDifficulty() == null) {
                throw new AssertionError("Unexpected off-region ServerLevel data");
            }
            if (level.getBlockStateIfLoaded(new net.minecraft.core.BlockPos(editX, editY, editZ)) != null) {
                throw new AssertionError("Off-region block read bypassed region ownership");
            }
            return level;
        }).join();
        var pos = new net.minecraft.core.BlockPos(editX, editY, editZ);
        var blockState = handle.getBlockState(pos);
        if (handle != edit.getCraftWorld().getHandle() || handle.getBlockStateIfLoaded(pos) != blockState
            || blockState != ((org.bukkit.craftbukkit.block.data.CraftBlockData) world.getBlockData(editLocation)).getState()
            || !handle.hasChunk(editX >> 4, editZ >> 4) || !handle.getChunkSource().hasChunk(editX >> 4, editZ >> 4)) {
            throw new AssertionError("Unexpected region-owned ServerLevel block data");
        }
        var outside = new net.minecraft.core.BlockPos(editX, world.getMaxHeight(), editZ);
        if (handle.getBlockStateIfLoaded(outside) != null
            || handle.getBlockState(outside) != net.minecraft.world.level.block.Blocks.VOID_AIR.defaultBlockState()) {
            throw new AssertionError("Unexpected ServerLevel out-of-bounds block data");
        }
        expectFailure(UnsupportedOperationException.class, () -> handle.setBlock(pos, blockState, 3));
        expectFailure(UnsupportedOperationException.class, () -> handle.addFreshEntity(null));
        expectFailure(UnsupportedOperationException.class, () ->
            ((org.bukkit.craftbukkit.CraftChunk) edit.getChunk()).getHandle(null));
        expectFailure(UnsupportedOperationException.class, () -> edit.setType(Material.OAK_LOG, true));
        expectFailure(UnsupportedOperationException.class, () -> edit.setType(Material.OAK_LOG));
        expectFailure(UnsupportedOperationException.class, () -> furnace.setType(Material.OAK_LOG, false));
        edit.setType(Material.OAK_LOG, false);
        if (offOwner != -2
            || api.blockSet(dimension, FURNACE.getX(), FURNACE.getY(), FURNACE.getZ(), state) != -1
            || api.blockSet(dimension, editX, editY, editZ, state) != 0
            || world.getHighestBlockAt(editX, editZ).getType() != Material.OAK_LOG) {
            throw new AssertionError("Unexpected live block write status");
        }
        var birch = Blocks.BIRCH_LOG.defaultBlockState().asBlockData();
        expectFailure(UnsupportedOperationException.class, () -> edit.setBlockData(birch, true));
        expectFailure(UnsupportedOperationException.class, () -> edit.setBlockData(birch));
        edit.setBlockData(birch, false);
        if (edit.getBlockState() != Blocks.BIRCH_LOG.defaultBlockState()
            || !edit.getBlockData().equals(birch)) throw new AssertionError("Live BlockData write did not persist");

        int id = player.getEntityId();
        if (api.playerHasPermission(id, "bridge.paper") != 1
            || api.playerHasPermission(id, "bridge.missing") != 0
            || api.playerHasPermission(id, "é".repeat(129)) >= 0
            || api.playerHasPermission(Integer.MAX_VALUE, "bridge.paper") >= 0
            || api.playerSendMessage(Integer.MAX_VALUE, MESSAGE) != 0
            || api.playerSendMessage(id, "é".repeat(4097)) >= 0
            || api.playerSendMessage(id, MESSAGE + " " + cow.getEntityId() + " " + dropped.getEntityId()
                + " " + natural.getEntityId() + " " + bolts[0] + " " + bolts[1] + " " + id) != 1
            || api.playerSetGameMode(Integer.MAX_VALUE, 0) != 0
            || api.playerSetGameMode(id, 4) >= 0
            || api.playerSetItem(Integer.MAX_VALUE, SLOT, PlayerInventoryView.stackPayload(
                CraftItemStack.asNMSCopy(emeralds))) != 0
            || api.playerSetItem(id, SLOT, PlayerInventoryView.stackPayload(
                CraftItemStack.asNMSCopy(new ItemStack(Material.DIAMOND, 65)))) != -1) {
            throw new AssertionError("Unexpected live player API status");
        }
        expectFailure(IllegalArgumentException.class, () -> player.setGameMode(null));
        CompletableFuture.runAsync(() -> expectFailure(IllegalStateException.class,
            () -> player.setGameMode(GameMode.ADVENTURE))).join();
        player.setGameMode(GameMode.ADVENTURE);
        verifyFlightAndExposure(player);
        var plugin = host.manager.getPlugin("BridgePaper");
        try {
            injectPermissions(host, player, plugin);
        } catch (ReflectiveOperationException failure) {
            throw new AssertionError(failure);
        }
        var damageProbe = new DamageProbe(host, plugin, player);
        var spawnedEntityProbe = new SpawnedEntityProbe(host, plugin, player);
        class PlayerStateCommand extends Command implements PluginIdentifiableCommand {
            PlayerStateCommand() {
                super(PLAYER_STATE_COMMAND);
            }

            @Override
            public Plugin getPlugin() {
                return plugin;
            }

            @Override
            public boolean execute(CommandSender sender, String label, String[] args) {
                if (sender instanceof Player observer && observer.getName().equals("BridgeObserver")
                        && List.of(args).equals(List.of("death"))) {
                    verifyZeroHealth(observer);
                    return true;
                }
                if (sender != player) throw new AssertionError("Unexpected player state probe sender");
                if (args.length == 2 && args[0].equals("wire")) {
                    packetPipeline(player, args[1].equals("on"));
                    return true;
                }
                if (args.length == 2 && args[0].equals("damage")) {
                    damageProbe.run(args[1]);
                    return true;
                }
                if (args.length == 2 && args[0].equals("spawned")) {
                    spawnedEntityProbe.run(args[1]);
                    return true;
                }
                if (args.length == 1 && args[0].equals("velocityswing")) {
                    verifyVelocityAndSwing(host, plugin, player);
                    return true;
                }
                if (args.length == 1 && args[0].equals("lanec")) {
                    LaneCRegression.playerStack(player);
                    LaneCRegression.inventoryOperations(player, plugin);
                    LaneCRegression.projectileOperations(player, plugin);
                    LaneCRegression.fishingOperations(player, plugin);
                    player.sendMessage("Player API regressions passed");
                    return true;
                }
                if (args.length == 1 && args[0].equals("liveitems")) {
                    verifyBiomes(player);
                    startLiveItemApis(host, plugin, player);
                    return true;
                }
                if (args.length == 1 && args[0].equals("clearliveitems")) {
                    clearLiveCooldown(player);
                    return true;
                }
                if (args.length == 1 && args[0].equals("privateplayer")) {
                    verifyPrivatePlayerState(player);
                    return true;
                }
                verifyCommandDispatch(host, plugin, player);
                verifyMotionAndVisualMutators(player);
                verifyPotionEffects(host, plugin, player);
                sendScoreboards(player);
                sendWorldEffects(host, player);
                if (api.playerSendMessage(id, POTION_VERIFIED) != 1) {
                    throw new AssertionError("Could not report the potion probe result");
                }
                return true;
            }
        }
        Bukkit.getCommandMap().register("rustoliaprobe", new PlayerStateCommand());
        Bukkit.getCommandMap().register("rustoliaprobe", new MenuProbe(host, plugin, player));
        var inventory = player.getInventory();
        var diamonds = new ItemStack(Material.DIAMOND, 3);
        CompletableFuture.runAsync(() -> expectFailure(IllegalStateException.class,
            () -> inventory.setItemInOffHand(diamonds))).join();
        inventory.setItemInOffHand(diamonds);
        inventory.clear(SLOT);
        CompletableFuture.runAsync(() -> {
            expectFailure(IllegalStateException.class, () -> player.setHealth(14.0));
            expectFailure(IllegalStateException.class, () -> player.setFoodLevel(12));
            expectFailure(IllegalStateException.class, () -> player.setSaturation(3.5f));
            expectFailure(IllegalStateException.class, () -> player.setExhaustion(1.25f));
        }).join();
        expectFailure(IllegalArgumentException.class, () -> player.setHealth(player.getMaxHealth() + 1));
        expectFailure(IllegalArgumentException.class, () -> player.setHealth(Double.NaN));
        expectFailure(IllegalArgumentException.class, () -> player.setSaturation(Float.NaN));
        expectFailure(IllegalArgumentException.class, () -> player.setExhaustion(Float.POSITIVE_INFINITY));
        expectFailure(IllegalArgumentException.class, () -> player.setHealth(-1.0));
        player.setHealth(14.0);
        player.setFoodLevel(12);
        player.setSaturation(3.5f);
        player.setExhaustion(1.25f);

        // Let the tracker pair the cow and the owner's mailbox apply the queued edits.
        expectFailure(IllegalArgumentException.class, () -> world.setDifficulty(null));
        expectFailure(IllegalStateException.class, () -> world.setDifficulty(Difficulty.HARD));
        host.scheduler.execute(plugin, () -> {
            world.setDifficulty(Difficulty.HARD);
            if (world.getDifficulty() != Difficulty.HARD) {
                throw new AssertionError("Difficulty getter did not reflect the global update");
            }
        });
        // The joining player is registered for world effects after the join callback.
        player.getScheduler().runDelayed(plugin, task -> {
            verifyExplosions(host, player.getLocation());
        }, null, 5);
        // Give viewers time to pair the mob before testing metadata updates.
        player.getScheduler().runDelayed(plugin, task -> verifySpawnedMetadata(cow), null, 8);
        // The connection drains the bounded mailbox independently of region callbacks.
        int[] attempts = {100};
        boolean[] wroteSword = {false};
        player.getScheduler().runAtFixedRate(plugin, task -> {
            if (--attempts[0] == 0) {
                task.cancel();
                throw new AssertionError("Timed out waiting for player mailbox edits");
            }
            if (player.getHealth() != 14.0 || player.getFoodLevel() != 12
                || player.getSaturation() != 3.5f || player.getExhaustion() != 1.25f) return;
            if (!wroteSword[0]) {
                inventory.setItem(0, sword);
                wroteSword[0] = true;
                return;
            }
            var held = inventory.getItem(0);
            if (held == null) return;
            verifyExcalibur(held);
            var hand = inventory.getItemInMainHand();
            if (!(held instanceof CraftItemStack) || !(hand instanceof CraftItemStack)) {
                throw new AssertionError("Missing Craft inventory or hand view");
            }
            verifyExcalibur(CraftItemStack.asBukkitCopy(CraftItemStack.asNMSCopy(hand)));
            task.cancel();
            if (player.getAllowFlight() || player.isFlying() || player.getFireTicks() > 0
                || player.getRemainingAir() != 410 || player.getMaximumAir() != 300) {
                throw new AssertionError("Flight and exposure getters did not reflect the applied edits");
            }
            if (spawnLocation.equals(cow.getLocation())) {
                throw new AssertionError("Cow location did not follow the simulation");
            }
            cow.remove();
            if (!cow.isDead() || cow.isValid() || world.getEntity(uuid) != null
                || world.getEntities().contains(cow) || !world.getEntitiesByClass(org.bukkit.entity.Cow.class).isEmpty()
                || world.getNearbyEntities(nearby).contains(cow)) {
                throw new AssertionError("Removed cow is still visible to world queries");
            }
            cow.remove();
            if (!world.getBlockAt(BLAST.getX(), BLAST.getY(), BLAST.getZ()).getType().isAir()
                || !world.getBlockAt(BLAST.getX() + 1, BLAST.getY(), BLAST.getZ()).getType().isAir()) {
                throw new AssertionError("Explosion edits did not persist in the live column");
            }
            net.minecraft.server.Bootstrap.realStdoutPrintln("RUSTOLIA LIVE API VERIFIED");
        }, null, 15, 1);
    }

    private static void verifySavedExplosion(Path regionPath) throws java.io.IOException {
        var info = new RegionStorageInfo("probe", Level.OVERWORLD, "chunk");
        var chunk = new ChunkPos(BLAST.getX() >> 4, BLAST.getZ() >> 4);
        try (var region = new RegionFile(info, regionPath, regionPath.getParent(), false);
             var input = region.getChunkDataInputStream(chunk)) {
            if (input == null) throw new AssertionError("Missing saved explosion column");
            var sections = NbtIo.read(input).getListOrEmpty("sections");
            for (int i = 0; i < sections.size(); i++) {
                var section = sections.getCompoundOrEmpty(i);
                if (section.getByteOr("Y", (byte) -128) != BLAST.getY() >> 4) continue;
                var states = section.getCompoundOrEmpty("block_states");
                var palette = states.getListOrEmpty("palette");
                int bits = Math.max(4, Integer.SIZE - Integer.numberOfLeadingZeros(palette.size() - 1));
                var storage = new SimpleBitStorage(bits, 4096, states.getLongArray("data").orElseThrow());
                var cells = java.util.List.of(BLAST, BLAST.east(), BLAST.below());
                var expected = java.util.List.of("minecraft:air", "minecraft:air", "minecraft:bedrock");
                for (int j = 0; j < cells.size(); j++) {
                    var pos = cells.get(j);
                    int index = ((pos.getY() & 15) << 8) | ((pos.getZ() & 15) << 4) | (pos.getX() & 15);
                    int entry = storage.get(index);
                    var name = palette.getString(entry)
                        .or(() -> palette.getCompoundOrEmpty(entry).getString("id")).orElseThrow();
                    if (!name.equals(expected.get(j))) throw new AssertionError("Unexpected saved block " + name);
                }
                return;
            }
            throw new AssertionError("Missing saved explosion section");
        }
    }

    public static void main(String[] args) throws Exception {
        try {
            run(args);
        } catch (Exception | AssertionError failure) {
            // Bootstrap redirects stderr through the server logger. Emit the
            // failure synchronously so it survives a standalone client exit.
            var trace = new java.io.StringWriter();
            failure.printStackTrace(new java.io.PrintWriter(trace));
            net.minecraft.server.Bootstrap.realStdoutPrintln(trace.toString());
            throw failure;
        }
    }

    private static void run(String[] args) throws Exception {
        if (args.length == 2 && args[0].equals("--inactive")) {
            try (var arena = Arena.ofConfined()) {
                var symbols = SymbolLookup.libraryLookup(Path.of(args[1]), arena);
                var api = new RustApiBridge(symbols);
                if (api.createExplosion(0, 40.5, 90.5, 40.5, 4, false, true) != -1) {
                    throw new AssertionError("Inactive FFM explosion did not return -1");
                }
                System.out.println("Inactive FFM explosion returned -1.");
            }
            return;
        }
        net.minecraft.SharedConstants.tryDetectVersion();
        net.minecraft.server.Bootstrap.bootStrap();
        if (args.length == 2 && args[0].equals("--saved")) {
            verifySavedExplosion(Path.of(args[1]));
            net.minecraft.server.Bootstrap.realStdoutPrintln("Saved FFM explosion verified.");
            return;
        }
        if (args.length == 2 && args[1].equals("worlds")) {
            joinMountedWorld(Integer.parseInt(args[0]));
            return;
        }
        if (args.length == 3 && args[1].equals("player-storage")) {
            joinPlayerStorageProbe(Integer.parseInt(args[0]), Integer.parseInt(args[2]));
            return;
        }
        if (args.length == 3 && (args[1].equals("advancements") || args[1].equals("advancements-reopen"))) {
            joinAdvancementProbe(Integer.parseInt(args[0]), args[1].equals("advancements-reopen"), Path.of(args[2]));
            return;
        }
        boolean setup = args.length == 2 && args[1].equals("setup");
        int port = Integer.parseInt(args[0]);
        var spawn = new Vec3(40.5, 64, 40.5);
        try (var socket = new Socket(); var observerSocket = new Socket()) {
            var client = new LocalClient(socket, port, setup ? "BridgeSetup" : "BridgeProbe", null);
            client.accept(client.join(spawn));
            if (setup) {
                client.give(36, Items.FURNACE, 1);
                var hit = new BlockHitResult(Vec3.atBottomCenterOf(FURNACE), Direction.UP, FURNACE.below(), false);
                client.send(client.server, new ServerboundUseItemOnPacket(InteractionHand.MAIN_HAND, hit, 1));
                while (true) {
                    if (client.receivePlayPacket() instanceof ClientboundBlockChangedAckPacket ack && ack.sequence() == 1) return;
                }
            }
            var observer = new LocalClient(observerSocket, port, "BridgeObserver", client);
            observer.accept(observer.join(spawn));
            int observedPlayer;
            while (true) {
                if (observer.receivePlayPacket() instanceof ClientboundAddEntityPacket add
                    && add.getType() == EntityTypes.PLAYER) {
                    observedPlayer = add.getId();
                    break;
                }
            }
            boolean motionCommandSent = false, potionVerified = false;
            boolean sawFlySpeed = false, sawWalkSpeed = false, sawMovementSpeed = false;
            var motionMetadata = new MotionMetadata();
            var potionMetadata = new PotionMetadata();
            var worldEffects = new WorldEffectsPackets();
            var bossPackets = new BossPackets();
            boolean bossBarsVerified = false, scoreboardsVerified = false, tileSignVerified = false;
            var scoreboardPackets = new ScoreboardPackets();
            var addedEffects = new ArrayList<>();
            var removedEffects = new ArrayList<>();
            var expectedRemovals = List.of(MobEffects.SPEED, MobEffects.NIGHT_VISION, MobEffects.GLOWING, MobEffects.INVISIBILITY);
            var expectedUpdates = List.of(MobEffects.SPEED, MobEffects.SPEED, MobEffects.NIGHT_VISION,
                MobEffects.GLOWING, MobEffects.INVISIBILITY);
            boolean changedMode = false, oak = false, birch = false, set = false, cleared = false;
            boolean vitals = false, hard = false;
            boolean sawFire = false, sawFireClear = false, sawSignedAir = false, sawOverMaxAir = false;
            var flight = new java.util.ArrayList<Integer>();
            int explosionPackets = 0;
            var destroyedBlocks = new HashSet<BlockPos>();
            var blastItems = new HashSet<Integer>();
            var fullDrops = new HashSet<net.minecraft.world.item.Item>();
            int cowId = -1, droppedId = -1, naturalId = -1;
            int effectId = -1, strikeId = -1, playerId = -1;
            var itemSpawns = new HashSet<Integer>();
            var swordDrops = new HashSet<Integer>();
            boolean swordSlot = false;
            var lightningSpawns = new HashSet<Integer>();
            var broadcasts = new HashSet<String>();
            var expectedBroadcasts = Set.of(BROADCAST, COMPONENT_BROADCAST, PERMITTED_BROADCAST, LEGACY_BROADCAST, VIRTUAL_PACKET);
            var cowSpawns = new HashSet<Integer>();
            var cowRemovals = new HashSet<Integer>();
            var cowMetadata = new java.util.HashMap<Integer, SpawnedMetadata>();
            var spawnUpdates = new ArrayList<LevelData.RespawnData>();
            boolean commandError = false;
            while (!changedMode || !oak || !birch || !cleared || !vitals || !hard || !cowRemovals.contains(cowId)
                || !cowMetadata.containsKey(cowId) || !cowMetadata.get(cowId).complete()
                || !itemSpawns.contains(droppedId) || !itemSpawns.contains(naturalId)
                || !swordSlot || !swordDrops.contains(droppedId) || !swordDrops.contains(naturalId)
                || !lightningSpawns.contains(effectId) || !lightningSpawns.contains(strikeId)
                || !broadcasts.containsAll(expectedBroadcasts) || destroyedBlocks.size() != 2 || fullDrops.size() != 2
                || explosionPackets < 2 || flight.size() < 3 || !sawFireClear || !sawSignedAir || !sawOverMaxAir
                || !sawFlySpeed || !sawWalkSpeed || !sawMovementSpeed || !motionMetadata.complete()
                || !potionVerified || !potionMetadata.flagsComplete() || addedEffects.size() < expectedUpdates.size()
                || removedEffects.size() < expectedRemovals.size()
                || spawnUpdates.size() < SpawnProbe.EXPECTED.size() || !commandError || !worldEffects.complete
                || !bossBarsVerified || !scoreboardsVerified || !tileSignVerified) {
                var packet = client.receivePlayPacket();
                tileSignVerified |= tileSignPacket(packet);
                if (packet instanceof ClientboundContainerSetSlotPacket slot
                    && slot.getContainerId() == 0 && slot.getSlot() == 36 && slot.getItem().is(Items.DIAMOND_SWORD)) {
                    verifyExcalibur(slot.getItem());
                    swordSlot = true;
                }
                if (packet instanceof ClientboundSetEntityDataPacket data && cowSpawns.contains(data.id())) {
                    cowMetadata.computeIfAbsent(data.id(), ignored -> new SpawnedMetadata()).read(data);
                }
                if (packet instanceof ClientboundSetEntityDataPacket data && itemSpawns.contains(data.id())) {
                    for (var field : data.packedItems()) {
                        if (field.id() == 8 && field.value() instanceof net.minecraft.world.item.ItemStack stack
                            && stack.is(Items.DIAMOND_SWORD)) {
                            verifyExcalibur(stack);
                            swordDrops.add(data.id());
                        }
                    }
                }
                if (packet instanceof ClientboundBossEventPacket boss) boss.dispatch(bossPackets);
                scoreboardPackets.read(packet);
                if (motionCommandSent) worldEffects.read(packet, observedPlayer, true);
                if (packet instanceof ClientboundSetDefaultSpawnPositionPacket spawnPacket && motionCommandSent) {
                    spawnUpdates.add(spawnPacket.respawnData());
                }
                if (packet instanceof ClientboundPlayerAbilitiesPacket abilities) {
                    if (changedMode && (abilities.canFly() || !flight.isEmpty()) && flight.size() < 3) {
                        flight.add((abilities.canFly() ? 4 : 0) | (abilities.isFlying() ? 2 : 0));
                    }
                    sawFlySpeed |= abilities.getFlyingSpeed() == 0.2f && abilities.getWalkingSpeed() == 0.1f;
                    sawWalkSpeed |= sawFlySpeed && abilities.getFlyingSpeed() == 0.2f && abilities.getWalkingSpeed() == 0.15f;
                }
                if (packet instanceof ClientboundUpdateAttributesPacket attributes && attributes.getEntityId() == observedPlayer) {
                    sawMovementSpeed |= attributes.getValues().stream().anyMatch(
                        entry -> entry.attribute().equals(Attributes.MOVEMENT_SPEED) && entry.base() == (double) 0.15f);
                }
                if (packet instanceof ClientboundSetEntityDataPacket data && data.id() == playerId) {
                    if (motionMetadata.complete()) potionMetadata.read(data);
                    else motionMetadata.read(data);
                    for (var field : data.packedItems()) {
                        if (field.id() == 0 && field.value() instanceof Byte flags) {
                            if ((flags & 1) != 0) sawFire = true;
                            else if (sawFire) sawFireClear = true;
                        }
                        if (field.id() == 1 && field.value() instanceof Integer air) {
                            sawSignedAir |= air == -2;
                            sawOverMaxAir |= air == 410;
                        }
                    }
                }
                if (packet instanceof ClientboundUpdateMobEffectPacket effect && effect.getEntityId() == observedPlayer) {
                    if (effect.getEffect().equals(MobEffects.SPEED)) {
                        boolean first = addedEffects.isEmpty();
                        if (effect.getEffectDurationTicks() != (first ? 200 : 240)
                            || effect.getEffectAmplifier() != (first ? 1 : 2)
                            || effect.shouldBlend() != first || effect.isEffectAmbient() == first
                            || effect.isEffectVisible() != first || effect.effectShowsIcon() != first) {
                            throw new AssertionError("Unexpected Speed update");
                        }
                    }
                    addedEffects.add(effect.getEffect());
                }
                if (packet instanceof ClientboundRemoveMobEffectPacket effect && effect.entityId() == observedPlayer) {
                    removedEffects.add(effect.effect());
                }
                if (packet instanceof ClientboundExplodePacket blast && blast.center().equals(Vec3.atCenterOf(BLAST))) {
                    if (blast.radius() != 4.0f) throw new AssertionError("Unexpected explosion radius");
                    explosionPackets++;
                }
                if (packet instanceof ClientboundBlockUpdatePacket update
                    && (update.getPos().equals(BLAST) || update.getPos().equals(BLAST.east()))
                    && update.getBlockState().isAir()) {
                    destroyedBlocks.add(update.getPos());
                }
                if (packet instanceof ClientboundAddEntityPacket add && add.getType() == EntityTypes.ITEM
                    && Vec3.atCenterOf(BLAST).distanceToSqr(add.getX(), add.getY(), add.getZ()) < 4) {
                    blastItems.add(add.getId());
                }
                if (packet instanceof ClientboundSetEntityDataPacket data && blastItems.contains(data.id())) {
                    for (var field : data.packedItems()) {
                        if (field.id() == 8 && field.value() instanceof net.minecraft.world.item.ItemStack stack
                            && (stack.is(Items.COBBLESTONE) || stack.is(Items.DIRT))) {
                            if (stack.getCount() != 1 || !fullDrops.add(stack.getItem())) {
                                throw new AssertionError("Unexpected full-drop stack " + stack);
                            }
                        }
                    }
                }
                if (packet instanceof ClientboundAddEntityPacket add && add.getType() == EntityTypes.COW && add.getId() > 0) {
                    cowSpawns.add(add.getId());
                }
                if (packet instanceof ClientboundAddEntityPacket add && add.getType() == EntityTypes.ITEM && add.getId() > 0) {
                    itemSpawns.add(add.getId());
                }
                if (packet instanceof ClientboundAddEntityPacket add && add.getType() == EntityTypes.LIGHTNING_BOLT
                    && add.getId() > 0) {
                    lightningSpawns.add(add.getId());
                }
                if (packet instanceof ClientboundChangeDifficultyPacket change
                    && change.difficulty() == net.minecraft.world.Difficulty.HARD && !change.locked()) {
                    hard = true;
                }
                if (packet instanceof ClientboundRemoveEntitiesPacket gone) {
                    for (int removed : gone.entityIds()) {
                        if (cowSpawns.contains(removed)) cowRemovals.add(removed);
                    }
                }
                if (packet instanceof ClientboundSetHealthPacket health
                    && health.getHealth() == 14.0f && health.getFood() == 12 && health.getSaturation() == 3.5f) {
                    vitals = true;
                }
                if (packet instanceof ClientboundSystemChatPacket chat && !chat.overlay()) {
                    var message = chat.content().getString();
                    if (message.equals(SCOREBOARDS_END)) {
                        scoreboardPackets.verify();
                        scoreboardsVerified = true;
                    }
                    if (message.equals(BOSS_BARS_END)) {
                        bossPackets.verify();
                        bossBarsVerified = true;
                    }
                    if (message.equals(CONSOLE_BROADCAST) || message.equals(DENIED_BROADCAST)) {
                        throw new AssertionError("Received a broadcast without its permission");
                    }
                    if (expectedBroadcasts.contains(message)) broadcasts.add(message);
                    potionVerified |= message.equals(POTION_VERIFIED);
                    commandError |= message.equals(COMMAND_ERROR);
                    if (message.startsWith(MESSAGE + " ")) {
                        var ids = message.substring(MESSAGE.length() + 1).split(" ");
                        cowId = Integer.parseInt(ids[0]);
                        droppedId = Integer.parseInt(ids[1]);
                        naturalId = Integer.parseInt(ids[2]);
                        effectId = Integer.parseInt(ids[3]);
                        strikeId = Integer.parseInt(ids[4]);
                        playerId = Integer.parseInt(ids[5]);
                    }
                }
                if (packet instanceof ClientboundGameEventPacket event
                    && event.getEvent() == ClientboundGameEventPacket.CHANGE_GAME_MODE) {
                    if (event.getParam() != 2) throw new AssertionError("Unexpected game mode " + event.getParam());
                    changedMode = true;
                }
                if (packet instanceof ClientboundBlockUpdatePacket update && update.getPos().equals(EDIT)) {
                    if (!oak && update.getBlockState().equals(Blocks.OAK_LOG.defaultBlockState())) oak = true;
                    else if (oak && !birch && update.getBlockState().equals(Blocks.BIRCH_LOG.defaultBlockState())) birch = true;
                    else throw new AssertionError("Unexpected live block update " + update.getBlockState());
                }
                if (packet instanceof ClientboundSetPlayerInventoryPacket slot && slot.slot() == SLOT) {
                    var stack = slot.contents();
                    if (!set && stack.is(Items.DIAMOND) && stack.getCount() == 3 && stack.getComponentsPatch().isEmpty()) set = true;
                    else if (set && !cleared && stack.isEmpty()) cleared = true;
                    else throw new AssertionError("Unexpected live slot update " + stack);
                }
                // Let the join edits drain before issuing another batch to the owner.
                if (!motionCommandSent && vitals && cowRemovals.contains(cowId)) {
                    client.command(PLAYER_STATE_COMMAND);
                    motionCommandSent = true;
                }
            }
            if (observedPlayer != playerId) throw new AssertionError("Observer tracked the wrong player");
            if (!spawnUpdates.equals(SpawnProbe.EXPECTED)) {
                throw new AssertionError("Unexpected world spawn packets " + spawnUpdates);
            }
            var observerMetadata = new MotionMetadata();
            var observerPotions = new PotionMetadata();
            var observerEffects = new WorldEffectsPackets();
            var observerScoreboards = new ScoreboardPackets();
            while (!observerMetadata.complete() || !observerPotions.flagsComplete() || !observerPotions.particlesComplete()
                || !observerEffects.complete) {
                var packet = observer.receivePlayPacket();
                observerEffects.read(packet, playerId, false);
                observerScoreboards.read(packet);
                if (packet instanceof ClientboundSetEntityDataPacket data && data.id() == playerId) {
                    if (observerMetadata.complete()) observerPotions.read(data);
                    else observerMetadata.read(data);
                }
            }
            if (!observerScoreboards.updates.isEmpty()) {
                throw new AssertionError("Observer received another board's packets " + observerScoreboards.updates);
            }
            if (!addedEffects.equals(expectedUpdates) || !removedEffects.equals(expectedRemovals)) {
                throw new AssertionError("Unexpected live effect packets " + addedEffects + " and " + removedEffects);
            }
            if (!flight.equals(java.util.List.of(4, 6, 0))) {
                throw new AssertionError("Unexpected ability flags " + flight);
            }
            if (explosionPackets != 2) throw new AssertionError("Expected two approved explosion packets, got " + explosionPackets);
            client.command(PLAYER_STATE_COMMAND + " privateplayer");
            verifyPrivatePlayerPackets(client, true);
            verifyPrivatePlayerPackets(observer, false);
            client.command(PLAYER_STATE_COMMAND + " velocityswing");
            verifyVelocityAndSwingPackets(client, playerId);
            verifyVelocityAndSwingPackets(observer, playerId);
            client.command(PLAYER_STATE_COMMAND + " lanec");
            while (true) {
                var result = client.next(ClientboundSystemChatPacket.class).content().getString();
                if (result.equals("Player API regressions passed")) break;
                if (result.equals(COMMAND_ERROR)) throw new AssertionError("Player API regression failed");
            }
            verifyLiveItemApiPackets(client);
            MenuProbe.verifyPackets(client);
            verifyDamagePackets(client, observer, playerId);
            verifySpawnedEntityPackets(client);
            verifyInterceptedPackets(client);
            socket.shutdownOutput();
            MenuProbe.awaitDisconnect(observer);
            while (!observer.next(ClientboundSystemChatPacket.class).content().getString().equals(PERMISSION_RETIRED)) {
                // Retirement runs after the quit listener and menu cleanup.
            }
            // Death closes open menus, so use the observer after the disconnect checks.
            observer.command(PLAYER_STATE_COMMAND + " death");
            MenuProbe.next(observer, ClientboundPlayerCombatKillPacket.class);
        }
    }
}
