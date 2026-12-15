import io.netty.buffer.Unpooled;
import java.nio.ByteBuffer;
import net.minecraft.network.FriendlyByteBuf;
import net.minecraft.tags.BlockTags;
import net.minecraft.world.item.HoneycombItem;
import net.minecraft.world.level.block.AbstractCandleBlock;
import net.minecraft.world.level.block.Block;
import net.minecraft.world.level.block.Blocks;
import net.minecraft.world.level.block.CampfireBlock;
import net.minecraft.world.level.block.DoorBlock;
import net.minecraft.world.level.block.InfestedBlock;
import net.minecraft.world.level.block.IronBarsBlock;
import net.minecraft.world.level.block.StairBlock;
import net.minecraft.world.level.block.WeatheringCopper;
import net.minecraft.world.level.block.state.BlockState;
import net.minecraft.world.level.block.state.properties.BlockStateProperties;
import net.minecraft.world.level.block.state.properties.Tilt;
import org.bukkit.Material;
import org.bukkit.craftbukkit.block.data.CraftBlockData;
import org.bukkit.entity.Entity;
import org.bukkit.entity.Player;
import org.bukkit.event.block.BlockFadeEvent;
import org.bukkit.event.block.BlockFormEvent;
import org.bukkit.event.block.EntityBlockFormEvent;
import org.bukkit.event.block.LeavesDecayEvent;
import org.bukkit.event.entity.EntityChangeBlockEvent;

/** The formation sites place the approved snapshot. The decay and fade
 * sites consult cancellation only, even when a listener edited the proposal. */
final class EnvironmentEvents {
    static final int LENGTH = 4 * Integer.BYTES;
    static final int CHANGE_LENGTH = LENGTH + 1; // Proposed block and initial cancellation.
    static final int MOB_CHANGE_LENGTH = CHANGE_LENGTH + Integer.BYTES + MobSnapshot.LENGTH;
    static final int DESTROY_LENGTH = LENGTH + Integer.BYTES + 1;

    static String destroy(LiveHost host, byte[] data, int length) {
        if (length != DESTROY_LENGTH || data.length < length) return "cancel";
        var input = ByteBuffer.wrap(data, 0, length);
        int x = input.getInt(), y = input.getInt(), z = input.getInt(), proposed = input.getInt();
        int xp = input.getInt(), drops = input.get() & 255;
        var world = LiveHost.captured(host).world;
        if (xp < 0 || drops > 1 || !host.owns(world, x >> 4, z >> 4)
            || y < world.getMinHeight() || y >= world.getMaxHeight()) return "cancel";
        var block = world.getBlockAt(x, y, z);
        var old = ((CraftBlockData) block.getBlockData()).getState();
        var replacement = old.getFluidState().createLegacyBlock();
        if (old.isAir() || Block.getId(replacement) != proposed) return "cancel";
        var event = new com.destroystokyo.paper.event.block.BlockDestroyEvent(
            block, replacement.asBlockData(), old.asBlockData(), xp, drops == 1);
        host.manager.callEvent(event);
        if (event.isCancelled()) return "cancel";
        String effect = event.playEffect()
            ? Integer.toString(Block.getId(((CraftBlockData) event.getEffectBlock()).getState())) : "-";
        return "destroy " + effect + " " + event.getExpToDrop() + " " + event.willDrop();
    }

    static String note(LiveHost host, byte[] data) {
        var input = ByteBuffer.wrap(data);
        int x = input.getInt(), y = input.getInt(), z = input.getInt();
        int instrument = input.get() & 255, note = input.get() & 255;
        var world = LiveHost.captured(host).world;
        if (!host.owns(world, x >> 4, z >> 4) || y < world.getMinHeight() || y >= world.getMaxHeight()
            || instrument >= org.bukkit.Instrument.values().length || note > 24) return "cancel";
        var block = world.getBlockAt(x, y, z);
        if (block.getType() != Material.NOTE_BLOCK) return "cancel";
        var event = new org.bukkit.event.block.NotePlayEvent(block, org.bukkit.Instrument.values()[instrument],
            new org.bukkit.Note(note));
        host.manager.callEvent(event);
        if (event.isCancelled()) return "cancel";
        var sound = CraftBlockData.toVanilla(event.getInstrument(),
            net.minecraft.world.level.block.state.properties.NoteBlockInstrument.class);
        return "play " + sound.ordinal() + " " + event.getNote().getId();
    }

