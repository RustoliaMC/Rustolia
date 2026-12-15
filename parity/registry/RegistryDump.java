import io.netty.buffer.Unpooled;
import io.papermc.paper.configuration.GlobalConfiguration;
import io.papermc.paper.plugin.lifecycle.event.registrar.ReloadableRegistrarEvent.Cause;
import java.io.*;
import java.nio.charset.StandardCharsets;
import java.nio.file.*;
import java.util.*;
import java.util.stream.Stream;
import java.util.zip.CRC32;
import java.util.zip.CheckedOutputStream;
import net.minecraft.SharedConstants;
import net.minecraft.core.*;
import net.minecraft.core.component.DataComponents;
import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.core.registries.Registries;
import net.minecraft.nbt.NbtIo;
import net.minecraft.nbt.NbtOps;
import net.minecraft.network.FriendlyByteBuf;
import net.minecraft.network.RegistryFriendlyByteBuf;
import net.minecraft.network.chat.ComponentSerialization;
import net.minecraft.network.protocol.Packet;
import net.minecraft.network.protocol.configuration.*;
import net.minecraft.resources.RegistryDataLoader;
import net.minecraft.server.Bootstrap;
import net.minecraft.server.RegistryLayer;
import net.minecraft.server.ReloadableServerRegistries;
import net.minecraft.server.network.config.SynchronizeRegistriesTask;
import net.minecraft.server.packs.PackType;
import net.minecraft.server.packs.repository.ServerPacksSource;
import net.minecraft.server.packs.resources.MultiPackResourceManager;
import net.minecraft.tags.TagLoader;
import net.minecraft.tags.BlockTags;
import net.minecraft.world.flag.FeatureFlags;
import net.minecraft.world.item.BlockItem;
import net.minecraft.world.item.ItemStack;
import net.minecraft.world.level.EmptyBlockGetter;
import net.minecraft.world.level.block.Block;
import net.minecraft.world.level.block.SupportType;
import net.minecraft.world.level.block.state.BlockState;
import net.minecraft.world.level.block.state.StateHolder;
import net.minecraft.world.level.levelgen.Heightmap;
import net.minecraft.world.level.levelgen.presets.WorldPresets;
import net.minecraft.world.level.lighting.LightEngine;
import net.minecraft.world.level.material.Fluid;
import net.minecraft.world.phys.AABB;
import net.minecraft.world.phys.shapes.CollisionContext;
import net.minecraft.world.phys.shapes.Shapes;
import net.minecraft.world.phys.shapes.VoxelShape;

/** Export actual runtime ids. Never start a game server or open a world. */
public class RegistryDump {
    static LayeredRegistryAccess<RegistryLayer> load() throws IOException {
        var layers = RegistryLayer.createRegistryAccess();
        try (var resources = new MultiPackResourceManager(PackType.SERVER_DATA,
                List.of(ServerPacksSource.createVanillaPackSource().fullResources()))) {
            var tags = TagLoader.loadTagsForExistingRegistries(resources,
                layers.getLayer(RegistryLayer.STATIC), Cause.INITIAL);
            var lookups = TagLoader.buildUpdatedLookups(layers.getAccessForLoading(RegistryLayer.WORLD), tags);
            var world = RegistryDataLoader.load(resources, lookups, RegistryDataLoader.WORLD_REGISTRIES,
                Runnable::run, Cause.INITIAL).join();
            var contexts = Stream.concat(lookups.stream(), world.listRegistries()).toList();
            var dimensions = RegistryDataLoader.load(resources, contexts,
                RegistryDataLoader.DIMENSION_REGISTRIES, Runnable::run, Cause.INITIAL).join();
            var normal = WorldPresets.createNormalWorldDimensions(HolderLookup.Provider.create(contexts.stream()))
                .bake(dimensions.lookupOrThrow(Registries.LEVEL_STEM));
            var initial = layers.replaceFrom(RegistryLayer.WORLD, world, normal.dimensionsRegistryAccess());
            var loaded = ReloadableServerRegistries.reload(initial, tags, resources, Runnable::run, Cause.INITIAL).join();
            var components = BuiltInRegistries.DATA_COMPONENT_INITIALIZERS.build(loaded.lookupWithUpdatedTags());
            tags.forEach(Registry.PendingTags::apply);
            components.forEach(entry -> entry.apply());
            return loaded.layers();
        }
    }

