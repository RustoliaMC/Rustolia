import io.netty.buffer.Unpooled;
import io.netty.handler.codec.DecoderException;
import net.minecraft.core.Direction;
import net.minecraft.network.RegistryFriendlyByteBuf;
import net.minecraft.world.item.BlockItem;
import net.minecraft.world.item.ItemStack;
import net.minecraft.world.level.block.SelectableSlotContainer;
import org.bukkit.Material;
import org.bukkit.block.Block;
import org.bukkit.block.ChiseledBookshelf;
import org.bukkit.block.data.Directional;
import org.bukkit.craftbukkit.CraftRegistry;
import org.bukkit.craftbukkit.block.CraftBlock;
import org.bukkit.craftbukkit.inventory.CraftItemStack;
import org.bukkit.entity.Player;
import org.bukkit.event.Event.Result;
import org.bukkit.event.block.Action;
import org.bukkit.event.player.PlayerInteractEvent;
import org.bukkit.inventory.ChiseledBookshelfInventory;
import org.bukkit.inventory.DecoratedPotInventory;
import org.bukkit.inventory.EquipmentSlot;
import org.bukkit.util.Vector;

/** ServerPlayerGameMode.useItemOn before either the block or the item acts. */
final class InteractEvents {
    private record Target(Block block, ChiseledBookshelfInventory shelf, DecoratedPotInventory pot,
                          org.bukkit.block.Crafter crafter, BeaconEvents.Snapshot beacon,
                          org.bukkit.inventory.ShelfInventory woodenShelf, org.bukkit.block.Campfire campfire) {}
    private static final ThreadLocal<Target> current = new ThreadLocal<>();

    static boolean validLength(int length) {
        return length >= 3 * Integer.BYTES + 3 + 3 * Double.BYTES + 1 && length <= HopperEvents.MAX_BYTES;
    }

    static boolean captures(Block block) {
        var target = current.get();
        return target != null && target.block.getWorld() == block.getWorld()
            && target.block.getX() == block.getX() && target.block.getY() == block.getY()
            && target.block.getZ() == block.getZ();
    }

    static org.bukkit.block.Shelf woodenShelf(Block block) {
        if (!captures(block) || current.get().woodenShelf == null) return null;
        return current.get().woodenShelf.getHolder();
    }

    static ChiseledBookshelf shelf(Block block) {
        if (!captures(block) || current.get().shelf == null) return null;
        return current.get().shelf.getHolder();
    }

    static org.bukkit.block.Campfire campfire(Block block) {
        return captures(block) ? current.get().campfire : null;
    }

    static org.bukkit.block.Crafter crafter(Block block) {
        return captures(block) ? current.get().crafter : null;
    }

    static BeaconEvents.Snapshot beacon(Block block) {
        return captures(block) ? current.get().beacon : null;
    }

    static org.bukkit.block.DecoratedPot pot(Block block) {
        if (!captures(block) || current.get().pot == null) return null;
        return current.get().pot.getHolder();
    }

    // CraftChiseledBookshelf.getSlot projects the hit onto the facing side.
    static int slot(Block block, Vector point) {
        return slot((Directional) block.getBlockData(), point);
    }

    static int slot(Directional data, Vector point) {
        double x = switch (data.getFacing()) {
            case NORTH -> 1 - point.getX();
            case SOUTH -> point.getX();
            case WEST -> point.getZ();
            case EAST -> 1 - point.getZ();
            default -> Double.NaN;
        };
        if (!Double.isFinite(x)) return -1;
        return SelectableSlotContainer.getSection((float) x, 3)
            + 3 * SelectableSlotContainer.getSection(1F - (float) point.getY(), 2);
    }

