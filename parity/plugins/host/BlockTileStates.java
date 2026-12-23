import java.lang.reflect.InvocationHandler;
import java.lang.reflect.InvocationTargetException;
import java.lang.reflect.Method;
import java.util.Objects;
import java.util.concurrent.ConcurrentHashMap;
import java.util.function.Supplier;
import net.minecraft.world.level.block.entity.BeaconBlockEntity;
import net.minecraft.core.BlockPos;
import net.minecraft.nbt.CompoundTag;
import net.minecraft.world.level.block.EntityBlock;
import net.minecraft.world.level.block.state.BlockState;
import org.bukkit.DyeColor;
import org.bukkit.Location;
import org.bukkit.Material;
import org.bukkit.block.Block;
import org.bukkit.block.Campfire;
import org.bukkit.block.Sign;
import org.bukkit.block.TileState;
import org.bukkit.block.data.BlockData;
import org.bukkit.block.sign.Side;
import org.bukkit.craftbukkit.CraftWorld;
import org.bukkit.craftbukkit.block.CraftBlockEntityState;
import org.bukkit.craftbukkit.block.CraftBlockState;
import org.bukkit.craftbukkit.block.CraftBlockStates;
import org.bukkit.craftbukkit.block.CraftBlockType;
import org.bukkit.craftbukkit.persistence.CraftPersistentDataContainer;
import org.bukkit.craftbukkit.persistence.CraftPersistentDataTypeRegistry;
import org.bukkit.persistence.PersistentDataContainer;

/** Bukkit snapshots over the block data and tile interfaces registered by Canvas. */
final class BlockTileStates {
    private static final String PDC = "PublicBukkitValues";
    private record Saved(Material type, CompoundTag fields, CompoundTag source) {}

    @FunctionalInterface
    interface Initialize {
        void accept(CraftBlockState state) throws Throwable;
    }

    // Keep local updates only while the underlying record is unchanged.
    private final ConcurrentHashMap<BlockPos, Saved> saved = new ConcurrentHashMap<>();

    void invalidate(BlockPos pos) {
        saved.remove(pos);
    }

    org.bukkit.block.BlockState create(Block block, BlockState initial, boolean snapshot, boolean writable,
            BlockContainers container, BlockSigns sign, Supplier<? extends TileState> eventView) {
        try {
            return create(block, initial, snapshot, writable, container, sign, eventView, null, ignored -> {});
        } catch (RuntimeException | Error failure) {
            throw failure;
        } catch (Throwable failure) {
            throw new IllegalStateException("Unable to capture tile", failure);
        }
    }

    org.bukkit.block.BlockState create(Block block, BlockState initial, boolean snapshot, boolean writable,
            BlockContainers container, BlockSigns sign, Supplier<? extends TileState> eventView,
            Supplier<CompoundTag> source, Initialize initialize) throws Throwable {
        var pos = new BlockPos(block.getX(), block.getY(), block.getZ());
        var value = createState(initial, pos, block.getWorld());
        var record = source == null ? null : source.get();
        var stored = saved.computeIfPresent(pos, (key, current) -> current.type() == value.getType()
            && Objects.equals(current.source(), record) ? current : null);
        if (stored != null) load(value, stored.fields());
        else {
            if (record != null && !record.isEmpty()) load(value, record);
            initialize.accept(value);
        }
        var view = new View(block, block.getLocation(), value, initial.getBukkitMaterial(), snapshot, writable,
            container, sign, eventView, !snapshot && stored == null ? initialize : null);
        view.record = record;
        if (!snapshot) view.source = source;
        return view.proxy();
    }

    private static CraftBlockState createState(BlockState initial, BlockPos pos, org.bukkit.World world) {
        if (initial.getBlock() instanceof net.minecraft.world.level.block.BedBlock) return new BedState(pos, initial);
        var tile = initial.getBlock() instanceof EntityBlock entity ? entity.newBlockEntity(pos, initial) : null;
        return CraftBlockStates.getBlockState(world instanceof CraftWorld ? world : null, pos, initial, tile, false);
    }

    private static void load(CraftBlockState state, CompoundTag fields) {
        if (state instanceof CraftBlockEntityState<?> tile) tile.loadData(fields.copy());
        if (state instanceof BedState bed) bed.data.putAll(fields.getCompoundOrEmpty(PDC));
        if (state instanceof org.bukkit.block.Banner banner && fields.contains("rustolia:base_color")) {
            banner.setBaseColor(DyeColor.valueOf(fields.getStringOr("rustolia:base_color", banner.getBaseColor().name())));
        }
    }

