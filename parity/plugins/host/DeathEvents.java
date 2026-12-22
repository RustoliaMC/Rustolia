import io.netty.buffer.Unpooled;
import java.nio.charset.StandardCharsets;
import java.util.ArrayList;
import java.util.HexFormat;
import java.util.List;
import net.kyori.adventure.text.Component;
import net.kyori.adventure.text.serializer.plain.PlainTextComponentSerializer;
import net.minecraft.network.RegistryFriendlyByteBuf;
import net.minecraft.world.item.ItemStack;
import org.bukkit.craftbukkit.CraftRegistry;
import org.bukkit.craftbukkit.damage.CraftDamageSource;
import org.bukkit.craftbukkit.inventory.CraftItemStack;
import org.bukkit.entity.Player;
import org.bukkit.event.entity.PlayerDeathEvent;

/** Construct the API event without executing CraftEventFactory's item drops
 * or mutating a mock ServerPlayer. Rust commits the returned decisions. */
final class DeathEvents {
    private record Attribution(Player victim, Player killer) {}
    private static final ThreadLocal<Attribution> current = new ThreadLocal<>();

    static Player killer(Player victim) {
        var attribution = current.get();
        return attribution != null && attribution.victim() == victim ? attribution.killer() : null;
    }

    private static String plain(Component message) {
        return message == null ? "" : PlainTextComponentSerializer.plainText().serialize(message);
    }

    // The command exchange permits 8 KiB per line and 64 KiB overall.
    private static int stacks(List<String> reply, String prefix,
                              List<org.bukkit.inventory.ItemStack> result) {
        var registry = CraftRegistry.getMinecraftRegistry();
        var output = new RegistryFriendlyByteBuf(Unpooled.buffer(128, 12 * 1024), registry);
        var scratch = new RegistryFriendlyByteBuf(Unpooled.buffer(128, 12 * 1024), registry);
        try {
            int count = 0;
            for (var stack : result) {
                if (stack == null || stack.isEmpty()) continue;
                PluginMenus.writeDelimitedStack(output, scratch, stack);
                ++count;
            }
            byte[] bytes = new byte[output.readableBytes()];
            output.getBytes(0, bytes);
            var hex = HexFormat.of();
            for (int offset = 0; offset < bytes.length; offset += 4000) {
                reply.add(prefix + hex.formatHex(bytes, offset, Math.min(offset + 4000, bytes.length)));
            }
            return count;
        } catch (RuntimeException failure) {
            // Preserve the native list if the plugin list cannot be serialized.
            return -1;
        } finally {
            scratch.release();
            output.release();
        }
    }