    // Weaving runs before the killed mob is removed. Burning powder snow
    // starts cancelled for mobs when mobGriefing is false.
    static String change(LiveHost host, byte[] data, int length) {
        if (length != MOB_CHANGE_LENGTH || data.length < length || MobSnapshot.current.get() != null) return "cancel";
        var input = new FriendlyByteBuf(Unpooled.wrappedBuffer(data, 0, length));
        try {
            int x = input.readInt(), y = input.readInt(), z = input.readInt(), proposed = input.readInt();
            int cancelled = input.readUnsignedByte();
            var world = LiveHost.captured(host).world;
            if (cancelled > 1 || !host.owns(world, x >> 4, z >> 4)
                || y < world.getMinHeight() || y >= world.getMaxHeight()) return "cancel";
            var block = world.getBlockAt(x, y, z);
            var state = Block.stateById(proposed);
            if (Block.getId(state) != proposed) return "cancel";
            var mob = MobSnapshot.read(host, input.readInt(), input, 0, null, null, world);
            if (input.isReadable()) return "cancel";
            boolean breakingDoor = false;
            if (!state.is(Blocks.COBWEB) && !(state.is(Blocks.AIR) && block.getType() == Material.POWDER_SNOW)) {
                var old = ((CraftBlockData) block.getBlockData()).getState();
                if (mob instanceof org.bukkit.entity.Wither) {
                    if (state != old.getFluidState().createLegacyBlock()) return "cancel";
                } else if (old.is(Blocks.BIG_DRIPLEAF)) {
                    if (state != old.setValue(BlockStateProperties.TILT, Tilt.UNSTABLE)) return "cancel";
                } else if (mob instanceof org.bukkit.entity.Ravager) {
                    if (!old.is(BlockTags.LEAVES) || state != old.getFluidState().createLegacyBlock()) return "cancel";
                } else if (mob instanceof org.bukkit.entity.Vindicator) {
                    if (!DoorBlock.isWoodenDoor(old) || old.getValue(DoorBlock.OPEN)
                        || state != old.getFluidState().createLegacyBlock()) return "cancel";
                    breakingDoor = true;
                } else if (mob instanceof org.bukkit.entity.Rabbit) {
                    if (!old.is(Blocks.CARROTS)) return "cancel";
                    var age = net.minecraft.world.level.block.CarrotBlock.AGE;
                    int before = old.getValue(age);
                    if (state != (before == 0 ? old.getFluidState().createLegacyBlock()
                        : old.setValue(age, before - 1))) return "cancel";
                } else if (mob instanceof org.bukkit.entity.Fox) {
                    var age = net.minecraft.world.level.block.SweetBerryBushBlock.AGE;
                    if (!GardenEvents.picked(old, state)
                        && (!old.is(Blocks.SWEET_BERRY_BUSH) || old.getValue(age) < 2
                            || state != old.setValue(age, 1))) return "cancel";
                } else if (mob instanceof org.bukkit.entity.Turtle) {
                    if (!old.isAir() || !state.is(Blocks.TURTLE_EGG)) return "cancel";
                } else if (mob instanceof org.bukkit.entity.Frog) {
                    if (!old.isAir() || !state.is(Blocks.FROGSPAWN)) return "cancel";
                } else if (mob instanceof org.bukkit.entity.Bee) {
                    var honey = net.minecraft.world.level.block.BeehiveBlock.HONEY_LEVEL;
                    if (!old.is(BlockTags.BEEHIVES) || !old.hasProperty(honey) || !state.hasProperty(honey)
                        || old.setValue(honey, state.getValue(honey)) != state) return "cancel";
                    int increase = state.getValue(honey) - old.getValue(honey);
                    if (increase < 1 || increase > 2) return "cancel";
                } else if (mob instanceof org.bukkit.entity.Villager) {
                    boolean harvest = old.getBlock() instanceof net.minecraft.world.level.block.CropBlock crop
                        && crop.isMaxAge(old) && state == old.getFluidState().createLegacyBlock();
                    boolean plant = old.isAir() && state == state.getBlock().defaultBlockState()
                        && state.getBlock().asItem().builtInRegistryHolder()
                            .is(net.minecraft.tags.ItemTags.VILLAGER_PLANTABLE_SEEDS);
                    boolean compost = old.is(Blocks.COMPOSTER) && state.is(Blocks.COMPOSTER);
                    if (!harvest && !plant && !compost) return "cancel";
                } else if (mob instanceof org.bukkit.entity.Enderman) {
                    boolean pickup = old.is(BlockTags.ENDERMAN_HOLDABLE) && state.is(Blocks.AIR);
                    boolean place = old.isAir() && (state.is(BlockTags.ENDERMAN_HOLDABLE) || state.is(Blocks.AIR));
                    if (!pickup && !place) return "cancel";
                } else if (!(mob instanceof org.bukkit.entity.Silverfish)) return "cancel";
                else if (old.getBlock() instanceof InfestedBlock infested) {
                    if (state != old.getFluidState().createLegacyBlock()
                        && state != infested.hostStateByInfested(old)) return "cancel";
                } else if (!InfestedBlock.isCompatibleHostBlock(old)
                    || state != InfestedBlock.infestedStateByHost(old)) return "cancel";
            }
            var event = breakingDoor
                ? new org.bukkit.event.entity.EntityBreakDoorEvent(mob, block, state.asBlockData())
                : new EntityChangeBlockEvent(mob, block, state.asBlockData());
            event.setCancelled(cancelled != 0);
            MobSnapshot.current.set(mob);
            host.manager.callEvent(event);
            return event.isCancelled() ? "cancel" : "allow";
        } catch (IndexOutOfBoundsException | IllegalArgumentException malformed) {
            return "cancel";
        } finally {
            MobSnapshot.current.remove();
            input.release();
        }
    }

