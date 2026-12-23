import io.netty.buffer.Unpooled;
import io.netty.handler.codec.DecoderException;
import io.papermc.paper.event.inventory.PaperInventoryMoveItemEvent;
import io.papermc.paper.event.inventory.PaperPrepareHopperTransferEvent;
import io.papermc.paper.event.inventory.PrepareHopperTransferEvent;
import java.util.Arrays;
import java.util.Collections;
import net.minecraft.network.RegistryFriendlyByteBuf;
import net.minecraft.world.SimpleContainer;
import net.minecraft.world.item.ItemStack;
import org.bukkit.Location;
import org.bukkit.Material;
import org.bukkit.block.Block;
import org.bukkit.block.DecoratedPot;
import org.bukkit.block.DoubleChest;
import org.bukkit.craftbukkit.CraftRegistry;
import org.bukkit.craftbukkit.inventory.CraftInventory;
import org.bukkit.craftbukkit.inventory.CraftItemStack;
import org.bukkit.event.inventory.HopperInventorySearchEvent;
import org.bukkit.event.inventory.InventoryPickupItemEvent;
import org.bukkit.event.inventory.InventoryType;
import org.bukkit.inventory.BrewerInventory;
import org.bukkit.inventory.ChiseledBookshelfInventory;
import org.bukkit.inventory.DecoratedPotInventory;
import org.bukkit.inventory.DoubleChestInventory;
import org.bukkit.inventory.FurnaceInventory;
import org.bukkit.inventory.Inventory;
import org.bukkit.inventory.InventoryHolder;
import org.bukkit.inventory.JukeboxInventory;
import org.bukkit.inventory.LecternInventory;

/** Detached inventory views of one staged move. The source mirror and the
 * explicit setItem proposal are separate decisions in HopperBlockEntity. */
final class HopperEvents {
    static final int MAX_BYTES = 256 * 1024;

    static final ThreadLocal<org.bukkit.entity.Item> current = new ThreadLocal<>();
    // A hopper cart can also pull from a moving chest.
    private record Vehicles(Inventory from, Inventory to) {}
    private static final ThreadLocal<Vehicles> vehicles = new ThreadLocal<>();

    static boolean owns(Object actor) {
        var pair = vehicles.get();
        return pair != null && (pair.from != null && pair.from.getHolder() == actor
            || pair.to != null && pair.to.getHolder() == actor);
    }

    static Inventory inventory(Object actor) {
        if (!owns(actor)) throw new UnsupportedOperationException("Vehicle inventory unavailable outside the transfer");
        var pair = vehicles.get();
        return pair.from != null && pair.from.getHolder() == actor ? pair.from : pair.to;
    }

    private static void deliver(LiveHost host, org.bukkit.event.Event event, Inventory from, Inventory to) {
        if (from == null && to == null) {
            host.manager.callEvent(event);
            return;
        }
        if (vehicles.get() != null) throw new IllegalStateException("Nested vehicle transfer");
        vehicles.set(new Vehicles(from, to));
        try {
            host.manager.callEvent(event);
        } finally {
            vehicles.remove();
        }
    }

    static String pickup(LiveHost host, byte[] data, int length) {
        if (length <= 0 || length > MAX_BYTES || data.length < length || current.get() != null) return "cancel";
        var bytes = new RegistryFriendlyByteBuf(Unpooled.wrappedBuffer(data, 0, length),
            CraftRegistry.getMinecraftRegistry());
        try {
            var hopper = read(host, bytes);
            if (hopper == null || hopper.type != InventoryType.HOPPER) return "cancel";
            var world = LiveHost.captured(host).world;
            var item = new GroundItemView(bytes, world, true);
            var at = item.view.getLocation();
            at.checkFinite();
            if (bytes.isReadable() || !host.owns(world, at.getBlockX() >> 4, at.getBlockZ() >> 4)) return "cancel";
            if (InventoryPickupItemEvent.getHandlerList().getRegisteredListeners().length == 0) return "allow";
            var event = new InventoryPickupItemEvent(hopper.view(), item.view);
            current.set(item.view);
            deliver(host, event, null, hopper.vehicle == null ? null : event.getInventory());
            // Only cancellation is supported. Do not collect the original
            // stack if the plugin tried to change the detached item.
            return !event.isCancelled() && item.change() == 0 ? "allow" : "cancel";
        } catch (IndexOutOfBoundsException | IllegalArgumentException | IllegalStateException | DecoderException malformed) {
            return "cancel";
        } finally {
            current.remove();
            bytes.release();
        }
    }