    private static <T> void registry(DataOutputStream out, Registry<T> registry) throws IOException {
        out.writeUTF(registry.key().identifier().toString());
        out.writeInt(registry.size());
        for (int id = 0; id < registry.size(); ++id) {
            var value = registry.byId(id);
            if (value == null || registry.getId(value) != id) throw new IOException("Bad id in " + registry.key());
            out.writeUTF(registry.getKey(value).toString());
        }
    }

    private static void state(DataOutputStream out, StateHolder<?, ?> state, String name, boolean base) throws IOException {
        out.writeUTF(name);
        out.writeBoolean(base);
        var properties = new TreeMap<String, String>();
        for (var property : state.getProperties()) properties.put(property.getName(), property.value(state).valueName());
        out.writeByte(properties.size());
        for (var entry : properties.entrySet()) {
            out.writeUTF(entry.getKey());
            out.writeUTF(entry.getValue());
        }
    }

    private static void states(DataOutputStream out) throws IOException {
        var blocks = Block.BLOCK_STATE_REGISTRY;
        out.writeInt(blocks.size());
        for (int id = 0; id < blocks.size(); ++id) {
            var value = blocks.byId(id);
            if (blocks.getId(value) != id) throw new IOException("Bad block state id");
            state(out, value, BuiltInRegistries.BLOCK.getKey(value.getBlock()).toString(),
                value == value.getBlock().defaultBlockState());
        }
        var fluids = Fluid.FLUID_STATE_REGISTRY;
        out.writeInt(fluids.size());
        for (int id = 0; id < fluids.size(); ++id) {
            var value = fluids.byId(id);
            if (fluids.getId(value) != id) throw new IOException("Bad fluid state id");
            state(out, value, BuiltInRegistries.FLUID.getKey(value.getType()).toString(),
                value == value.getType().defaultFluidState());
        }
    }

    @SuppressWarnings("deprecation") // The stronghold generator checks legacy solidity.
    private static int flags(BlockState state) {
        var level = EmptyBlockGetter.INSTANCE;
        boolean fluid = !state.getFluidState().isEmpty();
        boolean motion = state.is(BlockTags.BLOCKS_MOTION_IN_HEIGHTMAP);
        boolean noLeaves = state.is(BlockTags.BLOCKS_MOTION_IN_HEIGHTMAP_NO_LEAVES);
        if (Heightmap.Types.WORLD_SURFACE.isOpaque().test(state) == state.isAir()
                || Heightmap.Types.OCEAN_FLOOR.isOpaque().test(state) != motion
                || Heightmap.Types.MOTION_BLOCKING.isOpaque().test(state) != (motion || fluid)
                || Heightmap.Types.MOTION_BLOCKING_NO_LEAVES.isOpaque().test(state) != (noLeaves || fluid)) {
            throw new IllegalStateException("Heightmap predicates changed for " + state);
        }
        return (state.isAir() ? 1 : 0)
            | (fluid ? 1 << 1 : 0)
            | (motion ? 1 << 2 : 0)
            | (noLeaves ? 1 << 3 : 0)
            | (state.propagatesSkylightDown() ? 1 << 4 : 0)
            | (state.useShapeForLightOcclusion() ? 1 << 5 : 0)
            | (state.canOcclude() ? 1 << 6 : 0)
            | (state.hasBlockEntity() ? 1 << 7 : 0)
            | (state.canBeReplaced() ? 1 << 8 : 0)
            | (state.getBlock().hasDynamicShape() ? 1 << 9 : 0)
            | (state.isCollisionShapeFullBlock(level, BlockPos.ZERO) ? 1 << 10 : 0)
            | (state.hasLargeCollisionShape() ? 1 << 11 : 0)
            | (state.isRandomlyTicking() ? 1 << 12 : 0)
            | (state.requiresCorrectToolForDrops() ? 1 << 13 : 0)
            | (state.isSolidRender() ? 1 << 14 : 0)
            | (state.isSignalSource() ? 1 << 15 : 0)
            | (state.isSuffocating(level, BlockPos.ZERO) ? 1 << 16 : 0)
            | (state.isRedstoneConductor(level, BlockPos.ZERO) ? 1 << 17 : 0)
            | (state.ignitedByLava() ? 1 << 18 : 0)
            | (state.isSolid() ? 1 << 19 : 0);
    }