    private static boolean copperChange(BlockState before, BlockState proposed) {
        if (HoneycombItem.getWaxed(before).orElse(null) == proposed) return true;
        BlockState axe = WeatheringCopper.getPrevious(before).orElse(null);
        if (axe == null) {
            var unwaxed = HoneycombItem.WAX_OFF_BY_BLOCK.get().get(before.getBlock());
            if (unwaxed == null) return false;
            axe = unwaxed.withPropertiesOf(before);
        }
        if (axe == proposed) return true;
        // An axe also runs updateFromNeighbourShapes for stairs and bars.
        if (!proposed.is(axe.getBlock())) return false;
        if (axe.getBlock() instanceof StairBlock) {
            return axe.setValue(StairBlock.SHAPE, proposed.getValue(StairBlock.SHAPE)) == proposed;
        }
        return axe.getBlock() instanceof IronBarsBlock
            && axe.getValue(BlockStateProperties.WATERLOGGED).equals(proposed.getValue(BlockStateProperties.WATERLOGGED));
    }

    // PotionItem.useOn names the player. AbstractThrownPotion.douseFire
    // names the projectile, even if the original shooter has retired.
    static String change(LiveHost host, Entity actor, ByteBuffer input) {
        if (input.remaining() != CHANGE_LENGTH || !host.ownsEntity(actor)) return "cancel";
        var world = actor.getWorld();
        int x = input.getInt(), y = input.getInt(), z = input.getInt(), proposed = input.getInt();
        int cancelled = input.get() & 255;
        if (cancelled > 1 || !host.owns(world, x >> 4, z >> 4)
            || y < world.getMinHeight() || y >= world.getMaxHeight()) return "cancel";
        var block = world.getBlockAt(x, y, z);
        var before = ((CraftBlockData) block.getBlockData()).getState();
        var state = Block.stateById(proposed);
        if (Block.getId(state) != proposed) return "cancel";
        if (before.is(Blocks.BIG_DRIPLEAF)) {
            var tilt = actor instanceof org.bukkit.entity.Projectile ? Tilt.FULL : Tilt.UNSTABLE;
            if (state != before.setValue(BlockStateProperties.TILT, tilt)) return "cancel";
        } else if (actor instanceof Player) {
            if (before.is(Blocks.END_PORTAL_FRAME)) {
                var eye = net.minecraft.world.level.block.EndPortalFrameBlock.HAS_EYE;
                if (before.getValue(eye) || state != before.setValue(eye, true)) return "cancel";
            } else if (before.is(Blocks.SUSPICIOUS_SAND) || before.is(Blocks.SUSPICIOUS_GRAVEL)) {
                var plain = before.is(Blocks.SUSPICIOUS_SAND) ? Blocks.SAND : Blocks.GRAVEL;
                if (!state.is(before.getBlock()) && !state.is(plain)) return "cancel";
            } else if (before.is(Blocks.COMPOSTER)) {
                if (!state.is(Blocks.COMPOSTER)) return "cancel";
            } else if (before.is(Blocks.CAKE) || before.is(BlockTags.CANDLE_CAKES)) {
                var bites = net.minecraft.world.level.block.CakeBlock.BITES;
                int n = before.is(Blocks.CAKE) ? before.getValue(bites) : 0;
                var eaten = n == 6 ? Blocks.AIR.defaultBlockState()
                    : Blocks.CAKE.defaultBlockState().setValue(bites, n + 1);
                if (state != eaten && !(n == 0 && before.is(Blocks.CAKE)
                    && state.is(BlockTags.CANDLE_CAKES) && state == state.getBlock().defaultBlockState())) {
                    return "cancel";
                }
            } else if (before.is(Blocks.POWDER_SNOW)) {
                if (!state.is(Blocks.AIR)) return "cancel";
            } else if (!(before.is(BlockTags.CONVERTIBLE_TO_MUD) && state.is(Blocks.MUD))
                && !GardenEvents.picked(before, state) && !copperChange(before, state)) return "cancel";
        } else if (actor instanceof org.bukkit.entity.LightningStrike) {
            if (!(before.getBlock() instanceof net.minecraft.world.level.block.WeatheringCopper)
                || (state != net.minecraft.world.level.block.WeatheringCopper.getFirst(before)
                && state != net.minecraft.world.level.block.WeatheringCopper.getPrevious(before).orElse(null))) return "cancel";
        } else if (before.is(Blocks.TNT)) {
            if (!(actor instanceof org.bukkit.entity.Projectile)
                || state != before.getFluidState().createLegacyBlock()) return "cancel";
        } else if (before.is(Blocks.DECORATED_POT)) {
            if (!(actor instanceof org.bukkit.entity.Projectile shot)
                || shot.getShooter() != null && !(shot.getShooter() instanceof Player)
                || state != before.getFluidState().createLegacyBlock()) return "cancel";
        } else if (before.is(BlockTags.FIRE)) {
            if (state != before.getFluidState().createLegacyBlock()) return "cancel";
        } else if (AbstractCandleBlock.isLit(before) || CampfireBlock.isLitCampfire(before)) {
            if (state != before.setValue(BlockStateProperties.LIT, false)) return "cancel";
        } else return "cancel";
        var event = new EntityChangeBlockEvent(actor, block, state.asBlockData());
        event.setCancelled(cancelled != 0);
        host.manager.callEvent(event);
        return event.isCancelled() ? "cancel" : "allow";
    }