    static String search(LiveHost host, byte[] data, int length) {
        if (length < 26 || length > MAX_BYTES || data.length < length || BoatEvents.current.get() != null)
            return "empty";
        if (HopperInventorySearchEvent.getHandlerList().getRegisteredListeners().length == 0)
            return "original";
        var bytes = new RegistryFriendlyByteBuf(Unpooled.wrappedBuffer(data, 0, length),
            CraftRegistry.getMinecraftRegistry());
        try {
            int push = bytes.readUnsignedByte();
            var hopper = block(host, bytes);
            var search = block(host, bytes);
            int present = bytes.readUnsignedByte();
            if (push > 1 || hopper == null || search == null || present > 1) return "empty";
            var snapshot = present == 0 ? null : read(host, bytes);
            if (bytes.isReadable() || present == 1 && snapshot == null) return "empty";
            var selected = snapshot == null ? null : snapshot.view();
            var event = new HopperInventorySearchEvent(selected,
                push == 1 ? HopperInventorySearchEvent.ContainerType.DESTINATION
                    : HopperInventorySearchEvent.ContainerType.SOURCE,
                hopper, search);
            var vehicle = snapshot != null && snapshot.vehicle != null ? selected : null;
            deliver(host, event, push == 1 ? null : vehicle, push == 1 ? vehicle : null);
            return searchSelection(host, selected, event.getInventory());
        } catch (IndexOutOfBoundsException | IllegalArgumentException | IllegalStateException
                 | DecoderException | UnsupportedOperationException malformed) {
            return "empty";
        } finally {
            bytes.release();
        }
    }

    private static String searchSelection(LiveHost host, Inventory original, Inventory selected) {
        if (selected == null) return "empty";
        if (selected == original) return "original";
        var world = LiveHost.captured(host).world;
        var holder = selected.getHolder();
        if (holder instanceof org.bukkit.entity.Vehicle vehicle) {
            var at = vehicle.getLocation();
            if (at.getWorld() == world && host.owns(world, at.getBlockX() >> 4, at.getBlockZ() >> 4))
                return "vehicle:" + vehicle.getEntityId() + ":" + vehicle.getUniqueId();
            return "empty";
        }
        if (holder instanceof DoubleChest chest) holder = chest.getLeftSide();
        Block at = null;
        if (holder instanceof org.bukkit.block.BlockState state) {
            if (state.isPlaced()) at = state.getBlock();
        } else if (holder instanceof org.bukkit.inventory.BlockInventoryHolder container) {
            at = container.getBlock();
        }
        if (at == null || at.getWorld() != world
            || !host.owns(world, at.getX() >> 4, at.getZ() >> 4)) return "empty";
        return "block:" + at.getX() + ":" + at.getY() + ":" + at.getZ();
    }

    static String prepare(LiveHost host, byte[] data, int length) {
        if (length <= 0 || length > MAX_BYTES || data.length < length || BoatEvents.current.get() != null)
            return "cancel";
        if (PrepareHopperTransferEvent.getHandlerList().getRegisteredListeners().length == 0)
            return "0";
        var bytes = new RegistryFriendlyByteBuf(Unpooled.wrappedBuffer(data, 0, length),
            CraftRegistry.getMinecraftRegistry());
        try {
            int push = bytes.readUnsignedByte();
            var from = read(host, bytes);
            var to = read(host, bytes);
            if (push > 1 || from == null || to == null || bytes.isReadable()
                || (push == 1 ? from : to).type != InventoryType.HOPPER) return "cancel";
            var source = from.view();
            var destination = to.view();
            var event = new PaperPrepareHopperTransferEvent(source, destination, push == 1);
            deliver(host, event, from.vehicle == null ? null : source,
                to.vehicle == null ? null : destination);
            return Long.toUnsignedString(event.getDisallowedSlots());
        } catch (IndexOutOfBoundsException | IllegalArgumentException | IllegalStateException | DecoderException malformed) {
            return "cancel";
        } finally {
            bytes.release();
        }
    }