    static List<String> dispatch(LiveHost host, Player player, byte[] payload, int length) {
        var input = new RegistryFriendlyByteBuf(Unpooled.wrappedBuffer(payload, 0, length),
            CraftRegistry.getMinecraftRegistry());
        try {
            String cause = input.readCharSequence(input.readUnsignedByte(), StandardCharsets.US_ASCII).toString();
            // The attacker may have disconnected between damage and death.
            // Keep the fatal damage type without attributing a stale login.
            int id = input.readInt();
            var attacker = LifeEvents.attacker(host, player, cause, id);
            var source = id == -7 ? FireballEvents.source(host, player, input)
                : id == -6 ? CommandDamage.read(host, player, input, cause)
                : id == -4 ? FangEvents.source(host, player, input)
                : id == -3 ? BeeEvents.source(host, player, input, cause) : switch (cause) {
                case "sting" -> null;
                case "wind_charge" -> FireballEvents.wind(host, player, input);
                case "arrow", "trident" -> ArrowEvents.source(host, player, input, cause);
                case "lightning_bolt" -> {
                    if (id != -1 || !host.ownsEntity(player)) yield null;
                    var bolt = LightningEvents.read(host, player.getWorld(),
                        input.readSlice(LightningEvents.LENGTH).nioBuffer(), true);
                    yield LifeEvents.source(cause).eventEntityDamager(bolt.getHandle());
                }
                case "bad_respawn_point" -> id == -1 && host.ownsEntity(player) ? LifeEvents.anchor(input) : null;
                case "explosion", "player_explosion" -> LifeEvents.explosion(host, player, id, input);
                case "falling_stalactite" -> id == -1 ? LifeEvents.stalactite(host, player, input) : null;
                case "fireworks" -> RocketEvents.source(host, player, id, input);
                case "fireball", "unattributed_fireball" -> {
                    var shot = FireballEvents.source(host, player, input);
                    yield id == -1 && FireballEvents.matches(shot, cause) ? shot : null;
                }
                default -> LifeEvents.source(cause, attacker);
            };
            if (source == null || id == -4 && !FangEvents.matches(source, cause)
                || id == -7 && !FireballEvents.matches(source, cause)) throw new IllegalArgumentException("Invalid death source");
            int reward = input.readInt();
            boolean keepInventory = input.readBoolean();
            boolean keepLevel = input.readBoolean();
            boolean display = input.readBoolean();
            var message = Component.text(input.readCharSequence(input.readUnsignedShort(), StandardCharsets.UTF_8).toString());
            int count = input.readUnsignedShort();
            var drops = new ArrayList<org.bukkit.inventory.ItemStack>(count);
            for (int i = 0; i < count; ++i) {
                var item = ItemStack.OPTIONAL_STREAM_CODEC.decode(input);
                drops.add(CraftItemStack.asBukkitCopy(item));
            }
            Player credited = null;
            if (input.readableBytes() == 16) {
                var uuid = new java.util.UUID(input.readLong(), input.readLong());
                credited = host.onlinePlayers().stream()
                    .filter(actor -> actor != player && uuid.equals(actor.getUniqueId())
                        && actor.getWorld() == player.getWorld() && host.ownsEntity(actor))
                    .findFirst().orElse(null);
            }
            if (input.isReadable()) throw new IllegalStateException("Trailing death proposal data");
            var event = new PlayerDeathEvent(player, new CraftDamageSource(source),
                drops, reward, 0, message, display);
            event.setKeepInventory(keepInventory);
            event.setKeepLevel(keepLevel);
            event.setReviveHealth(player.getMaxHealth());
            event.setShouldPlayDeathSound(true);
            event.setDeathSound(org.bukkit.Sound.ENTITY_PLAYER_DEATH);
            event.setDeathSoundCategory(org.bukkit.SoundCategory.PLAYERS);
            event.setDeathSoundVolume(1);
            event.setDeathSoundPitch(1);
            var tracked = id == -6 ? null : event.getDamageSource().getDirectEntity();
            var falling = tracked instanceof org.bukkit.entity.FallingBlock actor ? actor : null;
            var tnt = id == -5 ? tracked : null;
            var crystal = tracked instanceof org.bukkit.craftbukkit.entity.CraftEnderCrystal c ? c : null;
            var firework = tracked instanceof org.bukkit.entity.Firework rocket ? rocket : null;
            var fireball = tracked instanceof org.bukkit.entity.Fireball shot
                && !(tracked instanceof org.bukkit.entity.AbstractWindCharge) ? shot : null;
            var creeper = tracked instanceof org.bukkit.entity.Creeper mob ? mob : null;
            var lightning = source.eventEntityDamager() instanceof net.minecraft.world.entity.LightningBolt bolt
                ? (org.bukkit.craftbukkit.entity.CraftLightningStrike) bolt.getBukkitEntity() : null;
            var arrow = tracked instanceof org.bukkit.craftbukkit.entity.CraftAbstractArrow a ? a : null;
            var mobDamage = (id == -3 || tracked instanceof org.bukkit.entity.Wither) && tracked instanceof org.bukkit.entity.Mob m ? m : null;
            var wind = tracked instanceof org.bukkit.entity.AbstractWindCharge w ? w : null;
            if (id == -4) FangEvents.enter(source);
            if (wind != null) LaunchEvents.current.set(wind);
            if (mobDamage != null) MobSnapshot.current.set(mobDamage);
            if (arrow != null) ArrowEvents.current.set(arrow);
            if (lightning != null) LightningEvents.current.set(lightning);
            if (creeper != null) MobSnapshot.current.set(creeper);
            if (fireball != null) FireballEvents.current.set(fireball);
            if (firework != null) RocketEvents.current.set(firework);
            if (crystal != null) CrystalEvents.current.set(crystal);
            if (tnt != null) TntEvents.current.set(tnt);
            if (falling != null) FallingEvents.current.set(falling);
            var previousDeath = current.get();
            var killer = credited != null ? credited
                : event.getDamageSource().getCausingEntity() instanceof Player actor ? actor : null;
            current.set(new Attribution(player, killer));
            try {
                host.manager.callEvent(event);
            } finally {
                if (previousDeath == null) current.remove();
                else current.set(previousDeath);
                if (falling != null) FallingEvents.current.remove();
                if (crystal != null) CrystalEvents.current.remove();
                if (tnt != null) TntEvents.current.remove();
                if (firework != null) RocketEvents.current.remove();
                if (fireball != null) FireballEvents.current.remove();
                if (creeper != null) MobSnapshot.current.remove();
                if (lightning != null) LightningEvents.current.remove();
                if (id == -4) FangEvents.exit();
                if (wind != null) LaunchEvents.current.remove();
                if (mobDamage != null) MobSnapshot.current.remove();
                if (arrow != null) ArrowEvents.current.remove();
            }
            if (event.isCancelled()) return List.of("cancel " + event.getReviveHealth());
            String broadcast = plain(event.deathMessage());
            String screen = event.deathScreenMessageOverride() == null ? broadcast : plain(event.deathScreenMessageOverride());
            var reply = new ArrayList<String>();
            reply.add(broadcast);
            reply.add(screen);
            int retained = stacks(reply, "keep ", event.getItemsToKeep());
            int emitted = stacks(reply, "drop ", event.getDrops());
            reply.add("death " + event.getKeepInventory() + " " + event.getKeepLevel()
                + " " + event.getShowDeathMessages() + " " + event.shouldDropExperience()
                + " " + event.getDroppedExp() + " " + event.getNewLevel() + " " + event.getNewTotalExp()
                + " " + event.getNewExp() + " " + retained + " " + emitted);
            return reply;
        } finally {
            input.release();
        }
    }
}