    private static void metadata(DataOutputStream out) throws IOException {
        var level = EmptyBlockGetter.INSTANCE;
        var blocks = Block.BLOCK_STATE_REGISTRY;
        var shapes = new LinkedHashMap<List<AABB>, Integer>();
        var faces = new LinkedHashMap<List<AABB>, Integer>();
        var occlusion = new ArrayList<VoxelShape>();
        var buffer = new ByteArrayOutputStream();
        var rows = new DataOutputStream(buffer);
        for (int id = 0; id < blocks.size(); ++id) {
            BlockState state = blocks.byId(id);
            var block = state.getBlock();
            var shape = state.getCollisionShape(level, BlockPos.ZERO, CollisionContext.empty());
            var boxes = shape.toAabbs();
            if (!block.hasDynamicShape()
                    && !boxes.equals(state.getCollisionShape(level, BlockPos.ZERO).toAabbs())) {
                throw new IOException("Cached collision differs for " + state);
            }
            rows.writeInt(flags(state));
            rows.writeInt(Fluid.FLUID_STATE_REGISTRY.getId(state.getFluidState()));
            rows.writeByte(state.getLightEmission());
            rows.writeByte(state.getLightDampening());
            rows.writeInt(shapes.computeIfAbsent(boxes, ignored -> shapes.size()));
            for (int face = 0; face < 6; ++face) {
                var voxel = LightEngine.getOcclusionShape(state, Direction.from3DDataValue(face));
                int index = faces.computeIfAbsent(voxel.toAabbs(), ignored -> {
                    occlusion.add(voxel);
                    return faces.size();
                });
                if (index > 1023) throw new IOException("Too many lighting shapes");
                rows.writeShort(index);
            }
            for (var type : new SupportType[]{SupportType.FULL, SupportType.CENTER, SupportType.RIGID}) {
                int mask = 0;
                for (var dir : Direction.values()) {
                    if (state.isFaceSturdy(level, BlockPos.ZERO, dir, type)) mask |= 1 << dir.get3DDataValue();
                }
                rows.writeByte(mask);
            }
            rows.writeFloat(block.getFriction());
            rows.writeFloat(block.getSpeedFactor());
            rows.writeFloat(block.getJumpFactor());
            rows.writeFloat(state.getDestroySpeed(level, BlockPos.ZERO));
        }
        out.writeInt(shapes.size());
        for (var shape : shapes.keySet()) {
            out.writeInt(shape.size());
            for (var box : shape) {
                out.writeDouble(box.minX);
                out.writeDouble(box.minY);
                out.writeDouble(box.minZ);
                out.writeDouble(box.maxX);
                out.writeDouble(box.maxY);
                out.writeDouble(box.maxZ);
            }
        }
        // Store the Java union test once for every pair of unique light faces.
        out.writeInt(faces.size());
        for (var a : occlusion) {
            for (var b : occlusion) out.writeBoolean(Shapes.faceShapeOccludes(a, b));
        }
        out.writeInt(blocks.size());
        buffer.writeTo(out);
        var items = BuiltInRegistries.ITEM;
        out.writeInt(items.size());
        for (int id = 0; id < items.size(); ++id) {
            var item = items.byId(id);
            out.writeInt(item instanceof BlockItem blockItem
                ? blocks.getId(blockItem.getBlock().defaultBlockState()) : -1);
        }
        for (int id = 0; id < items.size(); ++id) {
            var item = items.byId(id);
            out.writeByte(item.getDefaultMaxStackSize());
            out.writeInt(item.components().getOrDefault(DataComponents.MAX_DAMAGE, 0));
            out.writeBoolean(item.isEnabled(FeatureFlags.DEFAULT_FLAGS));
            var equip = item.components().get(DataComponents.EQUIPPABLE);
            out.writeByte(equip == null ? 255 : equip.slot().ordinal());
            var remainder = item.getCraftingRemainder();
            out.writeInt(remainder == null ? -1 : items.getId(remainder.item().value()));
            out.writeByte(remainder == null ? 0 : remainder.count());
        }
        Bootstrap.realStdoutPrintln("TRACE metadata " + blocks.size() + " collision " + shapes.size()
            + " light faces " + faces.size());
    }