    static String dispatch(LiveHost host, byte[] data, int length) {
        if (length <= 0 || length > MAX_BYTES || data.length < length || BoatEvents.current.get() != null)
            return "cancel";
        var bytes = new RegistryFriendlyByteBuf(Unpooled.wrappedBuffer(data, 0, length),
            CraftRegistry.getMinecraftRegistry());
        try {
            int push = bytes.readUnsignedByte(), slot = bytes.readUnsignedByte();
            var from = read(host, bytes);
            if (push > 1 || from == null || slot >= from.slots.length) return "cancel";
            var to = read(host, bytes);
            if (push == 1 && from.type == InventoryType.CRAFTER && to != null) {
                var output = ItemStack.OPTIONAL_STREAM_CODEC.decode(bytes);
                if (output.isEmpty() || bytes.isReadable()) return "cancel";
                var destination = to.view();
                var event = new org.bukkit.event.inventory.InventoryMoveItemEvent(
                    from.view(), CraftItemStack.asBukkitCopy(output), destination, true);
                deliver(host, event, null, to.vehicle == null ? null : destination);
                // A cancelled move still ejects the proposed result into
                // the world. The ingredient inventory remains untouched.
                long changed = ItemChanges.encode(output, event.getItem());
                if (changed == 0) return event.isCancelled() ? "cancel" : "allow";
                if (changed < 256) return "cancel";
                return (event.isCancelled() ? "eject " : "replace ") + changed;
            }
            if (push == 1 && from.type == InventoryType.DROPPER && to != null && !bytes.isReadable()) {
                // The move item is a copy. Editing it through the getter can
                // change the insertion, but cannot retype the source stack.
                if (from.slots[slot].isEmpty()) return "cancel";
                var original = from.slots[slot].copyWithCount(1);
                var moved = CraftItemStack.asBukkitCopy(original);
                var destination = to.view();
                var event = new org.bukkit.event.inventory.InventoryMoveItemEvent(from.view(), moved, destination, true);
                deliver(host, event, null, to.vehicle == null ? null : destination);
                if (event.isCancelled()) return "cancel";
                long mirror = ItemChanges.encode(original, moved);
                long change = ItemChanges.encode(CraftItemStack.asNMSCopy(moved), event.getItem());
                if (!valid(mirror) || !valid(change)) return "cancel";
                if (mirror != 0) return "mirror " + mirror + " " + change + " false";
                return change == 0 ? "allow" : "replace " + change;
            }
            if (to == null || bytes.isReadable()
                || (push == 1 ? from : to).type != InventoryType.HOPPER) return "cancel";
            var item = from.slots[slot];
            if (item.isEmpty() || item.getCount() > item.getMaxStackSize()) return "cancel";
            var original = item.copy();
            var source = from.view();
            var destination = to.view();
            var event = new PaperInventoryMoveItemEvent(source, CraftItemStack.asBukkitMirror(item), destination, push == 1);
            deliver(host, event, from.vehicle == null ? null : source,
                to.vehicle == null ? null : destination);
            // getItem().setType mutates the original source stack, even if
            // the listener then cancels or substitutes a different transfer.
            String mirror = ItemChanges.changedStack(original, item);
            String change = event.calledSetItem && !event.isCancelled()
                ? ItemChanges.consume(item, event.getItem()) : "0";
            if (mirror == null || change == null) return "cancel";
            if (!mirror.equals("0")) return "mirror " + mirror + " " + change + " " + event.isCancelled();
            if (event.isCancelled()) return "cancel";
            // Reading getItem itself changes Paper's per-direction skip flag.
            if (!event.calledGetItem && !event.calledSetItem) return "skip";
            return change.equals("0") ? "allow" : "replace " + change;
        } catch (IndexOutOfBoundsException | IllegalArgumentException | DecoderException malformed) {
            return "cancel";
        } finally {
            bytes.release();
        }
    }

    static String dispense(LiveHost host, byte[] data, int length) {
        if (length < 13 || length > MAX_BYTES || data.length < length) return "cancel";
        var input = new RegistryFriendlyByteBuf(Unpooled.wrappedBuffer(data, 0, length),
            CraftRegistry.getMinecraftRegistry());
        try {
            var block = block(host, input);
            if (block == null) return "cancel";
            int phase = input.readUnsignedByte();
            if (phase == 4) {
                int buildable = input.readUnsignedByte(), id = input.readInt();
                var state = net.minecraft.world.level.block.Block.stateById(id);
                if (input.isReadable() || buildable > 1 || net.minecraft.world.level.block.Block.getId(state) != id
                    || !(state.getBlock() instanceof net.minecraft.world.level.block.ShulkerBoxBlock)) return "cancel";
                var check = new org.bukkit.event.block.BlockCanBuildEvent(block, null, state.asBlockData(),
                    buildable == 1, org.bukkit.inventory.EquipmentSlot.HAND);
                host.manager.callEvent(check);
                return check.isBuildable() ? "allow" : "cancel";
            }
            if (phase == 7) {
                var holder = net.minecraft.core.registries.BuiltInRegistries.ENTITY_TYPE.get(input.readInt());
                if (input.isReadable() || holder.isEmpty()) return "cancel";
                var type = host.entityTypes.toBukkit(holder.get().value());
                if (!type.isAlive()) return "cancel";
                // EntityType.spawn selects DISPENSE_EGG only for the item-stack overload.
                var reason = type == org.bukkit.entity.EntityType.ARMOR_STAND
                    ? org.bukkit.event.entity.CreatureSpawnEvent.SpawnReason.DEFAULT
                    : org.bukkit.event.entity.CreatureSpawnEvent.SpawnReason.DISPENSE_EGG;
                var before = new com.destroystokyo.paper.event.entity.PreCreatureSpawnEvent(block.getLocation(), type, reason);
                host.manager.callEvent(before);
                return before.isCancelled() ? "cancel" : "allow";
            }
            if (block.getType() != Material.DROPPER && block.getType() != Material.DISPENSER) return "cancel";
            if (phase == 0 && !input.isReadable()) {
                var failed = new io.papermc.paper.event.block.BlockFailedDispenseEvent(block);
                host.manager.callEvent(failed);
                return failed.shouldPlayEffect() ? "allow" : "cancel";
            }
            if (phase == 1) {
                int slot = input.readUnsignedByte();
                var original = ItemStack.STREAM_CODEC.decode(input);
                if (slot >= 9 || original.isEmpty() || input.isReadable()) return "cancel";
                var before = new io.papermc.paper.event.block.BlockPreDispenseEvent(
                    block, CraftItemStack.asBukkitCopy(original), slot);
                host.manager.callEvent(before);
                return before.isCancelled() || ItemChanges.encode(original, before.getItemStack()) != 0
                    ? "cancel" : "allow";
            }
            if (phase == 3) return target(host, block, input);
            if (phase == 6) {
                if (block.getType() != Material.DISPENSER) return "cancel";
                return LaunchEvents.dispense(host, block, input);
            }
            if (phase == 9) {
                if (block.getType() != Material.DISPENSER) return "cancel";
                return equip(host, block, input);
            }
            if (phase == 8) {
                if (block.getType() != Material.DISPENSER) return "cancel";
                return StandEvents.dispense(host, block.getWorld(), input);
            }
            if (phase != 2 && phase != 5) return "cancel";
            var velocity = new org.bukkit.util.Vector(input.readDouble(), input.readDouble(), input.readDouble());
            velocity.checkFinite();
            var item = ItemStack.STREAM_CODEC.decode(input);
            if (input.isReadable() || item.getCount() != 1) return "cancel";
            if (phase == 5) {
                if (block.getType() != Material.DISPENSER || !(item.getItem() instanceof net.minecraft.world.item.MinecartItem
                    || item.getItem() instanceof net.minecraft.world.item.BoatItem)) return "cancel";
                return placement(host, block, item, velocity);
            }
            var event = new org.bukkit.event.block.BlockDispenseEvent(block, CraftItemStack.asBukkitCopy(item), velocity);
            host.manager.callEvent(event);
            if (event.isCancelled()) return "cancel";
            var motion = event.getVelocity();
            motion.checkFinite();
            long change = ItemChanges.encode(item, event.getItem());
            if (!valid(change)) return "cancel";
            return "dispense " + change + " " + motion.getX() + " " + motion.getY() + " " + motion.getZ();
        } catch (IndexOutOfBoundsException | IllegalArgumentException | DecoderException malformed) {
            return "cancel";
        } finally {
            input.release();
        }
    }