    private static CompoundTag fields(CraftBlockState state) {
        var fields = state instanceof CraftBlockEntityState<?> tile ? tile.getSnapshotNBT() : new CompoundTag();
        if (state instanceof BedState bed) fields.put(PDC, bed.data.toTagCompound());
        if (state instanceof org.bukkit.block.Banner banner) fields.putString("rustolia:base_color", banner.getBaseColor().name());
        return fields;
    }

    // Canvas removed the native bed block entity. Bukkit still exposes Bed
    // as a TileState for compatibility.
    @SuppressWarnings("removal")
    private static final class BedState extends CraftBlockState implements org.bukkit.block.Bed {
        private static final CraftPersistentDataTypeRegistry REGISTRY = new CraftPersistentDataTypeRegistry();
        private final CraftPersistentDataContainer data = new CraftPersistentDataContainer(REGISTRY);

        BedState(BlockPos pos, BlockState state) {
            super(null, pos, state);
        }

        @Override public boolean isSnapshot() { return true; }
        @Override public PersistentDataContainer getPersistentDataContainer() { return data; }

        @Override
        public DyeColor getColor() {
            var bed = (net.minecraft.world.level.block.BedBlock) block.getBlock();
            return DyeColor.valueOf(bed.getColor().name());
        }

        @Override
        public void setColor(DyeColor color) {
            var replacement = CraftBlockType.bukkitToMinecraft(Material.valueOf(color.name() + "_BED"));
            block = replacement.withPropertiesOf(block);
        }

        @Override
        public CraftBlockState copy() {
            var copy = new BedState(getPosition(), block);
            data.copyTo(copy.data, true);
            return copy;
        }
    }

    static void captureBeacon(CraftBlockState state, BeaconEvents.Snapshot source) {
        if (source == null || !(state instanceof org.bukkit.craftbukkit.block.CraftBeacon beacon)) return;
        BeaconBlockEntity tile = beacon.getBlockEntity();
        tile.levels = source.levels();
        beacon.setPrimaryEffect(source.primary());
        beacon.setSecondaryEffect(source.secondary());
        if (source.range() >= 0) beacon.setEffectRange(source.range());
    }

    static void captureCampfire(Campfire target, Campfire source) {
        if (source == null) return;
        for (int slot = 0; slot < source.getSize(); slot++) {
            target.setItem(slot, source.getItem(slot));
            target.setCookTime(slot, source.getCookTime(slot));
            target.setCookTimeTotal(slot, source.getCookTimeTotal(slot));
            if (source.isCookingDisabled(slot)) target.stopCooking(slot);
        }
    }

    private static final ClassValue<Class<? extends org.bukkit.block.BlockState>> TYPES = new ClassValue<>() {
        @Override
        protected Class<? extends org.bukkit.block.BlockState> computeValue(Class<?> type) {
            for (var candidate : type.getInterfaces()) {
                if (TileState.class.isAssignableFrom(candidate)) return candidate.asSubclass(TileState.class);
            }
            return type == CraftBlockState.class ? org.bukkit.block.BlockState.class : get(type.getSuperclass());
        }
    };

    private final class View implements InvocationHandler {
        private final Block block;
        private final Location location;
        private CraftBlockState state;
        private Supplier<CompoundTag> source;
        private CompoundTag record;
        private final Material original;
        private final boolean snapshot, writable;
        private final BlockContainers container;
        private final BlockSigns sign;
        private final Supplier<? extends TileState> eventView;
        private Initialize refresh;
        private boolean edited;

        View(Block block, Location location, CraftBlockState state, Material original, boolean snapshot,
                boolean writable, BlockContainers container, BlockSigns sign, Supplier<? extends TileState> eventView,
                Initialize refresh) {
            this.block = block;
            this.location = location;
            this.state = state;
            this.original = original;
            this.snapshot = snapshot;
            this.writable = writable;
            this.container = container;
            this.sign = sign;
            this.eventView = eventView;
            this.refresh = refresh;
        }

        org.bukkit.block.BlockState proxy() {
            return RustWorld.adapter(TYPES.get(state.getClass()), this);
        }