    static String dispatch(LiveHost host, Player player, byte[] data, int length) {
        if (!validLength(length) || data.length < length || current.get() != null
            || !host.ownsEntity(player)) return "cancel";
        var input = new RegistryFriendlyByteBuf(Unpooled.wrappedBuffer(data, 0, length),
            CraftRegistry.getMinecraftRegistry());
        try {
            var world = player.getWorld();
            int x = input.readInt(), y = input.readInt(), z = input.readInt();
            int face = input.readUnsignedByte(), hand = input.readUnsignedByte(), flags = input.readUnsignedByte();
            if (face > 6 || hand > 1 || flags > 7 || y < world.getMinHeight() || y >= world.getMaxHeight() || !host.owns(world, x >> 4, z >> 4)) return "cancel";
            var point = new Vector(input.readDouble(), input.readDouble(), input.readDouble());
            point.checkFinite();
            var block = world.getBlockAt(x, y, z);
            if (block == null || block.getWorld() != world || block.getX() != x
                || block.getY() != y || block.getZ() != z) return "cancel";
            var stack = ItemStack.OPTIONAL_STREAM_CODEC.decode(input);
            boolean bottle = stack.is(net.minecraft.world.item.Items.GLASS_BOTTLE);
            boolean air = face == 6;
            boolean usable = (flags & 4) != 0;
            if (usable && (air || stack.isEmpty())) return "cancel";
            if (air && !bottle) return "cancel";
            boolean hive = block.getType() == Material.BEE_NEST || block.getType() == Material.BEEHIVE;
            ChiseledBookshelfInventory shelf = null;
            org.bukkit.inventory.ShelfInventory woodenShelf = null;
            DecoratedPotInventory pot = null;
            org.bukkit.block.Crafter crafter = null;
            org.bukkit.block.Campfire campfire = null;
            BeaconEvents.Snapshot beacon = null;
            if (!air && block.getType() == Material.CHISELED_BOOKSHELF) {
                shelf = HopperEvents.shelf(block, input);
                if (shelf == null) return "cancel";
            } else if (!air && HopperEvents.isWoodenShelf(block)) {
                woodenShelf = HopperEvents.shelfInventory(block, input);
            } else if (!air && block.getType() == Material.DECORATED_POT) {
                pot = HopperEvents.pot(block, input);
                if (pot == null) return "cancel";
            } else if (!air && block.getType() == Material.CRAFTER) {
                crafter = HopperEvents.crafter(block, input);
                if (crafter == null) return "cancel";
            } else if (!air && CampfireEvents.matches(block)) {
                campfire = CampfireEvents.read(block, input);
            } else if (!air && block.getType() == Material.BEACON) {
                if (input.readableBytes() != 20) return "cancel";
                beacon = BeaconEvents.read(block, input.readSlice(20).nioBuffer());
            } else if (!usable && !bottle && !hive && !(stack.getItem() instanceof BlockItem)
                && block.getType() != Material.BELL && block.getType() != Material.VAULT
                && block.getType() != Material.JUKEBOX && block.getType() != Material.COMPOSTER && !GardenEvents.berries(block)
                && block.getType() != Material.CAKE && block.getType() != Material.CANDLE
                && !block.getType().name().endsWith("_CANDLE")
                && !block.getType().name().endsWith("CANDLE_CAKE")
                && block.getType() != Material.NOTE_BLOCK && block.getType() != Material.DAYLIGHT_DETECTOR
                && block.getType() != Material.POTENT_SULFUR && block.getType() != Material.TNT
                && !(block.getBlockData() instanceof org.bukkit.block.data.type.Bed)
                && !GardenEvents.isPot(block)
                && !((block.getType() == Material.SUSPICIOUS_SAND || block.getType() == Material.SUSPICIOUS_GRAVEL)
                    && stack.is(net.minecraft.world.item.Items.BRUSH))
                && !(block.getType() == Material.PUMPKIN && stack.is(net.minecraft.world.item.Items.SHEARS))
                && block.getType() != Material.RESPAWN_ANCHOR && block.getType() != Material.END_PORTAL_FRAME
                && !(stack.getItem() instanceof net.minecraft.world.item.MapItem && block.getType().name().endsWith("_BANNER"))
                && !(stack.getItem() instanceof net.minecraft.world.item.CushionItem)
                && !stack.is(net.minecraft.world.item.Items.PAINTING)
                && !stack.is(net.minecraft.world.item.Items.ITEM_FRAME)
                && !stack.is(net.minecraft.world.item.Items.GLOW_ITEM_FRAME)
                && !stack.is(net.minecraft.tags.ItemTags.BOATS)
                && !(block.getBlockData() instanceof org.bukkit.block.data.Rail
                    && (stack.is(net.minecraft.world.item.Items.MINECART) || stack.is(net.minecraft.world.item.Items.CHEST_MINECART)
                        || stack.is(net.minecraft.world.item.Items.HOPPER_MINECART)
                        || stack.is(net.minecraft.world.item.Items.TNT_MINECART)
                        || stack.is(net.minecraft.world.item.Items.FURNACE_MINECART)))
                && !((block.getType() == Material.OBSIDIAN || block.getType() == Material.BEDROCK)
                    && stack.is(net.minecraft.world.item.Items.END_CRYSTAL))) return "cancel";
            if (input.isReadable()) return "cancel";
            var event = new PlayerInteractEvent(player, air ? Action.RIGHT_CLICK_AIR : Action.RIGHT_CLICK_BLOCK,
                stack.isEmpty() ? null : CraftItemStack.asBukkitCopy(stack), air ? null : block,
                CraftBlock.notchToBlockFace(air ? Direction.SOUTH : Direction.from3DDataValue(face)),
                hand == 0 ? EquipmentSlot.HAND : EquipmentSlot.OFF_HAND, air ? null : point);
            // A water cauldron handles the bottle itself and dispatches the level-change event.
            boolean bottlePass = bottle && !air && !hive && block.getType() != Material.WATER_CAULDRON
                && pot == null && crafter == null && beacon == null && woodenShelf == null && campfire == null;
            if ((flags & 1) != 0 || bottlePass) event.setUseInteractedBlock(Result.DENY);
            if ((flags & 2) != 0) event.setUseItemInHand(Result.DENY);
            if (!air) current.set(new Target(block, shelf, pot, crafter, beacon, woodenShelf, campfire));
            host.manager.callEvent(event);
            // Abort when a listener edits the detached held stack.
            if (!stack.isEmpty() && ItemChanges.encode(stack, event.getItem()) != 0) return "cancel";
            var itemUse = event.useItemInHand();
            if (event.useInteractedBlock() == Result.DENY) {
                // Placement after a block veto requires explicit item use.
                return itemUse == Result.DENY
                    || (itemUse == Result.DEFAULT && stack.getItem() instanceof BlockItem)
                    ? "cancel" : "block";
            }
            return itemUse == Result.DENY ? "item" : "allow";
        } catch (IndexOutOfBoundsException | IllegalArgumentException | DecoderException malformed) {
            return "cancel";
        } finally {
            current.remove();
            input.release();
        }
    }