    static String egg(LiveHost host, ByteBuffer input) {
        var level = LiveHost.captured(host);
        var world = level.world;
        int x = input.getInt(), y = input.getInt(), z = input.getInt(), id = input.getInt();
        int previous = input.get();
        if (world.getEnvironment() != org.bukkit.World.Environment.THE_END || (previous & ~1) != 0
            || !host.owns(world, x >> 4, z >> 4) || y < world.getMinHeight() || y >= world.getMaxHeight()
            || id != Block.getId(Blocks.DRAGON_EGG.defaultBlockState())) return "cancel";
        // The native fight has finished. Its previous-kill flag is not
        // advanced until after the proposed egg state has been considered.
        var battle = RustWorld.adapter(org.bukkit.boss.DragonBattle.class, (proxy, method, args) ->
            switch (method.getName()) {
                case "hasBeenPreviouslyKilled" -> previous == 1;
                case "getEnderDragon" -> null;
                default -> throw new UnsupportedOperationException(method.toString());
            });
        var block = world.getBlockAt(x, y, z);
        var snapshot = level.snapshot(block, Blocks.DRAGON_EGG.defaultBlockState(), true);
        var event = new io.papermc.paper.event.block.DragonEggFormEvent(block, snapshot, battle);
        event.setCancelled(previous == 1);
        host.manager.callEvent(event);
        if (event.isCancelled()) return "cancel";
        return "state " + Block.getId(((CraftBlockData) snapshot.getBlockData()).getState());
    }