        @Override
        public Object invoke(Object proxy, Method method, Object[] args) throws Throwable {
            return switch (method.getName()) {
                case "getBlock" -> placed();
                case "getWorld" -> { placed(); yield location.getWorld(); }
                case "getX" -> location.getBlockX();
                case "getY" -> location.getBlockY();
                case "getZ" -> location.getBlockZ();
                case "getChunk" -> placed().getChunk();
                case "getLocation" -> location(args);
                case "isPlaced" -> block != null;
                case "isSnapshot" -> snapshot;
                case "getLightLevel" -> placed().getLightLevel();
                case "getDrops" -> placed().getDrops(args == null ? null : (org.bukkit.inventory.ItemStack) args[0],
                    args != null && args.length > 1 ? (org.bukkit.entity.Entity) args[1] : null);
                case "isSuffocating" -> block != null && block.isSuffocating();
                case "getMetadata" -> placed().getMetadata((String) args[0]);
                case "hasMetadata" -> placed().hasMetadata((String) args[0]);
                case "setMetadata" -> {
                    placed().setMetadata((String) args[0], (org.bukkit.metadata.MetadataValue) args[1]);
                    yield null;
                }
                case "removeMetadata" -> {
                    placed().removeMetadata((String) args[0], (org.bukkit.plugin.Plugin) args[1]);
                    yield null;
                }
                case "copy" -> copy(args);
                case "update" -> update(args);
                case "getPersistentDataContainer" -> {
                    refreshRecord();
                    yield persistentData();
                }
                case "getSide" -> sign == null ? call(state, method, args) : sign.side((Side) args[0]);
                case "isWaxed" -> sign == null ? call(state, method, args) : sign.isWaxed();
                case "setWaxed" -> {
                    if (sign == null) yield call(state, method, args);
                    sign.setWaxed((boolean) args[0]);
                    yield null;
                }
                case "getInventory", "getBlockInventory", "getSnapshotInventory" -> {
                    if (container == null) yield property(proxy, method, args);
                    yield container.inventory((org.bukkit.block.Container) proxy, method.getName().equals("getSnapshotInventory"));
                }
                case "getExitLocation" -> {
                    refreshRecord();
                    var exit = (Location) call(state, method, args);
                    if (exit != null) exit.setWorld(location.getWorld());
                    yield exit;
                }
                case "setExitLocation" -> {
                    var exit = (Location) args[0];
                    if (exit == null) yield property(proxy, method, args);
                    if (!Objects.equals(exit.getWorld(), location.getWorld())) {
                        throw new IllegalArgumentException("Cannot set exit location to different world");
                    }
                    exit = exit.clone();
                    exit.setWorld(state.isPlaced() ? state.getWorld() : null);
                    yield property(proxy, method, new Object[] {exit});
                }
                default -> property(proxy, method, args);
            };
        }

        private Block placed() {
            if (block == null) throw new IllegalStateException("Block state is not placed");
            return block;
        }

        private Location location(Object[] args) {
            if (args == null) return location.clone();
            var target = (Location) args[0];
            if (target != null) {
                target.setWorld(location.getWorld());
                target.set(location.getX(), location.getY(), location.getZ());
                target.setYaw(0);
                target.setPitch(0);
            }
            return target;
        }

        private void refreshRecord() throws Throwable {
            if (source == null || edited) return;
            var latest = source.get();
            if (latest.equals(record)) return;
            var next = createState(state.getHandle(), state.getPosition(), location.getWorld());
            if (!latest.isEmpty()) load(next, latest);
            if (refresh != null) refresh.accept(next);
            state = next;
            record = latest;
        }

        private Object property(Object proxy, Method method, Object[] args) throws Throwable {
            String name = method.getName();
            if (sign != null && method.isDefault()) return InvocationHandler.invokeDefault(proxy, method, args);
            boolean mutation = name.startsWith("set") || name.startsWith("add") || name.startsWith("remove")
                || name.startsWith("reset") || name.startsWith("clear");
            if (mutation || name.startsWith("get") || name.startsWith("is") || name.startsWith("has")) refreshRecord();
            if (refresh != null) {
                switch (name) {
                    case "getTier", "getPrimaryEffect", "getSecondaryEffect", "getEffectRange", "getBrewingTime",
                        "getFuelLevel", "getRecipeBrewTime", "getBurnTime", "getCookSpeedMultiplier",
                        "getCookTime", "getCookTimeTotal" -> {
                        if (!(state instanceof Campfire)) refresh.accept(state);
                    }
                    case "setPrimaryEffect", "setSecondaryEffect", "setEffectRange", "resetEffectRange",
                        "setBrewingTime", "setFuelLevel", "setRecipeBrewTime", "setBurnTime",
                        "setCookSpeedMultiplier", "setCookTime", "setCookTimeTotal" -> refresh = null;
                    default -> {}
                }
            }
            boolean eventProperty = switch (name) {
                case "getInventory", "getSnapshotInventory", "getPage", "setPage", "getLastInteractedSlot",
                    "getSlot", "getSherd", "getSherds", "getShards", "getCraftingTicks", "setCraftingTicks",
                    "isSlotDisabled", "setSlotDisabled", "isTriggered", "getItem", "getCookTime", "getCookTimeTotal",
                    "isCookingDisabled" -> true;
                case "setItem", "setCookTime", "setCookTimeTotal", "startCooking", "stopCooking" -> !snapshot;
                default -> false;
            };
            if (eventProperty && eventView != null) {
                var event = eventView.get();
                if (event != null) {
                    try {
                        return call(event, method, args);
                    } catch (UnsupportedOperationException unavailable) {
                        // Event views expose the fields included in their native notification.
                    }
                }
            }
            if (name.equals("getInventory") && state instanceof io.papermc.paper.block.TileStateInventoryHolder holder) {
                return holder.getSnapshotInventory();
            }
            var result = call(state, method, args);
            if (source != null && mutation) edited = true;
            return result;
        }