    private static String placement(LiveHost host, Block block, ItemStack item, org.bukkit.util.Vector location) {
        var event = new org.bukkit.event.block.BlockDispenseEvent(block, CraftItemStack.asBukkitCopy(item), location.clone());
        host.manager.callEvent(event);
        if (event.isCancelled() || ItemChanges.encode(item, event.getItem()) != 0) return "cancel";
        var destination = event.getVelocity();
        destination.checkFinite();
        if (destination.getX() == location.getX() && destination.getY() == location.getY()
            && destination.getZ() == location.getZ()) return "allow";
        return "place " + destination.getX() + " " + destination.getY() + " " + destination.getZ();
    }

    private static String equip(LiveHost host, Block block, RegistryFriendlyByteBuf input) {
        if (MobSnapshot.current.get() != null || StandEvents.current.get() != null) return "cancel";
        var item = ItemStack.STREAM_CODEC.decode(input);
        int target = input.readUnsignedByte(), id = input.readInt();
        if (item.getCount() != 1 || id <= 0) return "cancel";
        var world = block.getWorld();
        try {
            org.bukkit.entity.LivingEntity actor = switch (target) {
                case 0 -> host.onlinePlayers().stream().filter(player -> player.getEntityId() == id
                    && host.ownsEntity(player) && player.getWorld() == world).findFirst().orElse(null);
                case 1 -> {
                    var mob = MobSnapshot.read(host, id, input, 0, null, null, world);
                    MobSnapshot.current.set(mob);
                    yield mob;
                }
                case 2 -> {
                    var stand = StandEvents.target(host, world, id, input);
                    StandEvents.current.set(stand);
                    yield stand;
                }
                default -> null;
            };
            if (actor == null || input.isReadable() || actor.isDead()) return "cancel";
            var event = new org.bukkit.event.block.BlockDispenseArmorEvent(block, CraftItemStack.asBukkitCopy(item), actor);
            host.manager.callEvent(event);
            if (event.isCancelled()) return "cancel";
            String change = ItemChanges.consume(item, event.getItem());
            if (change == null) return "cancel";
            return change.equals("0") ? "allow" : "equip " + change;
        } finally {
            StandEvents.current.remove();
            MobSnapshot.current.remove();
        }
    }

    private static boolean filledBucket(Material material) {
        return material == Material.WATER_BUCKET || material == Material.LAVA_BUCKET || material == Material.POWDER_SNOW_BUCKET;
    }