    // Independently exercise Java's public predicates and direct shapes, without
    // going through the bit fields or the deduplicated tables in the file.
    private static void mining(DataOutputStream out) throws IOException {
        var items = BuiltInRegistries.ITEM;
        var blocks = BuiltInRegistries.BLOCK;
        var crc = new CRC32();
        var trace = new DataOutputStream(new CheckedOutputStream(OutputStream.nullOutputStream(), crc));
        int tools = 0;
        for (int i = 0; i < items.size(); ++i) {
            var item = items.byId(i);
            var tool = item.components().get(DataComponents.TOOL);
            out.writeBoolean(tool != null);
            if (tool == null) continue;
            ++tools;
            out.writeFloat(tool.defaultMiningSpeed());
            out.writeInt(tool.damagePerBlock());
            out.writeBoolean(tool.canDestroyBlocksInCreative());
            out.writeInt(tool.rules().size());
            for (var rule : tool.rules()) {
                out.writeFloat(rule.speed().orElse(-1f));
                out.writeByte(rule.correctForDrops().map(correct -> correct ? 1 : 0).orElse(2));
                out.writeInt(rule.blocks().size());
                for (var block : rule.blocks()) out.writeInt(blocks.getId(block.value()));
            }
            var stack = new net.minecraft.world.item.ItemStack(item);
            for (int b = 0; b < blocks.size(); ++b) {
                var state = blocks.byId(b).defaultBlockState();
                trace.writeFloat(stack.getDestroySpeed(state));
                trace.writeBoolean(stack.isCorrectToolForDrops(state));
            }
        }
        Bootstrap.realStdoutPrintln("TRACE mining " + tools + " " + crc.getValue());
    }