    static String air(LiveHost host, Player player, byte[] data, int length) {
        if (length < 2 || length > HopperEvents.MAX_BYTES || current.get() != null
            || !host.ownsEntity(player)) return "cancel";
        var input = new RegistryFriendlyByteBuf(Unpooled.wrappedBuffer(data, 0, length),
            CraftRegistry.getMinecraftRegistry());
        try {
            int hand = input.readUnsignedByte();
            var stack = ItemStack.OPTIONAL_STREAM_CODEC.decode(input);
            if (hand > 1 || stack.isEmpty() || input.isReadable()) return "cancel";
            var event = new PlayerInteractEvent(player, Action.RIGHT_CLICK_AIR,
                CraftItemStack.asBukkitCopy(stack), null, CraftBlock.notchToBlockFace(Direction.SOUTH),
                hand == 0 ? EquipmentSlot.HAND : EquipmentSlot.OFF_HAND, null);
            host.manager.callEvent(event);
            return event.useItemInHand() == Result.DENY || ItemChanges.encode(stack, event.getItem()) != 0
                ? "cancel" : "allow";
        } catch (IndexOutOfBoundsException | IllegalArgumentException | DecoderException malformed) {
            return "cancel";
        } finally {
            input.release();
        }
    }

    static String placement(LiveHost host, Player player, byte[] data, int length) {
        if (current.get() != null || !host.ownsEntity(player)) return "cancel";
        var input = new RegistryFriendlyByteBuf(Unpooled.wrappedBuffer(data, 0, length),
            CraftRegistry.getMinecraftRegistry());
        try {
            int x = input.readInt(), y = input.readInt(), z = input.readInt();
            int ax = input.readInt(), ay = input.readInt(), az = input.readInt();
            int previous = input.readInt(), hand = input.readUnsignedByte();
            var world = player.getWorld();
            if (hand > 1 || y < world.getMinHeight() || y >= world.getMaxHeight()
                || !host.owns(world, x >> 4, z >> 4) || !host.owns(world, ax >> 4, az >> 4)) return "cancel";
            var stack = ItemStack.OPTIONAL_STREAM_CODEC.decode(input);
            if (stack.isEmpty() || input.isReadable()) return "cancel";
            return BlockEvents.dispatch(host.manager, world, player, new net.minecraft.core.BlockPos(x, y, z),
                net.minecraft.world.level.block.Block.stateById(previous),
                new net.minecraft.core.BlockPos(ax, ay, az), stack,
                hand == 1 ? EquipmentSlot.OFF_HAND : EquipmentSlot.HAND) == 0 ? "allow" : "cancel";
        } catch (IndexOutOfBoundsException | IllegalArgumentException | DecoderException malformed) {
            return "cancel";
        } finally {
            input.release();
        }
    }