    private static String target(LiveHost host, Block block, RegistryFriendlyByteBuf input) {
        if (block.getType() != Material.DISPENSER) return "cancel";
        var facing = ((org.bukkit.block.data.Directional) block.getBlockData()).getFacing();
        int x = input.readInt(), y = input.readInt(), z = input.readInt();
        if (block.getX() + facing.getModX() != x || block.getY() + facing.getModY() != y
            || block.getZ() + facing.getModZ() != z || !host.owns(block.getWorld(), x >> 4, z >> 4)) return "cancel";
        var item = ItemStack.STREAM_CODEC.decode(input);
        if (input.isReadable() || item.getCount() != 1) return "cancel";
        var contents = CraftItemStack.asBukkitCopy(item);
        if (contents.getType() == Material.TNT)
            return placement(host, block, item, new org.bukkit.util.Vector(x + 0.5, y, z + 0.5));
        var target = new org.bukkit.util.Vector(x, y, z);
        var filled = filledBucket(contents.getType());
        boolean animal = item.getItem() instanceof net.minecraft.world.item.MobBucketItem;
        boolean shulker = item.getItem() instanceof net.minecraft.world.item.BlockItem box
            && box.getBlock() instanceof net.minecraft.world.level.block.ShulkerBoxBlock;
        boolean paper = switch (contents.getType()) {
            case BUCKET, BONE_MEAL, HONEYCOMB, GLOWSTONE, GLASS_BOTTLE, CARVED_PUMPKIN, FLINT_AND_STEEL -> true;
            case POTION -> item.getOrDefault(net.minecraft.core.component.DataComponents.POTION_CONTENTS,
                net.minecraft.world.item.alchemy.PotionContents.EMPTY).is(net.minecraft.world.item.alchemy.Potions.WATER);
            default -> false;
        };
        if (!filled && !animal && !shulker && !paper) return "cancel";
        org.bukkit.event.block.BlockDispenseEvent event = filled || animal || shulker
            ? new org.bukkit.event.block.BlockDispenseEvent(block, contents, target)
            : new io.papermc.paper.event.block.PaperBlockDispenseEvent(block, contents, target);
        host.manager.callEvent(event);
        if (event.isCancelled()) return "cancel";
        // The dispenser uses the original target position regardless of
        // changes to the event's velocity. Cross-handler reroutes are unsupported.
        long change = ItemChanges.encode(item, event.getItem());
        if (change == 0) return "allow";
        return filled && filledBucket(event.getItem().getType()) && valid(change) ? "target " + change : "cancel";
    }

    private static boolean valid(long change) {
        return valid(change, 1);
    }

    private static boolean valid(long change, int amount) {
        return change == 0 || (change >= 256 && (change & 255) == amount);
    }

    private static Block block(LiveHost host, RegistryFriendlyByteBuf bytes) {
        var world = LiveHost.captured(host).world;
        int x = bytes.readInt(), y = bytes.readInt(), z = bytes.readInt();
        if (y < world.getMinHeight() || y >= world.getMaxHeight() || !host.owns(world, x >> 4, z >> 4)) return null;
        var block = world.getBlockAt(x, y, z);
        return block != null && block.getWorld() == world && block.getX() == x
            && block.getY() == y && block.getZ() == z ? block : null;
    }

    static String copperSort(LiveHost host, byte[] data, int length) {
        if (MobSnapshot.current.get() != null) return "deny";
        var input = new RegistryFriendlyByteBuf(io.netty.buffer.Unpooled.wrappedBuffer(data, 0, length),
            org.bukkit.craftbukkit.CraftRegistry.getMinecraftRegistry());
        try {
            int validate = input.readUnsignedByte();
            var held = new java.util.concurrent.atomic.AtomicReference<ItemStack>();
            var mob = MobSnapshot.animal(host, input, name -> switch (name) {
                case "getMaxHealth" -> 12.0;
                case "getEquipment" -> MobSnapshot.equipment(MobSnapshot.current.get(),
                    org.bukkit.inventory.EquipmentSlot.HAND, held.get());
                case "getTarget" -> null;
                default -> throw new UnsupportedOperationException(name);
            });
            if (!(mob instanceof org.bukkit.entity.CopperGolem) || mob.isDead()) return "deny";
            held.set(ItemStack.OPTIONAL_STREAM_CODEC.decode(input));
            MobSnapshot.current.set(mob);
            if (validate == 1) {
                var at = block(host, input);
                if (at == null || input.isReadable()) return "deny";
                var event = new io.papermc.paper.event.entity.ItemTransportingEntityValidateTargetEvent(mob, at);
                host.manager.callEvent(event);
                return event.isAllowed() ? "allow" : "deny";
            }
            if (validate != 0 || held.get().isEmpty()) return "deny";
            var target = read(host, input);
            if (target == null || target.type() != InventoryType.CHEST || input.isReadable()) return "deny";
            var event = new io.papermc.paper.event.entity.ItemTransportingEntitySortEvent(mob,
                CraftItemStack.asBukkitCopy(held.get()), target.view());
            host.manager.callEvent(event);
            return switch (event.getResult()) {
                case ALLOW -> "allow";
                case DENY -> "deny";
                case DEFAULT -> "default";
            };
        } finally {
            MobSnapshot.current.remove();
            input.release();
        }
    }

    private static boolean chest(Block block) {
        return block.getType() == Material.CHEST || block.getType() == Material.TRAPPED_CHEST
            || ((org.bukkit.craftbukkit.block.data.CraftBlockData) block.getBlockData())
                .getState().is(net.minecraft.tags.BlockTags.COPPER_CHESTS);
    }

    static Inventory lootVehicle(LiveHost host, RegistryFriendlyByteBuf bytes) {
        var snapshot = read(host, bytes);
        return snapshot == null || snapshot.vehicle() == null ? null : snapshot.view();
    }

    static void deliverLoot(LiveHost host, org.bukkit.event.Event event, Inventory inventory) {
        var previous = vehicles.get();
        vehicles.set(new Vehicles(inventory, null));
        try {
            host.manager.callEvent(event);
        } finally {
            if (previous == null) vehicles.remove();
            else vehicles.set(previous);
        }
    }