    static String dispatch(LiveHost host, Player player, byte[] data, int length, boolean forming) {
        boolean byMob = length == LENGTH + Integer.BYTES + MobSnapshot.LENGTH;
        if (data.length < length || byMob && (player != null || !forming) || !byMob && length != LENGTH)
            throw new IllegalArgumentException("Malformed environment event");
        var level = LiveHost.captured(host);
        var world = level.world;
        if (player != null && (!forming || player.getWorld() != world || !host.ownsEntity(player))) {
            return "cancel";
        }
        var input = ByteBuffer.wrap(data, 0, length);
        int x = input.getInt(), y = input.getInt(), z = input.getInt(), proposed = input.getInt();
        if (!host.owns(world, x >> 4, z >> 4) || y < world.getMinHeight() || y >= world.getMaxHeight()) return "cancel";
        var block = world.getBlockAt(x, y, z);
        if (!forming && proposed == -1) {
            var before = block.getType();
            var event = new LeavesDecayEvent(block);
            host.manager.callEvent(event);
            return event.isCancelled() || block.getType() != before ? "cancel" : "allow";
        }
        var state = Block.stateById(proposed);
        if (Block.getId(state) != proposed) return "cancel";
        if (player != null
            && !(state == Blocks.FROSTED_ICE.defaultBlockState() && block.getType() == Material.WATER)
            && !(state == Blocks.WITHER_ROSE.defaultBlockState() && block.getType().isAir())) {
            return "cancel";
        }
        var snapshot = level.snapshot(block, state, true);
        if (byMob) {
            if (MobSnapshot.current.get() != null) return "cancel";
            var actor = new net.minecraft.network.FriendlyByteBuf(io.netty.buffer.Unpooled.wrappedBuffer(data, LENGTH, length - LENGTH));
            try {
                var mob = MobSnapshot.read(host, actor.readInt(), actor, 0, null, null, world);
                if (!(state.is(Blocks.SNOW) && mob instanceof org.bukkit.entity.Snowman && !mob.isDead())
                    && !(state.is(Blocks.WITHER_ROSE) && mob.isDead())) return "cancel";
                MobSnapshot.current.set(mob);
                var event = new EntityBlockFormEvent(mob, block, snapshot);
                host.manager.callEvent(event);
                if (event.isCancelled()) return "cancel";
                return "state " + Block.getId(((CraftBlockData) snapshot.getBlockData()).getState());
            } finally {
                MobSnapshot.current.remove();
                actor.release();
            }
        }
        if (forming) {
            var event = player != null ? new EntityBlockFormEvent(player, block, snapshot)
                : block.getType() == Material.TURTLE_EGG && state.is(Blocks.TURTLE_EGG)
                    ? new org.bukkit.event.block.BlockGrowEvent(block, snapshot)
                    : new BlockFormEvent(block, snapshot);
            host.manager.callEvent(event);
            if (event.isCancelled()) return "cancel";
            return "state " + Block.getId(((CraftBlockData) snapshot.getBlockData()).getState());
        }
        var event = new BlockFadeEvent(block, snapshot);
        host.manager.callEvent(event);
        return event.isCancelled() ? "cancel" : "allow";
    }
}