    static String stopUsing(LiveHost host, Player player, byte[] data, int length) {
        if (length <= Integer.BYTES || length > HopperEvents.MAX_BYTES || current.get() != null
            || !host.ownsEntity(player)) return "cancel";
        var input = new RegistryFriendlyByteBuf(Unpooled.wrappedBuffer(data, 0, length),
            CraftRegistry.getMinecraftRegistry());
        try {
            int elapsed = input.readInt();
            var stack = ItemStack.OPTIONAL_STREAM_CODEC.decode(input);
            if (elapsed < 0 || stack.isEmpty() || input.isReadable()) return "cancel";
            host.manager.callEvent(new io.papermc.paper.event.player.PlayerStopUsingItemEvent(
                player, CraftItemStack.asBukkitCopy(stack), elapsed));
            return "allow";
        } catch (IndexOutOfBoundsException | IllegalArgumentException | DecoderException malformed) {
            return "cancel";
        } finally {
            input.release();
        }
    }

    static String shear(LiveHost host, Player player, byte[] data, int length) {
        if (current.get() != null || !host.ownsEntity(player)) return "cancel";
        var input = new RegistryFriendlyByteBuf(Unpooled.wrappedBuffer(data, 0, length),
            CraftRegistry.getMinecraftRegistry());
        try {
            int x = input.readInt(), y = input.readInt(), z = input.readInt(), hand = input.readUnsignedByte();
            var world = player.getWorld();
            if (hand > 1 || y < world.getMinHeight() || y >= world.getMaxHeight()
                || !host.owns(world, x >> 4, z >> 4)) return "cancel";
            var block = world.getBlockAt(x, y, z);
            boolean pumpkin = block.getType() == Material.PUMPKIN;
            if (!pumpkin && ((block.getType() != Material.BEE_NEST && block.getType() != Material.BEEHIVE)
                || !(block.getBlockData() instanceof org.bukkit.block.data.type.Beehive hive)
                || hive.getHoneyLevel() != 5)) return "cancel";
            var tool = ItemStack.STREAM_CODEC.decode(input);
            var loot = ItemStack.STREAM_CODEC.decode(input);
            if (input.isReadable() || !tool.is(net.minecraft.world.item.Items.SHEARS) || tool.getCount() != 1
                || !loot.is(pumpkin ? net.minecraft.world.item.Items.PUMPKIN_SEEDS : net.minecraft.world.item.Items.HONEYCOMB)
                || loot.getCount() != (pumpkin ? 4 : 3)) return "cancel";
            var drops = new java.util.ArrayList<org.bukkit.inventory.ItemStack>();
            drops.add(CraftItemStack.asBukkitCopy(loot));
            var event = new io.papermc.paper.event.block.PlayerShearBlockEvent(
                player, block, CraftItemStack.asBukkitCopy(tool),
                hand == 0 ? EquipmentSlot.HAND : EquipmentSlot.OFF_HAND, drops);
            current.set(new Target(block, null, null, null, null, null, null));
            host.manager.callEvent(event);
            if (event.isCancelled() || ItemChanges.encode(tool, event.getItem()) != 0
                || event.getDrops().size() > 64) return "cancel";
            var out = new StringBuilder("drops");
            for (var drop : event.getDrops()) {
                if (drop == null || drop.isEmpty()) continue;
                long encoded = ItemChanges.encode(ItemStack.EMPTY, drop);
                if (encoded < 256) return "cancel";
                out.append(' ').append(encoded);
            }
            return out.toString();
        } catch (IndexOutOfBoundsException | IllegalArgumentException | DecoderException malformed) {
            return "cancel";
        } finally {
            current.remove();
            input.release();
        }
    }
}