    private static Snapshot read(LiveHost host, RegistryFriendlyByteBuf bytes) {
        int count = bytes.readUnsignedByte(), paired = bytes.readUnsignedByte();
        if (paired == 2) {
            int passengers = bytes.readUnsignedByte();
            if ((count != 27 && count != 5) || passengers > 1) return null;
            var actor = bytes.readSlice(Integer.BYTES + MobSnapshot.LENGTH + passengers * Integer.BYTES);
            var boat = BoatEvents.storage(host, actor.nioBuffer());
            if (boat == null || (count == 5) != (boat instanceof org.bukkit.entity.minecart.HopperMinecart)) return null;
            var slots = new ItemStack[count];
            for (int i = 0; i < count; i++) slots[i] = ItemStack.OPTIONAL_STREAM_CODEC.decode(bytes);
            return new Snapshot(null, null, count == 5 ? InventoryType.HOPPER : InventoryType.CHEST, slots, 0, boat, null);
        }
        var first = block(host, bytes);
        if (first == null || paired > 1) return null;
        var second = paired == 1 ? block(host, bytes) : null;
        if (paired == 1 && (second == null || !chest(first) || second.getType() != first.getType()
            || first.getY() != second.getY() || Math.abs(first.getX() - second.getX())
            + Math.abs(first.getZ() - second.getZ()) != 1)) return null;
        if (isWoodenShelf(first)) return count == 3 ? woodenShelf(first, bytes) : null;
        if (first.getType() == Material.CHISELED_BOOKSHELF) {
            return count == 6 ? readShelf(first, bytes) : null;
        }
        if (first.getType() == Material.DECORATED_POT) {
            return count == 1 ? readPot(first, bytes) : null;
        }
        if (first.getType() == Material.JUKEBOX) {
            if (count != 1) return null;
            int playing = bytes.readUnsignedByte();
            var record = ItemStack.OPTIONAL_STREAM_CODEC.decode(bytes);
            if (playing > 1 || (record.isEmpty() && playing != 0)
                || (!record.isEmpty() && (record.getCount() != 1
                    || !record.has(net.minecraft.core.component.DataComponents.JUKEBOX_PLAYABLE)))) return null;
            return new Snapshot(first, null, InventoryType.JUKEBOX, new ItemStack[] {record}, playing);
        }
        if (first.getType() == Material.CRAFTER) {
            if (count != 9) return null;
            return readCrafter(first, bytes);
        }
        var type = switch (first.getType()) {
            case COMPOSTER -> count <= 1 ? InventoryType.COMPOSTER : null;
            case HOPPER -> count == 5 ? InventoryType.HOPPER : null;
            case DISPENSER -> count == 9 ? InventoryType.DISPENSER : null;
            case DROPPER -> count == 9 ? InventoryType.DROPPER : null;
            case BARREL -> count > 0 && count <= 54 && count % 9 == 0 ? InventoryType.BARREL : null;
            case BREWING_STAND -> count == 5 ? InventoryType.BREWING : null;
            case FURNACE -> count == 3 ? InventoryType.FURNACE : null;
            case BLAST_FURNACE -> count == 3 ? InventoryType.BLAST_FURNACE : null;
            case SMOKER -> count == 3 ? InventoryType.SMOKER : null;
            default -> {
                if (count == 27 && ((org.bukkit.craftbukkit.block.data.CraftBlockData) first.getBlockData())
                    .getState().getBlock() instanceof net.minecraft.world.level.block.ShulkerBoxBlock)
                    yield InventoryType.SHULKER_BOX;
                yield chest(first) && count == (paired == 1 ? 54 : 27) ? InventoryType.CHEST : null;
            }
        };
        if (type == null) return null;
        var slots = new ItemStack[count];
        for (int i = 0; i < count; i++) slots[i] = ItemStack.OPTIONAL_STREAM_CODEC.decode(bytes);
        return new Snapshot(first, second, type, slots);
    }

    // CraftDecoratedPot.getSherd uses BRICK for an absent side.
    private static Snapshot readPot(Block block, RegistryFriendlyByteBuf bytes) {
        var sides = new java.util.EnumMap<DecoratedPot.Side, Material>(DecoratedPot.Side.class);
        var items = net.minecraft.core.registries.BuiltInRegistries.ITEM;
        for (var side : DecoratedPot.Side.values()) {
            int id = bytes.readInt();
            if (id < 0 || id >= items.size()) return null;
            Material material = org.bukkit.craftbukkit.inventory.CraftItemType.minecraftToBukkit(items.byId(id));
            if (material != Material.BRICK && !material.name().endsWith("_POTTERY_SHERD")) return null;
            sides.put(side, material);
        }
        var slots = new ItemStack[] { ItemStack.OPTIONAL_STREAM_CODEC.decode(bytes) };
        return new Snapshot(block, null, InventoryType.DECORATED_POT, slots, 0, null, sides);
    }

    static DecoratedPotInventory pot(Block block, RegistryFriendlyByteBuf bytes) {
        var snapshot = readPot(block, bytes);
        return snapshot == null ? null : (DecoratedPotInventory) snapshot.view();
    }