        private PersistentDataContainer persistentData() {
            if (container != null) return container.persistentData();
            if (sign != null) return sign.persistentData();
            var pdc = ((TileState) state).getPersistentDataContainer();
            if (snapshot || !writable || block == null) return pdc;
            var pos = state.getPosition();
            var captured = (CraftPersistentDataContainer) pdc;
            return new LivePersistentData(() -> {
                if (block.getType() != original) throw new IllegalStateException("Tile type changed");
                var current = saved.get(pos);
                return current == null || !Objects.equals(current.source(), record)
                    ? captured.toTagCompound() : current.fields().getCompoundOrEmpty(PDC).copy();
            }, data -> {
                if (block.getType() != original) throw new IllegalStateException("Tile type changed");
                saved.compute(pos, (key, current) -> {
                    var fields = current == null || !Objects.equals(current.source(), record)
                        ? fields(state) : current.fields().copy();
                    fields.put(PDC, data.copy());
                    return new Saved(original, fields, record);
                });
            });
        }

        private org.bukkit.block.BlockState copy(Object[] args) {
            var at = args == null ? location.clone() : ((Location) Objects.requireNonNull(args[0])).clone();
            if (args == null) at.setWorld(null);
            var copied = state.copy();
            copied.setBlockData(state.getBlockData());
            if (state instanceof TileState && copied instanceof TileState destination) {
                persistentData().copyTo(destination.getPersistentDataContainer(), true);
            }
            if (sign != null && copied instanceof Sign destination) {
                for (var side : Side.values()) {
                    var source = sign.side(side);
                    var target = destination.getSide(side);
                    for (int line = 0; line < 4; line++) target.line(line, source.line(line));
                    target.setColor(source.getColor());
                    target.setGlowingText(source.isGlowingText());
                }
                destination.setWaxed(sign.isWaxed());
            }
            if (container != null && copied instanceof org.bukkit.block.Container destination) {
                destination.getSnapshotInventory().setContents(container.inventory(destination, true).getContents());
            }
            return new View(null, at, copied, original, true, false, null, null, null, null).proxy();
        }

        private boolean update(Object[] args) throws Throwable {
            if (block == null) return true;
            if (!writable) return false;
            boolean force = args != null && (boolean) args[0];
            boolean physics = args == null || args.length < 2 || (boolean) args[1];
            var present = block.getType();
            if (present != original && (!force || sign != null)) return false;
            if (present == original) refreshRecord();
            var pos = state.getPosition();
            boolean sameType = state.getType() == original;
            var fields = state instanceof TileState && sameType ? fields(state) : null;
            int targetState = net.minecraft.world.level.block.Block.getId(state.getHandle());
            if (sameType && container != null) {
                if (!container.update(force, targetState)) return false;
            } else if (sameType && sign != null) {
                if (!sign.update(force, physics, targetState)) return false;
            } else if (sameType && state instanceof CraftBlockEntityState<?>) {
                var level = RustWorld.liveLevel(location.getWorld());
                if (level == null) return false;
                if (!snapshot) {
                    var current = saved.get(pos);
                    if (current != null && current.type() == original && Objects.equals(current.source(), record)) {
                        fields.put(PDC, current.fields().getCompoundOrEmpty(PDC).copy());
                    } else if (present == original && source != null) {
                        fields.put(PDC, source.get().getCompoundOrEmpty(PDC));
                    }
                }
                if (!level.writeTileSnapshot(pos, targetState, force, physics, fields)) return false;
                invalidate(pos);
                edited = false;
                return true;
            } else {
                BlockData data = state.getBlockData();
                if (!data.equals(block.getBlockData())) block.setBlockData(data, false);
            }
            if (!sameType) {
                invalidate(pos);
                return true;
            }
            if (fields != null) {
                saved.compute(pos, (key, current) -> {
                    if (!snapshot && sign == null && container == null && current != null && current.type() == original) {
                        fields.put(PDC, current.fields().getCompoundOrEmpty(PDC).copy());
                    }
                    return new Saved(original, fields, record);
                });
            }
            return true;
        }
    }

    private static Object call(Object provider, Method method, Object[] args) throws Throwable {
        try {
            return method.invoke(provider, args);
        } catch (InvocationTargetException error) {
            throw error.getCause();
        }
    }
}