    private static void metadataTrace() throws IOException {
        var crc = new CRC32();
        var blocks = Block.BLOCK_STATE_REGISTRY;
        try (var trace = new DataOutputStream(new CheckedOutputStream(OutputStream.nullOutputStream(), crc))) {
            for (int id = 0; id < blocks.size(); ++id) {
                var state = blocks.byId(id);
                trace.writeBoolean(state.isAir());
                trace.writeBoolean(!state.getFluidState().isEmpty());
                trace.writeBoolean(Heightmap.Types.MOTION_BLOCKING.isOpaque().test(state));
                trace.writeBoolean(Heightmap.Types.MOTION_BLOCKING_NO_LEAVES.isOpaque().test(state));
                trace.writeBoolean(state.hasBlockEntity());
                trace.writeBoolean(state.isSuffocating(EmptyBlockGetter.INSTANCE, BlockPos.ZERO));
                trace.writeBoolean(state.isRedstoneConductor(EmptyBlockGetter.INSTANCE, BlockPos.ZERO));
                trace.writeBoolean(state.ignitedByLava());
                trace.writeBoolean(state.canBeReplaced());
                trace.writeBoolean(state.getBlock().hasDynamicShape());
                trace.writeBoolean(state.propagatesSkylightDown());
                trace.writeByte(state.getLightEmission());
                trace.writeByte(state.getLightDampening());
                var boxes = state.getCollisionShape(EmptyBlockGetter.INSTANCE, BlockPos.ZERO).toAabbs();
                trace.writeInt(boxes.size());
                for (var box : boxes) {
                    trace.writeDouble(box.minX);
                    trace.writeDouble(box.minY);
                    trace.writeDouble(box.minZ);
                    trace.writeDouble(box.maxX);
                    trace.writeDouble(box.maxY);
                    trace.writeDouble(box.maxZ);
                }
                for (int face = 0; face < 6; ++face) {
                    var direction = Direction.from3DDataValue(face);
                    var other = blocks.byId((id * 31 + face) % blocks.size());
                    trace.writeBoolean(Shapes.faceShapeOccludes(LightEngine.getOcclusionShape(state, direction),
                        LightEngine.getOcclusionShape(other, direction.getOpposite())));
                }
            }
        }
        Bootstrap.realStdoutPrintln("TRACE block predicates " + crc.getValue());
    }

    @SuppressWarnings("unchecked")
    private static void configuration(DataOutputStream out, LayeredRegistryAccess<RegistryLayer> layers) throws IOException {
        List<Packet<?>> packets = new ArrayList<>();
        packets.add(new ClientboundUpdateEnabledFeaturesPacket(FeatureFlags.REGISTRY.toNames(FeatureFlags.DEFAULT_FLAGS)));
        var synchronize = new SynchronizeRegistriesTask(List.of(), layers);
        synchronize.start(packets::add);
        synchronize.handleResponse(List.of(), packets::add);
        out.writeInt(packets.size());
        var codec = ConfigurationProtocols.CLIENTBOUND.codec();
        for (Packet<?> packet : packets) {
            var buffer = new FriendlyByteBuf(Unpooled.buffer());
            try {
                codec.encode(buffer, (Packet<? super ClientConfigurationPacketListener>)packet);
                int id = buffer.readVarInt();
                out.writeInt(id);
                out.writeInt(buffer.readableBytes());
                buffer.readBytes(out, buffer.readableBytes());
            } finally {
                buffer.release();
            }
        }
        Bootstrap.realStdoutPrintln("TRACE packets " + packets.size());
    }

    // GiveCommand uses a one-item prototype even when granting multiple stacks.
    private static void itemDisplays(DataOutputStream out, RegistryAccess access) throws IOException {
        var items = BuiltInRegistries.ITEM;
        var ops = access.createSerializationContext(NbtOps.INSTANCE);
        var nbt = new ByteArrayOutputStream();
        var data = new DataOutputStream(nbt);
        var wire = new RegistryFriendlyByteBuf(Unpooled.buffer(), access);
        var crc = new CRC32();
        try {
            out.writeBytes("IDSP");
            out.writeInt(items.size());
            for (int id = 0; id < items.size(); ++id) {
                var name = new ItemStack(items.byId(id)).getDisplayName();
                var english = name.getString().getBytes(StandardCharsets.UTF_8);
                out.writeInt(english.length);
                out.write(english);
                nbt.reset();
                NbtIo.writeAnyTag(ComponentSerialization.CODEC.encodeStart(ops, name).getOrThrow(), data);
                out.writeInt(nbt.size());
                nbt.writeTo(out);

                // Compare the decoded Rust entries to the actual packet codec.
                wire.clear();
                ComponentSerialization.TRUSTED_STREAM_CODEC.encode(wire, name);
                crc.update(english);
                crc.update(wire.nioBuffer());
            }
        } finally {
            wire.release();
        }
        Bootstrap.realStdoutPrintln("TRACE item displays " + items.size() + " " + crc.getValue());
    }