    private static Snapshot readShelf(Block block, RegistryFriendlyByteBuf bytes) {
        int last = bytes.readInt();
        if (last < -1 || last > 5) return null;
        var slots = new ItemStack[6];
        for (int i = 0; i < slots.length; i++) {
            slots[i] = ItemStack.OPTIONAL_STREAM_CODEC.decode(bytes);
            if (slots[i].getCount() > 1) return null;
        }
        return new Snapshot(block, null, InventoryType.CHISELED_BOOKSHELF, slots, last);
    }

    static boolean isWoodenShelf(Block block) {
        return ((org.bukkit.craftbukkit.block.data.CraftBlockData) block.getBlockData())
            .getState().getBlock() instanceof net.minecraft.world.level.block.ShelfBlock;
    }

    private static Snapshot woodenShelf(Block block, RegistryFriendlyByteBuf bytes) {
        var slots = new ItemStack[3];
        for (int i = 0; i < slots.length; i++) slots[i] = ItemStack.OPTIONAL_STREAM_CODEC.decode(bytes);
        return new Snapshot(block, null, InventoryType.SHELF, slots, 0);
    }

    static org.bukkit.inventory.ShelfInventory shelfInventory(Block block, RegistryFriendlyByteBuf bytes) {
        return (org.bukkit.inventory.ShelfInventory) woodenShelf(block, bytes).view();
    }

    static ChiseledBookshelfInventory shelf(Block block, RegistryFriendlyByteBuf bytes) {
        var snapshot = readShelf(block, bytes);
        return snapshot == null ? null : (ChiseledBookshelfInventory) snapshot.view();
    }

    private static Snapshot readCrafter(Block first, RegistryFriendlyByteBuf bytes) {
        int flags = bytes.readUnsignedShort(), ticks = bytes.readInt();
        if (flags >= 1024 || ticks < 0) return null;
        var slots = new ItemStack[9];
        for (int i = 0; i < 9; i++) {
            slots[i] = ItemStack.OPTIONAL_STREAM_CODEC.decode(bytes);
            if ((flags & (1 << i)) != 0 && !slots[i].isEmpty()) return null;
        }
        return new Snapshot(first, null, InventoryType.CRAFTER, slots, ticks, null, null, flags);
    }

    static org.bukkit.block.Crafter crafter(Block block, RegistryFriendlyByteBuf bytes) {
        var snapshot = readCrafter(block, bytes);
        return snapshot == null ? null : (org.bukkit.block.Crafter) snapshot.view().getHolder();
    }

    static LecternInventory lectern(Block block, ItemStack book, int page) {
        return (LecternInventory) new Snapshot(block, null, InventoryType.LECTERN, new ItemStack[] {book}, page).view();
    }