    public static void main(String[] args) throws IOException, ReflectiveOperationException {
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        // Block.isDestroyable consults Paper's unsupported settings, which
        // a standalone registry export does not load from a server directory.
        var config = new GlobalConfiguration();
        config.unsupportedSettings = config.new UnsupportedSettings();
        var setter = GlobalConfiguration.class.getDeclaredMethod("set", GlobalConfiguration.class);
        setter.setAccessible(true);
        setter.invoke(null, config);
        var layers = load();
        var registries = layers.compositeAccess().registries()
            .sorted(Comparator.comparing(r -> r.key().identifier().toString())).toList();
        Path target = Path.of(args[0]);
        Files.createDirectories(target.getParent());
        Path temp = Files.createTempFile(target.getParent(), "registry-", ".tmp");
        try {
            var checksum = new CRC32();
            try (var out = new DataOutputStream(new CheckedOutputStream(
                    new BufferedOutputStream(Files.newOutputStream(temp)), checksum))) {
                out.writeBytes("RREG");
                out.writeInt(10);
                var version = SharedConstants.getCurrentVersion();
                out.writeInt(version.protocolVersion());
                out.writeInt(version.dataVersion().version());
                out.writeInt(registries.size());
                for (var entry : registries) registry(out, entry.value());
                states(out);
                metadata(out);
                mining(out);
                metadataTrace();
                configuration(out, layers);
                itemDisplays(out, layers.compositeAccess());
                // ExplosionDamageCalculator combines a state and its actual
                // fluid, including waterlogged variants of ordinary blocks.
                var states = Block.BLOCK_STATE_REGISTRY;
                out.writeInt(states.size());
                for (int id = 0; id < states.size(); ++id) {
                    var state = states.byId(id);
                    var fluid = state.getFluidState();
                    out.writeFloat(state.isAir() && fluid.isEmpty() ? -1.0F
                        : Math.max(state.getBlock().getExplosionResistance(), fluid.getExplosionResistance()));
                    out.writeBoolean(state.isDestroyable());
                }
                var sounds = BuiltInRegistries.SOUND_EVENT;
                out.writeInt(states.size());
                for (int id = 0; id < states.size(); ++id) {
                    var state = states.byId(id);
                    var type = state.getSoundType();
                    out.writeFloat(type.getVolume());
                    out.writeFloat(type.getPitch());
                    out.writeInt(sounds.getId(type.getPlaceSound()));
                    out.writeInt(sounds.getId(type.getStepSound()));
                    out.writeInt(sounds.getId(type.getFallSound()));
                    out.writeByte(state.instrument().ordinal());
                    out.writeByte((state.is(BlockTags.CLIMBABLE) || state.is(net.minecraft.world.level.block.Blocks.POWDER_SNOW) ? 1 : 0)
                        | (state.is(BlockTags.INSIDE_STEP_SOUND_BLOCKS) ? 2 : 0)
                        | (state.is(BlockTags.COMBINATION_STEP_SOUND_BLOCKS) ? 4 : 0)
                        | (state.is(BlockTags.CRYSTAL_SOUND_BLOCKS) ? 8 : 0)
                        | (state.is(BlockTags.FENCES) || state.is(BlockTags.WALLS)
                            || state.getBlock() instanceof net.minecraft.world.level.block.FenceGateBlock ? 16 : 0));
                }
                out.writeInt((int)checksum.getValue());
            }
            Files.move(temp, target, StandardCopyOption.ATOMIC_MOVE, StandardCopyOption.REPLACE_EXISTING);
            Bootstrap.realStdoutPrintln("TRACE registries " + registries.size() + " bytes " + Files.size(target));
        } finally {
            Files.deleteIfExists(temp);
        }
    }
}