    private record Snapshot(Block first, Block second, InventoryType type, ItemStack[] slots, int pageOrSlot,
                            org.bukkit.entity.Vehicle vehicle, java.util.Map<DecoratedPot.Side, Material> sides,
                            int crafterFlags) {
        Snapshot(Block first, Block second, InventoryType type, ItemStack[] slots, int pageOrSlot,
                 org.bukkit.entity.Vehicle vehicle, java.util.Map<DecoratedPot.Side, Material> sides) {
            this(first, second, type, slots, pageOrSlot, vehicle, sides, 0);
        }
        Snapshot(Block first, Block second, InventoryType type, ItemStack[] slots, int pageOrSlot) {
            this(first, second, type, slots, pageOrSlot, null, null);
        }

        Snapshot(Block first, Block second, InventoryType type, ItemStack[] slots) {
            this(first, second, type, slots, 0);
        }

        private InventoryHolder holder(Inventory view) {
            if (vehicle != null) return (InventoryHolder) vehicle;
            if (view instanceof DoubleChestInventory chest) return new DoubleChest(chest);
            Class<? extends InventoryHolder> role = switch (type) {
                case HOPPER -> org.bukkit.block.Hopper.class;
                case DISPENSER -> org.bukkit.block.Dispenser.class;
                case DROPPER -> org.bukkit.block.Dropper.class;
                case LECTERN -> org.bukkit.block.Lectern.class;
                case JUKEBOX -> org.bukkit.block.Jukebox.class;
                case COMPOSTER -> org.bukkit.inventory.BlockInventoryHolder.class;
                case CRAFTER -> org.bukkit.block.Crafter.class;
                case SHULKER_BOX -> org.bukkit.block.ShulkerBox.class;
                case DECORATED_POT -> DecoratedPot.class;
                case SHELF -> org.bukkit.block.Shelf.class;
                case CHISELED_BOOKSHELF -> org.bukkit.block.ChiseledBookshelf.class;
                case CHEST -> org.bukkit.block.Chest.class;
                case BARREL -> org.bukkit.block.Barrel.class;
                case BREWING -> org.bukkit.block.BrewingStand.class;
                case FURNACE -> org.bukkit.block.Furnace.class;
                case BLAST_FURNACE -> org.bukkit.block.BlastFurnace.class;
                case SMOKER -> org.bukkit.block.Smoker.class;
                default -> throw new AssertionError(type);
            };
            return RustWorld.adapter(role, (proxy, method, args) -> switch (method.getName()) {
                case "getInventory", "getSnapshotInventory", "getBlockInventory" -> view;
                case "getBlock" -> first;
                case "getSherd" -> sides.get(java.util.Objects.requireNonNull(args[0]));
                case "getSherds" -> new java.util.EnumMap<>(sides);
                case "getShards" -> java.util.List.copyOf(sides.values());
                case "getPage", "getLastInteractedSlot" -> pageOrSlot;
                case "getRecord" -> CraftItemStack.asBukkitCopy(slots[0]);
                case "getPlaying" -> CraftItemStack.asBukkitCopy(slots[0]).getType();
                case "hasRecord" -> !slots[0].isEmpty();
                case "isPlaying" -> pageOrSlot != 0;
                case "getCraftingTicks" -> pageOrSlot;
                case "getColor" -> {
                    var data = (org.bukkit.craftbukkit.block.data.CraftBlockData) first.getBlockData();
                    var color = ((net.minecraft.world.level.block.ShulkerBoxBlock) data.getState().getBlock()).getColor();
                    yield color == null ? null : org.bukkit.DyeColor.values()[color.getId()];
                }
                case "isTriggered" -> (crafterFlags & 512) != 0;
                case "isSlotDisabled" -> {
                    int slot = (int) args[0];
                    yield slot >= 0 && slot < 9 && (crafterFlags & (1 << slot)) != 0;
                }
                case "getSlot" -> InteractEvents.slot(first, (org.bukkit.util.Vector) args[0]);
                case "getLocation" -> args == null ? first.getLocation() : first.getLocation((Location) args[0]);
                case "getWorld" -> first.getWorld();
                case "getX" -> first.getX();
                case "getY" -> first.getY();
                case "getZ" -> first.getZ();
                case "getType" -> first.getType();
                case "getBlockData" -> first.getBlockData();
                case "isPlaced" -> true;
                default -> throw new UnsupportedOperationException(method.toString());
            });
        }

        private org.bukkit.inventory.ItemStack item(int slot) {
            if (type == InventoryType.COMPOSTER && (slot < 0 || slot >= slots.length)) return null;
            if ((type == InventoryType.LECTERN || type == InventoryType.DECORATED_POT || type == InventoryType.JUKEBOX)
                && slot != 0) return null;
            if (type == InventoryType.CHISELED_BOOKSHELF && (slot < 0 || slot >= slots.length)) return null;
            return slots[slot].isEmpty() ? null : CraftItemStack.asBukkitCopy(slots[slot]);
        }

        Inventory view() {
            Class<? extends Inventory> role = switch (type) {
                case BREWING -> BrewerInventory.class;
                case CRAFTER -> org.bukkit.inventory.CrafterInventory.class;
                case LECTERN -> LecternInventory.class;
                case JUKEBOX -> JukeboxInventory.class;
                case DECORATED_POT -> DecoratedPotInventory.class;
                case SHELF -> org.bukkit.inventory.ShelfInventory.class;
                case CHISELED_BOOKSHELF -> ChiseledBookshelfInventory.class;
                case FURNACE, BLAST_FURNACE, SMOKER -> FurnaceInventory.class;
                default -> second == null ? Inventory.class : DoubleChestInventory.class;
            };
            return RustWorld.adapter(role, (proxy, method, args) -> switch (method.getName()) {
                case "getType" -> type;
                case "getSize" -> slots.length;
                case "getMaxStackSize" -> type == InventoryType.LECTERN || type == InventoryType.CHISELED_BOOKSHELF
                    || (type == InventoryType.COMPOSTER && slots.length == 1) ? 1 : 64;
                case "getBook", "getRecord" -> item(0);
                case "getItem" -> item(args == null || args.length == 0 ? 0 : (int) args[0]);
                case "getIngredient" -> item(3);
                case "getFuel" -> item(type == InventoryType.BREWING ? 4 : 1);
                case "getSmelting" -> item(0);
                case "getResult" -> item(2);
                case "getLocation" -> vehicle != null ? vehicle.getLocation() : second == null ? first.getLocation()
                    : first.getLocation().add(second.getLocation()).multiply(0.5);
                case "getHolder" -> holder((Inventory) proxy);
                // CompoundContainer's first inventory is physically RIGHT.
                case "getLeftSide" -> new Snapshot(first, null, type, Arrays.copyOfRange(slots, 0, 27)).view();
                case "getRightSide" -> new Snapshot(second, null, type, Arrays.copyOfRange(slots, 27, 54)).view();
                case "iterator" -> {
                    int index = args == null ? 0 : (int) args[0];
                    var contents = Arrays.asList(((Inventory) proxy).getContents());
                    yield Collections.unmodifiableList(contents).listIterator(index < 0 ? slots.length + index + 1 : index);
                }
                case "getContents", "getStorageContents", "isEmpty", "contains", "containsAtLeast",
                     "first", "firstEmpty", "all" -> {
                    var copy = Arrays.stream(slots).map(ItemStack::copy).toArray(ItemStack[]::new);
                    yield method.invoke(new CraftInventory(new SimpleContainer(copy)), args);
                }
                default -> throw new UnsupportedOperationException(method.toString());
            });
        }
    }
}
