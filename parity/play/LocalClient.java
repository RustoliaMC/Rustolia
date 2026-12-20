import it.unimi.dsi.fastutil.ints.Int2ObjectOpenHashMap;
import it.unimi.dsi.fastutil.ints.IntList;
import net.minecraft.world.inventory.ContainerInput;
import net.minecraft.world.inventory.MenuType;
import net.minecraft.world.inventory.RecipeBookType;
import net.minecraft.world.item.crafting.display.FurnaceRecipeDisplay;
import net.minecraft.world.item.crafting.display.SlotDisplay;
import io.netty.buffer.ByteBuf;
import io.netty.buffer.Unpooled;
import java.io.*;
import java.net.InetSocketAddress;
import java.net.Socket;
import java.util.*;
import java.util.zip.CRC32;
import java.util.zip.Inflater;
import net.minecraft.ChatFormatting;
import net.minecraft.SharedConstants;
import net.minecraft.nbt.NbtOps;
import net.minecraft.nbt.CompoundTag;
import net.minecraft.core.*;
import net.minecraft.core.component.DataComponentPatch;
import net.minecraft.core.component.DataComponents;
import net.minecraft.core.particles.ParticleTypes;
import net.minecraft.core.component.DataComponentType;
import net.minecraft.network.codec.ByteBufCodecs;
import net.minecraft.network.codec.StreamCodec;
import net.minecraft.world.entity.player.Abilities;
import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.core.registries.Registries;
import net.minecraft.network.*;
import net.minecraft.network.chat.ChatType;
import net.minecraft.network.chat.Component;
import net.minecraft.network.chat.Style;
import net.minecraft.network.chat.contents.TranslatableContents;
import net.minecraft.network.chat.numbers.BlankFormat;
import net.minecraft.network.chat.numbers.FixedFormat;
import net.minecraft.network.chat.numbers.NumberFormat;
import net.minecraft.network.chat.numbers.StyledFormat;
import net.minecraft.network.protocol.Packet;
import net.minecraft.network.protocol.common.*;
import net.minecraft.network.protocol.common.custom.BrandPayload;
import net.minecraft.network.protocol.configuration.*;
import net.minecraft.network.protocol.game.*;
import net.minecraft.network.protocol.handshake.*;
import net.minecraft.network.protocol.login.*;
import net.minecraft.network.protocol.ping.ClientboundPongResponsePacket;
import net.minecraft.network.protocol.ping.ServerboundPingRequestPacket;
import net.minecraft.resources.Identifier;
import net.minecraft.resources.RegistryDataLoader;
import net.minecraft.resources.ResourceKey;
import net.minecraft.sounds.SoundEvent;
import net.minecraft.sounds.SoundEvents;
import net.minecraft.sounds.SoundSource;
import net.minecraft.server.Bootstrap;
import net.minecraft.server.RegistryLayer;
import net.minecraft.server.level.ClientInformation;
import net.minecraft.server.network.Filterable;
import net.minecraft.server.packs.resources.ResourceProvider;
import net.minecraft.tags.TagNetworkSerialization.NetworkPayload;
import net.minecraft.world.BossEvent;
import net.minecraft.world.Difficulty;
import net.minecraft.world.InteractionHand;
import net.minecraft.world.entity.EntityTypes;
import net.minecraft.world.entity.EquipmentSlot;
import net.minecraft.world.clock.WorldClocks;
import net.minecraft.world.flag.FeatureFlags;
import net.minecraft.world.item.DyeColor;
import net.minecraft.world.item.BlockItem;
import net.minecraft.world.item.Item;
import net.minecraft.world.item.Items;
import net.minecraft.world.item.alchemy.PotionContents;
import net.minecraft.world.item.alchemy.Potions;
import net.minecraft.world.item.component.BlocksAttacks;
import net.minecraft.world.item.component.FireworkExplosion;
import net.minecraft.world.item.component.Fireworks;
import net.minecraft.world.item.component.MapPostProcessing;
import net.minecraft.world.item.component.WritableBookContent;
import net.minecraft.world.item.component.WrittenBookContent;
import net.minecraft.world.item.enchantment.ItemEnchantments;
import net.minecraft.world.item.enchantment.Enchantment;
import net.minecraft.world.item.enchantment.Enchantments;
import net.minecraft.world.level.ChunkPos;
import net.minecraft.world.level.GameType;
import net.minecraft.world.level.gamerules.GameRules;
import net.minecraft.world.level.Level;
import net.minecraft.world.level.biome.Biomes;
import net.minecraft.world.level.block.Block;
import net.minecraft.world.level.block.Blocks;
import net.minecraft.world.level.block.BarrelBlock;
import net.minecraft.world.level.block.ChiseledBookShelfBlock;
import net.minecraft.world.level.block.ChestBlock;
import net.minecraft.world.level.block.SaplingBlock;
import net.minecraft.world.level.block.VineBlock;
import net.minecraft.world.level.block.entity.BannerPatternLayers;
import net.minecraft.world.level.block.entity.BannerPatterns;
import net.minecraft.world.level.block.entity.SignText;
import net.minecraft.world.level.block.entity.SignTextSlot;
import net.minecraft.world.level.block.entity.BlockEntityType;
import net.minecraft.world.level.block.entity.BlockEntityTypes;
import net.minecraft.world.level.block.state.BlockState;
import net.minecraft.world.level.block.state.properties.AttachFace;
import net.minecraft.world.level.block.state.properties.BambooLeaves;
import net.minecraft.world.level.block.state.properties.BedPart;
import net.minecraft.world.level.block.state.properties.BlockStateProperties;
import net.minecraft.world.level.block.state.properties.DoorHingeSide;
import net.minecraft.world.level.block.state.properties.DoubleBlockHalf;
import net.minecraft.world.level.block.state.properties.RedstoneSide;
import net.minecraft.world.item.ItemStack;
import net.minecraft.world.level.block.state.properties.ChestType;
import net.minecraft.world.level.chunk.LevelChunkSection;
import net.minecraft.world.level.chunk.PalettedContainerFactory;
import net.minecraft.world.level.saveddata.maps.MapDecorationTypes;
import net.minecraft.world.level.saveddata.maps.MapId;
import net.minecraft.world.phys.BlockHitResult;
import net.minecraft.world.phys.Vec3;
import net.minecraft.world.waypoints.Waypoint;
import net.minecraft.world.scores.DisplaySlot;
import net.minecraft.world.scores.Team;
import net.minecraft.world.scores.TeamColor;
import net.minecraft.world.scores.criteria.ObjectiveCriteria;

/** A socket peer using the actual Canvas handshake, login, configuration and game codecs. */
public final class LocalClient {
    private static final Vec3 SPAWN = new Vec3(40.5, 64, 40.5);
    private static final Vec3 SAVED = new Vec3(41.5, 64, 40.5);
    private static final Vec3 DISTANT = new Vec3(1576.5, 64, 40.5);
    private static final BlockPos REMOTE_TARGET = new BlockPos(1578, 63, 40);
    private static final BlockPos TARGET = new BlockPos(42, 63, 40);
    private static final BlockPos PLACED = new BlockPos(42, 64, 41);
    private final DataInputStream in;
    private final OutputStream out;
    private final String name;
    private final UUID uuid;
    final RegistryAccess registries;
    private final Map<ResourceKey<? extends Registry<?>>, List<RegistrySynchronization.PackedRegistryEntry>> entries = new HashMap<>();
    private final Map<ResourceKey<? extends Registry<?>>, NetworkPayload> tags = new HashMap<>();
    private final ProtocolInfo<ClientGamePacketListener> client;
    final ProtocolInfo<ServerGamePacketListener> server;
    private Optional<GlobalPos> lastDeath;
    private int entityId;
    private int initialSlot;
    private int permissionLevel;
    private float expectedTickRate = 20.0f;
    private boolean expectedStorm;
    private float expectedSpawnYaw, expectedSpawnPitch;
    private Difficulty expectedDifficulty = Difficulty.EASY;
    private int teleportId;
    private boolean loadingWorld = true;
    private int threshold = -1;
    private int compressed;
    private int lightUpdates;
    private final Map<BlockPos,Integer> openers = new HashMap<>();
    private BlockEntityType<?> signType = BlockEntityTypes.SIGN;
    private Map<BlockPos,CompoundTag> restoredSigns;
    private boolean mixedSignChunk;
    private Map<BlockPos,String> restoredSpawners;
    private Map<BlockPos,BlockState> livePlot;
    private int paintingMap = -1;
    private boolean takingCartographyResult;
    private BlockPos unsupportedSnow;
    private final List<ClientboundSoundPacket> containerSounds = new ArrayList<>();
    private int trackedItem = -1;
    private final Set<Integer> orbs = new HashSet<>();
    int experience;
    private int experiencePackets;
    private ItemEnchantments repairExpected;
    private boolean repaired;
    private int orbSpawns;
    private int anvilId = -1;
    private int anvilCost = -1;
    private BlockPos stationUsePos;
    private int stationUseEvent;
    private ClientboundUpdateRecipesPacket recipeUpdate;
    private ClientboundRecipeBookSettingsPacket bookSettings;
    private ClientboundRecipeBookAddPacket initialRecipes;
    private final List<ClientboundRecipeBookAddPacket.Entry> recipeAwards = new ArrayList<>();
    private int stonecutterId = -1;
    private int stonecutIndex = -2;
    private boolean takingLoomResult;
    private int smithingId = -1;
    private int smithingError = -1;
    private int enchantingId = -1;
    private final int[] offers = new int[10];
    private int brewingId = -1;
    private int bottleBits = -1;
    private int furnaceId = -1;
    private final int[] timer = {-1, -1, -1, -1};
    private Vec3 itemPosition;
    private long gameTime = Long.MIN_VALUE;
    private long worldTime = Long.MIN_VALUE;
    float expectedClockRate = 1.0f;
    ClientboundLoginPacket lastLogin;
    @FunctionalInterface
    interface ChunkStream {
        void batch() throws Exception;
    }
    ChunkStream extraChunks;
    private ChunkPos chunkCenter;
    private int chunkRadius;
    private final Set<ChunkPos> fringeChunks = new HashSet<>();
    private int lightSections = 26;
    private boolean hasSkyLight = true;
    private final Set<Identifier> knownAdvancements = new HashSet<>();
    private boolean receivedAdvancements;
    private int departingEntity = -1;
    private boolean inCombat;
    private int landingSounds;
    private int chatIndex;
    private List<String> listenerMessages;
    private final Map<ChunkPos, ClientboundLightUpdatePacketData> lights = new HashMap<>();
    private ClientboundLightUpdatePacket lastLight;

    private static void check(boolean condition, String what) {
        if (!condition) throw new AssertionError(what);
    }

    LocalClient(Socket socket, int port, String name, LocalClient first) throws Exception {
        this(socket, port, name, first, ClientInformation.createDefault());
    }

    LocalClient(Socket socket, int port, String name, LocalClient first, ClientInformation information) throws Exception {
        this(socket, port, name, first, information, null);
    }

    LocalClient(Socket socket, int port, String name, LocalClient first, ClientInformation information,
                RegistryAccess hostRegistries) throws Exception {
        socket.connect(new InetSocketAddress("127.0.0.1", port), 3000);
        socket.setSoTimeout(45000);
        socket.setTcpNoDelay(true);
        this.name = name;
        this.uuid = UUIDUtil.createOfflinePlayerUUID(name);
        this.in = new DataInputStream(new BufferedInputStream(socket.getInputStream()));
        this.out = socket.getOutputStream();
        login(port);
        this.registries = configure(first, information, hostRegistries);
        var decorator = RegistryFriendlyByteBuf.decorator(registries);
        this.client = GameProtocols.CLIENTBOUND_TEMPLATE.bind(decorator);
        this.server = GameProtocols.SERVERBOUND_TEMPLATE.bind(decorator, new GameProtocols.Context() {
            public boolean hasInfiniteMaterials() { return true; }
            public boolean canUseCommandBlocks() { return false; }
        });
    }

    private ServerboundUseItemOnPacket pendingUse;

    <T extends PacketListener> void send(ProtocolInfo<T> protocol, Packet<? super T> packet) throws IOException {
        if (!loadingWorld && packet instanceof ServerboundUseItemOnPacket use) {
            check(pendingUse == null, "unacknowledged use on block");
            pendingUse = use;
        }
        ByteBuf body = Unpooled.buffer();
        try {
            protocol.codec().encode(body, packet);
            sendFrame(body);
        } finally {
            body.release();
        }
    }

    private void sendFrame(ByteBuf body) throws IOException {
        ByteBuf frame = Unpooled.buffer();
        try {
            // Every serverbound message in this exchange fits under 256 bytes.
            check(threshold < 0 || body.readableBytes() < threshold, "large probe request");
            VarInt.write(frame, body.readableBytes() + (threshold < 0 ? 0 : 1));
            if (threshold >= 0) frame.writeByte(0);
            frame.writeBytes(body);
            frame.readBytes(out, frame.readableBytes());
        } finally {
            frame.release();
        }
    }

    // The patched ItemStack encoder requires a running MinecraftServer for
    // its component sanitizer. Use the field codecs for an unmodified stack
    // and require the full serverbound decoder to accept the resulting bytes.
    void give(int slot, Item item, int count) throws IOException {
        give(slot, item, count, DataComponentPatch.EMPTY);
    }

    void give(int slot, Item item, int count, DataComponentPatch patch) throws IOException {
        var body = new RegistryFriendlyByteBuf(Unpooled.buffer(), registries);
        try {
            body.writeVarInt(57);
            body.writeShort(slot);
            body.writeVarInt(count);
            Item.STREAM_CODEC.encode(body, item.builtInRegistryHolder());
            body.writeVarInt(patch.size());
            body.writeVarInt(0);
            for (var type : List.of(DataComponents.DAMAGE, DataComponents.REPAIR_COST)) {
                if (patch.map.get(type) instanceof Integer value) {
                    DataComponentType.STREAM_CODEC.encode(body,type);
                    StreamCodec<RegistryFriendlyByteBuf,Integer> codec = type.streamCodec().cast();
                    codec.apply(ByteBufCodecs.registryFriendlyLengthPrefixed(Integer.MAX_VALUE)).encode(body,value);
                }
            }
            if (patch.map.get(DataComponents.POTION_CONTENTS) instanceof PotionContents potion) {
                DataComponentType.STREAM_CODEC.encode(body, DataComponents.POTION_CONTENTS);
                PotionContents.STREAM_CODEC.apply(ByteBufCodecs.registryFriendlyLengthPrefixed(Integer.MAX_VALUE)).encode(body, potion);
            }
            if (patch.map.get(DataComponents.BANNER_PATTERNS) instanceof BannerPatternLayers patterns) {
                DataComponentType.STREAM_CODEC.encode(body, DataComponents.BANNER_PATTERNS);
                BannerPatternLayers.STREAM_CODEC.apply(ByteBufCodecs.registryFriendlyLengthPrefixed(Integer.MAX_VALUE)).encode(body, patterns);
            }
            for (var type : List.of(DataComponents.ENCHANTMENTS, DataComponents.STORED_ENCHANTMENTS)) {
                if (!(patch.map.get(type) instanceof ItemEnchantments levels)) continue;
                DataComponentType.STREAM_CODEC.encode(body, type);
                StreamCodec<RegistryFriendlyByteBuf,ItemEnchantments> codec = type.streamCodec().cast();
                codec.apply(ByteBufCodecs.registryFriendlyLengthPrefixed(Integer.MAX_VALUE)).encode(body, levels);
            }
            var copy = body.duplicate();
            var packet = (ServerboundSetCreativeModeSlotPacket)server.codec().decode(copy);
            check(!copy.isReadable() && packet.slotNum() == slot && packet.itemStack().is(item)
                && packet.itemStack().getCount() == count && packet.itemStack().getComponentsPatch().equals(patch), "creative stack");
            sendFrame(body);
        } finally {
            body.release();
        }
    }

    private int length() throws IOException {
        int length = 0;
        for (int shift = 0; shift < 21; shift += 7) {
            int b = in.readUnsignedByte();
            length |= (b & 127) << shift;
            if (b < 128) return length;
        }
        throw new IOException("Frame length exceeds 21 bits");
    }

    private Packet<?> receive(ProtocolInfo<?> protocol) throws Exception {
        byte[] bytes = new byte[length()];
        in.readFully(bytes);
        ByteBuf body = Unpooled.wrappedBuffer(bytes);
        try {
            if (threshold >= 0) {
                int size = VarInt.read(body);
                if (size == 0) {
                    check(body.readableBytes() < threshold, "uncompressed packet above threshold");
                } else {
                    check(size >= threshold && size <= 8 * 1024 * 1024, "invalid inflated size");
                    var zlib = new Inflater();
                    byte[] decoded = new byte[size + 1];
                    try {
                        zlib.setInput(bytes, body.readerIndex(), body.readableBytes());
                        int read = zlib.inflate(decoded);
                        check(read == size && zlib.finished() && zlib.getRemaining() == 0, "incomplete zlib frame");
                    } finally {
                        zlib.end();
                    }
                    ++compressed;
                    body.release();
                    body = Unpooled.wrappedBuffer(decoded, 0, size);
                }
            }
            int id = VarInt.read(body.duplicate());
            var packet = protocol.codec().decode(body);
            check(!body.isReadable(), "trailing bytes in " + packet.type());
            if (packet instanceof ClientboundLoginPacket login) {
                check(id == 50, "wrong play login ID");
                switchLevel(login.commonPlayerSpawnInfo());
            }
            if (protocol == client && packet instanceof ClientboundPostEffectsPacket) check(id == 83, "wrong post effects ID");
            if (packet instanceof ClientboundSetPlayerInventoryPacket) check(id == 110, "wrong inventory ID");
            if (packet instanceof ClientboundSetHeldSlotPacket) check(id == 107, "wrong held slot ID");
            if (packet instanceof ClientboundTrackedWaypointPacket) check(id == 141, "wrong waypoint ID");
            if (packet instanceof ClientboundSetChunkCacheCenterPacket center)
                chunkCenter = new ChunkPos(center.getX(), center.getZ());
            if (packet instanceof ClientboundSetChunkCacheRadiusPacket radius) chunkRadius = radius.getRadius();
            return packet;
        } finally {
            body.release();
        }
    }

    @SuppressWarnings("deprecation") // Server mappings expose only this public handshake constructor.
    private void login(int port) throws Exception {
        final int version = SharedConstants.getCurrentVersion().protocolVersion();
        check(version == 777, "unexpected server version");
        send(HandshakeProtocols.SERVERBOUND, new ClientIntentionPacket(version, "localhost", port, ClientIntent.LOGIN));
        send(LoginProtocols.SERVERBOUND, new ServerboundHelloPacket(name, UUID.randomUUID()));
        threshold = ((ClientboundLoginCompressionPacket)receive(LoginProtocols.CLIENTBOUND)).getCompressionThreshold();
        check(threshold == 256, "compression threshold");
        var profile = ((ClientboundLoginFinishedPacket)receive(LoginProtocols.CLIENTBOUND)).gameProfile();
        check(profile.name().equals(name) && profile.id().equals(uuid), "offline identity");
        send(LoginProtocols.SERVERBOUND, ServerboundLoginAcknowledgedPacket.INSTANCE);
    }

    private static <T> void install(Registry<T> registry, NetworkPayload tags) {
        if (tags != null) registry.prepareTagReload(tags.resolve(registry)).apply();
    }

    private RegistryAccess configure(LocalClient first, ClientInformation information,
                                     RegistryAccess hostRegistries) throws Exception {
        send(ConfigurationProtocols.SERVERBOUND, new ServerboundClientInformationPacket(information));
        var brand = (ClientboundCustomPayloadPacket)receive(ConfigurationProtocols.CLIENTBOUND);
        check(brand.payload() instanceof BrandPayload b && b.brand().equals("Rustolia"), "server brand");
        var features = (ClientboundUpdateEnabledFeaturesPacket)receive(ConfigurationProtocols.CLIENTBOUND);
        check(features.features().equals(FeatureFlags.REGISTRY.toNames(FeatureFlags.DEFAULT_FLAGS)), "enabled features");
        var packs = (ClientboundSelectKnownPacks)receive(ConfigurationProtocols.CLIENTBOUND);
        check(packs.knownPacks().isEmpty(), "known pack request");
        send(ConfigurationProtocols.SERVERBOUND, new ServerboundSelectKnownPacks(List.of()));

        Packet<?> packet;
        while ((packet = receive(ConfigurationProtocols.CLIENTBOUND)) instanceof ClientboundRegistryDataPacket data) {
            check(entries.put(data.registry(), data.entries()) == null, "duplicate synchronized registry");
            check(data.entries().stream().allMatch(e -> e.data().isPresent()), "missing registry data");
        }
        check(entries.size() == RegistryDataLoader.SYNCHRONIZED_REGISTRIES.size()
            && RegistryDataLoader.SYNCHRONIZED_REGISTRIES.stream().allMatch(data -> entries.containsKey(data.key())),
            "incorrect synchronized registries");
        tags.putAll(((ClientboundUpdateTagsPacket)packet).tags());
        check(tags.containsKey(Registries.BLOCK) && tags.containsKey(Registries.ITEM), "missing tags");
        // Paper's delayed Bukkit registries can only be populated once per
        // JVM. Compare all decoded data before sharing the loaded registries.
        if (first != null) {
            check(first.entries.equals(entries) && first.tags.equals(tags), "clients received different registries");
        }
        // The in-process host already installed Paper's process-wide registries.
        var access = first != null ? first.registries
            : hostRegistries != null ? hostRegistries : loadRegistries();
        check(receive(ConfigurationProtocols.CLIENTBOUND) instanceof ClientboundFinishConfigurationPacket,
            "missing finish configuration");
        send(ConfigurationProtocols.SERVERBOUND, ServerboundFinishConfigurationPacket.INSTANCE);
        return access;
    }

    private RegistryAccess loadRegistries() {
        var layers = RegistryLayer.createRegistryAccess();
        var builtins = layers.getLayer(RegistryLayer.STATIC);
        builtins.registries().forEach(reg -> install(reg.value(), tags.get(reg.key())));
        Map<ResourceKey<? extends Registry<?>>, RegistryDataLoader.NetworkedRegistryData> data = new HashMap<>();
        entries.forEach((key, list) -> data.put(key, new RegistryDataLoader.NetworkedRegistryData(
            list, tags.getOrDefault(key, NetworkPayload.EMPTY))));
        var world = RegistryDataLoader.load(data, ResourceProvider.EMPTY, builtins.listRegistries().toList(),
            RegistryDataLoader.SYNCHRONIZED_REGISTRIES, Runnable::run).join();
        var access = layers.replaceFrom(RegistryLayer.WORLD, world).compositeAccess();
        BuiltInRegistries.DATA_COMPONENT_INITIALIZERS.build(access).forEach(components -> components.apply());
        return access;
    }

    private static void checkLight(ClientboundLightUpdatePacketData light) {
        checkLayers(light.skyYMask(), light.emptySkyYMask(), light.skyUpdates());
        checkLayers(light.blockYMask(), light.emptyBlockYMask(), light.blockUpdates());
    }

    private static void checkLayers(BitSet data, BitSet empty, List<byte[]> layers) {
        checkLayers(data, empty, layers, 26);
    }

    static void checkLayers(BitSet data, BitSet empty, List<byte[]> layers, int sections) {
        var coverage = (BitSet)data.clone();
        coverage.or(empty);
        check(!data.intersects(empty) && coverage.length() == sections && coverage.cardinality() == sections
            && layers.size() == data.cardinality(), "invalid lighting masks");
        for (var bytes : layers) check(bytes.length == 2048, "invalid light layer");
    }

    private static int nibble(BitSet data, List<byte[]> layers, BlockPos pos) {
        int section = (pos.getY() >> 4) + 5;
        if (!data.get(section)) return 0;
        var bytes = layers.get(data.get(0, section).cardinality());
        int offset = ((pos.getY() & 15) << 8) | ((pos.getZ() & 15) << 4) | (pos.getX() & 15);
        return (bytes[offset >> 1] >> ((offset & 1) * 4)) & 15;
    }

    private static int sky(ClientboundLightUpdatePacketData light, BlockPos pos) {
        return nibble(light.skyYMask(), light.skyUpdates(), pos);
    }

    private void readChunk(ClientboundLevelChunkWithLightPacket chunk, PalettedContainerFactory palettes,
                                  Set<ChunkPos> remaining, Block target, Block placed) {
        int x = chunk.x(), z = chunk.z();
        check(remaining.remove(new ChunkPos(x, z)), "unexpected chunk " + x + "," + z);
        var light = chunk.lightData();
        checkLight(light);
        if (x == 2 && z == 2) {
            check(sky(light, new BlockPos(40, 63, 40)) == 0, "sky inside grass");
            check(sky(light, new BlockPos(40, 64, 40)) == 15, "no sky at spawn");
            check(sky(light, TARGET) == (target == Blocks.AIR ? 15 : 0), "light at break target");
        }
        var data = chunk.chunkData().getReadBuffer();
        try {
            for (int y = -4; y < 20; ++y) {
                var section = new LevelChunkSection(palettes, null, null, y);
                section.read(data);
                if (circuit != null && y == 4) circuit.read(x, z, section);
                check(section.getNoiseBiome(0, 0, 0).is(Biomes.PLAINS), "wrong biome");
                if (livePlot != null) {
                    for (var entry : livePlot.entrySet()) {
                        var pos = entry.getKey();
                        if (pos.getX() >> 4 == x && pos.getY() >> 4 == y && pos.getZ() >> 4 == z)
                            entry.setValue(section.getBlockState(pos.getX() & 15, pos.getY() & 15, pos.getZ() & 15));
                    }
                }
                if (x == 2 && z == 2) {
                    checkState(section, y, TARGET, target);
                    checkState(section, y, PLACED, placed);
                    if (placed == Blocks.WHEAT) checkState(section, y, PLACED.below(), Blocks.FARMLAND);
                    if (restoredSpawners != null) {
                        for (var pos : restoredSpawners.keySet()) checkState(section, y, pos, Blocks.SPAWNER);
                    }
                } else if (x == 98 && z == 2) {
                    checkState(section, y, REMOTE_TARGET, Blocks.GRASS_BLOCK);
                }
            }
            check(!data.isReadable(), "trailing section data");
            if (restoredSigns != null) {
                chunk.chunkData().forEachBlockEntityTag(x, z, (pos, kind, tag) -> {
                    if (mixedSignChunk && kind != signType) return;
                    check(kind == signType && !restoredSigns.containsKey(pos), "unexpected sign entity " + pos);
                    restoredSigns.put(pos.immutable(), tag);
                });
            }
            if (restoredSpawners != null) {
                chunk.chunkData().forEachBlockEntityTag(x, z, (pos, kind, tag) -> {
                    var mob = restoredSpawners.remove(pos);
                    check(mob != null && kind == BlockEntityTypes.MOB_SPAWNER, "unexpected saved entity at " + pos);
                    checkSpawnerTag(tag, mob);
                });
            }
        } finally {
            data.release();
        }
    }

    private static void checkState(LevelChunkSection section, int y, BlockPos pos, Block expected) {
        if (y == (pos.getY() >> 4)) {
            var state = section.getBlockState(pos.getX() & 15, pos.getY() & 15, pos.getZ() & 15);
            check(state.is(expected), "unexpected block at " + pos + ": " + state);
            if (expected == Blocks.WHEAT) check(state.getValue(BlockStateProperties.AGE_7) == 7, "immature saved wheat");
        }
    }

    int sharedFlags;
    int frozenTicks;
    net.minecraft.world.entity.Pose stance = net.minecraft.world.entity.Pose.STANDING;
    private int airSupply = 300;
    private int lowestAir = 300;
    private boolean burning;
    private boolean ignited;
    private boolean checkingFoodEffects;
    private int poisonHits;
    private float extraHealth;

    private int movementTarget(Packet<? super ClientGamePacketListener> move) {
        // The Java move packet exposes the delta but keeps its entity ID
        // protected. Recover the ID from the same play codec the client uses.
        var bytes = Unpooled.buffer();
        int id;
        try {
            client.codec().encode(bytes, move);
            VarInt.read(bytes);
            id = VarInt.read(bytes);
        } finally {
            bytes.release();
        }
        return id;
    }

    private boolean groundStep(ClientboundMoveEntityPacket.Pos move) {
        int id = movementTarget(move);
        if (orbs.contains(id)) return true;
        if (id != trackedItem) return false;
        var codec = new VecDeltaCodec();
        codec.setBase(itemPosition);
        itemPosition = move.getPositionDelta().decode(codec).endPosition();
        check(itemPosition.y >= 63.9999 && itemPosition.y < 69, "relative item position " + itemPosition);
        return true;
    }

    void checkOpeners(BlockPos position, int expected) {
        check(openers.getOrDefault(position, -1) == expected, "opener count at " + position + " " + openers);
    }

    private List<ClientboundSoundPacket> leverSounds;

    List<ClientboundSoundPacket> enableLeverSounds() {
        leverSounds = new ArrayList<>();
        return leverSounds;
    }

    void checkContainerSound(int number, SoundEvent event, Vec3 origin) {
        check(containerSounds.size() == number, "sound count " + containerSounds.size());
        var packet = containerSounds.getLast();
        check(packet.getSound().value() == event && new Vec3(packet.getX(), packet.getY(), packet.getZ()).equals(origin),
            "wrong container sound or offset");
    }

    // Tool changes can land on either side of the inventory acknowledgement.
    // Check the actual pinned main-hand component, including zero modifiers.
    private boolean heldSpeed(Packet<?> packet) {
        if (!(packet instanceof ClientboundUpdateAttributesPacket attributes)
                || attributes.getValues().size() != 1) return false;
        var value = attributes.getValues().getFirst();
        if (!value.attribute().equals(net.minecraft.world.entity.ai.attributes.Attributes.ATTACK_SPEED)) return false;
        check(attributes.getEntityId() > 0 && value.base() == 4., "wrong tool attribute base " + value);
        if (value.modifiers().isEmpty()) return true;
        check(value.modifiers().size() == 1, "unexpected attack modifiers " + value);
        var modifier = value.modifiers().iterator().next();
        var empty = net.minecraft.world.item.component.ItemAttributeModifiers.EMPTY;
        check(BuiltInRegistries.ITEM.stream().anyMatch(item -> item.getDefaultInstance()
            .getOrDefault(DataComponents.ATTRIBUTE_MODIFIERS, empty).modifiers().stream().anyMatch(entry ->
                entry.attribute().equals(value.attribute()) && entry.modifier().equals(modifier)
                    && entry.slot().test(net.minecraft.world.entity.EquipmentSlot.MAINHAND))),
            "unknown held modifier " + modifier);
        return true;
    }

    void checkHeldSpeed(Item item) throws Exception {
        var packet = next(ClientboundUpdateAttributesPacket.class);
        check(heldSpeed(packet) && packet.getEntityId() == entityId, "wrong held speed recipient");
        var value = packet.getValues().getFirst();
        var expected = item.getDefaultInstance().getOrDefault(DataComponents.ATTRIBUTE_MODIFIERS,
            net.minecraft.world.item.component.ItemAttributeModifiers.EMPTY).modifiers().stream()
            .filter(entry -> entry.attribute().equals(value.attribute()))
            .map(entry -> entry.modifier()).toList();
        check(expected.equals(List.copyOf(value.modifiers())), "wrong held speed for " + item);
    }

    void checkFringeBatch(ChunkPos center, int radius, Set<ChunkPos> loaded, int sections, boolean sky) throws Exception {
        int count = 0;
        var palettes = PalettedContainerFactory.create(registries);
        while (true) {
            var packet = receive(client);
            if (packet instanceof ClientboundChunkBatchFinishedPacket finish) {
                check(count > 0 && finish.batchSize() == count, name + " wrong fringe batch size");
                send(server, new ServerboundChunkBatchReceivedPacket(10.0f));
                return;
            }
            check(packet instanceof ClientboundLevelChunkWithLightPacket, name + " expected fringe chunk, got " + packet.type());
            var chunk = (ClientboundLevelChunkWithLightPacket) packet;
            var pos = new ChunkPos(chunk.x(), chunk.z());
            int dx = Math.abs(pos.x() - center.x()), dz = Math.abs(pos.z() - center.z());
            // Canvas uses the neighboring view for sending, outside the synchronous core.
            check(Math.max(dx, dz) > 2 && Math.max(dx, dz) <= radius + 1
                && net.minecraft.server.level.ChunkTrackingView.isWithinDistance(center.x(), center.z(), radius, pos.x(), pos.z(), true),
                name + " unexpected fringe chunk " + pos + " at center " + center + " (radius " + radius + ")");
            var data = chunk.chunkData().getReadBuffer();
            try {
                int bottom = sections == 26 ? -4 : 0;
                for (int section = bottom; section < bottom + sections - 2; section++)
                    new LevelChunkSection(palettes, null, null, section).read(data);
                check(!data.isReadable(), name + " trailing fringe chunk bytes");
            } finally {
                data.release();
            }
            loaded.add(pos);
            var light = chunk.lightData();
            checkLayers(light.skyYMask(), light.emptySkyYMask(), light.skyUpdates(), sky ? sections : 0);
            checkLayers(light.blockYMask(), light.emptyBlockYMask(), light.blockUpdates(), sections);
            count++;
        }
    }

    private boolean handleFringe(Packet<?> packet) throws Exception {
        if (packet instanceof ClientboundChunkBatchStartPacket && chunkCenter != null) {
            if (extraChunks != null) extraChunks.batch();
            else checkFringeBatch(chunkCenter, chunkRadius, fringeChunks, lightSections, hasSkyLight);
            return true;
        }
        return packet instanceof ClientboundForgetLevelChunkPacket forget && fringeChunks.remove(forget.pos());
    }

    ClientboundRecipeBookAddPacket initialRecipeBook() {
        return initialRecipes;
    }

    Packet<?> receivePlayPacket() throws Exception {
        return receive(client);
    }

    private Packet<?> receiveGameplay() throws Exception {
        Packet<?> packet;
        do {
            packet = receive(client);
        } while (handleFringe(packet));
        return packet;
    }

    <T extends Packet<?>> T next(Class<T> type) throws Exception {
        return next(type, null);
    }

    private <T extends Packet<?>> T next(Class<? extends T> expected, Class<? extends T> alternative) throws Exception {
        while (true) {
            var packet = receive(client);
            var type = alternative != null && alternative.isInstance(packet) ? alternative : expected;
            if (packet instanceof ClientboundLevelChunkWithLightPacket chunk && type.isInstance(packet))
                fringeChunks.remove(new ChunkPos(chunk.x(), chunk.z()));
            if (craftingClickId >= 0 && packet instanceof ClientboundContainerSetSlotPacket update) {
                check(update.getContainerId() == craftingClickId && update.getSlot() == 0, "wrong crafting preview slot");
                craftingUpdates.add(update);
                continue;
            }
            if (!type.isInstance(packet) && heldSpeed(packet)) continue;
            if (punch != null && punch.consume(packet)) continue;
            if (toss != null && toss.consume(packet)) {
                if (type.isInstance(packet)) return type.cast(packet);
                continue;
            }
            if (trialSoundPending && packet instanceof ClientboundSoundPacket sound) {
                checkOmenSound(sound, SoundEvents.APPLY_EFFECT_TRIAL_OMEN);
                trialSoundPending = false;
                if (type.isInstance(packet)) return type.cast(packet);
                continue;
            }
            if (hiddenSpeedPeer != null && packet instanceof ClientboundSetEntityDataPacket meta
                    && meta.id() == hiddenSpeedPeer.entityId) {
                // No visible particles makes areAllEffectsAmbient true. The
                // empty display list is already synchronized and stays clean.
                var fields = meta.packedItems();
                check(fields.size() == 1 && fields.getFirst().id() == 11 && Boolean.TRUE.equals(fields.getFirst().value()),
                    name + " wrong hidden effect metadata " + fields);
                hiddenSpeedPeer = null;
                checkSpeedAttribute(next(ClientboundUpdateAttributesPacket.class), meta.id(), 2);
                if (type.isInstance(packet)) return type.cast(packet);
                continue;
            }
            if (clearingSpeedPeer != null && packet instanceof ClientboundUpdateAttributesPacket attributes
                    && attributes.getEntityId() == clearingSpeedPeer.entityId) {
                checkSpeedAttribute(attributes, clearingSpeedPeer.entityId, 0);
                clearingSpeedPeer = null;
                if (type.isInstance(packet)) return type.cast(packet);
                continue;
            }
            if (grant != null && grant.consume(packet)) continue;
            if (regionDisplays != null && regionDisplays.collect(packet)) continue;
            if (listenerMessages != null && !type.isInstance(packet) && packet instanceof ClientboundSystemChatPacket chat) {
                check(!chat.overlay(), "unexpected plugin listener overlay");
                listenerMessages.add(chat.content().getString());
                continue;
            }
            if (packet instanceof ClientboundKeepAlivePacket ping) {
                if (type.isInstance(packet)) return type.cast(packet);
                send(server, new ServerboundKeepAlivePacket(ping.getId()));
            } else if (packet instanceof ClientboundTrackedWaypointPacket waypoint) {
                if (type.isInstance(packet)) return type.cast(packet);
                if (waypoints != null) waypoints.add(waypoint);
            } else if (paintingMap >= 0 && packet instanceof ClientboundMapItemDataPacket map
                    && map.mapId().id() == paintingMap) {
                // The held map can keep painting while we open the table or change slots.
                checkMapUpdate(map, paintingMap, paintingMap, false);
                if (type.isInstance(packet)) return type.cast(packet);
            } else if (lectern != null && lectern.collect(packet)) {
                if (type.isInstance(packet)) return type.cast(packet);
            } else if (livePlot != null && packet instanceof ClientboundBlockUpdatePacket change) {
                livePlot.replace(change.getPos(), change.getBlockState());
                if (type.isInstance(packet)) return type.cast(packet);
            } else if (unsupportedSnow != null && packet instanceof ClientboundLevelEventPacket event) {
                check(event.getType() == 2001 && event.getPos().equals(unsupportedSnow)
                    && event.getData() == Block.getId(Blocks.SNOW.defaultBlockState()), "unexpected snow break effect");
                unsupportedSnow = null;
            } else if (circuit != null && packet instanceof ClientboundBlockUpdatePacket change) {
                circuit.update(change);
                if (type.isInstance(packet)) return type.cast(packet);
            } else if (circuit != null && packet instanceof ClientboundSoundPacket sound) {
                circuit.sound(sound);
                if (type.isInstance(packet)) return type.cast(packet);
            } else if (leverSounds != null && packet instanceof ClientboundSoundPacket sound
                    && sound.getSound().value() == SoundEvents.LEVER_CLICK) {
                check(sound.getSource() == SoundSource.BLOCKS && sound.getVolume() == 0.3F
                    && (sound.getPitch() == 0.5F || sound.getPitch() == 0.6F), "unexpected lever click");
                leverSounds.add(sound);
                if (type.isInstance(packet)) return type.cast(packet);
            } else if (packet instanceof ClientboundBlockEventPacket lid
                    && (lid.getBlock() == Blocks.CHEST || lid.getBlock() == Blocks.ENDER_CHEST)) {
                check(lid.getB0() == 1 && lid.getB1() <= 4, "invalid lid event");
                openers.put(lid.getPos(), lid.getB1());
                if (type.isInstance(packet)) return type.cast(packet);
            } else if (takingCartographyResult && packet instanceof ClientboundSoundPacket sound
                    && sound.getSound().value() == SoundEvents.UI_CARTOGRAPHY_TABLE_TAKE_RESULT) {
                check(sound.getSource() == SoundSource.BLOCKS && sound.getPitch() == 1F && sound.getVolume() == 1F,
                    "cartography audio");
                containerSounds.add(sound);
                takingCartographyResult = false;
            } else if (takingLoomResult && packet instanceof ClientboundSoundPacket sound
                    && sound.getSound().value() == SoundEvents.UI_LOOM_TAKE_RESULT) {
                check(sound.getSource() == SoundSource.BLOCKS && sound.getPitch() == 1F && sound.getVolume() == 1F,
                    "loom audio");
                containerSounds.add(sound);
                takingLoomResult = false;
            } else if (landingSounds > 0 && packet instanceof ClientboundSoundPacket sound
                    && sound.getSource() == SoundSource.PLAYERS) {
                boolean impact = landingSounds == 2;
                check(sound.getSound().value() == (impact ? SoundEvents.PLAYER_BIG_FALL : SoundEvents.GRASS_FALL)
                    && sound.getVolume() == (impact ? 1F : 0.5F) && sound.getPitch() == (impact ? 1F : 0.75F)
                    && new Vec3(sound.getX(), sound.getY(), sound.getZ()).equals(SPAWN), "unexpected fall sound");
                --landingSounds;
            } else if (packet instanceof ClientboundSoundPacket sound && sound.getSource() == SoundSource.BLOCKS) {
                if (doorSound != null) {
                    check(sound.getSound().value() == doorSound && sound.getVolume() == 1
                        && sound.getPitch() >= 0.9F && sound.getPitch() <= 1
                        && new Vec3(sound.getX(), sound.getY(), sound.getZ()).equals(Vec3.atCenterOf(doorSoundPos)),
                        "wrong powered door or gate sound " + sound.getSound());
                    doorSound = null;
                    continue;
                }
                if (pendingUse != null && type.isInstance(packet)
                    && (sound.getSound().value() == SoundEvents.FIRECHARGE_USE || sound.getSound().value() == SoundEvents.BOOK_PUT))
                    return type.cast(packet);
                if (interactionSound != null) {
                    check(sound.getSound().value() == interactionSound && sound.getVolume() == 1F && sound.getPitch() == interactionPitch
                        && new Vec3(sound.getX(), sound.getY(), sound.getZ()).equals(Vec3.atCenterOf(interactionSoundPos)), "interaction sound");
                    interactionSound = null;
                    interactionPitch = 1F;
                    if (type.isInstance(packet)) return type.cast(packet);
                    continue;
                }
                if (expectedCauldronSound != null) {
                    check(sound.getSound().value() == expectedCauldronSound && sound.getVolume() == 1F && sound.getPitch() == 1F
                        && new Vec3(sound.getX(), sound.getY(), sound.getZ()).equals(new Vec3(40.5, 64.5, 42.5)),
                        "incorrect cauldron sound " + sound.getSound());
                    expectedCauldronSound = null;
                    if (type.isInstance(packet)) return type.cast(packet);
                    continue;
                }
                check(Set.of(SoundEvents.CHEST_OPEN, SoundEvents.CHEST_CLOSE, SoundEvents.ENDER_CHEST_OPEN,
                    SoundEvents.ENDER_CHEST_CLOSE, SoundEvents.BARREL_OPEN, SoundEvents.BARREL_CLOSE)
                    .contains(sound.getSound().value()), "unexpected block sound " + sound.getSound()
                        + " at " + new Vec3(sound.getX(), sound.getY(), sound.getZ()));
                check(sound.getPitch() >= 0.9F && sound.getPitch() <= 1F && sound.getVolume() == 0.5F, "container audio");
                containerSounds.add(sound);
                if (type.isInstance(packet)) return type.cast(packet);
            } else if (packet instanceof ClientboundPlayerInfoUpdatePacket info
                    && info.actions().equals(EnumSet.of(ClientboundPlayerInfoUpdatePacket.Action.UPDATE_LATENCY))) {
                check(!info.entries().isEmpty() && info.entries().stream().allMatch(entry -> entry.latency() >= 0),
                    "invalid player latency");
                if (type.isInstance(packet)) return type.cast(packet);
            } else if (packet instanceof ClientboundMoveEntityPacket.Pos motion && groundStep(motion)) {
                // Applied to the tracked item or a visible orb.
            } else if (packet instanceof ClientboundMoveEntityPacket.Pos periodic
                    && periodic.getPositionDelta() instanceof VecDelta.Linear d
                    && d.xa() == 0 && d.ya() == 0 && d.za() == 0 && !type.isInstance(packet)) {
                // A stationary tracked entity refreshes its position every 60 ticks.
            } else if (packet instanceof ClientboundAddEntityPacket spawn && spawn.getType() == EntityTypes.EXPERIENCE_ORB) {
                check(orbs.add(spawn.getId()), "duplicate experience orb");
                ++orbSpawns;
            } else if (checkingFoodEffects && packet instanceof ClientboundSetEntityDataPacket meta
                    && meta.id() == entityId && meta.packedItems().size() == 1 && meta.packedItems().getFirst().id() == 17) {
                extraHealth = (Float)meta.packedItems().getFirst().value();
                check(extraHealth >= 0 && extraHealth <= 16, "absorption amount " + extraHealth);
            } else if (checkingFoodEffects && packet instanceof ClientboundDamageEventPacket hit) {
                check(hit.entityId() == entityId && hit.sourceType().is(net.minecraft.world.damagesource.DamageTypes.MAGIC),
                    "unexpected poison damage");
                poisonHits++;
            } else if (packet instanceof ClientboundSetEntityDataPacket meta && meta.id() == entityId
                    && meta.packedItems().stream().allMatch(field -> field.id() <= 1 || field.id() == 6 || field.id() == 7)) {
                for (var field : meta.packedItems()) {
                    if (field.id() == 1) {
                        airSupply = (Integer)field.value();
                        lowestAir = Math.min(lowestAir, airSupply);
                    } else if (field.id() == 6) {
                        stance = (net.minecraft.world.entity.Pose)field.value();
                    } else if (field.id() == 7) {
                        frozenTicks = (Integer)field.value();
                    } else {
                        sharedFlags = Byte.toUnsignedInt((Byte)field.value());
                        burning = (sharedFlags & 1) != 0;
                        ignited |= burning;
                    }
                }
                if (type.isInstance(packet)) return type.cast(packet);
            } else if (packet instanceof ClientboundSetEntityDataPacket meta && orbs.contains(meta.id())) {
                check(meta.packedItems().stream().anyMatch(field -> field.id() == 8 && field.value() instanceof Integer amount
                    && amount > 0), "orb value metadata");
            } else if (packet instanceof ClientboundEntityPositionSyncPacket motion && orbs.contains(motion.id())) {
                check(Double.isFinite(motion.position().endPosition().length()), "orb position");
            } else if (packet instanceof ClientboundSetEntityMotionPacket motion && orbs.contains(motion.id())) {
                check(Double.isFinite(motion.movement().length()), "orb motion");
            } else if (packet instanceof ClientboundTakeItemEntityPacket take && orbs.contains(take.getItemId())) {
                check(take.getPlayerId() == entityId && take.getAmount() == 1, "orb collection");
            } else if (packet instanceof ClientboundRemoveEntitiesPacket gone && gone.entityIds().size() == 1
                    && orbs.remove(gone.entityIds().getInt(0))) {
                // The last collection or an orb merge removes the entity.
            } else if (packet instanceof ClientboundSetPlayerInventoryPacket slot
                    && slot.slot() == 0 && repairExpected != null) {
                check(!repaired && slot.contents().is(Items.IRON_PICKAXE)
                    && slot.contents().getDamageValue() == 0
                    && repairExpected.equals(slot.contents().get(DataComponents.ENCHANTMENTS)),
                    "Mending changed the wrong stack or lost components");
                repaired = true;
            } else if (packet instanceof ClientboundSetExperiencePacket xp) {
                ++experiencePackets;
                experience = xp.getTotalExperience();
                check(experience >= 0 && xp.getExperienceLevel() >= 0 && xp.getExperienceProgress() >= 0
                    && xp.getExperienceProgress() < 1, "invalid experience");
                if (type.isInstance(packet)) return type.cast(packet);
            } else if (packet instanceof ClientboundUpdateRecipesPacket recipes) {
                recipeUpdate = recipes;
                if (type.isInstance(packet)) return type.cast(packet);
            } else if (packet instanceof ClientboundRecipeBookSettingsPacket settings) {
                check(initialRecipes == null, "late recipe book settings");
                bookSettings = settings;
            } else if (packet instanceof ClientboundRecipeBookAddPacket recipes) {
                check(bookSettings != null, "missing recipe book settings");
                if (recipes.replace()) {
                    check(initialRecipes == null && recipes.entries().stream().noneMatch(e -> e.notification()),
                        "unexpected recipe book replacement");
                    initialRecipes = recipes;
                } else {
                    check(initialRecipes != null && !recipes.entries().isEmpty(), "unexpected recipe unlock");
                    recipeAwards.addAll(recipes.entries());
                }
            } else if (packet instanceof ClientboundContainerSetDataPacket field && stonecutterId >= 0) {
                check(field.getContainerId() == stonecutterId && field.getId() == 0, "stonecutter recipe field");
                stonecutIndex = field.getValue();
            } else if (packet instanceof ClientboundContainerSetDataPacket field && smithingId >= 0) {
                check(field.getContainerId() == smithingId && field.getId() == 0, "smithing data field");
                smithingError = field.getValue();
            } else if (packet instanceof ClientboundLevelEventPacket event && stationUsePos != null
                    && event.getType() == stationUseEvent) {
                check(event.getPos().equals(stationUsePos) && event.getData() == 0 && !event.isGlobalEvent(), "workstation use sound");
                stationUsePos = null;
            } else if (packet instanceof ClientboundContainerSetDataPacket field && anvilId >= 0) {
                check(field.getContainerId() == anvilId && field.getId() == 0, "anvil cost field");
                anvilCost = field.getValue();
            } else if (packet instanceof ClientboundBlockUpdatePacket wear && anvilId >= 0 && pendingUse == null) {
                check(wear.getPos().equals(TARGET.above()) && wear.getBlockState().is(Blocks.CHIPPED_ANVIL)
                    && wear.getBlockState().getValue(net.minecraft.world.level.block.AnvilBlock.FACING) == Direction.WEST,
                    "anvil wear changed facing");
            } else if (packet instanceof ClientboundContainerSetDataPacket field && enchantingId >= 0) {
                check(field.getContainerId() == enchantingId && field.getId() >= 0 && field.getId() < 10, "enchanting data id");
                offers[field.getId()] = field.getValue();
            } else if (packet instanceof ClientboundContainerSetDataPacket field && brewingId >= 0) {
                check(field.getContainerId() == brewingId && field.getId() >= 0 && field.getId() < 4, "brewing timer id");
                timer[field.getId()] = field.getValue();
            } else if (packet instanceof ClientboundBlockUpdatePacket change && brewingId >= 0 && pendingUse == null) {
                check(change.getPos().equals(TARGET.west().above()) && change.getBlockState().is(Blocks.BREWING_STAND),
                    "unexpected stand block update");
                bottleBits = 0;
                for (int i=0;i<3;i++) {
                    var property = net.minecraft.world.level.block.BrewingStandBlock.HAS_BOTTLE[i];
                    if (change.getBlockState().getValue(property)) bottleBits |= 1 << i;
                }
                if (type.isInstance(packet)) return type.cast(packet);
            } else if (packet instanceof ClientboundContainerSetDataPacket field && furnaceId >= 0) {
                check(field.getContainerId() == furnaceId && field.getId() >= 0 && field.getId() < 4, "cooking timer id");
                timer[field.getId()] = field.getValue();
            } else if (packet instanceof ClientboundSetHealthPacket hp) {
                check(hp.getHealth() >= 0 && hp.getHealth() <= 20 && hp.getFood() >= 0 && hp.getFood() <= 20 && hp.getSaturation() >= 0, "invalid health");
                if (type.isInstance(packet)) return type.cast(packet);
            } else if (packet instanceof ClientboundSetTimePacket time) {
                check(time.gameTime() >= gameTime, "game time went backwards");
                gameTime = time.gameTime();
                for (var entry : time.clockUpdates().entrySet()) {
                    if (entry.getKey().is(WorldClocks.OVERWORLD)) {
                        worldTime = entry.getValue().totalTicks();
                        check(entry.getValue().rate() == expectedClockRate, "incorrect overworld clock rate");
                    }
                }
                if (type.isInstance(packet)) return type.cast(packet);
            } else if (!(packet instanceof ClientboundChunkBatchStartPacket && type.isInstance(packet))
                    && handleFringe(packet)) {
                continue;
            } else if (packet instanceof ClientboundRemoveEntitiesPacket removal && departingEntity != -1
                    && !type.isInstance(packet)) {
                checkRemoval(removal, departingEntity);
                departingEntity = -1;
            } else if (packet instanceof ClientboundUpdateAdvancementsPacket advancements && !type.isInstance(packet)) {
                checkAdvancements(advancements);
            } else if (packet instanceof ClientboundPlayerCombatEndPacket end && inCombat) {
                var bytes = new FriendlyByteBuf(Unpooled.buffer());
                try {
                    ClientboundPlayerCombatEndPacket.STREAM_CODEC.encode(bytes, end);
                    check(bytes.readVarInt() >= 0 && !bytes.isReadable(), "invalid combat duration");
                } finally {
                    bytes.release();
                }
                inCombat = false;
            } else if (packet instanceof ClientboundLightUpdatePacket update) {
                var light = update.lightData();
                checkLayers(light.skyYMask(), light.emptySkyYMask(), light.skyUpdates(), hasSkyLight ? lightSections : 0);
                checkLayers(light.blockYMask(), light.emptyBlockYMask(), light.blockUpdates(), lightSections);
                ++lightUpdates;
                lastLight = update;
                lights.put(new ChunkPos(update.x(), update.z()), update.lightData());
            } else if (packet instanceof ClientboundEntityPositionSyncPacket motion && motion.id() == trackedItem) {
                itemPosition = motion.position().endPosition();
                check(itemPosition.y >= 63.9999 && itemPosition.y < 69, "item passed through floor or escaped " + itemPosition);
                if (type.isInstance(packet)) return type.cast(packet);
            } else if (packet instanceof ClientboundSetEntityMotionPacket velocity && velocity.id() == trackedItem) {
                check(velocity.movement().length() < 1.0, "item accelerated unexpectedly");
            } else {
                if (!type.isInstance(packet) && packet instanceof ClientboundBlockUpdatePacket update) {
                    throw new AssertionError(name + " expected " + type.getSimpleName() + ", got "
                        + packet.type() + " at " + update.getPos() + ": " + update.getBlockState());
                }
                if (!type.isInstance(packet) && packet instanceof ClientboundSystemChatPacket chat) {
                    throw new AssertionError(name + " expected " + type.getSimpleName() + ", got "
                        + packet.type() + ": " + chat.content().getString());
                }
                if (!type.isInstance(packet) && packet instanceof ClientboundSoundPacket sound) {
                    throw new AssertionError(name + " expected " + type.getSimpleName() + ", got " + sound.getSound()
                        + " from " + sound.getSource() + " at " + new Vec3(sound.getX(), sound.getY(), sound.getZ()));
                }
                if (!type.isInstance(packet) && packet instanceof ClientboundContainerSetSlotPacket slot) {
                    throw new AssertionError(name + " expected " + type.getSimpleName() + ", got menu "
                        + slot.getContainerId() + " slot " + slot.getSlot() + " with " + slot.getItem());
                }
                check(type.isInstance(packet), name + " expected " + type.getSimpleName() + ", got " + packet.type());
                return type.cast(packet);
            }
        }
    }

    private Circuit circuit;

    /** The east end of this T crosses the chunk boundary between x=47 and 48.
     * Track packets by position because light, sound and delayed updates can
     * arrive in different flushes. The two outputs have different edge rules. */
    private final class Circuit {
        final BlockPos source = new BlockPos(45, 64, 42);
        final BlockPos first = source.east(), junction = first.east(), last = junction.east();
        final BlockPos lamp = last.east(), branch = junction.south(), bulb = branch.south();
        final List<BlockPos> positions = List.of(source, first, junction, last, lamp, branch, bulb);
        final Map<BlockPos, BlockState> states = new HashMap<>();
        final List<BlockPos> updates = new ArrayList<>();
        final List<SoundEvent> sounds = new ArrayList<>();
        int sequence;

        void read(int x, int z, LevelChunkSection section) {
            for (var pos : positions) {
                if ((pos.getX() >> 4) == x && (pos.getZ() >> 4) == z) {
                    states.put(pos, section.getBlockState(pos.getX() & 15, 0, pos.getZ() & 15));
                }
            }
        }

        void update(ClientboundBlockUpdatePacket packet) {
            updates.add(packet.getPos());
            states.put(packet.getPos(), packet.getBlockState());
        }

        void sound(ClientboundSoundPacket packet) {
            var sound = packet.getSound().value();
            boolean lever = sound == SoundEvents.LEVER_CLICK;
            var pos = lever || sound == SoundEvents.STONE_BUTTON_CLICK_OFF ? source : bulb;
            // Audio can precede the block packet. The initial visit
            // starts with a rising edge and the rejoin with a falling one.
            float pitch = lever ? (firstPulse ? 0.6F : 0.5F) : 1;
            check(packet.getSource() == SoundSource.BLOCKS && packet.getVolume() == (lever ? 0.3F : 1)
                && packet.getPitch() == pitch
                && new Vec3(packet.getX(), packet.getY(), packet.getZ()).equals(Vec3.atCenterOf(pos)),
                "wrong circuit sound " + sound);
            sounds.add(sound);
        }

        void expect(BlockPos pos, BlockState expected) {
            check(states.get(pos) == expected, "expected " + expected + " at " + pos + ", got " + states.get(pos));
        }

        void wire(BlockPos pos, int power, String sides) {
            expect(pos, Blocks.REDSTONE_WIRE.defaultBlockState()
                .setValue(BlockStateProperties.POWER, power)
                .setValue(BlockStateProperties.NORTH_REDSTONE, sides.contains("N") ? RedstoneSide.SIDE : RedstoneSide.NONE)
                .setValue(BlockStateProperties.SOUTH_REDSTONE, sides.contains("S") ? RedstoneSide.SIDE : RedstoneSide.NONE)
                .setValue(BlockStateProperties.EAST_REDSTONE, sides.contains("E") ? RedstoneSide.SIDE : RedstoneSide.NONE)
                .setValue(BlockStateProperties.WEST_REDSTONE, sides.contains("W") ? RedstoneSide.SIDE : RedstoneSide.NONE));
        }

        void control(Block block, boolean on) {
            expect(source, block.defaultBlockState()
                .setValue(BlockStateProperties.ATTACH_FACE, AttachFace.FLOOR)
                .setValue(BlockStateProperties.HORIZONTAL_FACING, Direction.SOUTH)
                .setValue(BlockStateProperties.POWERED, on));
        }

        void network(boolean powered, boolean lampOn, boolean bulbOn) {
            wire(first, powered ? 15 : 0, "EW");
            wire(junction, powered ? 14 : 0, "ESW");
            wire(last, powered ? 13 : 0, "EW");
            wire(branch, powered ? 13 : 0, "NS");
            expect(lamp, Blocks.REDSTONE_LAMP.defaultBlockState().setValue(BlockStateProperties.LIT, lampOn));
            expect(bulb, Blocks.COPPER_BULB.weathering().unaffected().defaultBlockState().setValue(BlockStateProperties.LIT, bulbOn)
                .setValue(BlockStateProperties.POWERED, powered));
        }

        void use(BlockPos pos, int slot) throws Exception {
            send(server, new ServerboundSetCarriedItemPacket(slot));
            var against = slot == 8 ? pos : pos.below();
            var hit = new BlockHitResult(Vec3.atBottomCenterOf(against.above()), Direction.UP, against, false);
            updates.clear();
            send(server, new ServerboundUseItemOnPacket(InteractionHand.MAIN_HAND, hit, ++sequence));
            checkBlockAck(sequence);
            check(!updates.isEmpty() && updates.getFirst().equals(pos), "missing initial edit " + pos + ": " + updates);
        }

        void destroy(BlockPos pos) throws Exception {
            send(server, new ServerboundPlayerActionPacket(ServerboundPlayerActionPacket.Action.START_DESTROY_BLOCK,
                pos, Direction.UP, ++sequence));
            checkBlockAck(sequence);
            expect(pos, Blocks.AIR.defaultBlockState());
        }

        boolean firstPulse;
        void build(boolean disabled) throws Exception {
            firstPulse = true;
            send(server, new ServerboundMovePlayerPacket.PosRot(new Vec3(47.5, 64, 40.5), 0, 0, true, false));
            give(36, Items.REDSTONE, 16);
            give(37, Items.LEVER, 1);
            give(38, Items.REDSTONE_LAMP, 1);
            give(39, Items.COPPER_BULB.weathering().unaffected(), 1);
            give(40, Items.STONE_BUTTON, 1);
            use(first, 0);
            wire(first, 0, "NESW");
            use(first, 8);
            wire(first, 0, "");
            use(first, 8);
            wire(first, 0, "NESW");
            use(junction, 0);
            wire(first, 0, "EW");
            wire(junction, 0, "EW");
            use(last, 0);
            use(branch, 0);
            use(source, 1);
            use(lamp, 2);
            use(bulb, 3);
            control(Blocks.LEVER, false);
            network(false, false, false);
            use(source, 8);
            control(Blocks.LEVER, true);
            network(!disabled, !disabled, !disabled);
            checkQuiet(3100);
            if (disabled) {
                check(updates.equals(List.of(source)) && sounds.equals(List.of(SoundEvents.LEVER_CLICK)), "disabled circuit reacted");
                destroy(source.below());
                expect(source, Blocks.AIR.defaultBlockState());
                itemSpawn(Items.LEVER, 1);
                return;
            }
            int receiver = Math.min(updates.indexOf(lamp), updates.indexOf(bulb));
            for (var wire : List.of(first, junction, last, branch)) {
                check(updates.indexOf(wire) > 0 && updates.indexOf(wire) < receiver, "update order " + updates);
            }
            check(sounds.equals(List.of(SoundEvents.COPPER_BULB_TURN_ON, SoundEvents.LEVER_CLICK)), "first pulse " + sounds);
        }

        long time() throws Exception {
            command("time query gametime");
            var text = next(ClientboundSystemChatPacket.class).content().getString();
            check(text.startsWith("The time is "), "missing game clock " + text);
            return Long.parseLong(text.substring("The time is ".length()));
        }

        void waitForLamp() throws Exception {
            while (states.get(lamp).getValue(BlockStateProperties.LIT)) {
                next(ClientboundBlockUpdatePacket.class);
            }
        }

        void repeater(boolean saved) throws Exception {
            BlockState diode = Blocks.REPEATER.defaultBlockState()
                .setValue(BlockStateProperties.HORIZONTAL_FACING, Direction.WEST);
            BlockState light = Blocks.REDSTONE_LAMP.defaultBlockState();
            if (!saved) {
                firstPulse = true;
                send(server, new ServerboundMovePlayerPacket.PosRot(new Vec3(47.5, 64, 40.5), 0, 0, true, false));
                give(36, Items.LEVER, 1);
                give(37, Items.REDSTONE, 1);
                give(38, Items.REPEATER, 1);
                give(39, Items.REDSTONE_LAMP, 1);
                use(source, 0);
                use(first, 1);
                use(last, 3);
                use(source, 8);
                control(Blocks.LEVER, true);
                send(server, new ServerboundMovePlayerPacket.PosRot(new Vec3(47.5, 64, 40.5), -90, 0, true, false));
                // Item placement on an already powered input has its own one-tick request.
                use(junction, 2);
                while (!states.get(last).getValue(BlockStateProperties.LIT)) next(ClientboundBlockUpdatePacket.class);
                wire(first, 15, "EW");
                diode = diode.setValue(BlockStateProperties.POWERED, true);
                expect(junction, diode);
                for (int delay : new int[]{2, 3, 4, 1, 2, 3, 4}) {
                    use(junction, 8);
                    expect(junction, diode.setValue(BlockStateProperties.DELAY, delay));
                    check(updates.equals(List.of(junction)), "delay click changed the circuit " + updates);
                }
                checkQuiet(3110);
            } else {
                checkSlot(0, Items.LEVER, 1);
                checkSlot(1, Items.REDSTONE, 1);
                checkSlot(2, Items.REPEATER, 1);
                checkSlot(3, Items.REDSTONE_LAMP, 1);
                control(Blocks.LEVER, true);
                wire(first, 15, "EW");
                diode = diode.setValue(BlockStateProperties.DELAY, 4);
                expect(junction, diode.setValue(BlockStateProperties.POWERED, true));
                expect(last, light.setValue(BlockStateProperties.LIT, true));
                long before = time();
                use(source, 8);
                while (states.get(last).getValue(BlockStateProperties.LIT)) next(ClientboundBlockUpdatePacket.class);
                expect(junction, diode);
                wire(first, 0, "EW");
                check(updates.equals(List.of(source, first, junction, last)), "falling repeater order " + updates);
                // Eight ticks on the diode, then four for the lamp across the chunk edge.
                check(time() - before >= 11, "repeater or lamp delay skipped");
                checkQuiet(3112);
            }
            check(sounds.equals(List.of(SoundEvents.LEVER_CLICK)), "unexpected repeater sounds " + sounds);
        }

        void analogInput(int level) throws Exception {
            command("setblock 46 64 42 water_cauldron[level=" + level + "]");
            message("Changed the block at 46, 64, 42");
            expect(first, Blocks.WATER_CAULDRON.defaultBlockState().setValue(BlockStateProperties.LEVEL_CAULDRON, level));
            while (states.get(last).getValue(BlockStateProperties.POWER) != level) next(ClientboundBlockUpdatePacket.class);
            wire(last, level, "EW");
        }

        void comparator(boolean saved) throws Exception {
            var compare = Blocks.COMPARATOR.defaultBlockState()
                .setValue(BlockStateProperties.HORIZONTAL_FACING, Direction.WEST);
            var active = compare.setValue(BlockStateProperties.POWERED, true);
            var light = Blocks.REDSTONE_LAMP.defaultBlockState().setValue(BlockStateProperties.LIT, true);
            if (!saved) {
                send(server, new ServerboundMovePlayerPacket.PosRot(new Vec3(47.5, 64, 40.5), -90, 0, true, false));
                give(36, Items.COMPARATOR, 1);
                give(37, Items.REDSTONE, 1);
                give(38, Items.REDSTONE_LAMP, 1);
                use(junction, 0);
                expect(junction, compare);
                use(last, 1);
                use(lamp, 2);
                analogInput(3);
                expect(junction, active);
                while (!states.get(lamp).getValue(BlockStateProperties.LIT)) next(ClientboundBlockUpdatePacket.class);
                analogInput(2);
                use(junction, 8);
                expect(junction, active.setValue(BlockStateProperties.MODE_COMPARATOR,
                    net.minecraft.world.level.block.state.properties.ComparatorMode.SUBTRACT));
                wire(last, 2, "EW");
                expect(lamp, light);
            } else {
                checkSlot(0, Items.COMPARATOR, 1);
                checkSlot(1, Items.REDSTONE, 1);
                checkSlot(2, Items.REDSTONE_LAMP, 1);
                expect(junction, active.setValue(BlockStateProperties.MODE_COMPARATOR,
                    net.minecraft.world.level.block.state.properties.ComparatorMode.SUBTRACT));
                wire(last, 2, "EW");
                expect(lamp, light);
                use(junction, 8);
                expect(junction, active);
                analogInput(1);
                destroy(junction);
                waitForLamp();
                check(states.get(last).getValue(BlockStateProperties.POWER) == 0, "orphaned comparator signal");
            }
            checkQuiet(3120);
            check(sounds.isEmpty(), "predicted comparator click sent to initiator");
        }

        void resume() throws Exception {
            checkSlot(0, Items.REDSTONE, 16);
            checkSlot(1, Items.LEVER, 1);
            checkSlot(2, Items.REDSTONE_LAMP, 1);
            checkSlot(3, Items.COPPER_BULB.weathering().unaffected(), 1);
            checkSlot(4, Items.STONE_BUTTON, 1);
            control(Blocks.LEVER, true);
            network(true, true, true);
            long before = time();
            use(source, 8);
            control(Blocks.LEVER, false);
            network(false, true, true);
            waitForLamp();
            network(false, false, true);
            // The global clock and block owner can be a tick out of phase.
            check(time() - before >= 3 && sounds.equals(List.of(SoundEvents.LEVER_CLICK)), "lamp fell immediately or bulb clicked on falling edge");
            destroy(source);
            use(source, 4);
            control(Blocks.STONE_BUTTON, false);
            before = time();
            use(source, 8);
            control(Blocks.STONE_BUTTON, true);
            network(true, true, false);
            updates.clear();
            waitForLamp();
            control(Blocks.STONE_BUTTON, false);
            network(false, false, false);
            // Ambient block ticks share this packet stream with the circuit.
            updates.removeIf(pos -> !positions.contains(pos));
            check(updates.getFirst().equals(source) && updates.getLast().equals(lamp),
                "automatic release order " + updates);
            check(time() - before >= 23, "short stone button pulse or missing lamp delay");
            checkQuiet(3102);
            check(sounds.equals(List.of(SoundEvents.LEVER_CLICK, SoundEvents.COPPER_BULB_TURN_OFF, SoundEvents.STONE_BUTTON_CLICK_OFF)),
                "button pulse " + sounds);
            destroy(branch.below());
            expect(branch, Blocks.AIR.defaultBlockState());
            wire(junction, 0, "EW");
            itemSpawn(Items.REDSTONE, 1);
        }
    }

    private void redstone(String visit) throws Exception {
        boolean restart = visit.endsWith("Saved");
        circuit = new Circuit();
        accept(join(restart ? new Vec3(47.5, 64, 40.5) : SPAWN));
        initialView(false);
        if (visit.startsWith("comparator")) circuit.comparator(restart);
        else if (visit.startsWith("repeater")) circuit.repeater(restart);
        else if (restart) circuit.resume();
        else circuit.build(visit.equals("redstoneDisabled"));
    }

    private static final BlockPos IRON_DOOR_POS = new BlockPos(38, 64, 42);
    private BlockPos doorSoundPos = IRON_DOOR_POS;
    private SoundEvent doorSound;

    private void placeConnection(BlockPos pos, BlockState expected, int slot) throws Exception {
        if (slot != 0) send(server, new ServerboundSetCarriedItemPacket(slot));
        var hit = new BlockHitResult(Vec3.atBottomCenterOf(pos), Direction.UP, pos.below(), false);
        send(server, new ServerboundUseItemOnPacket(InteractionHand.MAIN_HAND, hit, slot + 1));
        var debit = next(ClientboundSetPlayerInventoryPacket.class);
        check(debit.slot() == slot && debit.contents().isEmpty(), "connected block placement debit " + debit);
        check(livePlot.get(pos) == expected, "expected " + expected + " before corrections, saw " + livePlot);
        var corrections = checkBlockAck(slot + 1);
        check(corrections.clicked().is(Blocks.GRASS_BLOCK) && corrections.adjacent() == expected,
            "wrong placement corrections at " + pos);
    }

    private void gates(boolean restart) throws Exception {
        var gate = new BlockPos(40, 64, 42);
        var source = gate.south();
        var pane = new BlockPos(40, 64, 38);
        doorSoundPos = gate;
        livePlot = new HashMap<>();
        for (var pos : List.of(gate, gate.west(), gate.east(), source, pane, pane.east())) livePlot.put(pos, null);
        var initial = restart ? join(SPAWN, GameType.SURVIVAL, GameType.CREATIVE) : join(SPAWN);
        initialView(false);
        accept(initial);
        var oak = Blocks.OAK_FENCE.defaultBlockState();
        var nether = Blocks.NETHER_BRICK_FENCE.defaultBlockState();
        var glass = Blocks.GLASS_PANE.defaultBlockState();
        var bars = Blocks.IRON_BARS.defaultBlockState().setValue(BlockStateProperties.WEST, true);
        var south = Blocks.OAK_FENCE_GATE.defaultBlockState().setValue(BlockStateProperties.HORIZONTAL_FACING, Direction.SOUTH);
        var north = south.setValue(BlockStateProperties.HORIZONTAL_FACING, Direction.NORTH);
        var open = north.setValue(BlockStateProperties.OPEN, true);
        if (!restart) {
            give(36, Items.OAK_FENCE, 1);
            give(37, Items.OAK_FENCE_GATE, 1);
            give(38, Items.NETHER_BRICK_FENCE, 1);
            give(39, Items.GLASS_PANE, 1);
            give(40, Items.IRON_BARS, 1);
            switchMode(GameType.SURVIVAL, "Survival", true);
            placeConnection(gate.west(), oak, 0);
            placeConnection(gate, south, 1);
            placeConnection(gate.east(), nether.setValue(BlockStateProperties.WEST, true), 2);
            placeConnection(pane, glass, 3);
            placeConnection(pane.east(), bars, 4);
            send(server, new ServerboundSetCarriedItemPacket(0));

            // Walk around the fence to open from the opposite side. Closing must retain the new facing.
            var side = SPAWN.add(2, 0, 0);
            var corner = side.add(0, 0, 3);
            send(server, new ServerboundMovePlayerPacket.PosRot(side, 0, 0, true, false));
            send(server, new ServerboundMovePlayerPacket.PosRot(corner, 180, 0, true, false));
            send(server, new ServerboundMovePlayerPacket.PosRot(Vec3.atBottomCenterOf(source), 180, 0, true, false));
            var hit = new BlockHitResult(Vec3.atCenterOf(gate).relative(Direction.SOUTH, 0.5), Direction.SOUTH, gate, false);
            for (int sequence = 6; sequence <= 7; sequence++) {
                var expected = sequence == 6 ? open : north;
                send(server, new ServerboundUseItemOnPacket(InteractionHand.MAIN_HAND, hit, sequence));
                checkUpdate(gate, Blocks.OAK_FENCE_GATE);
                check(livePlot.get(gate) == expected, "gate hand toggle " + livePlot);
                var corrections = checkBlockAck(sequence);
                check(corrections.clicked() == expected && corrections.adjacent().isAir(), "gate hand corrections");
            }
            send(server, new ServerboundMovePlayerPacket.PosRot(corner, 0, 0, true, false));
            send(server, new ServerboundMovePlayerPacket.PosRot(side, 0, 0, true, false));
            send(server, new ServerboundMovePlayerPacket.PosRot(SPAWN, 0, 0, true, false));
            doorSound = SoundEvents.FENCE_GATE_OPEN;
            plotBlock(source, "redstone_block");
        }
        check(doorSound == null && livePlot.get(source).is(Blocks.REDSTONE_BLOCK)
            && livePlot.get(gate) == open.setValue(BlockStateProperties.POWERED, true)
            && livePlot.get(gate.west()) == oak.setValue(BlockStateProperties.EAST, true)
            && livePlot.get(gate.east()) == nether.setValue(BlockStateProperties.WEST, true)
            && livePlot.get(pane) == glass.setValue(BlockStateProperties.EAST, true)
            && livePlot.get(pane.east()) == bars, "powered gate and connections " + livePlot);
        if (restart) {
            doorSound = SoundEvents.FENCE_GATE_CLOSE;
            plotBlock(source, "air");
            check(doorSound == null && livePlot.get(gate) == north && livePlot.get(source).isAir(), "gate power off");
            plotBlock(gate, "air");
            plotBlock(pane.east(), "air");
            check(livePlot.get(gate).isAir() && livePlot.get(gate.west()) == oak && livePlot.get(gate.east()) == nether
                && livePlot.get(pane.east()).isAir() && livePlot.get(pane) == glass, "stale connections " + livePlot);
        }
        checkQuiet(3550);
    }

    private static BlockState door(Block block, DoorHingeSide hinge, boolean open, boolean powered) {
        return block.defaultBlockState().setValue(BlockStateProperties.HORIZONTAL_FACING, Direction.SOUTH)
            .setValue(BlockStateProperties.DOUBLE_BLOCK_HALF, DoubleBlockHalf.LOWER)
            .setValue(BlockStateProperties.DOOR_HINGE, hinge)
            .setValue(BlockStateProperties.OPEN, open).setValue(BlockStateProperties.POWERED, powered);
    }

    private void checkDoor(BlockPos pos, BlockState lower) {
        check(livePlot.get(pos) == lower
            && livePlot.get(pos.above()) == lower.setValue(BlockStateProperties.DOUBLE_BLOCK_HALF, DoubleBlockHalf.UPPER),
            "expected " + lower + " at " + pos + " with matching upper, saw " + livePlot);
    }

    private void placeDoor(BlockPos pos, BlockState lower, int slot, int remaining, int sequence) throws Exception {
        var hit = new BlockHitResult(Vec3.atBottomCenterOf(pos), Direction.UP, pos.below(), false);
        send(server, new ServerboundUseItemOnPacket(InteractionHand.MAIN_HAND, hit, sequence));
        checkUpdate(pos, lower.getBlock());
        checkUpdate(pos.above(), lower.getBlock());
        checkDoor(pos, lower);
        var debit = next(ClientboundSetPlayerInventoryPacket.class);
        check(debit.slot() == slot && (remaining == 0 ? debit.contents().isEmpty()
            : debit.contents().is(lower.getBlock().asItem()) && debit.contents().getCount() == remaining),
            "door placement debit " + debit);
        var corrections = checkBlockAck(sequence);
        check(corrections.clicked().is(Blocks.GRASS_BLOCK) && corrections.adjacent() == lower,
            "wrong door placement correction at " + pos);
    }

    private void useDoor(BlockPos bottom, BlockState expected, boolean byHand, int sequence) throws Exception {
        var top = bottom.above();
        var hit = new BlockHitResult(Vec3.atCenterOf(top).relative(Direction.NORTH, 0.5), Direction.NORTH, top, false);
        send(server, new ServerboundUseItemOnPacket(InteractionHand.MAIN_HAND, hit, sequence));
        if (byHand) {
            checkUpdate(top, expected.getBlock());
            checkUpdate(bottom, expected.getBlock());
        }
        var corrections = checkBlockAck(sequence);
        check(corrections.clicked() == expected.setValue(BlockStateProperties.DOUBLE_BLOCK_HALF, DoubleBlockHalf.UPPER)
            && corrections.adjacent().isAir(), "wrong upper-half correction at " + top);
        checkDoor(bottom, expected);
    }

    private void doors(boolean restart) throws Exception {
        var east = new BlockPos(41, 64, 42);
        var west = east.west();
        var source = IRON_DOOR_POS.west();
        livePlot = new HashMap<>();
        for (var pos : List.of(east, west, IRON_DOOR_POS, source, east.above(), west.above(), IRON_DOOR_POS.above()))
            livePlot.put(pos, null);
        var initial = restart ? join(SPAWN, GameType.SURVIVAL, GameType.CREATIVE) : join(SPAWN);
        initialView(false);
        accept(initial);
        var left = door(Blocks.OAK_DOOR, DoorHingeSide.LEFT, false, false);
        var right = door(Blocks.OAK_DOOR, DoorHingeSide.RIGHT, false, false);
        var opened = left.setValue(BlockStateProperties.OPEN, true);
        var iron = door(Blocks.IRON_DOOR, DoorHingeSide.LEFT, false, false);
        var powered = door(Blocks.IRON_DOOR, DoorHingeSide.LEFT, true, true);
        if (!restart) {
            give(36, Items.OAK_DOOR, 2);
            give(37, Items.IRON_DOOR, 1);
            give(38, Items.DIAMOND_AXE, 1);
            switchMode(GameType.SURVIVAL, "Survival", true);
            // Looking south, east is the left neighbor. The same centered
            // click chooses the opposite hinge on the second door.
            placeDoor(east, left, 0, 1, 1);
            placeDoor(west, right, 0, 0, 2);
            useDoor(east, opened, true, 3);
            send(server, new ServerboundSetCarriedItemPacket(1));
            placeDoor(IRON_DOOR_POS, iron, 1, 0, 4);
            useDoor(IRON_DOOR_POS, iron, false, 5);
            send(server, new ServerboundSetCarriedItemPacket(0));
            doorSound = SoundEvents.IRON_DOOR_OPEN;
            plotBlock(source, "redstone_block");
        } else {
            checkSlot(2, Items.DIAMOND_AXE, 1);
        }
        checkDoor(east, opened);
        checkDoor(west, right);
        checkDoor(IRON_DOOR_POS, powered);
        check(doorSound == null && livePlot.get(source).is(Blocks.REDSTONE_BLOCK), "missing door power or sound");
        checkQuiet(3501);
        if (!restart) return;

        doorSound = SoundEvents.IRON_DOOR_CLOSE;
        plotBlock(source, "air");
        checkDoor(IRON_DOOR_POS, iron);
        check(doorSound == null && livePlot.get(source).isAir(), "iron door did not lose power");
        send(server, new ServerboundMovePlayerPacket.PosRot(SPAWN, 0, 0, true, false));
        send(server, new ServerboundSetCarriedItemPacket(2));
        send(server, new ServerboundPlayerActionPacket(ServerboundPlayerActionPacket.Action.START_DESTROY_BLOCK,
            east.above(), Direction.NORTH, 6));
        checkBlockAck(6);
        send(server, new ServerboundPlayerActionPacket(ServerboundPlayerActionPacket.Action.STOP_DESTROY_BLOCK,
            east.above(), Direction.NORTH, 7));
        checkBlockAck(7);
        checkUpdate(east.above(), Blocks.AIR);
        checkUpdate(east, Blocks.AIR);
        var tool = next(ClientboundSetPlayerInventoryPacket.class);
        check(tool.slot() == 2 && tool.contents().is(Items.DIAMOND_AXE) && tool.contents().getDamageValue() == 1,
            "upper door break did not cost a single axe use");
        itemSpawn(Items.OAK_DOOR, 1);
        checkQuiet(3503); // A second drop would be an unexpected entity packet.
        checkDoor(west, right);
    }

    private final class TorchCircuit {
        final BlockPos stone = new BlockPos(42, 64, 42);
        final BlockPos lever = stone.north(), floor = stone.above(), wall = stone.east(), lamp = wall.east();
        final BlockState switchOff = Blocks.LEVER.defaultBlockState()
            .setValue(BlockStateProperties.ATTACH_FACE, AttachFace.WALL)
            .setValue(BlockStateProperties.HORIZONTAL_FACING, Direction.NORTH);
        final BlockState floorOn = Blocks.REDSTONE_TORCH.defaultBlockState();
        final BlockState wallOn = Blocks.REDSTONE_WALL_TORCH.defaultBlockState()
            .setValue(BlockStateProperties.HORIZONTAL_FACING, Direction.EAST);
        final BlockState lampOn = Blocks.REDSTONE_LAMP.defaultBlockState().setValue(BlockStateProperties.LIT, true);
        int sequence;

        void use(int slot, BlockPos target, Direction face, BlockState expected) throws Exception {
            send(server, new ServerboundSetCarriedItemPacket(slot));
            var hit = new BlockHitResult(Vec3.atCenterOf(target).relative(face, 0.5), face, target, false);
            send(server, new ServerboundUseItemOnPacket(InteractionHand.MAIN_HAND, hit, ++sequence));
            var change = next(ClientboundBlockUpdatePacket.class);
            var pos = slot == 8 ? target : target.relative(face);
            check(change.getPos().equals(pos) && change.getBlockState() == expected,
                "expected " + expected + " at " + pos + ", got " + change.getBlockState() + " at " + change.getPos());
            checkBlockAck(sequence);
        }

        void remove(BlockPos pos) throws Exception {
            send(server, new ServerboundPlayerActionPacket(ServerboundPlayerActionPacket.Action.START_DESTROY_BLOCK,
                pos, Direction.UP, ++sequence));
            checkUpdate(pos, Blocks.AIR);
            if (pos.equals(stone)) checkUpdate(wall, Blocks.AIR);
            checkBlockAck(sequence);
        }

        void pulse(boolean powered) throws Exception {
            use(8, lever, Direction.NORTH, switchOff.setValue(BlockStateProperties.POWERED, powered));
            // Acknowledgement must precede both scheduled torch updates.
            // The lamp may light as soon as the wall torch recovers.
            var pending = new HashMap<BlockPos, BlockState>();
            pending.put(floor, floorOn.setValue(BlockStateProperties.LIT, !powered));
            pending.put(wall, wallOn.setValue(BlockStateProperties.LIT, !powered));
            pending.put(lamp, lampOn.setValue(BlockStateProperties.LIT, !powered));
            while (!pending.isEmpty()) {
                var change = next(ClientboundBlockUpdatePacket.class);
                check(pending.remove(change.getPos()) == change.getBlockState(),
                    "wrong delayed update " + change.getBlockState() + " at " + change.getPos());
                if (change.getPos().equals(lamp)) {
                    check(!pending.containsKey(wall) && (!powered || pending.isEmpty()), "early lamp update");
                }
            }
        }

        void run() throws Exception {
            accept(join(SPAWN));
            initialView(false);
            var sounds = enableLeverSounds();
            give(36, Items.STONE, 1);
            give(37, Items.LEVER, 1);
            give(38, Items.REDSTONE_TORCH, 2);
            give(39, Items.REDSTONE_LAMP, 1);
            use(0, stone.below(), Direction.UP, Blocks.STONE.defaultBlockState());
            use(1, stone, Direction.NORTH, switchOff);
            use(2, stone, Direction.UP, floorOn);
            use(2, stone, Direction.EAST, wallOn);
            use(3, lamp.below(), Direction.UP, lampOn);
            pulse(true);
            pulse(false);
            check(sounds.size() == 2 && sounds.getFirst().getPitch() == 0.6F && sounds.getLast().getPitch() == 0.5F,
                "wrong lever sounds for torch circuit");
            remove(lamp);
            remove(lever);
            remove(floor);
            remove(stone);
            itemSpawn(Items.REDSTONE_TORCH, 1);
        }
    }

    void checkUpdate(BlockPos pos, Block expected) throws Exception {
        var update = next(ClientboundBlockUpdatePacket.class);
        check(update.getPos().equals(pos) && update.getBlockState().is(expected),
            name + " expected " + expected + " at " + pos + ", got " + update.getBlockState() + " at " + update.getPos());
    }

    CompoundTag signData(BlockPos pos) throws Exception {
        var data = next(ClientboundBlockEntityDataPacket.class);
        check(data.getPos().equals(pos) && data.getType() == signType, "expected sign data at " + pos);
        return data.getTag();
    }

    void signEditor(BlockPos pos, SignTextSlot side) throws Exception {
        var editor = next(ClientboundOpenSignEditorPacket.class);
        check(editor.pos().equals(pos) && editor.slot() == side, "wrong editor " + editor);
    }

    void sendSign(BlockPos pos, SignTextSlot side, List<String> lines) throws IOException {
        send(server, new ServerboundSignUpdatePacket(pos, lines, side));
    }

    static void checkSign(CompoundTag tag, List<String> front, List<String> back) {
        for (var side : Map.of("front_text", front, "back_text", back).entrySet()) {
            var text = SignText.CODEC.parse(NbtOps.INSTANCE, tag.getCompoundOrEmpty(side.getKey())).getOrThrow();
            for (boolean filtered : new boolean[]{false, true}) {
                var actual = text.getMessages(filtered).stream().map(Component::getString).toList();
                check(actual.equals(side.getValue()), "wrong " + side.getKey() + " " + actual + " in " + tag);
            }
        }
    }

    record Corrections(BlockState clicked, BlockState adjacent) {}

    Corrections checkBlockAck(int sequence) throws Exception {
        var use = pendingUse;
        if (use != null) check(use.sequence() == sequence, "wrong use sequence");
        Corrections result = null;
        if (use != null && circuit == null) {
            var pos = use.hitResult().getBlockPos();
            var clicked = next(ClientboundBlockUpdatePacket.class);
            var adjacent = next(ClientboundBlockUpdatePacket.class);
            check(clicked.getPos().equals(pos) && adjacent.getPos().equals(pos.relative(use.hitResult().getDirection())),
                "missing block corrections after use at " + pos);
            result = new Corrections(clicked.getBlockState(), adjacent.getBlockState());
        }
        var ack = next(ClientboundBlockChangedAckPacket.class);
        check(ack.sequence() == sequence, name + " wrong block action acknowledgement");
        if (use != null && circuit != null) {
            // next() collects the propagated edits and the actor corrections
            // together. Only the edits count towards the circuit's edge order.
            var pos = use.hitResult().getBlockPos();
            var neighbor = pos.relative(use.hitResult().getDirection());
            check(circuit.updates.size() >= 2 && circuit.updates.removeLast().equals(neighbor)
                && circuit.updates.removeLast().equals(pos), "wrong final circuit corrections at " + pos);
            result = new Corrections(circuit.states.get(pos), circuit.states.get(neighbor));
        }
        pendingUse = null;
        return result;
    }

    void breakBlock(BlockPos pos, int sequence) throws Exception {
        send(server, new ServerboundPlayerActionPacket(ServerboundPlayerActionPacket.Action.START_DESTROY_BLOCK,
            pos, Direction.UP, sequence));
        int before = lightUpdates;
        checkUpdate(pos, Blocks.AIR);
        checkBlockAck(sequence);
        check(lightUpdates > before && lastLight.x() == pos.getX() >> 4 && lastLight.z() == pos.getZ() >> 4
            && sky(lastLight.lightData(), pos) == 15, "broken surface did not expose sky");
    }

    void checkTabEntry(LocalClient peer) throws Exception {
        checkTabEntry(peer, GameType.CREATIVE);
    }

    private void checkTabEntry(LocalClient peer, GameType mode) throws Exception {
        var info = next(ClientboundPlayerInfoUpdatePacket.class);
        check(info.actions().equals(EnumSet.of(ClientboundPlayerInfoUpdatePacket.Action.ADD_PLAYER,
            ClientboundPlayerInfoUpdatePacket.Action.UPDATE_GAME_MODE,
            ClientboundPlayerInfoUpdatePacket.Action.UPDATE_LISTED)) && info.entries().size() == 1, "player info flags");
        var entry = info.entries().getFirst();
        check(entry.profileId().equals(peer.uuid) && entry.profile().name().equals(peer.name)
            && entry.gameMode() == mode && entry.listed(), name + " tab list entry for " + peer.name);
    }

    boolean checkSpawn(LocalClient peer) throws Exception {
        return checkSpawn(peer, SPAWN);
    }

    private boolean checkSpawn(LocalClient peer, Vec3 expected) throws Exception {
        var entity = next(ClientboundAddEntityPacket.class);
        check(entity.getId() == peer.entityId && entity.getUUID().equals(peer.uuid)
            && entity.getType() == EntityTypes.PLAYER, name + " wrong peer entity");
        check(new Vec3(entity.getX(), entity.getY(), entity.getZ()).equals(expected)
            && entity.getMovement().equals(Vec3.ZERO) && entity.getXRot() == 0
            && entity.getYRot() == 0 && entity.getYHeadRot() == 0, name + " wrong peer pose");
        var sync = next(ClientboundEntityPositionSyncPacket.class);
        check(sync.id() == peer.entityId && sync.position().endPosition().equals(expected)
            && sync.yRot() == 0 && sync.xRot() == 0, name + " wrong peer pairing sync");
        return sync.onGround();
    }

    void checkRemoval(LocalClient peer) throws Exception {
        checkRemoval(next(ClientboundRemoveEntitiesPacket.class), peer.entityId);
    }

    private void checkRemoval(ClientboundRemoveEntitiesPacket packet, int entity) {
        var ids = packet.entityIds();
        check(ids.size() == 1 && ids.getInt(0) == entity, name + " wrong removal for entity " + entity);
    }

    ClientboundPlayerPositionPacket checkPosition(Vec3 expected) throws Exception {
        var teleport = next(ClientboundPlayerPositionPacket.class);
        check(teleport.relatives().isEmpty() && teleport.change().position().equals(expected)
            && teleport.id() != teleportId, name + " unexpected teleport " + teleport);
        teleportId = teleport.id();
        return teleport;
    }

    void accept(ClientboundPlayerPositionPacket teleport) throws Exception {
        acceptOnly(teleport);
        if (loadingWorld) {
            send(server, new ServerboundPlayerLoadedPacket());
            loadingWorld = false;
        }
    }

    void acceptOnly(ClientboundPlayerPositionPacket teleport) throws Exception {
        var change = teleport.change();
        var pos = change.position();
        send(server, new ServerboundAcceptTeleportationPacket(teleport.id(), pos.x, pos.y, pos.z, change.yRot(), change.xRot()));
    }

    private static Set<ChunkPos> grid(int centerX) {
        var chunks = new HashSet<ChunkPos>();
        for (int z = 0; z < 5; ++z) {
            for (int x = centerX - 2; x <= centerX + 2; ++x) chunks.add(new ChunkPos(x, z));
        }
        return chunks;
    }

    private void checkCenter(int centerX) throws Exception {
        var center = next(ClientboundSetChunkCacheCenterPacket.class);
        check(center.getX() == centerX && center.getZ() == 2, name + " incorrect cache center");
    }

    void forget(Set<ChunkPos> old) throws Exception {
        int forgotten = old.size();
        for (int i = 0; i < forgotten; ++i) {
            var forget = next(ClientboundForgetLevelChunkPacket.class);
            check(old.remove(forget.pos()), name + " unexpected forgotten chunk " + forget.pos());
        }
        check(old.isEmpty(), name + " incomplete forget set");
    }

    private void view(int centerX, Integer previousX, Block target, Block placed) throws Exception {
        checkCenter(centerX);
        var chunks = grid(centerX);
        if (previousX != null) {
            var old = grid(previousX);
            var leavingCore = new HashSet<>(old);
            leavingCore.removeAll(chunks);
            // A one-column move can downgrade a core chunk to the fringe.
            leavingCore.removeIf(pos -> {
                boolean retained = Math.abs(pos.x() - centerX) <= chunkRadius + 1
                    && net.minecraft.server.level.ChunkTrackingView.isWithinDistance(
                        centerX, 2, chunkRadius, pos.x(), pos.z(), true);
                if (retained) fringeChunks.add(pos);
                return retained;
            });
            forget(leavingCore);
            chunks.removeAll(old);
        }
        batch(chunks, target, placed);
    }

    private void batch(Set<ChunkPos> chunks, Block target, Block placed) throws Exception {
        var palettes = PalettedContainerFactory.create(registries);
        int count = chunks.size();
        int total = 0;
        while (!chunks.isEmpty()) {
            next(ClientboundChunkBatchStartPacket.class);
            int before = compressed;
            int batchCount = 0;
            while (true) {
                var packet = next(ClientboundLevelChunkWithLightPacket.class, ClientboundChunkBatchFinishedPacket.class);
                if (packet instanceof ClientboundChunkBatchFinishedPacket finish) {
                    check(batchCount > 0 && finish.batchSize() == batchCount && compressed - before == batchCount,
                        "incomplete compressed batch");
                    send(server, new ServerboundChunkBatchReceivedPacket(10.0f));
                    break;
                }
                readChunk((ClientboundLevelChunkWithLightPacket) packet, palettes, chunks, target, placed);
                ++batchCount;
            }
            total += batchCount;
        }
        check(chunks.isEmpty() && total == count, "incomplete chunk set");
    }

    ClientboundPlayerPositionPacket join(Vec3 expected) throws Exception {
        return join(expected, GameType.CREATIVE, null);
    }

    private ClientboundPlayerPositionPacket join(Vec3 expected, GameType mode, GameType previous) throws Exception {
        beginJoin(mode, previous);
        return checkPosition(expected);
    }

    private void beginJoin(GameType mode, GameType previous) throws Exception {
        var join = next(ClientboundLoginPacket.class);
        lastLogin = join;
        entityId = join.playerId();
        var spawn = join.commonPlayerSpawnInfo();
        check(spawn.seaLevel() == (spawn.isFlat() ? -63 : 63), "wrong login sea level " + spawn.seaLevel());
        lastDeath = spawn.lastDeathLocation();
        check(!join.onlineMode() && spawn.gameType() == mode && spawn.previousGameType().equals(Optional.ofNullable(previous)) && spawn.dimension() == Level.OVERWORLD,
            "incorrect join mode or dimension");
        var dimension = spawn.dimensionType().value();
        check(dimension.minY() == -64 && dimension.height() == 384, "incorrect build height");
        initialState(mode);
        initialCommands();
    }

    void initialState(GameType mode) throws Exception {
        var difficulty = next(ClientboundChangeDifficultyPacket.class);
        check(difficulty.difficulty() == expectedDifficulty && !difficulty.locked(), "login difficulty");
        checkAbilities(mode);
        initialSlot = next(ClientboundSetHeldSlotPacket.class).slot();
        check(initialSlot >= 0 && initialSlot < 9, "invalid initial held slot");
    }

    private void initialCommands() throws Exception {
        var level = next(ClientboundEntityEventPacket.class).getEventId();
        check(level >= 24 && level <= 28, "initial permissions");
        permissionLevel = level - 24;
        next(ClientboundCommandsPacket.class);
    }

    void checkCompass(Vec3 spawn) throws Exception {
        var target = next(ClientboundSetDefaultSpawnPositionPacket.class).respawnData();
        check(target.globalPos().equals(GlobalPos.of(Level.OVERWORLD, BlockPos.containing(spawn)))
            && target.yaw() == expectedSpawnYaw && target.pitch() == expectedSpawnPitch,
            name + " unexpected compass target " + target);
    }

    void switchLevel(CommonPlayerSpawnInfo destination) {
        var dimension = destination.dimensionType().value();
        lightSections = dimension.height() / 16 + 2;
        hasSkyLight = dimension.hasSkyLight();
        lights.clear();
        fringeChunks.clear();
        gameTime = Long.MIN_VALUE;
        worldTime = Long.MIN_VALUE;
    }

    private void checkAdvancements(ClientboundUpdateAdvancementsPacket packet) {
        // Canvas clears its first-packet flag even when the initial flush has no changes.
        check(!receivedAdvancements || !packet.shouldReset(), name + " repeated advancement reset");
        check(packet.showAdvancements() && !(packet.added().isEmpty() && packet.removed().isEmpty()
            && packet.progress().isEmpty()), name + " invalid advancement update");
        check(knownAdvancements.containsAll(packet.removed()), name + " removed an unknown advancement");
        knownAdvancements.removeAll(packet.removed());
        for (var entry : packet.added()) {
            check(knownAdvancements.add(entry.advancement().id()), name + " duplicate advancement");
        }
        check(knownAdvancements.containsAll(packet.progress().keySet()), name + " progress for an unknown advancement");
        receivedAdvancements = true;
    }

    void checkLevelInfo(Vec3 spawn) throws Exception {
        var border = next(ClientboundInitializeBorderPacket.class);
        check(border.getNewCenterX() == 0 && border.getNewCenterZ() == 0 && border.getOldSize() == 59999968
            && border.getNewSize() == border.getOldSize() && border.getLerpTime() == 0
            && border.getNewAbsoluteMaxSize() == 29999984 && border.getWarningBlocks() == 5
            && border.getWarningTime() == 300, "initial border");
        check(next(ClientboundSetTimePacket.class).clockUpdates().keySet().stream().anyMatch(h -> h.is(WorldClocks.OVERWORLD)),
            "missing full clock sync");
        checkCompass(spawn);
        // CraftBukkit uses STOP_RAINING for DOWNFALL and START_RAINING for CLEAR.
        var weather = next(ClientboundGameEventPacket.class);
        check(weather.getEvent() == (expectedStorm ? ClientboundGameEventPacket.STOP_RAINING
            : ClientboundGameEventPacket.START_RAINING) && weather.getParam() == 0, "unexpected weather");
        for (var event : List.of(ClientboundGameEventPacket.RAIN_LEVEL_CHANGE, ClientboundGameEventPacket.THUNDER_LEVEL_CHANGE)) {
            var packet = next(ClientboundGameEventPacket.class);
            check(packet.getEvent() == event && packet.getParam() == (expectedStorm ? 1 : 0), "unexpected weather level");
        }
        var start = next(ClientboundGameEventPacket.class);
        check(start.getEvent() == ClientboundGameEventPacket.LEVEL_CHUNKS_LOAD_START, "missing load start");
        var state = next(ClientboundTickingStatePacket.class);
        check(!state.isFrozen() && state.tickRate() == expectedTickRate, "destination ticking state");
    }

    void initialLevel(Vec3 spawn, GameType mode) throws Exception {
        initialLevel(spawn, mode, 2, () -> {});
    }

    void checkEmptyPostEffects() throws Exception {
        check(next(ClientboundPostEffectsPacket.class).postEffects().isEmpty(), name + " unexpected post effects");
    }

    @FunctionalInterface
    private interface RestoredEffects {
        void check() throws Exception;
    }

    private void initialLevel(Vec3 spawn, GameType mode, int centerX, RestoredEffects effects) throws Exception {
        checkLevelInfo(spawn);
        if (loginBoss != null) {
            loginBoss.expect("add", this);
            loginBoss = null;
        }
        check(next(ClientboundSetChunkCacheRadiusPacket.class).getRadius() == 2, "cache radius");
        check(next(ClientboundSetSimulationDistancePacket.class).simulationDistance() == 2, "simulation distance");
        checkCenter(centerX);
        checkTabEntry(this, mode);
        checkLevelInfo(spawn);
        effects.check();
        checkEmptyPostEffects();
    }

    void initialView(boolean reopened) throws Exception {
        initialView(reopened, () -> {});
    }

    private void initialView(boolean reopened, RestoredEffects effects) throws Exception {
        initialLevel(SPAWN, lastLogin.commonPlayerSpawnInfo().gameType(), 2, effects);
        batch(grid(2), reopened ? Blocks.AIR : Blocks.GRASS_BLOCK, reopened ? Blocks.STONE : Blocks.AIR);
    }

    void checkSlot(int index, Item item, int count) throws Exception {
        var slot = next(ClientboundSetPlayerInventoryPacket.class);
        check(slot.slot() == index && slot.contents().is(item) && slot.contents().getCount() == count,
            name + " unexpected inventory update " + slot);
    }

    private void swap(Item main, int mainCount, Item off, int offCount) throws Exception {
        send(server, new ServerboundPlayerActionPacket(ServerboundPlayerActionPacket.Action.SWAP_ITEM_WITH_OFFHAND,
            BlockPos.ZERO, Direction.DOWN, 0));
        checkSlot(2, main, mainCount);
        checkSlot(40, off, offCount);
    }

    private void equipment(LocalClient peer, EquipmentSlot slot, Item item) throws Exception {
        var packet = next(ClientboundSetEquipmentPacket.class);
        check(packet.getEntity() == peer.entityId && packet.getSlots().size() == 1, "peer equipment identity");
        var entry = packet.getSlots().getFirst();
        check(entry.getFirst() == slot && entry.getSecond().is(item), "wrong equipment " + entry);
    }

    private void play(boolean reopened) throws Exception {
        var teleport = join(reopened ? SAVED : SPAWN);
        if (reopened) {
            check(teleport.change().yRot() == 45.0f && teleport.change().xRot() == -7.5f, "saved player rotation");
        }
        accept(teleport);
        initialView(reopened);
        if (reopened) {
            var slot = next(ClientboundSetPlayerInventoryPacket.class);
            check(slot.slot() == 2 && slot.contents().is(Items.STONE) && slot.contents().getCount() == 1
                && slot.contents().getComponentsPatch().isEmpty(), "restored plain stone stack");
            checkSlot(11, Items.ENDER_PEARL, 16);
            checkSlot(39, Items.IRON_HELMET, 1);
            checkSlot(40, Items.GLASS, 3);
            check(initialSlot == slot.slot(), "invalid restored hotbar selection");
        } else {
            checkQuiet(50);
            breakBlock(TARGET, 1);
            give(38, Items.STONE, 1);
            send(server, new ServerboundSetCarriedItemPacket(2));
            give(11, Items.ENDER_PEARL, 16);
            give(5, Items.IRON_HELMET, 1);
            give(45, Items.GLASS, 3);
            // Illegal stack size is rejected without erasing the existing slot.
            give(11, Items.ENDER_PEARL, 17);
            checkSlot(11, Items.ENDER_PEARL, 16);
            swap(Items.GLASS, 3, Items.STONE, 1);
            swap(Items.STONE, 1, Items.GLASS, 3);
            var hit = new BlockHitResult(new Vec3(42.5, 64, 41.5), Direction.UP, PLACED.below(), false);
            send(server, new ServerboundUseItemOnPacket(InteractionHand.MAIN_HAND, hit, 2));
            checkUpdate(PLACED, Blocks.STONE);
            checkBlockAck(2);
            check(sky(lastLight.lightData(), PLACED) == 0, "placed block still exposed to sky");
            // Creative placement cannot obstruct the player.
            var overlap = new BlockHitResult(SPAWN, Direction.UP, new BlockPos(40, 63, 40), false);
            send(server, new ServerboundUseItemOnPacket(InteractionHand.MAIN_HAND, overlap, 3));
            var rejected = checkBlockAck(3);
            check(rejected.clicked().is(Blocks.GRASS_BLOCK) && rejected.adjacent().isAir(),
                "overlapping placement was not corrected");
            // Attempt to move into the stone. Confirm the authoritative correction.
            send(server, new ServerboundMovePlayerPacket.PosRot(new Vec3(42.5,64,41.5), 0, 0, true, false));
            accept(checkPosition(SPAWN));
            send(server, new ServerboundMovePlayerPacket.PosRot(SAVED, 45.0f, -7.5f, true, false));
        }
        // Require the server to process movement before disconnect. Also
        // reject any extra held-slot or inventory packet on a restored join.
        checkQuiet(60);
    }

    // Two request/response turns require the server to poll pending updates
    // between them. Any leaked update fails next() without a timing sleep.
    void checkQuiet(long token) throws Exception {
        for (long stamp : new long[]{token, token + 1}) {
            send(server, new ServerboundPingRequestPacket(stamp));
            check(next(ClientboundPongResponsePacket.class).time() == stamp, name + " incorrect pong");
        }
    }

    private ClientboundPlayerPositionPacket checkTransfer(Vec3 destination, boolean potion) throws Exception {
        return checkTransfer(destination, potion, true);
    }

    private ClientboundPlayerPositionPacket checkTransfer(Vec3 destination, boolean potion, boolean checkStale) throws Exception {
        var screen = next(ClientboundRespawnPacket.class);
        check(screen.dataToKeep() == ClientboundRespawnPacket.KEEP_ALL_DATA
            && screen.commonPlayerSpawnInfo().dimension() == Level.OVERWORLD, "transfer did not preserve player data");
        var placed = checkPosition(destination);
        for (int i = 0; i < 2; ++i) {
            var state = next(ClientboundTickingStatePacket.class);
            check(state.tickRate() == expectedTickRate && !state.isFrozen(), "transfer tick state");
        }
        checkAbilities(screen.commonPlayerSpawnInfo().gameType());
        var refreshed = checkPosition(destination);
        check(placed.change().equals(refreshed.change()), "refresh moved the player");
        check(next(ClientboundEntityEventPacket.class).getEventId() == 24 + permissionLevel, "transfer permissions");
        checkLevelInfo(SPAWN);
        var inventory = next(ClientboundContainerSetContentPacket.class);
        check(inventory.containerId() == 0 && inventory.items().size() == 46, "transfer inventory");
        var attributes = next(ClientboundUpdateAttributesPacket.class);
        check(attributes.getEntityId() == entityId && attributes.getValues().stream().anyMatch(value ->
            value.attribute().is(net.minecraft.world.entity.ai.attributes.Attributes.MAX_HEALTH)
            && value.base() == 20 && value.modifiers().isEmpty()), "transfer max health");
        var self = next(ClientboundSetEntityDataPacket.class);
        check(self.id() == entityId && self.packedItems().size() == 21, "transfer self metadata");
        for (int i = 0; i < 21; i++) check(self.packedItems().get(i).id() == i, "missing player field " + i);
        check(((List<?>)self.packedItems().get(10).value()).size() == (potion ? 1 : 0), "transfer particles");
        check(next(ClientboundSetHeldSlotPacket.class).slot() < 9, "transfer selection");
        check(next(ClientboundEntityEventPacket.class).getEventId() == 23, "transfer debug info");
        check(next(ClientboundGameEventPacket.class).getEvent() == ClientboundGameEventPacket.IMMEDIATE_RESPAWN,
            "transfer respawn rule");
        int oldXp = experience;
        check(next(ClientboundSetExperiencePacket.class).getTotalExperience() == oldXp, "transfer experience");
        if (potion) checkPotion(false);
        var health = next(ClientboundSetHealthPacket.class);
        check(self.packedItems().get(9).value().equals(health.getHealth()), "transfer self health");
        // Only the final refresh ID unlocks the player's movement.
        acceptOnly(placed);
        if (checkStale) {
            checkQuiet(refreshed.id() * 100L);
        }
        return refreshed;
    }

    void travel(String command, Vec3 destination, int from, int to) throws Exception {
        travel(command, destination, from, to, false);
    }

    void travelWithPostTeleport(String command, Vec3 destination, int from, int to) throws Exception {
        send(server, new ServerboundChatCommandPacket(command));
        var refreshed = checkTransfer(destination, false, false);
        // The owner publishes the destination view for the post-teleport
        // callback before either client acknowledgement reaches it.
        view(to, from, Blocks.AIR, Blocks.AIR);
        accept(refreshed);
    }

    void travel(String command, Vec3 destination, int from, int to, LocalClient peer) throws Exception {
        travel(command, destination, from, to, peer.entityId);
    }

    private void travel(String command, Vec3 destination, int from, int to, int entity) throws Exception {
        departingEntity = entity;
        try {
            travel(command, destination, from, to, false);
            if (departingEntity != -1) {
                checkRemoval(next(ClientboundRemoveEntitiesPacket.class), entity);
            }
        } finally {
            departingEntity = -1;
        }
    }

    private void travel(String command, Vec3 destination, int from, int to, boolean potion) throws Exception {
        send(server, new ServerboundChatCommandPacket(command));
        accept(checkTransfer(destination, potion));
        view(to, from, Blocks.AIR, Blocks.AIR);
    }

    void message(String text) throws Exception {
        var packet = next(ClientboundSystemChatPacket.class);
        check(!packet.overlay() && packet.content().getString().equals(text), name + " wrong chat " + packet);
    }

    List<String> collectListenerMessages() {
        check(listenerMessages == null, "already collecting plugin listener messages");
        listenerMessages = new ArrayList<>();
        return listenerMessages;
    }

    void finishListenerMessages() {
        listenerMessages = null;
    }

    void unsignedChat(String sender, ResourceKey<ChatType> type, String body, String decorated) throws Exception {
        var packet = next(ClientboundPlayerChatPacket.class);
        checkUnsignedChat(packet, sender, body);
        check(packet.unsignedContent().isEmpty() && packet.chatType().chatType().is(type)
            && packet.chatType().decorate(Component.literal(body)).getString().equals(decorated),
            name + " unexpected unsigned player chat " + packet);
    }

    void unsignedPluginChat(String sender, String body, String rendered) throws Exception {
        var packet = next(ClientboundPlayerChatPacket.class);
        checkUnsignedChat(packet, sender, body);
        var unsigned = packet.unsignedContent().orElseThrow();
        check(packet.chatType().chatType().unwrapKey().isEmpty() && unsigned.getString().equals(rendered)
            && packet.chatType().decorate(unsigned).getString().equals(rendered), name + " unexpected plugin chat " + packet);
    }

    private void checkUnsignedChat(ClientboundPlayerChatPacket packet, String sender, String body) {
        check(packet.sender().equals(UUIDUtil.createOfflinePlayerUUID(sender))
            && packet.globalIndex() == chatIndex++ && packet.index() == 0 && packet.signature().isEmpty()
            && packet.body().content().equals(body) && packet.body().salt() == 0
            && packet.body().lastSeen().entries().isEmpty() && packet.filterMask().isEmpty()
            && packet.chatType().targetName().isEmpty(),
            name + " unexpected unsigned player chat " + packet);
    }

    void command(String command) throws Exception {
        send(server, new ServerboundChatCommandPacket(command));
    }

    void checkInteractionSwing(InteractionHand hand) throws Exception {
        var swing = next(ClientboundSwingAnimationPacket.class);
        check(swing.entityId() == entityId && swing.hand() == hand
            && swing.animation().equals(net.minecraft.world.item.component.SwingAnimation.DEFAULT),
            name + " incorrect interaction swing");
    }

    private void weather(boolean restart) throws Exception {
        expectedClockRate = 0.0f;
        expectedStorm = restart;
        var teleport = join(SPAWN);
        initialView(false);
        accept(teleport);
        var weather = BuiltInRegistries.GAME_RULE.getResourceKey(GameRules.ADVANCE_WEATHER).orElseThrow();
        var time = BuiltInRegistries.GAME_RULE.getResourceKey(GameRules.ADVANCE_TIME).orElseThrow();
        var query = new ServerboundClientCommandPacket(ServerboundClientCommandPacket.Action.REQUEST_GAMERULE_VALUES);
        send(server, query);
        var rules = next(ClientboundGameRuleValuesPacket.class).values();
        check(Boolean.toString(restart).equals(rules.get(weather)) && "false".equals(rules.get(time)),
            "saved weather and clock rules");
        next(ClientboundSetTimePacket.class);
        checkQuiet(1500);
        if (restart) return;

        send(server, new ServerboundSetGameRulePacket(List.of(new ServerboundSetGameRulePacket.Entry(weather, "true"))));
        // A stalled connection can coalesce ticks. Each delivered pair must
        // still land on the float ramp, with one preceding threshold event.
        float last = 0;
        while (last < 1) {
            var rain = next(ClientboundGameEventPacket.class);
            boolean crossing = rain.getEvent() == ClientboundGameEventPacket.STOP_RAINING;
            if (crossing) {
                check(rain.getParam() == 0, "rain threshold event parameter");
                rain = next(ClientboundGameEventPacket.class);
            }
            var thunder = next(ClientboundGameEventPacket.class);
            float value = rain.getParam();
            check(rain.getEvent() == ClientboundGameEventPacket.RAIN_LEVEL_CHANGE
                && thunder.getEvent() == ClientboundGameEventPacket.THUNDER_LEVEL_CHANGE
                && thunder.getParam() == value && value > last && value <= 1, "storm level packet sequence");
            check(crossing == (last <= 0.2 && value > 0.2), "rain threshold order");
            while (last < value) last = Math.min(1f, last + 0.01f);
            check(last == value, "invalid weather interpolation");
        }
        send(server, query);
        var updated = next(ClientboundGameRuleValuesPacket.class).values();
        check("true".equals(updated.get(weather)) && "false".equals(updated.get(time)),
            "changing weather advanced the world clock");
        checkQuiet(1502);
    }

    private void commands() throws Exception {
        var teleport = join(SPAWN);
        initialView(false);
        accept(teleport);
        // Two short moves slide the view by one column and back. Sending
        // retained terrain again or forgetting it will fail view().
        send(server,new ServerboundMovePlayerPacket.PosRot(new Vec3(48.5,64,40.5),0,0,true,false));
        view(3,2,Blocks.GRASS_BLOCK,Blocks.AIR);
        send(server,new ServerboundMovePlayerPacket.PosRot(SPAWN,0,0,true,false));
        view(2,3,Blocks.GRASS_BLOCK,Blocks.AIR);
        send(server, new ServerboundCommandSuggestionPacket(531, "/setb"));
        var suggestions = next(ClientboundCommandSuggestionsPacket.class);
        check(suggestions.id() == 531 && suggestions.start() == 1 && suggestions.length() == 4
            && suggestions.suggestions().size() == 1 && suggestions.suggestions().getFirst().text().equals("setblock"),
            "incorrect command completion");
        command("seed");
        message("Seed: [0]");
        check(gameTime >= 0 && worldTime >= 0, "missing initial time");
        command("time set 47000");
        message("Set the time to 47000");
        check(worldTime >= 47000 && worldTime < 48000, "numeric clock update");
        command("time set day");
        message("Set the time to 49000");
        check(worldTime >= 49000, "marker did not select next day");
        command("time query day repetition");
        message("The time is 2");
        command("setblock ~2 ~ ~ glowstone");
        var source = TARGET.above();
        checkUpdate(source, Blocks.GLOWSTONE);
        message("Changed the block at 42, 64, 40");
        int illuminated = lightUpdates;
        // A light level of fifteen reaches every column within 14 horizontal steps.
        check(illuminated == 6 && lights.size() == 6, "incomplete cross-chunk light propagation " + illuminated);
        for (int x = 27; x <= 57; ++x) {
            for (int z = 25; z <= 55; ++z) {
                var pos = new BlockPos(x,64,z);
                var data = lights.get(new ChunkPos(x >> 4,z >> 4));
                int level = data == null ? 0 : nibble(data.blockYMask(), data.blockUpdates(), pos);
                check(level == Math.max(0,15-source.distManhattan(pos)), "wrong block light at " + pos);
            }
        }
        command("setblock ~2 ~ ~ furnace");
        message("Block entity placement is unavailable");
        command("setblock 42 64 40 stone");
        checkUpdate(source, Blocks.STONE);
        message("Changed the block at 42, 64, 40");
        check(lightUpdates == 2 * illuminated && lights.values().stream().allMatch(d -> d.blockYMask().isEmpty()), "light not cleared");
        command("tp ~-1 ~1 ~");
        accept(checkPosition(new Vec3(39.5, 65, 40.5)));
        checkQuiet(171);
    }

    private void commandSuggestions(int id, String input, String... expected) throws Exception {
        send(server, new ServerboundCommandSuggestionPacket(id, input));
        var reply = next(ClientboundCommandSuggestionsPacket.class);
        int start = Math.max(1, input.lastIndexOf(' ') + 1);
        check(reply.id() == id && reply.start() == start && reply.length() == input.length() - start
            && reply.suggestions().stream().allMatch(s -> s.tooltip().isEmpty())
            && reply.suggestions().stream().map(s -> s.text()).toList().equals(List.of(expected)),
            "incorrect completion for " + input + " got " + reply);
    }

    // Canvas executeOnGlobal catches the syntax exception and passes its
    // rendered message to CommandSourceStack.sendFailure as one literal.
    private static void globalFailure(ClientboundSystemChatPacket reply, Component error) {
        var expected = Component.empty().append(Component.literal(error.getString())).withStyle(ChatFormatting.RED);
        check(!reply.overlay() && reply.content().equals(expected), "wrong global command failure " + reply);
    }

    private void difficultyReply(String result, Difficulty level) throws Exception {
        var reply = next(ClientboundSystemChatPacket.class);
        var expected = Component.translatable("commands.difficulty." + result, level.getDisplayName());
        if (result.equals("failure")) globalFailure(reply, expected);
        else check(!reply.overlay() && reply.content().equals(expected), "wrong difficulty reply " + reply);
    }

    private void difficultyChanged(Difficulty level) throws Exception {
        var packet = next(ClientboundChangeDifficultyPacket.class);
        check(packet.difficulty() == level && !packet.locked(), name + " wrong difficulty update " + packet);
    }

    private void objective(String id, Component title, NumberFormat format, DisplaySlot... slots) throws Exception {
        var add = next(ClientboundSetObjectivePacket.class);
        var render = id.equals("life") ? ObjectiveCriteria.RenderType.HEARTS : ObjectiveCriteria.RenderType.INTEGER;
        check(add.getMethod() == ClientboundSetObjectivePacket.METHOD_ADD && add.getObjectiveName().equals(id)
            && add.getDisplayName().equals(title) && add.getRenderType() == render
            && add.getNumberFormat().equals(Optional.ofNullable(format)), name + " incorrect objective " + id);
        for (var slot : slots) {
            var display = next(ClientboundSetDisplayObjectivePacket.class);
            check(display.getSlot() == slot && id.equals(display.getObjectiveName()), name + " wrong display " + slot);
        }
    }

    private void visibleScores(String objective, Map<String,Integer> expected) throws Exception {
        // PlayerScores is an unordered map. Require every owner exactly once.
        while (!expected.isEmpty()) {
            var score = next(ClientboundSetScorePacket.class);
            check(score.objectiveName().equals(objective) && Objects.equals(expected.remove(score.owner()), score.score())
                && score.display().isEmpty() && score.numberFormat().isEmpty(), name + " unexpected row " + score);
        }
    }

    private ClientboundPlayerPositionPacket scoreboardLogin(boolean saved, String... players) throws Exception {
        beginJoin(GameType.CREATIVE, null);
        var life = new HashMap<String,Integer>();
        var food = new HashMap<String,Integer>();
        var xp = new HashMap<String,Integer>();
        life.put("Victim", 17);
        for (String owner : players) {
            life.put(owner, 20);
            food.put(owner, 20);
            xp.put(owner, 0);
        }
        objective("life", Component.literal("Life ♥"), null, DisplaySlot.LIST, DisplaySlot.BELOW_NAME);
        visibleScores("life", life);
        objective("manual", Component.literal("Record").withStyle(ChatFormatting.GOLD), BlankFormat.INSTANCE, DisplaySlot.SIDEBAR);
        check(next(ClientboundSetScorePacket.class).equals(new ClientboundSetScorePacket("Other", "manual", -74,
            Optional.of(Component.literal("Champion").withStyle(ChatFormatting.AQUA)),
            Optional.of(new FixedFormat(Component.literal("Best"))))), "lost manual score override");
        objective("hunger", Component.literal("Food"), new FixedFormat(Component.literal("Full")), DisplaySlot.TEAM_GOLD);
        visibleScores("hunger", food);
        if (saved) {
            objective("Goals", Component.literal("Goals"), null, DisplaySlot.TEAM_BLUE);
            // Only the other player's row survives the reset and restart.
            scoreRow("Victim", "Goals", -1);
        }
        objective("experience", Component.literal("XP"), new StyledFormat(Style.EMPTY.withColor(ChatFormatting.GREEN)),
            DisplaySlot.TEAM_RED);
        visibleScores("experience", xp);
        objective("deaths", Component.literal("Deaths"), null, DisplaySlot.TEAM_WHITE);
        check(next(ClientboundSetScorePacket.class).equals(new ClientboundSetScorePacket("Victim", "deaths", 2,
            Optional.of(Component.literal("Fallen")), Optional.of(new StyledFormat(Style.EMPTY.withBold(true))))),
            "lost death score override");
        var teleport = checkPosition(SPAWN);
        initialView(false);
        return teleport;
    }

    private void scoreRow(String owner, String id, int value) throws Exception {
        var score = next(ClientboundSetScorePacket.class);
        check(score.equals(new ClientboundSetScorePacket(owner, id, value, Optional.empty(), Optional.empty())),
            name + " unexpected score update " + score);
    }

    private void initialScores(String owner) throws Exception {
        for (String id : List.of("life", "hunger", "experience")) {
            scoreRow(owner, id, id.equals("experience") ? 0 : 20);
        }
    }

    private void triggerCommands(LocalClient guest) throws Exception {
        var players = List.of(this, guest);
        command("scoreboard objectives add Marker dummy");
        translatedReply("commands.scoreboard.objectives.add.success", "[Marker]");
        command("scoreboard objectives add Votes trigger");
        translatedReply("commands.scoreboard.objectives.add.success", "[Votes]");
        command("scoreboard objectives setdisplay sidebar Votes");
        for (var player : players) player.objective("Votes", Component.literal("Votes"), null, DisplaySlot.SIDEBAR);
        translatedReply("commands.scoreboard.objectives.display.set", "sidebar", "Votes");
        guest.command("scoreboard players enable @s Votes");
        guest.message("Unknown or incomplete command");
        guest.command("trigger Marker");
        globalFailure(guest.next(ClientboundSystemChatPacket.class), Component.translatable("commands.trigger.failed.invalid"));
        guest.command("trigger Votes");
        globalFailure(guest.next(ClientboundSystemChatPacket.class), Component.translatable("commands.trigger.failed.unprimed"));

        String enable = "scoreboard players enable " + guest.name + " Votes";
        String success = "commands.scoreboard.players.enable.success.single";
        commandSuggestions(600, "/scoreboard players enable " + guest.name + " V", "Votes");
        command(enable);
        // Creating the row broadcasts zero. Changing only the lock sends no score packet.
        for (var player : players) player.scoreRow(guest.name, "Votes", 0);
        translatedReply(success, "[Votes]", guest.name);
        command(enable);
        globalFailure(next(ClientboundSystemChatPacket.class), Component.translatable("commands.scoreboard.players.enable.failed"));
        guest.commandSuggestions(601, "/trigger V", "Votes");
        guest.command("trigger Votes set -4");
        for (var player : players) player.scoreRow(guest.name, "Votes", -4);
        guest.translatedReply("commands.trigger.set.success", "[Votes]", -4);
        // Empty completions are suppressed. A stale suggestion would precede the error.
        guest.send(guest.server, new ServerboundCommandSuggestionPacket(602, "/trigger V"));
        guest.command("trigger Votes");
        globalFailure(guest.next(ClientboundSystemChatPacket.class), Component.translatable("commands.trigger.failed.unprimed"));
        command(enable);
        translatedReply(success, "[Votes]", guest.name);
        guest.command("trigger Votes add -3");
        for (var player : players) player.scoreRow(guest.name, "Votes", -7);
        guest.translatedReply("commands.trigger.add.success", "[Votes]", -3);
        command(enable);
        translatedReply(success, "[Votes]", guest.name);
        guest.checkQuiet(603);
        checkQuiet(605);
    }

    private static void triggerSaved(int port) throws Exception {
        try (var socket = new Socket()) {
            var guest = new LocalClient(socket, port, "RustoliaGuest", null);
            guest.beginJoin(GameType.CREATIVE, null);
            check(guest.permissionLevel == 0, "returning trigger user became an operator");
            guest.objective("Votes", Component.literal("Votes"), null, DisplaySlot.SIDEBAR);
            guest.scoreRow(guest.name, "Votes", -7);
            var login = guest.checkPosition(SPAWN);
            guest.initialView(false);
            guest.accept(login);
            guest.commandSuggestions(607, "/trigger V", "Votes");
            guest.command("trigger Votes");
            guest.scoreRow(guest.name, "Votes", -6);
            guest.translatedReply("commands.trigger.simple.success", "[Votes]");
            guest.command("trigger Votes");
            globalFailure(guest.next(ClientboundSystemChatPacket.class), Component.translatable("commands.trigger.failed.unprimed"));
            guest.checkQuiet(608);
        }
    }

    private void scoreCommands(LocalClient peer) throws Exception {
        var clients = List.of(this, peer);
        command("scoreboard objectives add Goals dummy");
        translatedReply("commands.scoreboard.objectives.add.success", "[Goals]");
        // Preserve the preseeded sidebar. Both clients track every displayed objective.
        command("scoreboard objectives setdisplay sidebar.team.blue Goals");
        for (var client : clients) client.objective("Goals", Component.literal("Goals"), null, DisplaySlot.TEAM_BLUE);
        translatedReply("commands.scoreboard.objectives.display.set", "sidebar.team.blue", "Goals");
        command("scoreboard players set @s Goals 12");
        for (var client : clients) client.scoreRow(name, "Goals", 12);
        translatedReply("commands.scoreboard.players.set.success.single", "[Goals]", name, 12);
        command("scoreboard players add @s Goals 3");
        for (var client : clients) client.scoreRow(name, "Goals", 15);
        translatedReply("commands.scoreboard.players.add.success.single", 3, "[Goals]", name, 15);
        command("scoreboard players set " + peer.name + " Goals 7");
        for (var client : clients) client.scoreRow(peer.name, "Goals", 7);
        translatedReply("commands.scoreboard.players.set.success.single", "[Goals]", peer.name, 7);
        var operation = "scoreboard players operation @s Goals ";
        // Verify a failed division against a different read-only objective.
        // The next remainder depends on the untouched target and source.
        command(operation + "/= @s experience");
        globalFailure(next(ClientboundSystemChatPacket.class), Component.translatable("arguments.operation.div0"));
        String[] ops = {"%=", "-=", "/=", "><"};
        int[] totals = {1, -6, -1, 7};
        for (int i = 0; i < ops.length; i++) {
            command(operation + ops[i] + " " + peer.name + " Goals");
            for (var client : clients) {
                client.scoreRow(name, "Goals", totals[i]);
                if (ops[i].equals("><")) client.scoreRow(peer.name, "Goals", -1);
            }
            translatedReply("commands.scoreboard.players.operation.success.single", "[Goals]", name, totals[i]);
        }
        command("scoreboard players reset @s Goals");
        for (var client : clients) {
            var reset = client.next(ClientboundResetScorePacket.class);
            check(reset.equals(new ClientboundResetScorePacket(name, "Goals")), client.name + " wrong reset " + reset);
        }
        translatedReply("commands.scoreboard.players.reset.specific.single", "[Goals]", name);
    }

    private static void scoreboard(int port, boolean saved) throws Exception {
        try (Socket first = new Socket()) {
            var viewer = new LocalClient(first, port, "RustoliaProbe", null);
            if (saved) {
                viewer.accept(viewer.scoreboardLogin(true, viewer.name, "Victim"));
                viewer.checkQuiet(547);
                return;
            }
            var initial = viewer.scoreboardLogin(false);
            viewer.initialScores(viewer.name);
            viewer.accept(initial);
            viewer.checkQuiet(549);
            try (Socket second = new Socket()) {
                var peer = new LocalClient(second, port, "Victim", viewer);
                var other = peer.scoreboardLogin(false, viewer.name);
                // The first player tick corrects the saved health from 17 to 20
                // before teleport acknowledgement starts entity tracking.
                peer.initialScores(peer.name);
                viewer.initialScores(peer.name);
                peer.accept(other);
                viewer.checkTabEntry(peer);
                viewer.checkSpawn(peer);
                peer.checkTabEntry(viewer);
                peer.checkSpawn(viewer);
                viewer.scoreCommands(peer);
                viewer.checkQuiet(551);
                peer.checkQuiet(553);
            }
        }
    }

    private void teamReply(String result, Object... args) throws Exception {
        translatedReply("commands.team." + result, args);
    }

    private void translatedReply(String key, Object... args) throws Exception {
        var reply = next(ClientboundSystemChatPacket.class);
        check(!reply.overlay() && reply.content().getContents() instanceof TranslatableContents text
            && text.getKey().equals(key) && text.getArgs().length == args.length
            && reply.content().getString().equals(Component.translatable(key, args).getString()),
            "wrong feedback for " + key + " " + reply);
    }

    private static void teamDefinition(ClientboundSetPlayerTeamPacket packet, String id, boolean create,
            TeamColor color, String... members) {
        var action = create ? ClientboundSetPlayerTeamPacket.Action.ADD : null;
        var parameters = new ClientboundSetPlayerTeamPacket.Parameters(Component.literal(id), Component.empty(), Component.empty(),
            Team.Visibility.ALWAYS, Team.CollisionRule.ALWAYS, Optional.ofNullable(color), (byte)3);
        check(packet.getName().equals(id) && packet.getTeamAction() == action && packet.getPlayerAction() == action
            && packet.getParameters().equals(Optional.of(parameters)) && packet.getPlayers().equals(List.of(members)),
            "wrong team definition " + packet.getName() + " " + packet.getPlayers());
    }

    private void teamLogin(boolean saved) throws Exception {
        beginJoin(GameType.SURVIVAL, null);
        if (saved) {
            var remaining = new HashSet<>(List.of("Red", "Blue"));
            while (!remaining.isEmpty()) {
                var packet = next(ClientboundSetPlayerTeamPacket.class);
                var id = packet.getName();
                check(remaining.remove(id), "unexpected saved team " + id);
                boolean blue = id.equals("Blue");
                teamDefinition(packet, id, true, blue ? TeamColor.BLUE : null, blue ? "RustoliaGuest" : "RustoliaProbe");
            }
        }
        var position = checkPosition(SPAWN);
        initialView(false);
        accept(position);
    }

    private final class Pearl {
        final int owner;
        boolean cooldown, expired, damage, health;
        Vec3 predicted, destination, audioPosition;

        Pearl(int owner) {
            this.owner = owner;
        }

        void predict(ClientboundAddEntityPacket shot) {
            // The wall is reached on tick two. oldPosition() is the end
            // of tick one, even if the first snapshot came after impact.
            var velocity = shot.getMovement();
            var origin = SPAWN.add(0, 1.62F - (double)0.1F, 0);
            if (shot.getZ() == SPAWN.z) predicted = origin.add(velocity.add(0, -0.03, 0).scale(0.99F));
            else if (shot.getZ() > 42.5) predicted = origin.add(velocity.scale(1.0 / 0.99F).add(0, 0.03, 0));
            else predicted = new Vec3(shot.getX(), shot.getY(), shot.getZ());
        }

        boolean consume(Packet<?> packet) throws Exception {
            if (packet instanceof ClientboundCooldownPacket delay) {
                check(entityId == owner && !expired && delay.cooldownGroup().toString().equals("minecraft:ender_pearl")
                    && delay.duration() == (cooldown ? 0 : 20), "wrong pearl cooldown " + delay);
                expired = cooldown;
                cooldown = true;
            } else if (packet instanceof ClientboundPlayerPositionPacket warp) {
                var change = warp.change();
                check(entityId == owner && destination == null && warp.id() != teleportId && warp.relatives().isEmpty()
                    && change.deltaMovement().equals(Vec3.ZERO) && change.xRot() == 0 && change.yRot() == 0,
                    "wrong pearl teleport " + warp);
                destination = change.position();
                teleportId = warp.id();
                acceptOnly(warp);
            } else if (packet instanceof ClientboundEntityPositionSyncPacket pos && pos.id() == owner) {
                check(entityId != owner && destination == null, "duplicate pearl tracker sync");
                destination = pos.position().endPosition();
            } else if (packet instanceof ClientboundMoveEntityPacket.Pos move && movementTarget(move) == owner) {
                var codec = new VecDeltaCodec();
                codec.setBase(SPAWN);
                var position = move.getPositionDelta().decode(codec).endPosition();
                if (position.equals(SPAWN)) return false; // periodic stationary refresh
                check(entityId != owner && destination == null, "duplicate pearl tracker movement");
                destination = position;
            } else if (packet instanceof ClientboundDamageEventPacket hit) {
                check(!damage && hit.entityId() == owner && hit.sourceType().is(net.minecraft.world.damagesource.DamageTypes.ENDER_PEARL)
                    && hit.sourceCauseId() == -1 && hit.sourceDirectId() == -1 && hit.sourcePosition().isEmpty(),
                    "wrong pearl damage " + hit);
                damage = true;
            } else if (packet instanceof ClientboundSetHealthPacket hp) {
                check(entityId == owner && !health && damage && hp.getHealth() == 15, "wrong pearl health " + hp.getHealth());
                health = true;
            } else if (packet instanceof ClientboundSoundPacket audio && audio.getSound().value() == SoundEvents.PLAYER_TELEPORT) {
                check(audioPosition == null && audio.getSource() == SoundSource.PLAYERS && audio.getVolume() == 1
                    && audio.getPitch() == 1, "wrong teleport sound");
                audioPosition = new Vec3(audio.getX(), audio.getY(), audio.getZ());
            } else return false;
            return true;
        }

        boolean complete() {
            return destination != null && audioPosition != null && damage
                && (entityId != owner || health && expired);
        }

        @Override public String toString() {
            return "cooldown=" + cooldown + " expiry=" + expired + " damage=" + damage + " health=" + health
                + " destination=" + destination + " sound=" + audioPosition;
        }

        void validate(Pearl other) {
            // LpVec3 quantizes each component and the observer can receive
            // relative movement in 1/4096 units. Sounds use eighths of a block.
            var sound = new Vec3((int)(destination.x * 8) / 8., (int)(destination.y * 8) / 8., (int)(destination.z * 8) / 8.);
            check(destination.distanceTo(predicted) < 0.00012 && destination.distanceTo(other.predicted) < 0.00012
                && destination.distanceTo(other.destination) < 0.00045
                && sound.equals(audioPosition) && sound.equals(other.audioPosition),
                "pearl destination " + destination + " predicted " + predicted + " tracked " + other.destination);
        }
    }

    private static final class Cloud {
        int id;
        UUID uuid;
        float radius = 3;
        boolean waiting;

        void pair(ClientboundAddEntityPacket add, ClientboundSetEntityDataPacket meta) {
            check(uuid == null && add.getId() > 0 && add.getType() == EntityTypes.AREA_EFFECT_CLOUD
                && add.getData() == 0 && add.getMovement().equals(Vec3.ZERO)
                && new Vec3(add.getX(), add.getY(), add.getZ()).equals(SPAWN.add(0, 0, 1.125)),
                "cloud not centered on the player hit");
            id = add.getId();
            uuid = add.getUUID();
            update(meta, true);
        }

        void update(ClientboundSetEntityDataPacket meta, boolean initial) {
            check(meta.id() == id, "wrong cloud metadata target");
            boolean particle = false;
            for (var field : meta.packedItems()) {
                switch (field.id()) {
                    case 8 -> {
                        float next = (Float) field.value();
                        check(next >= 0.5F && next < radius, "unexpected cloud radius " + next);
                        radius = next;
                    }
                    case 9 -> {
                        check(!field.value().equals(waiting), "unchanged cloud waiting state");
                        waiting = (Boolean) field.value();
                    }
                    case 10 -> {
                        check(!particle && field.value() instanceof net.minecraft.core.particles.ColorParticleOption color
                            && color.getType() == ParticleTypes.ENTITY_EFFECT && color.getAlpha() == 1
                            && color.getRed() == 0x33 / 255F && color.getGreen() == 0xeb / 255F
                            && color.getBlue() == 1, "wrong swiftness cloud particle");
                        particle = true;
                    }
                    default -> throw new AssertionError("unexpected cloud field " + field);
                }
            }
            check(particle == initial && (!waiting || radius == 3), "unexpected cloud state");
        }

        void report() {
            // One decay step and both half-block costs bring the initial
            // radius down to 1.995. More decay can occur before the snapshot.
            check(uuid != null && !waiting && radius <= 1.9951F, "missing active cloud " + radius);
            Bootstrap.realStdoutPrintln("TRACE cloud " + uuid + " " + radius);
        }
    }

    private void endPair(ClientboundAddEntityPacket add) throws Exception {
        check(receive(client) instanceof ClientboundBundleDelimiterPacket, "unclosed entity bundle");
        var sync = (ClientboundEntityPositionSyncPacket)receive(client);
        check(sync.id() == add.getId() && sync.position().endPosition().equals(new Vec3(add.getX(), add.getY(), add.getZ())),
            "wrong throw pairing position");
    }

    private static void restoredCloud(int port) throws Exception {
        try (Socket socket = new Socket()) {
            var watcher = new LocalClient(socket, port, "RustoliaWatcher", null);
            var start = watcher.join(new Vec3(46.5, 64, 41.625), GameType.SURVIVAL, null);
            watcher.initialView(false);
            watcher.accept(start);
            watcher.next(ClientboundBundleDelimiterPacket.class);
            var add = (ClientboundAddEntityPacket)watcher.receive(watcher.client);
            var cloud = new Cloud();
            cloud.pair(add, (ClientboundSetEntityDataPacket)watcher.receive(watcher.client));
            watcher.endPair(add);
            cloud.report();
        }
    }

    private Toss toss;

    // Gameplay, equipment and projectile updates travel on different owner ticks.
    // Consume each pairing atomically, but allow those three streams to interleave.
    private final class Toss {
        final int owner;
        final boolean egg, survival, potion, bottle;
        final Map<Integer,Integer> orbValues = new HashMap<>();
        int collected;
        final Pearl pearl;
        final Cloud cloud;
        int peerId;
        boolean particles, speed, peerParticles;
        final Map<Integer,UUID> chicks = new HashMap<>();
        int id;
        UUID uuid;
        boolean sound, swing, inventory, impact, removed, heardChick;

        Toss(int owner, Item item, boolean survival) {
            this.owner = owner;
            egg = item == Items.BLUE_EGG;
            bottle = item == Items.EXPERIENCE_BOTTLE;
            cloud = item == Items.LINGERING_POTION ? new Cloud() : null;
            potion = item == Items.SPLASH_POTION || cloud != null;
            pearl = item == Items.ENDER_PEARL ? new Pearl(owner) : null;
            this.survival = survival;
        }

        void item(ItemStack stack) {
            check(stack.is(bottle ? Items.EXPERIENCE_BOTTLE : pearl != null ? Items.ENDER_PEARL : egg ? Items.BLUE_EGG : Items.SNOWBALL)
                && stack.getCount() == 1,
                "wrong projectile stack " + stack);
        }

        void remaining(ItemStack stack) {
            if (potion) check(stack.isEmpty(), "potion was not consumed");
            else item(stack);
        }

        void pair() throws Exception {
            var add = (ClientboundAddEntityPacket)receive(client);
            var meta = (ClientboundSetEntityDataPacket)receive(client);
            int entity = add.getId();
            check(entity > 0 && entity != owner && entity != entityId && meta.id() == entity, "wrong projectile bundle");
            if (cloud != null && add.getType() == EntityTypes.AREA_EFFECT_CLOUD) {
                cloud.pair(add, meta);
            } else if (add.getType() == EntityTypes.CHICKEN) {
                // Hatch rolls are independent of the thrower's hand and cannot
                // be forced by a client. A blue egg can only produce cold chicks.
                check(egg && chicks.put(entity, add.getUUID()) == null && chicks.size() <= 4, "unexpected hatch");
                var fields = meta.packedItems();
                check(fields.stream().anyMatch(f -> f.id() == 9 && Float.valueOf(4).equals(f.value()))
                    && fields.stream().anyMatch(f -> f.id() == 16 && Boolean.TRUE.equals(f.value()))
                    && fields.stream().anyMatch(f -> f.id() == 18 && f.value() instanceof net.minecraft.core.Holder<?> v
                        && v.unwrapKey().orElseThrow().equals(net.minecraft.world.entity.animal.chicken.ChickenVariants.COLD)),
                    "wrong hatchling " + fields);
                check(receive(client) instanceof ClientboundUpdateAttributesPacket attrs && attrs.getEntityId() == entity,
                    "missing chick attributes");
            } else {
                var type = bottle ? EntityTypes.EXPERIENCE_BOTTLE : cloud != null ? EntityTypes.LINGERING_POTION
                    : pearl != null ? EntityTypes.ENDER_PEARL : potion ? EntityTypes.SPLASH_POTION
                    : egg ? EntityTypes.EGG : EntityTypes.SNOWBALL;
                check(id == 0 && add.getType() == type
                    && add.getData() == owner, "wrong projectile or owner " + add.getData());
                id = entity;
                uuid = add.getUUID();
                // Pairing can occur on launch, after one step, or at impact.
                var velocity = add.getMovement();
                double z = add.getZ();
                if (bottle) {
                    // A vertical shot reaches the flat ground in two ticks.
                    check(Math.abs(add.getX() - 40.5) < 0.03 && Math.abs(z - 40.5) < 0.03
                        && add.getY() >= 64 && add.getY() <= 65.53
                        && Math.abs(velocity.x) < 0.015 && Math.abs(velocity.z) < 0.015
                        && velocity.y > -0.85 && velocity.y < -0.68, "wrong bottle motion " + velocity);
                } else if (potion) {
                    check(Math.abs(add.getX() - 40.5) < 0.02 && add.getY() >= 65.51 && add.getY() <= 65.72
                        && (z == 40.5 || z > 40.95 && z < 40.99 || Math.abs(z - 41.325) < 1e-6)
                        && Math.abs(velocity.x) < 0.01 && velocity.y > 0.045 && velocity.y < 0.175
                        && velocity.z > 0.44 && velocity.z < 0.49, "wrong potion motion " + z + " " + velocity);
                } else check(Math.abs(add.getX() - 40.5) < 0.06 && add.getY() >= 65.36 && add.getY() <= 65.53
                    && (z == 40.5 || z > 41.95 && z < 42.02 || Math.abs(z - 43) < 1e-8)
                    && Math.abs(velocity.x) < 0.027 && velocity.y > -0.09 && velocity.y < 0.027
                    && velocity.z > 1.44 && velocity.z < 1.53, "wrong throw motion " + z + " " + velocity);
                if (pearl != null) pearl.predict(add);
                check(meta.packedItems().size() == 1 && meta.packedItems().getFirst().id() == 8, "missing thrown item");
                var stack = (ItemStack)meta.packedItems().getFirst().value();
                if (potion) checkBottle(stack, cloud != null);
                else item(stack);
            }
            endPair(add);
        }

        boolean consume(Packet<?> packet) throws Exception {
            if (pearl != null && pearl.consume(packet)) return true;
            if (bottle) {
                // The general orb tracker validates collector and packet order.
                // Merged orbs can be picked up repeatedly under a single ID.
                if (packet instanceof ClientboundSetEntityDataPacket meta && orbs.contains(meta.id())) {
                    int amount = (Integer)meta.packedItems().getFirst().value();
                    check(Set.of(1, 3, 7).contains(amount), "wrong bottle orb " + amount);
                    orbValues.put(meta.id(), amount);
                } else if (packet instanceof ClientboundTakeItemEntityPacket take && orbs.contains(take.getItemId())) {
                    check(orbValues.containsKey(take.getItemId()), "bottle pickup without value");
                    collected += orbValues.get(take.getItemId());
                } else if (packet instanceof ClientboundSetExperiencePacket xp) {
                    int level = collected < 7 ? 0 : 1;
                    float progress = level == 0 ? collected / 7F : (collected - 7) / 9F;
                    check(xp.getTotalExperience() == collected && xp.getExperienceLevel() == level
                        && Math.abs(xp.getExperienceProgress() - progress) < 1e-6, "wrong bottle XP " + collected);
                } else if (packet instanceof ClientboundRemoveEntitiesPacket gone && gone.entityIds().size() == 1
                        && orbs.contains(gone.entityIds().getInt(0))) return false;
            }
            if (packet instanceof ClientboundBundleDelimiterPacket) {
                pair();
            } else if (packet instanceof ClientboundEntityEventPacket event) {
                check(pearl == null && !potion && !bottle && id > 0 && !impact && eventTarget(event) == id && event.getEventId() == 3, "projectile impact");
                impact = true;
            } else if ((potion || bottle) && packet instanceof ClientboundLevelEventPacket level) {
                var at = bottle ? new BlockPos(40, 64, 40) : new BlockPos(40, 65, 41);
                check(id > 0 && !impact && !level.isGlobalEvent() && level.getPos().equals(at)
                    && level.getType() == (particles ? 1053 : 2002) && level.getData() == (particles ? 0 : bottle ? 0xff385dc6 : 0xff33ebff),
                    "wrong splash impact " + level.getType() + " " + level.getData() + " at " + level.getPos());
                impact = particles;
                particles = true;
            } else if (potion && packet instanceof ClientboundUpdateMobEffectPacket effect) {
                check(!speed, "duplicate splash speed");
                checkSplashSpeed(effect, true, cloud != null ? 900 : entityId == owner ? 3240 : 3600);
                speed = true;
            } else if (potion && packet instanceof ClientboundSetEntityDataPacket meta && meta.id() == peerId) {
                check(!peerParticles, "duplicate peer speed particles");
                checkSpeedParticles(meta, peerId);
                checkSpeedAttribute(next(ClientboundUpdateAttributesPacket.class), peerId, 1);
                peerParticles = true;
            } else if (cloud != null && packet instanceof ClientboundSetEntityDataPacket meta && meta.id() == cloud.id) {
                cloud.update(meta, false);
            } else if (packet instanceof ClientboundRemoveEntitiesPacket gone) {
                check((impact || pearl != null && id > 0) && !removed && gone.entityIds().size() == 1 && gone.entityIds().getInt(0) == id,
                    "wrong projectile removal");
                removed = true;
            } else if (packet instanceof ClientboundSoundPacket audio) {
                // A hatchling can call during the post-impact catch-up interval.
                // Its owner broadcast can arrive before the next mob pairing.
                if (egg && audio.getSound().value() == SoundEvents.CHICKEN_AMBIENT_BABY.value()) {
                    check(audio.getSource() == SoundSource.NEUTRAL && audio.getVolume() == 1
                        && audio.getPitch() >= 1.3F && audio.getPitch() <= 1.7F, "wrong chick ambient sound");
                    heardChick = true;
                    return true;
                }
                var cue = bottle ? SoundEvents.EXPERIENCE_BOTTLE_THROW : cloud != null ? SoundEvents.LINGERING_POTION_THROW
                    : pearl != null ? SoundEvents.ENDER_PEARL_THROW : potion ? SoundEvents.SPLASH_POTION_THROW
                    : egg ? SoundEvents.EGG_THROW : SoundEvents.SNOWBALL_THROW;
                check(!sound && audio.getSound().value() == cue
                    && audio.getSource() == (egg || potion && cloud == null ? SoundSource.PLAYERS : SoundSource.NEUTRAL)
                    && audio.getVolume() == 0.5F && audio.getPitch() >= 0.4F / 1.2F && audio.getPitch() <= 0.5F
                    && new Vec3(audio.getX(), audio.getY(), audio.getZ()).equals(SPAWN),
                    name + " wrong throw sound " + audio.getSound() + " " + audio.getSource() + " " + audio.getVolume()
                        + " " + audio.getPitch() + " at " + audio.getX() + "," + audio.getY() + "," + audio.getZ());
                sound = true;
            } else if (packet instanceof ClientboundSwingAnimationPacket arm) {
                check(!swing && entityId != owner && arm.entityId() == owner
                    && arm.hand() == (egg ? InteractionHand.OFF_HAND : InteractionHand.MAIN_HAND)
                    && arm.animation().equals(net.minecraft.world.item.component.SwingAnimation.DEFAULT), "wrong throw swing");
                swing = true;
            } else if (packet instanceof ClientboundContainerSetSlotPacket slot) {
                check(survival && !inventory && entityId == owner && slot.getContainerId() == 0
                    && slot.getStateId() == (egg ? 2 : 1) && slot.getSlot() == (egg ? 45 : 36), "wrong consumed slot");
                remaining(slot.getItem());
                inventory = true;
            } else if (packet instanceof ClientboundSetEquipmentPacket equipment) {
                var entry = equipment.getSlots().getFirst();
                check(survival && !inventory && entityId != owner && equipment.getEntity() == owner
                    && equipment.getSlots().size() == 1 && entry.getFirst() == (egg ? EquipmentSlot.OFFHAND : EquipmentSlot.MAINHAND),
                    "wrong thrower equipment");
                remaining(entry.getSecond());
                inventory = true;
            } else if (!chicks.isEmpty()) {
                if (packet instanceof ClientboundMoveEntityPacket move) return chicks.containsKey(movementTarget(move));
                if (packet instanceof ClientboundRotateHeadPacket head) return chicks.containsKey(movementTarget(head));
                if (packet instanceof ClientboundSetEntityMotionPacket move) return chicks.containsKey(move.id());
                if (packet instanceof ClientboundEntityPositionSyncPacket pos) return chicks.containsKey(pos.id());
                return false;
            } else return false;
            return true;
        }

        boolean complete() {
            return removed && sound && swing == (entityId != owner) && inventory == survival && speed == potion
                && peerParticles == potion && (pearl == null || pearl.complete());
        }
    }

    private void experienceBottle() throws Exception {
        var start = join(SPAWN, GameType.SURVIVAL, null);
        initialView(false);
        var slot = next(ClientboundSetPlayerInventoryPacket.class);
        check(slot.slot() == 0 && slot.contents().is(Items.EXPERIENCE_BOTTLE)
            && slot.contents().getCount() == 2, "missing experience bottles");
        accept(start);
        checkQuiet(1750);
        check(experience == 0 && orbSpawns == 0, "unexpected initial XP");
        toss = new Toss(entityId, Items.EXPERIENCE_BOTTLE, true);
        send(server, new ServerboundUseItemPacket(InteractionHand.MAIN_HAND, 175, 0, 90));
        checkBlockAck(175);
        checkExperience(3, 11);
        checkQuiet(1751);
        check(toss.complete() && toss.particles && toss.impact && orbSpawns > 0
            && toss.collected == experience, "incomplete bottle throw " + toss.collected + "/" + experience);
    }

    private void throwItem(LocalClient guest, Item item, boolean survival) throws Exception {
        var viewers = List.of(this, guest);
        for (var viewer : viewers) viewer.toss = viewer.new Toss(entityId, item, survival);
        toss.peerId = guest.entityId;
        guest.toss.peerId = entityId;
        boolean egg = item == Items.BLUE_EGG;
        int sequence = egg ? 172 : 171;
        send(server, new ServerboundUseItemPacket(egg ? InteractionHand.OFF_HAND : InteractionHand.MAIN_HAND, sequence, 0, 0));
        // Queue the retry immediately. It may only produce an acknowledgement.
        if (toss.pearl != null) send(server, new ServerboundUseItemPacket(InteractionHand.MAIN_HAND, sequence + 1, 0, 0));
        checkBlockAck(sequence);
        if (toss.pearl != null) checkBlockAck(sequence + 1);
        for (var viewer : viewers) {
            viewer.checkQuiet(sequence * 10L);
            var flight = viewer.toss;
            if (flight.cloud != null) {
                // Save before another dose shrinks the cloud. The effect and
                // metadata can arrive in either order on the two connections.
                if (!flight.speed) viewer.next(ClientboundUpdateMobEffectPacket.class);
                for (int i = 0; i < 20 && (flight.cloud.radius > 2 || !flight.peerParticles); ++i)
                    viewer.next(ClientboundSetEntityDataPacket.class);
            } else {
                for (int i = 0; i < 3 && !flight.complete(); ++i) viewer.next(ClientboundSetTimePacket.class);
            }
            check(flight.complete(), viewer.name + " incomplete throw " + flight.id + " sound=" + flight.sound
                + " swing=" + flight.swing + " consumed=" + flight.inventory + " removed=" + flight.removed
                + " pearl=" + flight.pearl);
        }
        // Allow hatching and both trackers to catch up. The next throw must
        // also be outside the swing animation's restart delay.
        if (toss.cloud == null) {
            long end = gameTime + 21;
            while (gameTime < end) next(ClientboundSetTimePacket.class);
        }
        for (var viewer : viewers) viewer.checkQuiet(sequence * 10L + 2);
        if (toss.cloud != null) {
            toss.cloud.report();
            var other = guest.toss.cloud;
            check(toss.cloud.uuid.equals(other.uuid) && toss.cloud.id == other.id && !other.waiting && other.radius <= 1.9951F,
                "inconsistent cloud on peer");
        }
        check(toss.id == guest.toss.id && toss.uuid.equals(guest.toss.uuid) && toss.chicks.equals(guest.toss.chicks)
            && Set.of(0, 1, 4).contains(toss.chicks.size()), "different projectile or hatch on peer");
        if (toss.heardChick || guest.toss.heardChick) check(!toss.chicks.isEmpty(), "chick call without a hatch");
        if (toss.pearl != null) toss.pearl.validate(guest.toss.pearl);
        toss = guest.toss = null;
    }

    private static void thrown(int port, String visit) throws Exception {
        boolean pearl = visit.equals("pearl");
        boolean survival = !visit.equals("thrownCreative");
        var mode = survival ? GameType.SURVIVAL : GameType.CREATIVE;
        try (Socket first = new Socket(); Socket second = new Socket()) {
            var actor = new LocalClient(first, port, "RustoliaProbe", null);
            var start = actor.join(SPAWN, mode, null);
            actor.initialView(false);
            actor.checkSlot(0, pearl ? Items.ENDER_PEARL : Items.SNOWBALL, 2);
            if (!pearl) actor.checkSlot(40, Items.BLUE_EGG, 2);
            actor.accept(start);
            actor.checkQuiet(1700);
            var guest = new LocalClient(second, port, "RustoliaGuest", actor);
            var side = SPAWN.add(2, 0, 0);
            var observer = guest.join(side, mode, null);
            guest.initialView(false);
            guest.accept(observer);
            actor.checkTabEntry(guest, mode);
            actor.checkSpawn(guest, side);
            guest.checkTabEntry(actor, mode);
            guest.checkSpawn(actor);
            var hands = guest.next(ClientboundSetEquipmentPacket.class);
            check(hands.getEntity() == actor.entityId && hands.getSlots().size() == (pearl ? 1 : 2)
                && hands.getSlots().getFirst().getSecond().is(pearl ? Items.ENDER_PEARL : Items.SNOWBALL)
                && (pearl || hands.getSlots().getLast().getSecond().is(Items.BLUE_EGG)), "wrong thrower hands");
            if (pearl) {
                actor.plotRule("spawn_monsters", "false");
                actor.plotRule("natural_health_regeneration", "false");
            }
            var wall = new BlockPos(40, 65, 43);
            actor.command("setblock 40 65 43 stone");
            actor.checkUpdate(wall, Blocks.STONE);
            actor.message("Changed the block at 40, 65, 43");
            guest.checkUpdate(wall, Blocks.STONE);
            guest.checkQuiet(1702);
            if (pearl) actor.throwItem(guest, Items.ENDER_PEARL, true);
            else {
                actor.throwItem(guest, Items.SNOWBALL, survival);
                actor.throwItem(guest, Items.BLUE_EGG, survival);
            }
        }
    }

    private static void checkBottle(ItemStack stack, boolean lingering) {
        check(stack.is(lingering ? Items.LINGERING_POTION : Items.SPLASH_POTION) && stack.getCount() == 1
            && stack.get(DataComponents.POTION_CONTENTS).is(Potions.SWIFTNESS), "wrong swiftness bottle " + stack);
    }

    private static void checkSpeedParticles(ClientboundSetEntityDataPacket meta, int peer) {
        var fields = meta.packedItems();
        check(meta.id() == peer && fields.size() == 1 && fields.getFirst().id() == 10
            && fields.getFirst().value() instanceof List<?> particles && particles.size() == 1
            && particles.getFirst() instanceof net.minecraft.core.particles.ColorParticleOption color
            && color.getType() == ParticleTypes.ENTITY_EFFECT && color.getAlpha() == 1
            && color.getRed() == 0x33 / 255F && color.getGreen() == 0xeb / 255F && color.getBlue() == 1,
            "wrong observer Speed particles " + fields);
    }

    private void checkSplashSpeed(ClientboundUpdateMobEffectPacket packet, boolean added, int initial) throws Exception {
        int ticks = packet.getEffectDurationTicks();
        check(packet.getEntityId() == entityId && packet.getEffect().equals(net.minecraft.world.effect.MobEffects.SPEED)
            && packet.getEffectAmplifier() == 0 && packet.shouldBlend() == added
            && packet.effectShowsIcon() && packet.isEffectVisible() && !packet.isEffectAmbient()
            && (added ? ticks == initial : ticks > 0 && ticks < initial), name + " wrong Speed duration " + ticks);
        checkSpeedAttribute(1);
    }

    private void checkSpeedAttribute(int level) throws Exception {
        checkSpeedAttribute(next(ClientboundUpdateAttributesPacket.class), entityId, level);
    }

    private void checkSpeedAttribute(ClientboundUpdateAttributesPacket attributes, int target, int level) {
        var entry = attributes.getValues().getFirst();
        check(attributes.getEntityId() == target && attributes.getValues().size() == 1
            && entry.attribute().equals(net.minecraft.world.entity.ai.attributes.Attributes.MOVEMENT_SPEED)
            && entry.base() == 0.1F && entry.modifiers().size() == (level == 0 ? 0 : 1),
            name + " wrong speed attribute " + entry);
        if (level == 0) return;
        var modifier = entry.modifiers().iterator().next();
        check(modifier.amount() == 0.2F * level
            && modifier.id().toString().equals("minecraft:effect.speed")
            && modifier.operation() == net.minecraft.world.entity.ai.attributes.AttributeModifier.Operation.ADD_MULTIPLIED_TOTAL,
            name + " wrong speed modifier " + entry);
    }

    private static void splash(int port, String visit) throws Exception {
        boolean saved = visit.equals("splashSaved"), lingering = visit.equals("cloud");
        // The horizontal throw hits the guest's north face on tick two. The
        // thrower's box is 0.4 blocks from the potion, for 90% duration.
        var near = SPAWN.add(0, 0, 1.125);
        try (Socket first = new Socket(); Socket second = new Socket()) {
            var actor = new LocalClient(first, port, "RustoliaProbe", null);
            var start = actor.join(SPAWN, GameType.SURVIVAL, null);
            actor.initialView(false, () -> {
                if (saved) actor.checkSplashSpeed(actor.next(ClientboundUpdateMobEffectPacket.class), false, 3240);
            });
            if (!saved) {
                var slot = actor.next(ClientboundSetPlayerInventoryPacket.class);
                check(slot.slot() == 0, "splash potion not selected");
                checkBottle(slot.contents(), lingering);
            }
            actor.accept(start);
            actor.checkQuiet(1740);
            var guest = new LocalClient(second, port, "RustoliaGuest", actor);
            var observer = guest.join(near, GameType.SURVIVAL, null);
            guest.initialView(false, () -> {
                if (saved) guest.checkSplashSpeed(guest.next(ClientboundUpdateMobEffectPacket.class), false, 3600);
            });
            guest.accept(observer);
            actor.checkTabEntry(guest, GameType.SURVIVAL);
            actor.checkSpawn(guest, near);
            guest.checkTabEntry(actor, GameType.SURVIVAL);
            guest.checkSpawn(actor);
            if (!saved) {
                var hands = guest.next(ClientboundSetEquipmentPacket.class);
                check(hands.getEntity() == actor.entityId && hands.getSlots().size() == 1
                    && hands.getSlots().getFirst().getFirst() == EquipmentSlot.MAINHAND, "wrong splash hand");
                checkBottle(hands.getSlots().getFirst().getSecond(), lingering);
                actor.throwItem(guest, lingering ? Items.LINGERING_POTION : Items.SPLASH_POTION, true);
            } else {
                checkSpeedParticles(actor.next(ClientboundSetEntityDataPacket.class), guest.entityId);
                checkSpeedParticles(guest.next(ClientboundSetEntityDataPacket.class), actor.entityId);
                actor.checkSpeedAttribute(actor.next(ClientboundUpdateAttributesPacket.class), guest.entityId, 1);
                guest.checkSpeedAttribute(guest.next(ClientboundUpdateAttributesPacket.class), actor.entityId, 1);
                long end = guest.gameTime + 21;
                while (guest.gameTime < end) guest.next(ClientboundSetTimePacket.class);
                actor.checkQuiet(1742);
                guest.checkQuiet(1744);
            }
        }
    }

    private boolean swordVisit;
    private ShieldBlock shieldBlock;
    private Punch punch;

    private final class ShieldBlock {
        final int defender;
        final boolean axe;
        boolean blocked, disabled, cooldown, stopped, worn, impact;

        ShieldBlock(LocalClient guest, boolean axe) {
            defender = guest.entityId;
            this.axe = axe;
        }

        boolean consume(Packet<?> packet) {
            if (packet instanceof ClientboundSoundPacket sound && sound.getSource() == SoundSource.PLAYERS) {
                var cue = sound.getSound().value();
                if (cue == SoundEvents.PLAYER_HURT) {
                    check(entityId != defender && !impact, "unexpected shield impact sound");
                    impact = true;
                    return true;
                }
                if (cue != SoundEvents.SHIELD_BLOCK.value() && cue != SoundEvents.SHIELD_BREAK.value()) return false;
                check(sound.getPitch() >= 0.8F && sound.getPitch() <= 1.2F, "shield pitch");
                if (cue == SoundEvents.SHIELD_BREAK.value()) {
                    check(axe && !disabled && !blocked && sound.getVolume() == 0.8F, "unexpected shield disable");
                    disabled = true;
                } else {
                    check(!blocked && disabled == axe && sound.getVolume() == 1, "wrong shield block");
                    blocked = true;
                }
            } else if (packet instanceof ClientboundCooldownPacket delay) {
                check(axe && !cooldown && entityId == defender && delay.duration() == 100
                    && delay.cooldownGroup().toString().equals("minecraft:shield"), "wrong shield cooldown " + delay);
                cooldown = true;
            } else if (packet instanceof ClientboundSetEntityDataPacket meta && meta.id() == defender) {
                check(axe && !stopped && meta.packedItems().size() == 1 && meta.packedItems().getFirst().id() == 8
                    && meta.packedItems().getFirst().value().equals((byte)2), "shield use not stopped " + meta);
                stopped = true;
            } else if (packet instanceof ClientboundSetPlayerInventoryPacket slot) {
                check(axe && !worn && entityId == defender && slot.slot() == 40 && slot.contents().is(Items.SHIELD)
                    && slot.contents().getDamageValue() == 10, "wrong shield wear " + slot);
                worn = true;
            } else if (packet instanceof ClientboundSetEquipmentPacket equipment) {
                var slot = equipment.getSlots().getFirst();
                check(axe && !worn && entityId != defender && equipment.getEntity() == defender && equipment.getSlots().size() == 1
                    && slot.getFirst() == EquipmentSlot.OFFHAND && slot.getSecond().is(Items.SHIELD)
                    && slot.getSecond().getDamageValue() == 10, "wrong tracked shield wear " + slot);
                worn = true;
            } else return false;
            return true;
        }

        @Override public String toString() {
            return "block=" + blocked + " disable=" + disabled + " cooldown=" + cooldown
                + " stopped=" + stopped + " worn=" + worn + " impact=" + impact;
        }

        boolean complete() {
            return blocked && impact == (entityId != defender) && disabled == axe && stopped == axe && worn == axe
                && cooldown == (axe && entityId == defender);
        }
    }

    // Damage, sound and tracker updates can be flushed in different orders.
    private final class Punch {
        final int attacker, victim;
        final boolean allowed, partial;
        final float expectedHealth, expectedYaw;
        boolean impact;
        final int expectedMotions;
        final String killer, obituary;
        int motions;
        boolean sound, damage, hurt, health, death, message, score;

        Punch(LocalClient actor, LocalClient target, boolean allowed, float expectedHealth, int observerMotions) {
            attacker = actor.entityId;
            victim = target.entityId;
            this.allowed = allowed;
            partial = target.swordVisit && !allowed;
            expectedYaw = target.swordVisit ? 90 : -90;
            this.expectedHealth = expectedHealth;
            expectedMotions = entityId == victim ? (allowed ? 1 : 0) : observerMotions;
            killer = actor.name;
            obituary = expectedHealth == 0 ? target.name + " was slain by " + killer : null;
        }

        boolean consume(Packet<?> packet) {
            if (shieldBlock != null && shieldBlock.consume(packet)) return true;
            if (packet instanceof ClientboundPlayerCombatEnterPacket) {
                check(entityId == victim && !inCombat && (allowed || partial), name + " unexpected combat entry");
                inCombat = true;
            } else if (packet instanceof ClientboundSoundPacket audio && audio.getSource() == SoundSource.PLAYERS) {
                var cue = audio.getSound().value();
                if (partial && cue == SoundEvents.PLAYER_HURT) {
                    check(entityId == attacker && !impact, "unexpected partial block hurt sound");
                    impact = true;
                    return true;
                }
                if (allowed && cue == (obituary == null ? SoundEvents.PLAYER_HURT : SoundEvents.PLAYER_DEATH)) return true;
                check(!sound && cue == (allowed ? SoundEvents.PLAYER_ATTACK_STRONG : SoundEvents.PLAYER_ATTACK_NODAMAGE),
                    name + " wrong attack sound " + cue);
                sound = true;
            } else if (packet instanceof ClientboundDamageEventPacket event) {
                check(allowed && !damage && event.entityId() == victim && event.sourcePosition().isEmpty()
                    && event.sourceType().is(net.minecraft.world.damagesource.DamageTypes.PLAYER_ATTACK)
                    && event.sourceCauseId() == attacker && event.sourceDirectId() == attacker,
                    name + " wrong player damage " + event);
                damage = true;
            } else if (packet instanceof ClientboundHurtAnimationPacket animation) {
                check(allowed && !hurt && animation.id() == victim && Math.abs(animation.yaw() - expectedYaw) < 0.01,
                    name + " wrong hurt animation " + animation);
                hurt = true;
            } else if (packet instanceof ClientboundSetEntityMotionPacket impulse) {
                // Compare the quantized packet using the same LP codec as the server.
                var bytes = Unpooled.buffer();
                try {
                    // A partial block first pulls toward the attacker by 0.5.
                    // Fresh knockback halves that before adding the 0.4 impulse.
                    LpVec3.write(bytes, new Vec3(0, 0.4, partial ? 0.4F - 0.25 : 0.4F));
                    check(motions < expectedMotions && impulse.id() == victim
                        && impulse.movement().equals(LpVec3.read(bytes)), name + " wrong knockback " + impulse);
                } finally {
                    bytes.release();
                }
                motions++;
            } else if (packet instanceof ClientboundSetHealthPacket hp) {
                check((allowed || partial) && entityId == victim && !health && hp.getHealth() == expectedHealth,
                    name + " unexpected health " + hp.getHealth());
                health = true;
            } else if (obituary != null && packet instanceof ClientboundEntityEventPacket event) {
                check(!death && eventTarget(event) == victim && event.getEventId() == net.minecraft.world.entity.EntityEvent.DEATH,
                    name + " wrong death animation");
                death = true;
            } else if (obituary != null && packet instanceof ClientboundPlayerCombatKillPacket screen) {
                check(!message && entityId == victim && screen.playerId() == victim && obituary.equals(screen.message().getString()),
                    name + " wrong death screen " + screen);
                message = true;
            } else if (obituary != null && packet instanceof ClientboundSystemChatPacket chat) {
                check(!message && entityId == attacker && !chat.overlay() && obituary.equals(chat.content().getString()),
                    name + " wrong death chat " + chat);
                message = true;
            } else if (obituary != null && packet instanceof ClientboundSetScorePacket row) {
                check(!score && row.equals(new ClientboundSetScorePacket(killer, "Wins", 1, Optional.empty(), Optional.empty())),
                    name + " wrong kill credit " + row);
                score = true;
            } else return false;
            return true;
        }

        boolean complete() {
            return sound && motions == expectedMotions && (!allowed || damage && (entityId != victim || hurt && health))
                && (!partial || (entityId == victim ? health : impact))
                && (obituary == null || death && message && score)
                && (shieldBlock == null || shieldBlock.complete());
        }
    }

    private void duelAttack(LocalClient target, boolean allowed, float expectedHealth, int observerMotions, long token) throws Exception {
        // Drain buffered clock updates. Repeated hits also need a fresh damage window.
        checkQuiet(token);
        int delay = observerMotions > 0 ? 22 : 10;
        if (shieldBlock != null) delay = shieldBlock.axe ? 45 : 22;
        if (target.swordVisit) delay = allowed ? 22 : 45;
        long ready = gameTime + delay;
        while (gameTime < ready) next(ClientboundSetTimePacket.class);
        var viewers = List.of(this, target);
        for (var viewer : viewers) viewer.punch = viewer.new Punch(this, target, allowed, expectedHealth, observerMotions);
        send(server, new ServerboundAttackPacket(target.entityId));
        for (var viewer : viewers) {
            viewer.checkQuiet(token + 2);
            var hit = viewer.punch;
            for (int i = 0; i < 2 && !hit.complete(); ++i) viewer.next(ClientboundSetTimePacket.class);
            viewer.checkQuiet(token + 4);
            check(hit.complete(), viewer.name + " incomplete attack feedback sound=" + hit.sound
                + " damage=" + hit.damage + " hurt=" + hit.hurt + " motions=" + hit.motions + "/" + hit.expectedMotions
                + " health=" + hit.health + " death=" + hit.death + " message=" + hit.message + " score=" + hit.score
                + " shield=" + viewer.shieldBlock);
            viewer.punch = null;
        }
    }

    private void duelLogin(Vec3 position, boolean saved, int health, String visit) throws Exception {
        swordVisit = visit.startsWith("duelSword");
        beginJoin(GameType.SURVIVAL, null);
        if (saved) {
            var team = next(ClientboundSetPlayerTeamPacket.class);
            check(team.getPlayers().size() == 2 && team.getPlayers().containsAll(List.of("RustoliaProbe", "RustoliaGuest")),
                "wrong duel team membership");
            teamDefinition(team, "Duel", true, null, team.getPlayers().toArray(String[]::new));
        }
        var teleport = checkPosition(position);
        initialView(false);
        if (swordVisit || visit.equals("duelShield")) {
            if (position.equals(SPAWN)) checkSlot(1, Items.IRON_AXE, 1);
            else if (swordVisit) {
                var slot = next(ClientboundSetPlayerInventoryPacket.class);
                check(slot.slot() == 0, "sword not in selected hand");
                checkSword(slot.contents(), false);
            } else checkSlot(40, Items.SHIELD, 1);
        }
        check(next(ClientboundSetHealthPacket.class).getHealth() == health, name + " wrong login health");
        accept(teleport);
    }

    private void observerDuel(LocalClient guest, boolean filtered) throws Exception {
        if (!filtered) {
            plotRule("natural_health_regeneration", "false");
            for (var row : List.of(Map.entry("Wins", "playerKillCount"), Map.entry("Kills", "totalKillCount"),
                    Map.entry("Deaths", "deathCount"))) {
                command("scoreboard objectives add " + row.getKey() + " " + row.getValue());
                translatedReply("commands.scoreboard.objectives.add.success", "[" + row.getKey() + "]");
            }
            // A changed velocity adds a tracker delta before the mandatory
            // update. A second identical impulse sends only the latter.
            duelAttack(guest, true, 2, 2, 4050);
            duelAttack(guest, true, 1, 1, 4060);
            return;
        }
        // The new session has a zero velocity baseline. Filtering suppresses
        // its first changed delta, while both viewers still see the impulse.
        command("scoreboard objectives setdisplay sidebar Wins");
        for (var viewer : List.of(this, guest)) viewer.objective("Wins", Component.literal("Wins"), null, DisplaySlot.SIDEBAR);
        translatedReply("commands.scoreboard.objectives.display.set", "sidebar", "Wins");
        duelAttack(guest, true, 0, 1, 4070);
        for (String objective : List.of("Wins", "Kills", "Deaths")) {
            String owner = objective.equals("Deaths") ? guest.name : name;
            command("scoreboard players get " + owner + " " + objective);
            translatedReply("commands.scoreboard.players.get.success", owner, 1, "[" + objective + "]");
        }
    }

    private void shieldDuel(LocalClient guest) throws Exception {
        plotRule("natural_health_regeneration", "false");
        guest.send(guest.server, new ServerboundUseItemPacket(InteractionHand.OFF_HAND, 151, 0, 0));
        guest.checkFlags(3);
        guest.checkBlockAck(151);
        checkUseFlags(guest.entityId, 3);
        // Cross a full clock interval to clear the five-tick raise delay.
        long raised = guest.gameTime + 22;
        while (guest.gameTime < raised) guest.next(ClientboundSetTimePacket.class);
        // The shield is fully raised but the attacker is behind the guest.
        duelAttack(guest, true, 19, 0, 4080);

        turnGuest(guest, 180);
        for (boolean axe : new boolean[]{false, true}) {
            if (axe) {
                send(server, new ServerboundSetCarriedItemPacket(1));
                guest.equipment(this, EquipmentSlot.MAINHAND, Items.IRON_AXE);
            }
            shieldBlock = new ShieldBlock(guest, axe);
            guest.shieldBlock = guest.new ShieldBlock(guest, axe);
            duelAttack(guest, false, 19, 0, axe ? 4100 : 4090);
            shieldBlock = guest.shieldBlock = null;
        }

        // A retry on cooldown is acknowledged without starting use.
        guest.send(guest.server, new ServerboundUseItemPacket(InteractionHand.OFF_HAND, 152, 180, 0));
        guest.checkBlockAck(152);
        var clear = guest.next(ClientboundCooldownPacket.class);
        check(clear.cooldownGroup().toString().equals("minecraft:shield") && clear.duration() == 0, "shield cooldown expiry");
        guest.send(guest.server, new ServerboundUseItemPacket(InteractionHand.OFF_HAND, 153, 180, 0));
        guest.checkFlags(3);
        guest.checkBlockAck(153);
        checkUseFlags(guest.entityId, 3);
        guest.send(guest.server, new ServerboundPlayerActionPacket(ServerboundPlayerActionPacket.Action.RELEASE_USE_ITEM,
            BlockPos.ZERO, Direction.DOWN, 0));
        guest.checkFlags(2);
        checkUseFlags(guest.entityId, 2);
        checkQuiet(4110);
        guest.checkQuiet(4112);
    }

    private void turnGuest(LocalClient guest, int yaw) throws Exception {
        guest.send(guest.server, new ServerboundMovePlayerPacket.Rot(yaw, 0, true, false));
        var turn = next(ClientboundMoveEntityPacket.class);
        if (!turn.hasRotation()) turn = next(ClientboundMoveEntityPacket.class);
        check(turn.hasRotation() && Math.abs(turn.getYRot()) == yaw
            && Math.abs(next(ClientboundRotateHeadPacket.class).getYHeadRot()) == yaw, "guest did not turn");
    }

    private static void checkSword(ItemStack sword, boolean blocking) {
        // The exact component temporarily installed by Canvas SwordItem.use.
        var expected = blocking ? new BlocksAttacks(0, 0,
            List.of(new BlocksAttacks.DamageReduction(90, Optional.empty(), 0, 0.5F)),
            new BlocksAttacks.ItemDamageFunction(Integer.MAX_VALUE, 0, 1),
            Optional.empty(), Optional.empty(), Optional.empty()) : null;
        check(sword.is(Items.IRON_SWORD) && sword.getCount() == 1 && sword.getDamageValue() == 0
            && sword.getComponentsPatch().size() == (blocking ? 1 : 0)
            && Objects.equals(sword.get(DataComponents.BLOCKS_ATTACKS), expected), "wrong sword " + sword);
    }

    private void trackedSword(LocalClient guest, boolean blocking) throws Exception {
        var update = next(ClientboundSetEquipmentPacket.class);
        check(update.getEntity() == guest.entityId && update.getSlots().size() == 1
            && update.getSlots().getFirst().getFirst() == EquipmentSlot.MAINHAND, "wrong sword hand " + update);
        checkSword(update.getSlots().getFirst().getSecond(), blocking);
    }

    private void swordOverlay(LocalClient guest, int state, int sequence) throws Exception {
        boolean blocking = sequence > 0;
        var update = guest.next(ClientboundContainerSetSlotPacket.class);
        check(update.getContainerId() == 0 && update.getStateId() == state && update.getSlot() == 36,
            "wrong sword slot " + update);
        checkSword(update.getItem(), blocking);
        guest.checkFlags(blocking ? 1 : 0);
        if (blocking) guest.checkBlockAck(sequence);
        checkUseFlags(guest.entityId, blocking ? 1 : 0);
        trackedSword(guest, blocking);
    }

    private void swordDuel(LocalClient guest, boolean enabled) throws Exception {
        trackedSword(guest, false);
        if (enabled) plotRule("natural_health_regeneration", "false");
        turnGuest(guest, 180);
        guest.send(guest.server, new ServerboundUseItemPacket(InteractionHand.MAIN_HAND, 161, -180, 0));
        if (!enabled) {
            // Restarted with the option off. Same frontal punch now deals a full point.
            guest.checkBlockAck(161);
            duelAttack(guest, true, 14, 0, 4140);
            return;
        }
        swordOverlay(guest, 1, 161);
        // Half damage reaches the defender. The attacker sees a single changed
        // velocity and a no-damage attack result, even on the nine-point axe hit.
        duelAttack(guest, false, 19.5F, 1, 4120);
        send(server, new ServerboundSetCarriedItemPacket(1));
        guest.equipment(this, EquipmentSlot.MAINHAND, Items.IRON_AXE);
        duelAttack(guest, false, 15, 0, 4130);
        guest.send(guest.server, new ServerboundPlayerActionPacket(ServerboundPlayerActionPacket.Action.RELEASE_USE_ITEM,
            BlockPos.ZERO, Direction.DOWN, 0));
        swordOverlay(guest, 2, 0);

        // Disconnect during a second use. The next login must see an ordinary sword.
        send(server, new ServerboundSetCarriedItemPacket(0));
        guest.equipment(this, EquipmentSlot.MAINHAND, Items.AIR);
        turnGuest(guest, 0);
        guest.send(guest.server, new ServerboundUseItemPacket(InteractionHand.MAIN_HAND, 162, 0, 0));
        swordOverlay(guest, 3, 162);
        guest.checkQuiet(4136);
        checkQuiet(4138);
    }

    private static void duel(int port, String visit) throws Exception {
        boolean saved = visit.equals("duelSaved"), shield = visit.equals("duelShield");
        int guestHealth = switch (visit) {
            case "duelFlush" -> 3;
            case "duelFilter" -> 1;
            case "duelSaved" -> 19;
            case "duelSwordOff" -> 15;
            default -> 20;
        };
        try (Socket first = new Socket(); Socket second = new Socket()) {
            var actor = new LocalClient(first, port, "RustoliaProbe", null);
            actor.duelLogin(SPAWN, saved, 20, visit);
            actor.checkQuiet(4000);
            var guest = new LocalClient(second, port, "RustoliaGuest", actor);
            var position = SPAWN.add(0, 0, 2);
            guest.duelLogin(position, saved, guestHealth, visit);
            actor.checkTabEntry(guest, GameType.SURVIVAL);
            check(actor.checkSpawn(guest, position), "guest not grounded");
            guest.checkTabEntry(actor, GameType.SURVIVAL);
            check(guest.checkSpawn(actor), "actor not grounded");
            if (actor.swordVisit) {
                actor.swordDuel(guest, visit.equals("duelSword"));
                return;
            }
            if (shield) {
                actor.equipment(guest, EquipmentSlot.OFFHAND, Items.SHIELD);
                actor.shieldDuel(guest);
                return;
            }
            if (visit.equals("duelFlush") || visit.equals("duelFilter")) {
                actor.observerDuel(guest, visit.equals("duelFilter"));
                return;
            }
            if (saved) {
                actor.duelAttack(guest, true, 18, 0, 4010);
                return;
            }
            actor.plotRule("natural_health_regeneration", "false");
            actor.plotRule("pvp", "false");
            actor.duelAttack(guest, false, 20, 0, 4020);
            actor.plotRule("pvp", "true");
            var viewers = List.of(actor, guest);
            actor.command("team add Duel");
            for (var viewer : viewers) {
                teamDefinition(viewer.next(ClientboundSetPlayerTeamPacket.class), "Duel", true, null);
                teamDefinition(viewer.next(ClientboundSetPlayerTeamPacket.class), "Duel", false, null);
            }
            actor.teamReply("add.success", "[Duel]");
            for (var member : viewers) {
                actor.command("team join Duel " + member.name);
                for (var viewer : viewers) {
                    var join = viewer.next(ClientboundSetPlayerTeamPacket.class);
                    check(join.getName().equals("Duel") && join.getPlayerAction() == ClientboundSetPlayerTeamPacket.Action.ADD
                        && join.getPlayers().equals(List.of(member.name)), "wrong duel team join");
                }
                actor.teamReply("join.success.single", member.name, "[Duel]");
            }
            for (boolean friendly : new boolean[]{false, true}) {
                actor.command("team modify Duel friendlyFire " + friendly);
                for (var viewer : viewers) {
                    var update = viewer.next(ClientboundSetPlayerTeamPacket.class);
                    check(update.getName().equals("Duel") && update.getTeamAction() == null
                        && update.getParameters().orElseThrow().options() == (friendly ? 3 : 2), "wrong friendly fire flag");
                }
                actor.teamReply("option.friendlyfire." + (friendly ? "enabled" : "disabled"), "[Duel]");
                actor.duelAttack(guest, friendly, friendly ? 19 : 20, 0, friendly ? 4040 : 4030);
            }
        }
    }

    private static void teams(int port, boolean saved) throws Exception {
        try (Socket first = new Socket(); Socket second = new Socket()) {
            var actor = new LocalClient(first, port, "RustoliaProbe", null);
            actor.teamLogin(saved);
            var peer = new LocalClient(second, port, "RustoliaGuest", actor);
            peer.teamLogin(saved);
            actor.checkTabEntry(peer, GameType.SURVIVAL);
            peer.checkTabEntry(actor, GameType.SURVIVAL);
            check(actor.permissionLevel == 2 && peer.permissionLevel == 0, "team command permissions");
            var viewers = List.of(actor, peer);
            if (!saved) {
                peer.command("team add Rogue");
                peer.message("Unknown or incomplete command");
                for (String id : List.of("Red", "Blue")) {
                    actor.command("team add " + id);
                    for (var viewer : viewers) {
                        // createTeam always sets the display name after adding the team.
                        teamDefinition(viewer.next(ClientboundSetPlayerTeamPacket.class), id, true, null);
                        teamDefinition(viewer.next(ClientboundSetPlayerTeamPacket.class), id, false, null);
                    }
                    actor.teamReply("add.success", "[" + id + "]");
                }
                actor.command("team add Red");
                globalFailure(actor.next(ClientboundSystemChatPacket.class), Component.translatable("commands.team.add.duplicate"));
                actor.commandSuggestions(555, "/team list B", "Blue");
                actor.command("team modify Blue color blue");
                for (var viewer : viewers)
                    teamDefinition(viewer.next(ClientboundSetPlayerTeamPacket.class), "Blue", false, TeamColor.BLUE);
                actor.teamReply("option.color.success", "[Blue]", "blue");
                // Canvas moves a holder by sending only the destination join.
                for (String target : List.of("Red", "Red " + peer.name, "Blue " + peer.name)) {
                    String id = target.split(" ")[0];
                    String member = target.equals(id) ? actor.name : peer.name;
                    actor.command("team join " + target);
                    for (var viewer : viewers) {
                        var join = viewer.next(ClientboundSetPlayerTeamPacket.class);
                        check(join.getName().equals(id) && join.getTeamAction() == null && join.getParameters().isEmpty()
                            && join.getPlayerAction() == ClientboundSetPlayerTeamPacket.Action.ADD
                            && join.getPlayers().equals(List.of(member)), "wrong team transfer " + join.getPlayers());
                    }
                    actor.teamReply("join.success.single", member, "[" + id + "]");
                }
                actor.command("team list Red");
                actor.teamReply("list.members.success", "[Red]", 1, actor.name);
            } else {
                actor.command("team list Blue");
                actor.teamReply("list.members.success", "[Blue]", 1, peer.name);
                // Canvas removes this membership without broadcasting a leave.
                actor.command("team leave " + peer.name);
                actor.teamReply("leave.success.single", peer.name);
                actor.command("team list Blue");
                actor.teamReply("list.members.empty", "[Blue]");
                actor.command("team remove Blue");
                for (var viewer : viewers) {
                    var remove = viewer.next(ClientboundSetPlayerTeamPacket.class);
                    check(remove.getName().equals("Blue") && remove.getTeamAction() == ClientboundSetPlayerTeamPacket.Action.REMOVE
                        && remove.getPlayerAction() == null && remove.getParameters().isEmpty() && remove.getPlayers().isEmpty(),
                        "wrong team removal");
                }
                actor.teamReply("remove.success", "[Blue]");
            }
            var visibility = saved ? Team.Visibility.HIDE_FOR_OTHER_TEAMS : Team.Visibility.HIDE_FOR_OWN_TEAM;
            actor.command("team modify Red deathMessageVisibility " + visibility.getSerializedName());
            // Changing death visibility resends the team, but the wire fields
            // contain only name-tag visibility. Check actual chat delivery too.
            for (var viewer : viewers)
                teamDefinition(viewer.next(ClientboundSetPlayerTeamPacket.class), "Red", false, null);
            actor.teamReply("option.deathMessageVisibility.success", "[Red]", visibility.getDisplayName());
            peer.landingSounds = 2;
            if (saved) {
                actor.fallAndDie(SPAWN); // The unteamed guest must receive no message.
            } else {
                actor.fatalFall(SPAWN);
                peer.message(actor.name + " fell from a high place");
            }
            actor.checkQuiet(556);
            peer.checkQuiet(558);
            check(peer.landingSounds == 0, "missing fall sounds for observer");
        }
    }

    // Decode the packed operation through Canvas's own handler. Both viewers
    // share one UUID for the lifetime of the event in this server process.
    private static final class BossProbe implements ClientboundBossEventPacket.Handler {
        private UUID id;
        private String operation;
        private float progress;
        private BossEvent.BossBarOverlay style = BossEvent.BossBarOverlay.PROGRESS;

        private void expect(String expected, LocalClient... players) throws Exception {
            for (var player : players) {
                operation = null;
                player.next(ClientboundBossEventPacket.class).dispatch(this);
                check(expected.equals(operation), player.name + " expected " + expected + ", got " + operation);
            }
        }

        @Override public void add(UUID uuid, Component text, float value, BossEvent.BossBarColor color,
                BossEvent.BossBarOverlay overlay, boolean darken, boolean music, boolean fog) {
            if (id == null) id = uuid;
            check(id.equals(uuid) && text.equals(Component.literal("Progress")) && value == progress
                && color == BossEvent.BossBarColor.WHITE && overlay == style && !darken && !music && !fog,
                "incorrect bossbar snapshot " + uuid + " " + text + " " + value + " " + overlay);
            operation = "add";
        }

        @Override public void updateProgress(UUID uuid, float value) {
            check(uuid.equals(id) && value == progress, "bossbar progress " + value);
            operation = "value";
        }

        @Override public void updateStyle(UUID uuid, BossEvent.BossBarColor color, BossEvent.BossBarOverlay overlay) {
            check(uuid.equals(id) && color == BossEvent.BossBarColor.WHITE && overlay == style, "bossbar style");
            operation = "style";
        }

        @Override public void remove(UUID uuid) {
            check(uuid.equals(id), "removed another bossbar");
            operation = "remove";
        }
    }

    private BossProbe loginBoss;

    private void joinBoss(BossProbe saved) throws Exception {
        loginBoss = saved;
        var initial = join(SPAWN);
        initialView(false);
        accept(initial);
    }

    private static void bossbar(int port, boolean saved) throws Exception {
        try (Socket first = new Socket(); Socket second = new Socket()) {
            var bar = new BossProbe();
            if (saved) {
                bar.style = BossEvent.BossBarOverlay.NOTCHED_10;
                bar.progress = 0.25F;
            }
            var actor = new LocalClient(first, port, "RustoliaProbe", null);
            actor.joinBoss(saved ? bar : null);
            var peer = new LocalClient(second, port, "RustoliaGuest", actor);
            peer.joinBoss(saved ? bar : null);
            actor.checkTabEntry(peer);
            actor.checkSpawn(peer);
            peer.checkTabEntry(actor);
            peer.checkSpawn(actor);
            check(actor.permissionLevel == 2 && peer.permissionLevel == 0, "bossbar permissions");
            String label = "[Progress]";
            if (!saved) {
                peer.command("bossbar list");
                peer.message("Unknown or incomplete command");
                actor.command("bossbar add demo 'Progress'");
                actor.translatedReply("commands.bossbar.create.success", label);
                actor.commandSuggestions(612, "/bossbar set de", "minecraft:demo");
                actor.command("bossbar set demo players @a");
                bar.expect("add", actor, peer);
                var reply = actor.next(ClientboundSystemChatPacket.class);
                String key = "commands.bossbar.set.players.success.some";
                check(!reply.overlay() && reply.content().getContents() instanceof TranslatableContents text
                    && text.getKey().equals(key) && text.getArgs().length == 3
                    && List.of(actor.name + ", " + peer.name, peer.name + ", " + actor.name).stream().anyMatch(names ->
                        reply.content().getString().equals(Component.translatable(key, label, 2, names).getString())),
                    "unexpected bossbar audience " + reply);
                actor.command("bossbar set demo style notched_10");
                bar.style = BossEvent.BossBarOverlay.NOTCHED_10;
                bar.expect("style", actor, peer);
                actor.translatedReply("commands.bossbar.set.style.success", label);
                actor.command("bossbar set demo value 25");
                bar.progress = 0.25F;
                bar.expect("value", actor, peer);
                actor.translatedReply("commands.bossbar.set.value.success", label, 25);
                actor.command("bossbar set demo visible false");
                bar.expect("remove", actor, peer);
                actor.translatedReply("commands.bossbar.set.visible.success.hidden", label);
                actor.command("bossbar set demo visible true");
                bar.expect("add", actor, peer);
                actor.translatedReply("commands.bossbar.set.visible.success.visible", label);
            }
            actor.command("bossbar get demo value");
            actor.translatedReply("commands.bossbar.get.value", label, 25);
            actor.command("bossbar list");
            actor.translatedReply("commands.bossbar.list.bars.some", 1, label);
            if (saved) {
                actor.command("bossbar remove demo");
                bar.expect("remove", actor, peer);
                actor.translatedReply("commands.bossbar.remove.success", label);
                actor.command("bossbar list");
                actor.translatedReply("commands.bossbar.list.bars.none");
            }
            actor.checkQuiet(613);
            peer.checkQuiet(615);
        }
    }

    // Resource displays can arrive during login or between replies. Keep the
    // normal packet ordering checks for everything except this scenario's bars.
    private static final class RegionDisplays implements ClientboundBossEventPacket.Handler {
        private UUID tps, ram;
        private boolean allowTps, allowAction, allowRam, disabling;
        private boolean sawTps, sawAction, sawRam;

        boolean collect(Packet<?> packet) {
            if (packet instanceof ClientboundBossEventPacket boss) {
                boss.dispatch(this);
            } else if (packet instanceof ClientboundSetActionBarTextPacket action) {
                check(allowAction && tps == null && action.text().getString().equals("Players 1"),
                    "unexpected region action display " + action.text());
                sawAction = true;
            } else return false;
            return true;
        }

        @Override public void add(UUID id, Component title, float progress, BossEvent.BossBarColor color,
                BossEvent.BossBarOverlay overlay, boolean darken, boolean music, boolean fog) {
            check(title.getString().equals("Waiting for region update...") && progress == 0
                && overlay == BossEvent.BossBarOverlay.PROGRESS && !darken && !music && !fog,
                "unexpected initial region display " + title);
            if (color == BossEvent.BossBarColor.BLUE) {
                check(allowTps && tps == null && !sawAction, "unexpected TPS boss bar");
                tps = id;
            } else {
                check(allowRam && ram == null && color == BossEvent.BossBarColor.GREEN,
                    "unexpected RAM boss bar " + color);
                ram = id;
            }
        }

        @Override public void updateName(UUID id, Component title) {
            String text = title.getString();
            if (id.equals(tps)) {
                check(text.equals("Players 1"), "unexpected TPS format " + text);
                sawTps = true;
            } else {
                // The live value varies. Only the configured template and precision are stable.
                boolean hasMemory = new File("/proc/self/status").canRead() && new File("/proc/meminfo").canRead();
                check(id.equals(ram) && (text.matches("Memory [0-9]{1,3}[.][0-9]") || (!hasMemory && text.equals("RAM: N/A"))),
                    "unexpected RAM format " + text);
                sawRam = true;
            }
        }

        @Override public void updateProgress(UUID id, float value) {
            check((id.equals(tps) || id.equals(ram)) && value >= 0 && value <= 1, "invalid region progress " + value);
        }

        @Override public void remove(UUID id) {
            if (id.equals(tps)) {
                check(allowAction && sawTps, "premature TPS removal");
                tps = null;
                allowTps = false;
            } else {
                check(disabling && id.equals(ram), "unexpected region bar removal " + id);
                ram = null;
            }
        }
    }

    private RegionDisplays regionDisplays;

    private void awaitDisplay(java.util.function.BooleanSupplier ready, String description) throws Exception {
        long deadline = System.nanoTime() + 8_000_000_000L;
        do {
            checkQuiet(617);
            if (ready.getAsBoolean()) return;
            Thread.sleep(40);
        } while (System.nanoTime() < deadline);
        throw new AssertionError("missing region display " + description);
    }

    private void regionbar(boolean saved) throws Exception {
        var bars = new RegionDisplays();
        regionDisplays = bars;
        bars.allowAction = bars.allowRam = saved;
        joinBoss(null);
        check(permissionLevel == 3, "regionbar permission level");
        checkQuiet(619);
        if (!saved) {
            // New profiles have neither display enabled, both default to boss placement.
            bars.allowTps = true;
            command("regionbar tps_bar");
            message("Enabled TPS_BAR for " + name);
            awaitDisplay(() -> bars.sawTps, "TPS boss");

            bars.allowAction = true;
            command("canvas:regionbar tps_bar @s action_bar");
            message("Set TPS_BAR bar placement for " + name + " to action_bar");
            awaitDisplay(() -> bars.sawAction, "TPS action after boss removal");

            bars.allowRam = true;
            command("canvas regionbar ram_bar");
            message("Enabled RAM_BAR for " + name);
        }
        // On a fresh connection both saved settings must materialize without a command.
        awaitDisplay(() -> bars.sawAction && bars.sawRam && bars.ram != null, "TPS action and RAM boss");
        if (saved) {
            command("regionbar tps_bar");
            message("Disabled TPS_BAR for " + name);
            bars.disabling = true;
            command("canvas regionbar ram_bar");
            message("Disabled RAM_BAR for " + name);
            awaitDisplay(() -> bars.ram == null, "RAM removal");
        }
    }

    private static void worldSpawn(int port, boolean saved) throws Exception {
        var home = new Vec3(44.5, 64, 45.5);
        try (Socket first = new Socket()) {
            if (saved) {
                // A new profile has no saved position or personal respawn point.
                var newcomer = new LocalClient(first, port, "RustoliaNew", null);
                var login = newcomer.join(home);
                check(login.change().yRot() == 90 && login.change().xRot() == 20, "new profile spawn rotation");
                newcomer.expectedSpawnYaw = 90;
                newcomer.expectedSpawnPitch = 20;
                newcomer.initialLevel(home, GameType.CREATIVE);
                newcomer.batch(grid(2), Blocks.GRASS_BLOCK, Blocks.AIR);
                newcomer.accept(login);
                newcomer.checkQuiet(560);
                return;
            }
            var actor = new LocalClient(first, port, "RustoliaProbe", null);
            var initial = actor.join(SPAWN);
            actor.initialView(false);
            actor.accept(initial);
            try (Socket second = new Socket()) {
                var peer = new LocalClient(second, port, "RustoliaGuest", actor);
                var other = peer.join(SPAWN);
                peer.initialView(false);
                peer.accept(other);
                actor.checkTabEntry(peer);
                actor.checkSpawn(peer);
                peer.checkTabEntry(actor);
                peer.checkSpawn(actor);
                check(actor.permissionLevel == 2 && peer.permissionLevel == 0, "setworldspawn permissions");
                peer.command("setworldspawn 42 64 43");
                peer.message("Unknown or incomplete command");
                actor.command("setworldspawn 44 64 45 90 20");
                for (var player : List.of(actor, peer)) {
                    player.expectedSpawnYaw = 90;
                    player.expectedSpawnPitch = 20;
                    player.checkCompass(home);
                }
                // The pinned English translation renders only four of the six arguments.
                var reply = actor.next(ClientboundSystemChatPacket.class);
                check(!reply.overlay() && reply.content().getContents() instanceof TranslatableContents text
                    && text.getKey().equals("commands.setworldspawn.success")
                    && java.util.Arrays.equals(text.getArgs(), new Object[]{44, 64, 45, 90F, 20F, "minecraft:overworld"}),
                    "wrong setworldspawn feedback " + reply);
                actor.checkQuiet(562);
                peer.checkQuiet(564);
            }
        }
    }

    private void xpState(int level, float progress, int total) throws Exception {
        var xp = next(ClientboundSetExperiencePacket.class);
        check(xp.getExperienceLevel() == level && xp.getExperienceProgress() == progress
            && xp.getTotalExperience() == total, name + " wrong XP " + xp.getExperienceLevel()
            + " " + xp.getExperienceProgress() + " " + xp.getTotalExperience());
    }

    private void clearedSlot(int index) throws Exception {
        var slot = next(ClientboundContainerSetSlotPacket.class);
        check(slot.getContainerId() == 0 && slot.getSlot() == index && slot.getItem().isEmpty(),
            name + " expected cleared slot " + index + " got " + slot);
    }

    private void clearCommands(LocalClient peer) throws Exception {
        peer.command("clear");
        peer.message("Unknown or incomplete command");
        give(9, Items.IRON_INGOT, 4);
        give(36, Items.IRON_INGOT, 2);
        peer.equipment(this, EquipmentSlot.MAINHAND, Items.IRON_INGOT);
        command("clear @s minecraft:iron_ingot 0");
        translatedReply("commands.clear.test.single", 6, name);

        // Removal visits hotbar first. Menu changes arrive in menu slot order,
        // then InventoryMenu.slotsChanged refreshes the crafting result.
        command("clear @s iron_ingot 3");
        var rest = next(ClientboundContainerSetSlotPacket.class);
        check(rest.getContainerId() == 0 && rest.getSlot() == 9 && rest.getItem().is(Items.IRON_INGOT)
            && rest.getItem().getCount() == 3, "wrong partial clear");
        clearedSlot(36);
        clearedSlot(0);
        translatedReply("commands.clear.success.single", 3, name);
        peer.equipment(this, EquipmentSlot.MAINHAND, Items.AIR);
        command("clear");
        clearedSlot(9);
        clearedSlot(0);
        translatedReply("commands.clear.success.single", 3, name);
        command("clear");
        clearedSlot(0);
        globalFailure(next(ClientboundSystemChatPacket.class), Component.translatable("clear.failed.single", name));

        peer.give(9, Items.OAK_PLANKS, 2);
        peer.give(10, Items.SPRUCE_PLANKS, 3);
        peer.give(11, Items.DIRT, 4);
        peer.click(0, -1, 10, 0, ContainerInput.PICKUP);
        var cursor = peer.next(ClientboundContainerSetContentPacket.class).carriedItem();
        check(cursor.is(Items.SPRUCE_PLANKS) && cursor.getCount() == 3, "missing planks on cursor");
        String target = "clear " + peer.name + " ";
        command(target + "#minecraft:planks 0");
        translatedReply("commands.clear.test.single", 5, peer.name);
        peer.checkQuiet(585);
        command(target + "#minecraft:planks 4");
        translatedReply("commands.clear.success.single", 4, peer.name);
        peer.clearedSlot(9);
        var leftover = peer.next(ClientboundSetCursorItemPacket.class).contents();
        check(leftover.is(Items.SPRUCE_PLANKS) && leftover.getCount() == 1, "wrong cursor remainder");
        peer.clearedSlot(0);
        command(target + "spruce_planks");
        translatedReply("commands.clear.success.single", 1, peer.name);
        check(peer.next(ClientboundSetCursorItemPacket.class).contents().isEmpty(), "stale cursor");
        peer.clearedSlot(0);
        command(target + "* 0");
        translatedReply("commands.clear.test.single", 4, peer.name);
        checkQuiet(587);
        peer.checkQuiet(589);
    }

    // Every accepted stack plays a pickup sound. A one-tick item may expire
    // between tracker snapshots, but a visible one must disappear uncollected.
    private final class Grant {
        final Item item;
        final Set<Integer> visible = new HashSet<>();
        int sounds, remaining;

        Grant(Item item, int count) {
            this.item = item;
            sounds = remaining = Math.ceilDiv(count, item.getDefaultInstance().getMaxStackSize());
        }

        boolean consume(Packet<?> packet) throws Exception {
            if (packet instanceof ClientboundSoundPacket sound && sound.getSound().value() == SoundEvents.ITEM_PICKUP) {
                check(--sounds >= 0 && sound.getSource() == SoundSource.PLAYERS && sound.getVolume() == 0.2F
                    && sound.getPitch() >= 0.6F && sound.getPitch() <= 3.4F
                    && new Vec3(sound.getX(), sound.getY(), sound.getZ()).equals(SPAWN), "wrong give sound " + sound);
            } else if (packet instanceof ClientboundAddEntityPacket spawn && spawn.getType() == EntityTypes.ITEM) {
                check(--remaining >= 0 && visible.add(spawn.getId()), "extra give item");
                check(receive(client) instanceof ClientboundSetEntityDataPacket data && data.id() == spawn.getId()
                    && data.packedItems().size() == 1 && data.packedItems().getFirst().id() == 8
                    && data.packedItems().getFirst().value() instanceof ItemStack stack && stack.is(item)
                    && stack.getCount() == 1, "expected one give prototype");
                check(receive(client) instanceof ClientboundEntityPositionSyncPacket sync && sync.id() == spawn.getId()
                    && sync.position().endPosition().equals(new Vec3(spawn.getX(), spawn.getY(), spawn.getZ())),
                    "wrong give item pairing");
            } else if (packet instanceof ClientboundRemoveEntitiesPacket gone && gone.entityIds().size() == 1
                    && visible.remove(gone.entityIds().getInt(0))) {
                // A take-item animation or an inventory pickup would fail next().
            } else return false;
            return true;
        }
    }

    private Grant grant;

    private void expectGrant(Item item, int count) {
        grant = new Grant(item, count);
    }

    private void grantSlot(int slot, int count, int soundsLeft) throws Exception {
        var update = next(ClientboundContainerSetSlotPacket.class);
        check(grant.sounds == soundsLeft && update.getContainerId() == 0 && update.getSlot() == slot
            && update.getItem().is(grant.item) && update.getItem().getCount() == count,
            "wrong grant order or slot " + slot + " got " + update);
    }

    private void finishGrant() throws Exception {
        long deadline = System.nanoTime() + 4_000_000_000L;
        do {
            checkQuiet(595);
            if (grant.sounds == 0 && grant.visible.isEmpty()) {
                grant = null;
                return;
            }
            Thread.sleep(10);
        } while (System.nanoTime() < deadline);
        throw new AssertionError(name + " missing give sounds " + grant.sounds + " or removals " + grant.visible);
    }

    private void giveReply(LocalClient target, Item item, int count) throws Exception {
        var reply = next(ClientboundSystemChatPacket.class);
        // GiveCommand uses a single-item prototype even for multi-stack grants.
        var display = item.getDefaultInstance().getDisplayName();
        check(!reply.overlay() && reply.content().getContents() instanceof TranslatableContents text
            && text.getKey().equals("commands.give.success.single") && text.getArgs().length == 3
            && Integer.valueOf(count).equals(text.getArgs()[0]) && display.equals(text.getArgs()[1])
            && text.getArgs()[2] instanceof Component player && player.getString().equals(target.name),
            "wrong give feedback " + reply);
    }

    private void giveCommands(LocalClient peer) throws Exception {
        peer.command("give @s stone");
        peer.message("Unknown or incomplete command");
        // Preserve the selected stack so that equipment changes cannot race the reply.
        peer.give(36, Items.DIRT, 1);
        equipment(peer, EquipmentSlot.MAINHAND, Items.DIRT);
        for (var viewer : List.of(this, peer)) viewer.expectGrant(Items.STONE, 65);
        command("give " + peer.name + " minecraft:stone 65");
        giveReply(peer, Items.STONE, 65);
        peer.grantSlot(37, 64, 1);
        peer.grantSlot(38, 1, 0);
        for (var viewer : List.of(this, peer)) {
            viewer.finishGrant();
            viewer.expectGrant(Items.DIAMOND, 1);
        }
        command("give " + peer.name + " diamond");
        giveReply(peer, Items.DIAMOND, 1);
        peer.grantSlot(39, 1, 0);
        finishGrant();
        peer.finishGrant();
    }

    private LocalClient hiddenSpeedPeer, clearingSpeedPeer;

    private void expectHiddenSpeed() throws Exception {
        if (hiddenSpeedPeer != null) next(ClientboundSetEntityDataPacket.class);
        check(hiddenSpeedPeer == null, name + " missing hidden effect ambience");
    }

    private void commandSpeed(boolean added) throws Exception {
        var packet = next(ClientboundUpdateMobEffectPacket.class);
        int ticks = packet.getEffectDurationTicks();
        check(packet.getEntityId() == entityId && packet.getEffect().equals(net.minecraft.world.effect.MobEffects.SPEED)
            && packet.getEffectAmplifier() == 1 && packet.shouldBlend() == added
            && !packet.effectShowsIcon() && !packet.isEffectVisible() && !packet.isEffectAmbient()
            && (added ? ticks == 800 : ticks > 0 && ticks < 800), name + " wrong hidden Speed II " + ticks);
        checkSpeedAttribute(2);
    }

    private void removedCommandSpeed() throws Exception {
        var packet = next(ClientboundRemoveMobEffectPacket.class);
        check(packet.entityId() == entityId && packet.effect().equals(net.minecraft.world.effect.MobEffects.SPEED),
            name + " wrong effect removal " + packet);
        checkSpeedAttribute(0);
    }

    private boolean trialSoundPending;

    private static void checkOmenSound(ClientboundSoundPacket sound, SoundEvent expected) {
        check(sound.getSound().value() == expected && sound.getSource() == SoundSource.PLAYERS
            && sound.getPitch() == 1 && sound.getVolume() == 1
            && new Vec3(sound.getX(), sound.getY(), sound.getZ()).equals(SPAWN), "wrong omen sound " + sound);
    }

    private List<?> peerParticles(LocalClient actor, boolean ambient) throws Exception {
        var packet = next(ClientboundSetEntityDataPacket.class);
        var fields = packet.packedItems();
        check(packet.id() == actor.entityId && fields.size() == 2 && fields.getFirst().id() == 10
            && fields.getFirst().value() instanceof List<?> && fields.getLast().id() == 11
            && Boolean.valueOf(ambient).equals(fields.getLast().value()), "wrong particle metadata " + fields);
        return (List<?>)fields.getFirst().value();
    }

    private void omenCommands(LocalClient peer) throws Exception {
        var trial = net.minecraft.world.effect.MobEffects.TRIAL_OMEN;
        peer.trialSoundPending = true; // May precede or follow the peer's metadata update.
        command("effect give @s trial_omen 40");
        translatedReply("commands.effect.give.success.single", trial.value().getDisplayName(), name, 40);
        checkFoodEffect(trial, 800, 0);
        checkOmenSound(next(ClientboundSoundPacket.class), SoundEvents.APPLY_EFFECT_TRIAL_OMEN);
        check(peer.peerParticles(this, false).equals(List.of(ParticleTypes.TRIAL_OMEN)), "wrong trial omen particles");
        if (peer.trialSoundPending) peer.next(ClientboundSoundPacket.class);

        // Upgrading a live effect hides these particles without replaying the addition cue.
        command("effect give @s trial_omen 45 1 true");
        translatedReply("commands.effect.give.success.single", trial.value().getDisplayName(), name, 45);
        var changed = next(ClientboundUpdateMobEffectPacket.class);
        check(changed.getEntityId() == entityId && changed.getEffect().equals(trial) && changed.getEffectAmplifier() == 1
            && changed.getEffectDurationTicks() == 900 && !changed.shouldBlend() && !changed.effectShowsIcon()
            && !changed.isEffectVisible(), "wrong Trial Omen update");
        check(peer.peerParticles(this, true).isEmpty(), "hidden Trial Omen still visible");

        var hero = net.minecraft.world.effect.MobEffects.HERO_OF_THE_VILLAGE;
        command("effect give @s hero_of_the_village 40");
        translatedReply("commands.effect.give.success.single", hero.value().getDisplayName(), name, 40);
        checkFoodEffect(hero, 800, 0);
        var list = peer.peerParticles(this, false);
        int rgb = hero.value().getColor();
        check(list.size() == 1 && list.getFirst() instanceof net.minecraft.core.particles.ColorParticleOption color
            && color.getType() == ParticleTypes.ENTITY_EFFECT && color.getAlpha() == 1
            && color.getRed() == (rgb >> 16 & 255) / 255F && color.getGreen() == (rgb >> 8 & 255) / 255F
            && color.getBlue() == (rgb & 255) / 255F, "wrong hero particles " + list);

        command("effect clear");
        translatedReply("commands.effect.clear.everything.success.single", name);
        var pending = new java.util.HashSet<>(List.of(trial, hero));
        while (!pending.isEmpty()) {
            var removal = next(ClientboundRemoveMobEffectPacket.class);
            check(removal.entityId() == entityId && pending.remove(removal.effect()),
                "unexpected omen cleanup " + removal);
        }
        // The last visible effect went away. No ambient flag was changed.
        var clear = peer.next(ClientboundSetEntityDataPacket.class);
        check(clear.id() == entityId && clear.packedItems().size() == 1
            && clear.packedItems().getFirst().id() == 10
            && List.of().equals(clear.packedItems().getFirst().value()), "visible effect not cleared " + clear);
    }

    private void effectCommands(LocalClient peer, boolean saved) throws Exception {
        if (saved) {
            peer.hiddenSpeedPeer = this;
            peer.expectHiddenSpeed();
            // The guest was cleared before restart. Only one target changes.
            command("effect clear @a");
            removedCommandSpeed();
            translatedReply("commands.effect.clear.everything.success.single", name);
            peer.checkSpeedAttribute(peer.next(ClientboundUpdateAttributesPacket.class), entityId, 0);
            omenCommands(peer);
        } else {
            peer.command("effect give @s speed");
            peer.message("Unknown or incomplete command");
            hiddenSpeedPeer = peer;
            peer.hiddenSpeedPeer = this;
            command("effect give @a speed 40 1 true");
            commandSpeed(true);
            peer.commandSpeed(true);
            var speed = net.minecraft.world.effect.MobEffects.SPEED.value().getDisplayName();
            var reply = next(ClientboundSystemChatPacket.class);
            check(!reply.overlay() && reply.content().getContents() instanceof TranslatableContents text
                && text.getKey().equals("commands.effect.give.success.multiple")
                && java.util.Arrays.equals(text.getArgs(), new Object[]{speed, 2, 40}),
                "wrong combined effect result " + reply);
            expectHiddenSpeed();
            peer.expectHiddenSpeed();
            String clear = "effect clear " + peer.name + " minecraft:speed";
            clearingSpeedPeer = peer;
            command(clear);
            peer.removedCommandSpeed();
            translatedReply("commands.effect.clear.specific.success.single", speed, peer.name);
            if (clearingSpeedPeer != null) next(ClientboundUpdateAttributesPacket.class);
            check(clearingSpeedPeer == null, "missing observer speed reset");
            command(clear);
            globalFailure(next(ClientboundSystemChatPacket.class), Component.translatable("commands.effect.clear.specific.failed"));
            next(ClientboundSetTimePacket.class); // Save after the hidden duration has advanced.
        }
        // Neither the hidden particles nor a second command reply may leak.
        checkQuiet(5981);
        peer.checkQuiet(5983);
    }

    private static void playerCommands(int port, String visit) throws Exception {
        try (Socket first = new Socket(); Socket second = new Socket()) {
            var actor = new LocalClient(first, port, "RustoliaProbe", null);
            var initial = actor.join(SPAWN);
            actor.initialView(false, () -> {
                if (visit.equals("effectSaved")) actor.commandSpeed(false);
            });
            actor.xpState(0, 0, 0);
            actor.accept(initial);
            var peer = new LocalClient(second, port, "RustoliaGuest", actor);
            var other = peer.join(SPAWN);
            peer.initialView(false);
            peer.xpState(0, 0, 0);
            peer.accept(other);
            actor.checkTabEntry(peer);
            actor.checkSpawn(peer);
            peer.checkTabEntry(actor);
            peer.checkSpawn(actor);
            check(actor.permissionLevel == 2 && peer.permissionLevel == 0, visit + " command permissions");
            if (visit.equals("effect") || visit.equals("effectSaved")) {
                actor.effectCommands(peer, visit.equals("effectSaved"));
                return;
            }
            if (visit.equals("trigger")) {
                actor.triggerCommands(peer);
                return;
            }
            if (visit.equals("clear")) {
                actor.clearCommands(peer);
                return;
            }
            if (visit.equals("give")) {
                actor.giveCommands(peer);
                return;
            }
            peer.command("xp add @s 1");
            peer.message("Unknown or incomplete command");
            actor.commandSuggestions(580, "/xp query @s l", "levels");

            // Setting levels or progress leaves total earned XP alone.
            actor.command("experience set @s 4 levels");
            actor.translatedReply("commands.experience.set.levels.success.single", 4, actor.name);
            actor.xpState(4, 0, 0);
            actor.command("xp set @s 12");
            actor.translatedReply("commands.experience.set.points.success.single", 12, actor.name);
            actor.xpState(4, 12F / 15F, 0);
            actor.command("experience set @s 15 points");
            globalFailure(actor.next(ClientboundSystemChatPacket.class),
                Component.translatable("commands.experience.set.points.invalid"));
            actor.command("xp query @s points");
            actor.translatedReply("commands.experience.query.points", actor.name, 12);

            // Only the target receives the XP packets, including both level crossings.
            actor.command("xp add " + peer.name + " 7");
            actor.translatedReply("commands.experience.add.points.success.single", 7, peer.name);
            peer.xpState(1, 0, 7);
            actor.command("experience add " + peer.name + " 2 levels");
            actor.translatedReply("commands.experience.add.levels.success.single", 2, peer.name);
            peer.xpState(3, 0, 7);
            actor.command("xp add " + peer.name + " -1 points");
            actor.translatedReply("commands.experience.add.points.success.single", -1, peer.name);
            peer.xpState(2, 1F - 1F / 11F, 6);
            actor.command("experience query " + peer.name + " levels");
            actor.translatedReply("commands.experience.query.levels", peer.name, 2);
            actor.checkQuiet(581);
            peer.checkQuiet(583);
            check(actor.experiencePackets == 3 && peer.experiencePackets == 4, "unexpected XP update");
        }
    }

    private static void difficulty(int port, boolean restart) throws Exception {
        try (Socket first = new Socket()) {
            var actor = new LocalClient(first, port, "RustoliaProbe", null);
            if (restart) actor.expectedDifficulty = Difficulty.NORMAL;
            var initial = actor.join(SPAWN);
            actor.initialView(false);
            actor.accept(initial);
            check(actor.permissionLevel == 2, "expected a gamemaster");
            actor.command("difficulty");
            actor.difficultyReply("query", actor.expectedDifficulty);
            if (restart) {
                actor.checkQuiet(540);
                return;
            }
            try (Socket second = new Socket()) {
                var peer = new LocalClient(second, port, "RustoliaGuest", actor);
                var other = peer.join(SPAWN);
                peer.initialView(false);
                peer.accept(other);
                actor.checkTabEntry(peer);
                actor.checkSpawn(peer);
                peer.checkTabEntry(actor);
                peer.checkSpawn(actor);
                check(peer.permissionLevel == 0, "unexpected guest permissions");
                peer.command("difficulty peaceful");
                peer.message("Unknown or incomplete command");
                actor.commandSuggestions(542, "/difficulty h", "hard");
                actor.command("difficulty hard");
                actor.difficultyChanged(Difficulty.HARD);
                actor.difficultyReply("success", Difficulty.HARD);
                peer.difficultyChanged(Difficulty.HARD);
                actor.command("difficulty hard");
                actor.difficultyReply("failure", Difficulty.HARD);

                // Suppress successful replies, but neither the state packets
                // nor the duplicate-value failure. Read both peers before the next edit.
                actor.command("gamerule send_command_feedback false");
                actor.command("difficulty normal");
                actor.difficultyChanged(Difficulty.NORMAL);
                peer.difficultyChanged(Difficulty.NORMAL);
                actor.command("difficulty");
                actor.command("difficulty normal");
                actor.difficultyReply("failure", Difficulty.NORMAL);
                actor.plotRule("send_command_feedback", "true");
                actor.checkQuiet(543);
                peer.checkQuiet(545);
            }
        }
    }

    private long stopwatchReply(String input, String result, String id) throws Exception {
        command("stopwatch " + input);
        var reply = next(ClientboundSystemChatPacket.class);
        var key = "commands.stopwatch." + result;
        if (result.equals("already_exists") || result.equals("does_not_exist")) {
            globalFailure(reply, Component.translatable(key, id));
            return 0;
        }
        if (reply.overlay() || !(reply.content().getContents() instanceof TranslatableContents text)
            || !text.getKey().equals(key)) throw new AssertionError(input + " got " + reply);
        var args = text.getArgs();
        boolean query = result.equals("query");
        check(args.length == (query ? 2 : 1) && id.equals(args[0]), "wrong stopwatch ID " + reply);
        if (!query) {
            check(reply.content().getString().equals(Component.translatable(key, id).getString()), "wrong reply " + reply);
            return 0;
        }
        check(args[1] instanceof Number, "non-numeric elapsed time " + reply);
        long millis = Math.round(((Number) args[1]).doubleValue() * 1000);
        double seconds = new net.minecraft.world.Stopwatch(0).elapsedSeconds(millis);
        check(millis >= 0 && reply.content().getString().equals(Component.translatable(key, id, seconds).getString()),
            "incorrect stopwatch duration " + reply);
        return millis;
    }

    private void stopwatch(boolean restart) throws Exception {
        var teleport = join(SPAWN);
        initialView(false);
        accept(teleport);
        String lap = "minecraft:lap", other = "probe:lap";
        if (!restart) {
            commandSuggestions(532, "/stopw", "stopwatch");
            command("help");
            var usage = next(ClientboundSystemChatPacket.class);
            check(!usage.overlay() && usage.content().getString().lines()
                .filter("/stopwatch <create|query|restart|remove> <id> [scale]"::equals).count() == 1, "stopwatch usage");
            stopwatchReply("create lap", "create.success", lap);
            stopwatchReply("create " + lap, "already_exists", lap);
            stopwatchReply("create " + other, "create.success", other);
        }
        commandSuggestions(533, "/stopwatch query la", lap, other);
        long elapsed = stopwatchReply("query lap", "query", lap);
        if (elapsed == 0) next(ClientboundSetTimePacket.class);
        // Scale only affects the command result. The visible time stays positive and unscaled.
        long scaled = stopwatchReply("query lap -2.5", "query", lap);
        check(scaled >= elapsed && scaled > 0, "scaled the displayed time");
        Bootstrap.realStdoutPrintln("TRACE stopwatch " + scaled);
        if (restart) {
            commandSuggestions(534, "/stopwatch restart minecraft:l", lap);
            stopwatchReply("restart lap", "restart.success", lap);
            // Compare two clocks in order, without assuming a fixed network latency.
            check(stopwatchReply("query lap", "query", lap) < stopwatchReply("query " + other, "query", other),
                "restarted stopwatch was not younger");
            stopwatchReply("remove lap", "remove.success", lap);
            commandSuggestions(535, "/stopwatch remove la", other);
            stopwatchReply("query lap", "does_not_exist", lap);
            stopwatchReply("remove " + other, "remove.success", other);
            send(server, new ServerboundCommandSuggestionPacket(536, "/stopwatch query la"));
            checkQuiet(537); // Canvas suppresses an empty suggestion list.
        }
    }

    void checkAbilities(GameType mode) throws Exception {
        var actual = next(ClientboundPlayerAbilitiesPacket.class);
        var expected = new Abilities();
        mode.updatePlayerAbilities(expected);
        check(actual.canFly() == expected.mayfly && actual.canInstabuild() == expected.instabuild
            && actual.isInvulnerable() == expected.invulnerable && actual.isFlying() == expected.flying
            && actual.getFlyingSpeed() == expected.getFlyingSpeed() && actual.getWalkingSpeed() == expected.getWalkingSpeed(),
            "wrong " + mode + " abilities");
    }

    void switchMode(GameType mode, String name, boolean byCommand) throws Exception {
        if (byCommand) command("gamemode " + mode.getName());
        else send(server, new ServerboundChangeGameModePacket(mode));
        checkAbilities(mode);
        var info = next(ClientboundPlayerInfoUpdatePacket.class);
        check(info.actions().equals(EnumSet.of(ClientboundPlayerInfoUpdatePacket.Action.UPDATE_GAME_MODE))
            && info.entries().getFirst().profileId().equals(uuid) && info.entries().getFirst().gameMode() == mode,
            "wrong mode on tab list");
        var event = next(ClientboundGameEventPacket.class);
        check(event.getEvent() == ClientboundGameEventPacket.CHANGE_GAME_MODE && event.getParam() == mode.getId(),
            "wrong game mode event");
        checkAbilities(mode);
        message("Set own game mode to " + name + " Mode");
    }

    private void checkTool(int damage) throws Exception {
        var stack = next(ClientboundSetPlayerInventoryPacket.class);
        check(stack.slot() == 1 && stack.contents().is(Items.IRON_PICKAXE)
            && stack.contents().getDamageValue() == damage && stack.contents().get(DataComponents.REPAIR_COST) == 3,
            "tool damage or repair cost changed incorrectly");
    }

    private void modes(boolean restart) throws Exception {
        var teleport = restart ? join(SPAWN,GameType.SURVIVAL,GameType.SPECTATOR) : join(SPAWN);
        accept(teleport);
        initialView(false);
        if (restart) {
            checkSlot(0,Items.STONE,1);
            checkTool(8);
            check(initialSlot == 1, "restored selection");
            checkQuiet(900);
            return;
        }
        send(server,new ServerboundMovePlayerPacket.PosRot(SPAWN,0,0,true,false));
        give(36,Items.STONE,2);
        give(37,Items.IRON_PICKAXE,1,DataComponentPatch.builder()
            .set(DataComponents.DAMAGE,7).set(DataComponents.REPAIR_COST,3).build());
        switchMode(GameType.ADVENTURE,"Adventure",true);
        send(server,new ServerboundPlayerActionPacket(ServerboundPlayerActionPacket.Action.START_DESTROY_BLOCK,
            TARGET,Direction.UP,1));
        checkUpdate(TARGET,Blocks.GRASS_BLOCK);
        checkBlockAck(1);
        switchMode(GameType.SPECTATOR,"Spectator",false);
        send(server,new ServerboundMovePlayerPacket.PosRot(new Vec3(40.5,62,40.5),0,0,false,false));
        send(server,new ServerboundMovePlayerPacket.PosRot(SPAWN,0,0,true,false));
        checkQuiet(800);
        switchMode(GameType.SURVIVAL,"Survival",true);
        var hit = new BlockHitResult(new Vec3(42.5,64,41.5),Direction.UP,PLACED.below(),false);
        send(server,new ServerboundUseItemOnPacket(InteractionHand.MAIN_HAND,hit,2));
        checkUpdate(PLACED,Blocks.STONE);
        checkSlot(0,Items.STONE,1);
        checkBlockAck(2);
        send(server,new ServerboundSetCarriedItemPacket(1));
        send(server,new ServerboundPlayerActionPacket(ServerboundPlayerActionPacket.Action.START_DESTROY_BLOCK,
            PLACED,Direction.UP,3));
        checkBlockAck(3);
        send(server,new ServerboundPlayerActionPacket(ServerboundPlayerActionPacket.Action.ABORT_DESTROY_BLOCK,
            PLACED,Direction.UP,4));
        checkBlockAck(4);
        send(server,new ServerboundPlayerActionPacket(ServerboundPlayerActionPacket.Action.START_DESTROY_BLOCK,
            PLACED,Direction.UP,5));
        checkBlockAck(5);
        send(server,new ServerboundPlayerActionPacket(ServerboundPlayerActionPacket.Action.STOP_DESTROY_BLOCK,
            PLACED,Direction.UP,6));
        checkBlockAck(6);
        checkUpdate(PLACED, Blocks.AIR);
        checkTool(8);
        checkQuiet(850);
    }

    void click(int menu, int state, int slot, int button, ContainerInput input) throws Exception {
        send(server, new ServerboundContainerClickPacket(menu,state,(short)slot,(byte)button,input,
            new Int2ObjectOpenHashMap<>(),HashedStack.EMPTY));
    }

    private ClientboundContainerSetContentPacket openChest(int sequence) throws Exception {
        return openStorage(sequence, false);
    }

    ClientboundContainerSetContentPacket openStorage(int sequence, boolean hopper) throws Exception {
        var pos = TARGET.above(hopper ? 2 : 1);
        var hit = new BlockHitResult(Vec3.atBottomCenterOf(pos.above()), Direction.UP, pos, false);
        send(server,new ServerboundUseItemOnPacket(InteractionHand.MAIN_HAND,hit,sequence));
        var open = next(ClientboundOpenScreenPacket.class);
        if (hopper) check(open.getType() == MenuType.HOPPER && open.getTitle().equals(Component.translatable("container.hopper")),
            "wrong hopper menu");
        else check(open.getType() == MenuType.GENERIC_9x3 && open.getTitle().getString().equals("Chest"), "wrong chest menu");
        var content = next(ClientboundContainerSetContentPacket.class);
        check(content.containerId() == open.getContainerId() && open.getContainerId() > 0
            && content.items().size() == (hopper ? 41 : 63) && content.carriedItem().isEmpty(), "storage content packet");
        checkBlockAck(sequence);
        return content;
    }

    private final class HiddenInventory {
        private int state;

        private ItemStack personalSlot(int index) throws Exception {
            var change = next(ClientboundContainerSetSlotPacket.class);
            state = (state + 1) & 32767;
            check(change.getContainerId() == 0 && change.getStateId() == state && change.getSlot() == index,
                "expected personal slot " + index + " state " + state + ", got " + change);
            return change.getItem();
        }

        void run() throws Exception {
            var teleport = join(SPAWN);
            initialView(false);
            accept(teleport);
            give(5, Items.IRON_HELMET, 1);
            give(9, Items.STONE, 3);
            give(45, Items.STONE, 2);
            var initial = fullClick(0, 11, 0, ContainerInput.PICKUP);
            check(initial.items().get(5).is(Items.IRON_HELMET) && initial.items().get(45).getCount() == 2,
                "missing equipment before opening chest");
            state = initial.stateId();
            command("setblock 42 64 40 chest");
            checkUpdate(TARGET.above(), Blocks.CHEST);
            message("Changed the block at 42, 64, 40");
            var chest = openChest(1);
            check(chest.items().get(27).getCount() == 3, "missing player stack in chest view");

            // The occupied offhand wins over both storage and empty hotbar slots.
            expectGrant(Items.STONE, 4);
            command("give @s stone 4");
            giveReply(LocalClient.this, Items.STONE, 4);
            var offhand = personalSlot(45);
            check(offhand.is(Items.STONE) && offhand.getCount() == 6, "wrong offhand grant");
            finishGrant();

            // F sends a personal slot even though the open chest has no
            // shield slot. Its next equipment poll sees the change too.
            click(chest.containerId(), chest.stateId(), 0, 40, ContainerInput.SWAP);
            int chestState = storageChanged(chest.containerId(), 6);
            check(chestState == chest.stateId() + 1, "chest state after offhand swap");
            check(personalSlot(45).isEmpty() && personalSlot(45).isEmpty(), "offhand was not emptied");
            click(chest.containerId(), chestState, 1, 40, ContainerInput.SWAP);
            check(personalSlot(45).isEmpty(), "no-op F did not correct the offhand");

            // A stale swap forces both the full-state and post-click
            // offhand updates before the regular equipment poll.
            click(chest.containerId(), chest.stateId(), 0, 40, ContainerInput.SWAP);
            var recovered = next(ClientboundContainerSetContentPacket.class);
            check(recovered.containerId() == chest.containerId() && recovered.stateId() == chestState + 1
                && recovered.items().get(0).isEmpty(), "stale swap did not empty the chest slot");
            for (int i = 0; i < 3; i++) {
                var returned = personalSlot(45);
                check(returned.is(Items.STONE) && returned.getCount() == 6, "offhand failed to recover");
            }

            // Number key 3 moves personal inventory index 9 into hotbar
            // index 2. Their raw slots in this chest menu are 27 and 56.
            click(chest.containerId(), recovered.stateId(), 27, 2, ContainerInput.SWAP);
            var from = next(ClientboundContainerSetSlotPacket.class);
            var to = next(ClientboundContainerSetSlotPacket.class);
            check(from.getContainerId() == chest.containerId() && from.getStateId() == recovered.stateId() + 1
                && from.getSlot() == 27 && from.getItem().isEmpty(), "wrong number-key source");
            check(to.getContainerId() == chest.containerId() && to.getStateId() == from.getStateId() + 1
                && to.getSlot() == 56 && to.getItem().is(Items.STONE) && to.getItem().getCount() == 3,
                "wrong number-key destination");
            command("clear");
            var visible = next(ClientboundContainerSetSlotPacket.class);
            check(visible.getContainerId() == chest.containerId() && visible.getStateId() == to.getStateId() + 1
                && visible.getSlot() == 56 && visible.getItem().isEmpty(), "wrong chest state after clear");
            check(personalSlot(0).isEmpty(), "wrong hidden crafting preview");
            translatedReply("commands.clear.success.single", 10, name);
            check(personalSlot(5).isEmpty() && personalSlot(45).isEmpty(), "equipment was not cleared");
            send(server, new ServerboundContainerClosePacket(chest.containerId()));
            var restored = fullClick(0, 11, 0, ContainerInput.PICKUP);
            check(restored.stateId() == ((state + 1) & 32767) && restored.items().stream().allMatch(ItemStack::isEmpty)
                && restored.carriedItem().isEmpty(), "personal state or contents reset on close");
            checkQuiet(597);
        }
    }

    private int storageChanged(int menu, int count) throws Exception {
        var update = next(ClientboundContainerSetSlotPacket.class);
        check(update.getContainerId() == menu && update.getSlot() == 0 && update.getItem().is(Items.STONE)
            && update.getItem().getCount() == count, "wrong storage slot update");
        return update.getStateId();
    }

    private static void containers(int port, boolean hopper) throws Exception {
        try (Socket first = new Socket(); Socket second = new Socket()) {
            var a = new LocalClient(first,port,"RustoliaA",null);
            var initialA = a.join(SPAWN);
            a.initialView(false);
            var b = new LocalClient(second,port,"RustoliaProbe",a);
            var initialB = b.join(SPAWN);
            b.initialView(false);
            a.accept(initialA);
            b.accept(initialB);
            a.checkTabEntry(b);
            a.checkSpawn(b);
            b.checkTabEntry(a);
            b.checkSpawn(a);
            a.give(9,Items.STONE,11);
            a.click(0,-1,9,0,ContainerInput.PICKUP);
            var inv = a.next(ClientboundContainerSetContentPacket.class);
            check(inv.containerId() == 0 && inv.items().size() == 46 && inv.items().get(9).isEmpty()
                && inv.carriedItem().is(Items.STONE) && inv.carriedItem().getCount() == 11, "inventory pickup");
            a.click(0,inv.stateId(),10,0,ContainerInput.PICKUP);
            var placed = a.next(ClientboundContainerSetSlotPacket.class);
            check(placed.getSlot() == 10 && placed.getItem().getCount() == 11, "inventory correction");
            a.send(a.server,new ServerboundContainerClosePacket(0));
            var pos = TARGET.above(hopper ? 2 : 1);
            var block = hopper ? Blocks.HOPPER : Blocks.CHEST;
            a.command(hopper ? "setblock 42 65 40 hopper" : "setblock 42 64 40 chest");
            a.checkUpdate(pos, block);
            a.message("Changed the block at 42, " + pos.getY() + ", 40");
            b.checkUpdate(pos, block);
            var menuA = a.openStorage(5, hopper);
            if (!hopper) {
                a.checkOpeners(pos, 1);
                a.checkContainerSound(1, SoundEvents.CHEST_OPEN, Vec3.atCenterOf(pos));
            }
            var menuB = b.openStorage(7, hopper);
            if (!hopper) {
                b.checkOpeners(pos, 2);
                b.checkContainerSound(1, SoundEvents.CHEST_OPEN, Vec3.atCenterOf(pos));
            }
            int slot = hopper ? 6 : 28;
            check(menuA.items().get(slot).getCount() == 11 && menuB.items().get(slot).isEmpty(), "shared player inventory");
            a.click(menuA.containerId(),-1,slot,0,ContainerInput.QUICK_MOVE);
            var moved = a.next(ClientboundContainerSetContentPacket.class);
            check(moved.items().get(slot).isEmpty() && moved.items().getFirst().getCount() == 11, "stale menu resync");
            int state = b.storageChanged(menuB.containerId(),11);
            b.click(menuB.containerId(),state,0,1,ContainerInput.PICKUP);
            b.storageChanged(menuB.containerId(),5);
            check(b.next(ClientboundSetCursorItemPacket.class).contents().getCount() == 6, "split stack cursor");
            a.storageChanged(menuA.containerId(),5);
            a.send(a.server,new ServerboundContainerClosePacket(menuA.containerId()));
            a.click(menuA.containerId(),0,0,0,ContainerInput.PICKUP);
            a.checkQuiet(450);
            // B disconnects while carrying six items. Close must put them back.
            b.checkQuiet(451);
            if (hopper) check(a.containerSounds.isEmpty() && b.containerSounds.isEmpty()
                && a.openers.isEmpty() && b.openers.isEmpty(), "hopper emitted a chest opening effect");
        }
    }

    private void savedHopper() throws Exception {
        var teleport = join(SPAWN);
        initialView(false);
        checkSlot(0, Items.STONE, 6);
        accept(teleport);
        var saved = openStorage(1, true);
        check(saved.items().getFirst().is(Items.STONE) && saved.items().getFirst().getCount() == 5
            && saved.items().subList(1, 5).stream().allMatch(ItemStack::isEmpty)
            && saved.items().get(32).getCount() == 6, "hopper or cursor lost on restart");
        // Supply an output only after the second login. Leave the hopper
        // open to observe its owner-published changes without clicking it.
        command("setblock 42 64 40 chest");
        checkUpdate(TARGET.above(), Blocks.CHEST);
        message("Changed the block at 42, 64, 40");
        int remaining = 5;
        while (remaining > 0) {
            var change = next(ClientboundContainerSetSlotPacket.class);
            var stack = change.getItem();
            check(change.getContainerId() == saved.containerId() && change.getSlot() == 0
                && (stack.isEmpty() || stack.is(Items.STONE)) && stack.getCount() < remaining,
                "hopper output did not decrease " + stack);
            remaining = stack.getCount();
        }
        send(server, new ServerboundContainerClosePacket(saved.containerId()));
        var chest = openChest(2);
        check(chest.items().getFirst().is(Items.STONE) && chest.items().getFirst().getCount() == 5
            && chest.items().subList(1, 27).stream().allMatch(ItemStack::isEmpty), "hopper lost or duplicated items");
        click(chest.containerId(), -1, 0, 0, ContainerInput.QUICK_MOVE);
        var empty = next(ClientboundContainerSetContentPacket.class);
        check(empty.items().getFirst().isEmpty() && empty.items().get(54).getCount() == 11, "hopper output recovery");
        send(server, new ServerboundContainerClosePacket(chest.containerId()));
        checkQuiet(455);
    }

    private void checkHalf(BlockPos pos, ChestType type) throws Exception {
        var update = next(ClientboundBlockUpdatePacket.class);
        var block = update.getBlockState();
        check(update.getPos().equals(pos) && block.is(Blocks.CHEST) && block.getValue(ChestBlock.TYPE) == type
            && block.getValue(ChestBlock.FACING) == Direction.NORTH,"chest half " + pos + " " + type + " got " + update);
    }

    private ClientboundContainerSetContentPacket transferLarge(int id, int from, int to) throws Exception {
        click(id,-1,from,0,ContainerInput.PICKUP);
        var carried = next(ClientboundContainerSetContentPacket.class);
        check(!carried.carriedItem().isEmpty() && carried.items().get(from).isEmpty(),"large chest pickup " + from);
        click(id,-1,to,0,ContainerInput.PICKUP);
        var placed = next(ClientboundContainerSetContentPacket.class);
        check(placed.containerId() == id && placed.items().size() == 90 && placed.carriedItem().isEmpty()
            && ItemStack.matches(placed.items().get(to),carried.carriedItem()),"large chest placement " + to);
        return placed;
    }

    private void doubleChest(boolean saved) throws Exception {
        var teleport = join(SPAWN);
        initialView(false);
        if (saved) checkSlot(0,Items.CHEST,1);
        accept(teleport);
        var left = TARGET.above();
        var right = left.east();
        if (!saved) {
            give(36,Items.CHEST,1);
            for (int i=0;i<2;i++) {
                var base = TARGET.east(i);
                var floor = new BlockHitResult(Vec3.atBottomCenterOf(base.above()),Direction.UP,base,false);
                send(server,new ServerboundUseItemOnPacket(InteractionHand.MAIN_HAND,floor,i+1));
                if (i==0) checkHalf(left,ChestType.SINGLE);
                else {
                    checkHalf(right,ChestType.RIGHT);
                    checkHalf(left,ChestType.LEFT);
                }
                checkBlockAck(i+1);
            }
            give(9,Items.GOLD_INGOT,9);
            give(10,Items.IRON_INGOT,17);
        }
        var pos = saved ? right : left;
        var hit = new BlockHitResult(Vec3.atCenterOf(pos),Direction.NORTH,pos,false);
        if (saved) {
            command("setblock 42 65 40 stone");
            checkUpdate(left.above(),Blocks.STONE);
            message("Changed the block at 42, 65, 40");
            send(server,new ServerboundUseItemOnPacket(InteractionHand.MAIN_HAND,hit,3));
            checkBlockAck(3);
            command("setblock 42 65 40 air");
            checkUpdate(left.above(),Blocks.AIR);
            message("Changed the block at 42, 65, 40");
        }
        send(server,new ServerboundUseItemOnPacket(InteractionHand.MAIN_HAND,hit,4));
        var open=next(ClientboundOpenScreenPacket.class);
        check(open.getType()==MenuType.GENERIC_9x6 && open.getTitle().getString().equals("Large Chest"),"large chest menu");
        var contents=next(ClientboundContainerSetContentPacket.class);
        int id=open.getContainerId();
        check(contents.containerId()==id && contents.items().size()==90,"large chest contents");
        checkBlockAck(4);
        checkOpeners(left, 1);
        checkOpeners(right, 1);
        checkContainerSound(1, SoundEvents.CHEST_OPEN, Vec3.atCenterOf(left).add(0.5,0,0));
        if (!saved) {
            transferLarge(id,54,0);
            contents=transferLarge(id,55,53);
        }
        check(contents.items().get(0).is(Items.GOLD_INGOT) && contents.items().get(0).getCount()==9
            && contents.items().get(53).is(Items.IRON_INGOT) && contents.items().get(53).getCount()==17,"slot order from " + pos);
        if (saved) {
            transferLarge(id,0,54);
            send(server,new ServerboundContainerClosePacket(id));
            send(server,new ServerboundPlayerActionPacket(ServerboundPlayerActionPacket.Action.START_DESTROY_BLOCK,
                right,Direction.UP,5));
            checkUpdate(right,Blocks.AIR);
            checkHalf(left,ChestType.SINGLE);
            checkBlockAck(5);
            var remaining=openChest(6);
            check(remaining.items().get(26).is(Items.IRON_INGOT) && remaining.items().get(26).getCount()==17
                && remaining.items().get(27).is(Items.GOLD_INGOT),"remaining half");
        }
    }

    private void checkBarrel(boolean open) throws Exception {
        var packet = next(ClientboundBlockUpdatePacket.class);
        var state = packet.getBlockState();
        check(packet.getPos().equals(TARGET.above()) && state.is(Blocks.BARREL)
            && state.getValue(BarrelBlock.FACING) == Direction.NORTH
            && state.getValue(BarrelBlock.OPEN) == open, "barrel state " + packet);
    }

    private void barrel(boolean saved) throws Exception {
        var teleport = join(SPAWN);
        initialView(false);
        if (saved) checkSlot(0,Items.BARREL,1);
        accept(teleport);
        if (!saved) {
            give(36,Items.BARREL,1);
            var floor = new BlockHitResult(new Vec3(42.5,64,40.5),Direction.UP,TARGET,false);
            send(server,new ServerboundUseItemOnPacket(InteractionHand.MAIN_HAND,floor,1));
            checkBarrel(false);
            checkBlockAck(1);
            command("setblock 42 65 40 stone");
            checkUpdate(TARGET.above(2),Blocks.STONE);
            message("Changed the block at 42, 65, 40");
            give(9,Items.DIAMOND,23);
        }
        var side = new BlockHitResult(new Vec3(42,64.5,40.5),Direction.WEST,TARGET.above(),false);
        send(server,new ServerboundUseItemOnPacket(InteractionHand.MAIN_HAND,side,2));
        var open = next(ClientboundOpenScreenPacket.class);
        check(open.getType() == MenuType.GENERIC_9x6 && open.getTitle().getString().equals("Barrel"),"barrel menu");
        var content = next(ClientboundContainerSetContentPacket.class);
        int id = open.getContainerId();
        check(content.containerId() == id && content.items().size() == 90 && content.carriedItem().isEmpty(),
            "six barrel rows and inventory");
        checkBarrel(true);
        checkContainerSound(1, SoundEvents.BARREL_OPEN, new Vec3(42.5,64.5,40));
        checkBlockAck(2);
        int from = saved ? 53 : 54, to = saved ? 54 : 53;
        check(content.items().get(from).is(Items.DIAMOND) && content.items().get(from).getCount() == 23
            && content.items().get(to).isEmpty(), "unexpected slot on barrel open");
        click(id,-1,from,0,ContainerInput.PICKUP);
        var first = next(ClientboundContainerSetContentPacket.class);
        check(first.carriedItem().getCount() == 23 && first.items().get(from).isEmpty(),"barrel pickup");
        click(id,-1,to,0,ContainerInput.PICKUP);
        var second = next(ClientboundContainerSetContentPacket.class);
        check(second.carriedItem().isEmpty() && second.items().get(to).getCount() == 23,"barrel transfer");
        // Disconnect with the first menu open. The next join must see a
        // closed barrel, including a new transition to open on first use.
        if (saved) {
            send(server,new ServerboundContainerClosePacket(id));
            checkBarrel(false);
            checkContainerSound(2, SoundEvents.BARREL_CLOSE, new Vec3(42.5,64.5,40));
            checkQuiet(822);
        }
    }

    private void chestLid(boolean override) throws Exception {
        var teleport = join(SPAWN);
        initialView(false);
        accept(teleport);
        command("setblock 42 64 40 chest");
        checkUpdate(TARGET.above(),Blocks.CHEST);
        message("Changed the block at 42, 64, 40");
        command("setblock 42 65 40 stone");
        checkUpdate(TARGET.above(2),Blocks.STONE);
        message("Changed the block at 42, 65, 40");
        if (override) {
            var menu = openChest(1);
            send(server,new ServerboundContainerClosePacket(menu.containerId()));
        } else {
            var hit = new BlockHitResult(new Vec3(42,64.5,40.5),Direction.WEST,TARGET.above(),false);
            send(server,new ServerboundUseItemOnPacket(InteractionHand.MAIN_HAND,hit,1));
            checkBlockAck(1);
        }
        command("setblock 42 65 40 glass");
        checkUpdate(TARGET.above(2),Blocks.GLASS);
        message("Changed the block at 42, 65, 40");
        openChest(2);
    }

    private void savedChest() throws Exception {
        var teleport = join(SPAWN);
        initialView(false);
        checkSlot(0,Items.STONE,6);
        accept(teleport);
        var saved = openChest(1);
        check(saved.items().getFirst().is(Items.STONE) && saved.items().getFirst().getCount() == 5
            && saved.items().get(54).getCount() == 6, "chest or cursor lost on restart");
        click(saved.containerId(),-1,0,0,ContainerInput.QUICK_MOVE);
        var empty = next(ClientboundContainerSetContentPacket.class);
        check(empty.items().getFirst().isEmpty() && empty.items().get(54).getCount() == 11, "chest withdrawal");
        send(server,new ServerboundContainerClosePacket(saved.containerId()));
        send(server,new ServerboundPlayerActionPacket(ServerboundPlayerActionPacket.Action.START_DESTROY_BLOCK,
            TARGET.above(),Direction.UP,2));
        checkUpdate(TARGET.above(),Blocks.AIR);
        checkBlockAck(2);
        give(36,Items.CHEST,1);
        var hit = new BlockHitResult(new Vec3(42.5,64,40.5),Direction.UP,TARGET,false);
        send(server,new ServerboundUseItemOnPacket(InteractionHand.MAIN_HAND,hit,3));
        checkUpdate(TARGET.above(),Blocks.CHEST);
        checkBlockAck(3);
        var fresh = openChest(4);
        check(fresh.items().subList(0,27).stream().allMatch(item -> item.isEmpty()), "new chest not empty");
        send(server,new ServerboundContainerClosePacket(fresh.containerId()));
        checkQuiet(453);
    }

    void itemSpawn(Item item, int count) throws Exception {
        var drop = next(ClientboundAddEntityPacket.class);
        check(drop.getType() == EntityTypes.ITEM && drop.getId() != entityId, "ground entity type");
        trackedItem = drop.getId();
        itemPosition = new Vec3(drop.getX(),drop.getY(),drop.getZ());
        var meta = next(ClientboundSetEntityDataPacket.class);
        check(meta.id() == trackedItem && meta.packedItems().size() == 1
            && meta.packedItems().getFirst().id() == 8
            && meta.packedItems().getFirst().value() instanceof net.minecraft.world.item.ItemStack stack
            && stack.is(item) && stack.getCount() == count, "dropped stack metadata");
        var start = itemPosition;
        var sync = next(ClientboundEntityPositionSyncPacket.class);
        check(sync.id() == trackedItem && sync.position().endPosition().equals(start), "initial item position");
    }

    void collectionAnimation(int count) throws Exception {
        var pickup = next(ClientboundTakeItemEntityPacket.class);
        check(pickup.getPlayerId() == entityId && pickup.getItemId() == trackedItem && pickup.getAmount() == count, "item pickup");
    }

    void collect(int count) throws Exception {
        collectionAnimation(count);
        var removed = next(ClientboundRemoveEntitiesPacket.class).entityIds();
        check(removed.size() == 1 && removed.getInt(0) == trackedItem, "collected entity still present");
        trackedItem = -1;
    }

    private int craftingClickId = -1;
    private final List<ClientboundContainerSetSlotPacket> craftingUpdates = new ArrayList<>();

    private void checkCraftOffhand(ClientboundContainerSetContentPacket content) throws Exception {
        var off = next(ClientboundContainerSetSlotPacket.class);
        check(off.getContainerId() == 0 && off.getSlot() == 45, "craft sync must include personal offhand");
        if (content.containerId() == 0) {
            check(off.getStateId() == ((content.stateId() + 1) & 32767)
                && ItemStack.matches(off.getItem(), content.items().get(45)), "wrong offhand echo");
        }
    }

    private ClientboundContainerSetContentPacket fullClick(int id, int slot, int button, ContainerInput input) throws Exception {
        craftingClickId = id;
        craftingUpdates.clear();
        click(id,-1,slot,button,input);
        var data = next(ClientboundContainerSetContentPacket.class);
        craftingClickId = -1;
        check(data.containerId() == id && data.items().size() == 46, "crafting sync");
        if (!craftingUpdates.isEmpty()) {
            int state = data.stateId() - craftingUpdates.size();
            for (var preview : craftingUpdates) {
                check(preview.getStateId() == (state++ & 32767), "skipped crafting preview");
            }
            check(ItemStack.matches(craftingUpdates.getLast().getItem(), data.items().getFirst()), "stale final preview");
            checkCraftOffhand(data);
            if (slot == 0) {
                // CraftItemEvent forces a full sync before the stale-state repair.
                var recovered = next(ClientboundContainerSetContentPacket.class);
                check(recovered.containerId() == id && recovered.stateId() == ((data.stateId() + (id == 0 ? 2 : 1)) & 32767)
                    && ItemStack.matches(data.carriedItem(), recovered.carriedItem()), "stale crafting correction");
                for (int i = 0; i < 46; i++) {
                    check(ItemStack.matches(data.items().get(i), recovered.items().get(i)), "craft changed twice at " + i);
                }
                checkCraftOffhand(recovered);
            }
        }
        return data;
    }

    private ClientboundContainerSetContentPacket shiftFurnace(int index) throws Exception {
        click(furnaceId, -1, index, 0, ContainerInput.QUICK_MOVE);
        var data = next(ClientboundContainerSetContentPacket.class);
        check(data.containerId() == furnaceId && data.items().size() == 39, "furnace resync");
        return data;
    }

    private ClientboundContainerSetContentPacket stonecutShift(int slot) throws Exception {
        click(stonecutterId, -1, slot, 0, ContainerInput.QUICK_MOVE);
        var data = next(ClientboundContainerSetContentPacket.class);
        check(data.containerId() == stonecutterId && data.items().size() == 38 && stonecutIndex == -1,
            "stonecutter did not clear selection on input change");
        return data;
    }

    private void selectStonecut(Item input, Item output, int count) throws Exception {
        var stack = new net.minecraft.world.item.ItemStack(input);
        var choices = recipeUpdate.stonecutterRecipes().selectByInput(stack).entries();
        for (int i = 0; i < choices.size(); i++) {
            var entry = choices.get(i).recipe();
            check(entry.recipe().isEmpty(), "server recipe exposed in display");
            if (entry.optionDisplay() instanceof net.minecraft.world.item.crafting.display.SlotDisplay.ItemStackSlotDisplay display
                && display.stack().create().is(output)) {
                check(display.stack().count() == count, "wrong stonecut yield on the client");
                send(server, new ServerboundContainerButtonClickPacket(stonecutterId, i));
                var preview = next(ClientboundContainerSetContentPacket.class);
                check(preview.containerId() == stonecutterId && preview.items().get(1).is(output)
                    && preview.items().get(1).getCount() == count && stonecutIndex == i,
                    "stonecutter produced a different output from its display");
                return;
            }
        }
        throw new AssertionError("missing stonecutter option " + output);
    }

    private void stonecutter(boolean restart) throws Exception {
        var teleport = restart ? join(SPAWN, GameType.SURVIVAL, GameType.CREATIVE) : join(SPAWN);
        check(recipeUpdate != null && recipeUpdate.stonecutterRecipes().size() == 351
            && recipeUpdate.itemSets().size() == 9
            && recipeUpdate.itemSets().get(net.minecraft.world.item.crafting.RecipePropertySet.SMITHING_BASE)
              .test(new net.minecraft.world.item.ItemStack(Items.DIAMOND_HELMET)), "recipe synchronization");
        initialView(false);
        accept(teleport);
        if (restart) {
            checkSlot(0, Items.STONECUTTER, 1);
            checkSlot(6, Items.STONE_SLAB, 6);
            checkSlot(7, Items.CUT_COPPER_SLAB.weathering().unaffected(), 8);
            checkSlot(8, Items.CUT_COPPER_SLAB.weathering().unaffected(), 64);
            checkQuiet(1320);
            return;
        }
        give(36, Items.STONECUTTER, 1);
        give(9, Items.COPPER_BLOCK.weathering().unaffected(), 9);
        give(10, Items.STONE, 3);
        var pos = TARGET.west().above();
        var placement = new BlockHitResult(new Vec3(41.5, 64, 40.5), Direction.UP, pos.below(), false);
        send(server, new ServerboundUseItemOnPacket(InteractionHand.MAIN_HAND, placement, 85));
        var placed = next(ClientboundBlockUpdatePacket.class);
        check(placed.getPos().equals(pos) && placed.getBlockState().is(Blocks.STONECUTTER)
            && placed.getBlockState().getValue(net.minecraft.world.level.block.StonecutterBlock.FACING) == Direction.NORTH,
            "stonecutter placement or facing");
        checkBlockAck(85);
        switchMode(GameType.SURVIVAL, "Survival", true);
        var hit = new BlockHitResult(new Vec3(41.5, 64.56, 40.5), Direction.UP, pos, false);
        send(server, new ServerboundUseItemOnPacket(InteractionHand.MAIN_HAND, hit, 86));
        var open = next(ClientboundOpenScreenPacket.class);
        stonecutterId = open.getContainerId();
        check(open.getType() == MenuType.STONECUTTER && stonecutterId > 0
            && open.getTitle().equals(net.minecraft.network.chat.Component.translatable("container.stonecutter")),
            "wrong stonecutter screen");
        var data = next(ClientboundContainerSetContentPacket.class);
        check(data.containerId() == stonecutterId && data.items().size() == 38
            && data.items().get(2).is(Items.COPPER_BLOCK.weathering().unaffected()), "stonecutter layout");
        checkBlockAck(86);
        check(stonecutIndex == 0, "wrong starting stonecutter selection");
        var loaded = stonecutShift(2);
        check(loaded.items().get(0).getCount() == 9 && loaded.items().get(1).isEmpty(), "missing stonecutter input");
        send(server, new ServerboundContainerButtonClickPacket(stonecutterId, 512));
        checkQuiet(1322);
        selectStonecut(Items.COPPER_BLOCK.weathering().unaffected(), Items.CUT_COPPER_SLAB.weathering().unaffected(), 8);
        interactionSound = SoundEvents.UI_STONECUTTER_TAKE_RESULT;
        interactionSoundPos = pos;
        var first = stonecutShift(1).items();
        check(first.get(0).isEmpty() && first.get(1).isEmpty() && first.get(37).getCount() == 64
            && first.get(36).getCount() == 8, "wrong repeated stonecut or output split");
        checkQuiet(1326);
        check(interactionSound == null, "missing copper stonecut sound");
        check(stonecutShift(3).items().get(1).isEmpty(), "stale selection after input change");
        selectStonecut(Items.STONE, Items.STONE_SLAB, 2);
        next(ClientboundSetTimePacket.class); // StonecutterMenu emits at most one result sound per tick.
        interactionSound = SoundEvents.UI_STONECUTTER_TAKE_RESULT;
        var second = stonecutShift(1).items();
        check(second.get(35).is(Items.STONE_SLAB) && second.get(35).getCount() == 6, "stone slab yield");
        check(stonecutShift(1).items().get(35).getCount() == 6, "duplicate stone slabs");
        send(server, new ServerboundContainerClosePacket(stonecutterId));
        checkQuiet(1324);
        check(interactionSound == null, "missing stone slab stonecut sound");
    }

    private ClientboundContainerSetContentPacket smithingShift(int slot, int error) throws Exception {
        click(smithingId, -1, slot, 0, ContainerInput.QUICK_MOVE);
        var data = next(ClientboundContainerSetContentPacket.class);
        check(data.containerId() == smithingId && data.items().size() == 40 && error == smithingError,
            "unexpected smithing layout or error on shift " + slot);
        return data;
    }

    private void trimmed(net.minecraft.world.item.ItemStack armor, Item expected) {
        var trim = armor.get(DataComponents.TRIM);
        check(armor.is(expected) && armor.getCount() == 1 && armor.getDamageValue() == 142
            && armor.get(DataComponents.REPAIR_COST) == 7
            && armor.get(DataComponents.ENCHANTMENTS).getLevel(registries.getOrThrow(Enchantments.PROTECTION)) == 3
            && trim != null && trim.material().getRegisteredName().equals("minecraft:amethyst")
            && trim.pattern().getRegisteredName().equals("minecraft:coast"), "smithing lost armor components");
    }

    private void smithing(boolean restart) throws Exception {
        var teleport = restart ? join(SPAWN, GameType.SURVIVAL, GameType.CREATIVE) : join(SPAWN);
        initialView(false);
        accept(teleport);
        if (restart) {
            checkSlot(0, Items.SMITHING_TABLE, 1);
            checkSlot(1, Items.NETHERITE_INGOT, 4);
            var armor = next(ClientboundSetPlayerInventoryPacket.class);
            check(armor.slot() == 8, "wrong upgraded armor slot");
            trimmed(armor.contents(), Items.NETHERITE_CHESTPLATE);
            checkSlot(9, Items.COAST_ARMOR_TRIM_SMITHING_TEMPLATE, 1);
            checkSlot(10, Items.AMETHYST_SHARD, 1);
            checkQuiet(1310);
            return;
        }
        var levels = new ItemEnchantments.Mutable(ItemEnchantments.EMPTY);
        levels.set(registries.getOrThrow(Enchantments.PROTECTION), 3);
        give(36, Items.SMITHING_TABLE, 1);
        give(9, Items.COAST_ARMOR_TRIM_SMITHING_TEMPLATE, 2);
        give(10, Items.DIAMOND_CHESTPLATE, 1, DataComponentPatch.builder()
            .set(DataComponents.ENCHANTMENTS, levels.toImmutable()).set(DataComponents.DAMAGE, 142)
            .set(DataComponents.REPAIR_COST, 7).build());
        give(11, Items.AMETHYST_SHARD, 2);
        give(12, Items.NETHERITE_UPGRADE_SMITHING_TEMPLATE, 1);
        give(13, Items.NETHERITE_INGOT, 5);
        var pos = TARGET.west().above();
        var placement = new BlockHitResult(new Vec3(41.5, 64, 40.5), Direction.UP, pos.below(), false);
        send(server, new ServerboundUseItemOnPacket(InteractionHand.MAIN_HAND, placement, 75));
        var update = next(ClientboundBlockUpdatePacket.class);
        check(update.getPos().equals(pos) && update.getBlockState().is(Blocks.SMITHING_TABLE), "smithing block");
        checkBlockAck(75);
        switchMode(GameType.SURVIVAL, "Survival", true);
        var hit = new BlockHitResult(new Vec3(41.5, 65, 40.5), Direction.UP, pos, false);
        send(server, new ServerboundUseItemOnPacket(InteractionHand.MAIN_HAND, hit, 76));
        var open = next(ClientboundOpenScreenPacket.class);
        smithingId = open.getContainerId();
        check(open.getType() == MenuType.SMITHING && smithingId > 0
            && open.getTitle().equals(net.minecraft.network.chat.Component.translatable("container.upgrade")),
            "wrong smithing screen");
        var data = next(ClientboundContainerSetContentPacket.class);
        check(data.containerId() == smithingId && data.items().size() == 40
            && data.items().get(4).is(Items.COAST_ARMOR_TRIM_SMITHING_TEMPLATE), "smithing grid");
        checkBlockAck(76);
        check(smithingError == 0, "wrong initial error");
        smithingShift(4, 0);
        smithingShift(5, 0);
        var preview = smithingShift(6, 0).items();
        trimmed(preview.get(3), Items.DIAMOND_CHESTPLATE);
        check(!preview.get(1).has(DataComponents.TRIM), "trim changed input");
        stationUsePos = pos;
        stationUseEvent = net.minecraft.world.level.block.LevelEvent.SOUND_SMITHING_TABLE_USED;
        var result = smithingShift(3, 0).items();
        trimmed(result.get(39), Items.DIAMOND_CHESTPLATE);
        check(result.get(0).getCount() == 1 && result.get(2).getCount() == 1, "spent wrong trim count");
        checkQuiet(1312);
        check(stationUsePos == null, "missing armor trim sound");
        check(smithingShift(39, 1).items().get(3).isEmpty(), "duplicate trim accepted");
        var rejected = smithingShift(3, 1).items();
        check(rejected.get(39).isEmpty() && rejected.get(0).getCount() == 1 && rejected.get(2).getCount() == 1,
            "duplicate trim mutated inventory");
        smithingShift(0, 0);
        smithingShift(2, 0);
        smithingShift(7, 0);
        trimmed(smithingShift(8, 0).items().get(3), Items.NETHERITE_CHESTPLATE);
        stationUsePos = pos;
        trimmed(smithingShift(3, 0).items().get(39), Items.NETHERITE_CHESTPLATE);
        var end = smithingShift(3, 0).items();
        check(end.get(0).isEmpty() && end.get(1).isEmpty() && end.get(2).getCount() == 4
            && end.get(3).isEmpty() && end.get(38).isEmpty(), "duplicate upgrade or wrong material cost");
        // Disconnect with the leftover ingots still in the menu.
        checkQuiet(1311);
        check(stationUsePos == null, "missing netherite upgrade sound");
    }

    private void grindstone(boolean restart) throws Exception {
        var teleport = restart ? join(SPAWN, GameType.SURVIVAL, GameType.CREATIVE) : join(SPAWN);
        initialView(false);
        accept(teleport);
        if (restart) {
            checkSlot(0, Items.GRINDSTONE, 1);
            checkSlot(8, Items.BOOK, 1);
            checkExperience(1, 1);
            checkQuiet(1304);
            return;
        }
        var levels = new ItemEnchantments.Mutable(ItemEnchantments.EMPTY);
        levels.set(registries.getOrThrow(Enchantments.EFFICIENCY), 1);
        give(36, Items.GRINDSTONE, 1);
        give(9, Items.ENCHANTED_BOOK, 1, DataComponentPatch.builder()
            .set(DataComponents.STORED_ENCHANTMENTS, levels.toImmutable())
            .set(DataComponents.REPAIR_COST, 7).build());
        var pos = TARGET.west().above();
        var placement = new BlockHitResult(new Vec3(41.5, 64, 40.5), Direction.UP, pos.below(), false);
        send(server, new ServerboundUseItemOnPacket(InteractionHand.MAIN_HAND, placement, 65));
        var update = next(ClientboundBlockUpdatePacket.class);
        var state = update.getBlockState();
        check(update.getPos().equals(pos) && state.is(Blocks.GRINDSTONE)
            && state.getValue(net.minecraft.world.level.block.GrindstoneBlock.FACE)
                == net.minecraft.world.level.block.state.properties.AttachFace.FLOOR
            && state.getValue(net.minecraft.world.level.block.GrindstoneBlock.FACING) == Direction.SOUTH,
            "wrong grindstone placement");
        checkBlockAck(65);
        switchMode(GameType.SURVIVAL, "Survival", true);
        var hit = new BlockHitResult(new Vec3(41.5, 65, 40.5), Direction.UP, pos, false);
        send(server, new ServerboundUseItemOnPacket(InteractionHand.MAIN_HAND, hit, 66));
        var open = next(ClientboundOpenScreenPacket.class);
        int id = open.getContainerId();
        check(open.getType() == MenuType.GRINDSTONE && id > 0
            && open.getTitle().equals(net.minecraft.network.chat.Component.translatable("container.grindstone_title")),
            "wrong grindstone screen");
        var data = next(ClientboundContainerSetContentPacket.class);
        check(data.containerId() == id && data.items().size() == 39 && data.items().get(3).is(Items.ENCHANTED_BOOK),
            "wrong grindstone layout");
        checkBlockAck(66);
        click(id, -1, 3, 0, ContainerInput.QUICK_MOVE);
        var preview = next(ClientboundContainerSetContentPacket.class);
        check(preview.items().get(0).get(DataComponents.STORED_ENCHANTMENTS).equals(levels.toImmutable())
            && preview.items().get(2).is(Items.BOOK) && preview.items().get(2).getComponentsPatch().isEmpty(),
            "grindstone preview or input mutated");
        checkQuiet(1306);
        check(orbSpawns == 0 && experience == 0, "grindstone preview awarded XP");
        stationUsePos = pos;
        stationUseEvent = net.minecraft.world.level.block.LevelEvent.SOUND_GRINDSTONE_USED;
        click(id, -1, 2, 0, ContainerInput.QUICK_MOVE);
        var result = next(ClientboundContainerSetContentPacket.class);
        check(result.items().get(38).is(Items.BOOK) && result.items().get(38).getComponentsPatch().isEmpty()
            && result.items().subList(0, 4).stream().allMatch(s -> s.isEmpty()), "grindstone payout");
        click(id, -1, 2, 0, ContainerInput.QUICK_MOVE);
        check(next(ClientboundContainerSetContentPacket.class).items().get(38).getCount() == 1, "duplicate book");
        send(server, new ServerboundContainerClosePacket(id));
        checkExperience(1, 1);
        check(orbSpawns == 1, "wrong grindstone orb count");
        checkQuiet(1308);
        check(stationUsePos == null, "missing grindstone sound");
    }

    private void repairedTool(net.minecraft.world.item.ItemStack tool) {
        check(tool.is(Items.IRON_PICKAXE) && tool.getDamageValue() == 0 && tool.getCount() == 1
            && tool.get(DataComponents.REPAIR_COST) == 3 && tool.getHoverName().getString().equals("Mine雪🥕"),
            "incorrect anvil repair");
    }

    private void anvil(boolean restart) throws Exception {
        var teleport = restart ? join(SPAWN, GameType.SURVIVAL, GameType.CREATIVE) : join(SPAWN);
        initialView(false);
        accept(teleport);
        if (restart) {
            checkSlot(0, Items.ANVIL, 1);
            checkSlot(1, Items.IRON_INGOT, 3);
            var tool = next(ClientboundSetPlayerInventoryPacket.class);
            check(tool.slot() == 8, "repaired tool in wrong slot");
            repairedTool(tool.contents());
        }
        var experience = next(ClientboundSetExperiencePacket.class);
        check(experience.getExperienceLevel() == (restart ? 25 : 30) && experience.getExperienceProgress() == 0.5f
            && experience.getTotalExperience() == 1024, "wrong starting XP for anvil");
        var pos = TARGET.above();
        if (!restart) {
            give(36, Items.ANVIL, 1);
            give(9, Items.IRON_PICKAXE, 1, DataComponentPatch.builder()
                .set(DataComponents.DAMAGE, 134).set(DataComponents.REPAIR_COST, 1).build());
            give(10, Items.IRON_INGOT, 6);
            var placement = new BlockHitResult(new Vec3(42.5, 64, 40.5), Direction.UP, TARGET, false);
            send(server, new ServerboundUseItemOnPacket(InteractionHand.MAIN_HAND, placement, 55));
            var placed = next(ClientboundBlockUpdatePacket.class);
            check(placed.getPos().equals(pos) && placed.getBlockState().is(Blocks.ANVIL)
                && placed.getBlockState().getValue(net.minecraft.world.level.block.AnvilBlock.FACING) == Direction.WEST,
                "wrong anvil placement");
            checkBlockAck(55);
            switchMode(GameType.SURVIVAL, "Survival", true);
        }
        var hit = new BlockHitResult(new Vec3(42.5, 65, 40.5), Direction.UP, pos, false);
        send(server, new ServerboundUseItemOnPacket(InteractionHand.MAIN_HAND, hit, 56));
        var open = next(ClientboundOpenScreenPacket.class);
        anvilId = open.getContainerId();
        check(open.getType() == MenuType.ANVIL && anvilId > 0
            && open.getTitle().equals(net.minecraft.network.chat.Component.translatable("container.repair")),
            "wrong anvil screen");
        var data = next(ClientboundContainerSetContentPacket.class);
        check(data.containerId() == anvilId && data.items().size() == 39 && data.items().get(0).isEmpty()
            && data.items().get(1).isEmpty() && data.items().get(2).isEmpty(), "wrong anvil inputs");
        checkBlockAck(56);
        check(anvilCost == 0, "wrong starting anvil cost");
        if (restart) {
            send(server, new ServerboundContainerClosePacket(anvilId));
            send(server, new ServerboundRenameItemPacket("After close"));
            checkQuiet(1284);
            return;
        }
        click(anvilId, -1, 3, 0, ContainerInput.QUICK_MOVE);
        data = next(ClientboundContainerSetContentPacket.class);
        check(data.items().get(0).getDamageValue() == 134 && data.items().get(2).isEmpty(), "anvil tool input");
        click(anvilId, -1, 4, 0, ContainerInput.QUICK_MOVE);
        data = next(ClientboundContainerSetContentPacket.class);
        check(anvilCost == 4 && data.items().get(1).getCount() == 6 && data.items().get(2).getDamageValue() == 0, "anvil preview");
        send(server, new ServerboundRenameItemPacket("x".repeat(49) + "🥕"));
        checkQuiet(1286);
        send(server, new ServerboundRenameItemPacket("Mine§\n雪🥕"));
        data = next(ClientboundContainerSetContentPacket.class);
        check(anvilCost == 5 && data.items().get(0).getDamageValue() == 134, "rename charge or input mutation");
        repairedTool(data.items().get(2));
        stationUsePos = pos;
        stationUseEvent = net.minecraft.world.level.block.LevelEvent.SOUND_ANVIL_USED;
        click(anvilId, -1, 2, 0, ContainerInput.QUICK_MOVE);
        var xp = next(ClientboundSetExperiencePacket.class);
        check(xp.getExperienceLevel() == 25 && xp.getExperienceProgress() == 0.5f && xp.getTotalExperience() == 1024,
            "incorrect anvil XP deduction");
        data = next(ClientboundContainerSetContentPacket.class);
        check(anvilCost == -1 && data.items().get(0).isEmpty() && data.items().get(1).getCount() == 3
            && data.items().get(2).isEmpty(), "wrong anvil input consumption");
        repairedTool(data.items().get(38));
        click(anvilId, -1, 2, 0, ContainerInput.QUICK_MOVE);
        var replay = next(ClientboundContainerSetContentPacket.class);
        check(replay.items().get(1).getCount() == 3 && replay.items().get(2).isEmpty(), "duplicate anvil take");
        checkQuiet(1288);
        check(stationUsePos == null, "missing anvil use sound");
        // Leave the unspent material in the anvil on disconnect.
    }

    private void enchantingTable(boolean restart) throws Exception {
        var teleport = restart ? join(SPAWN, GameType.SURVIVAL, GameType.CREATIVE) : join(SPAWN);
        initialView(false);
        accept(teleport);
        if (restart) {
            checkSlot(0, Items.ENCHANTING_TABLE, 1);
            var book = next(ClientboundSetPlayerInventoryPacket.class);
            check(book.slot() == 1 && book.contents().is(Items.ENCHANTED_BOOK)
                && !book.contents().get(DataComponents.STORED_ENCHANTMENTS).isEmpty(), "lost enchanted book");
            checkSlot(9, Items.BOOK, 1);
        }
        var experience = next(ClientboundSetExperiencePacket.class);
        check(experience.getExperienceLevel() == (restart ? 27 : 30) && experience.getExperienceProgress() == 0.5f
            && experience.getTotalExperience() == 1024, "wrong starting XP");
        var table = TARGET.above();
        if (!restart) {
            give(36, Items.ENCHANTING_TABLE, 1);
            give(9, Items.BOOK, 2);
            give(10, Items.LAPIS_LAZULI, 3);
            var placement = new BlockHitResult(new Vec3(42.5, 64, 40.5), Direction.UP, TARGET, false);
            send(server, new ServerboundUseItemOnPacket(InteractionHand.MAIN_HAND, placement, 31));
            checkUpdate(table, Blocks.ENCHANTING_TABLE);
            checkBlockAck(31);
            for (var at : List.of(new BlockPos(44, 64, 40), new BlockPos(44, 64, 41), new BlockPos(44, 65, 40))) {
                command("setblock 44 " + at.getY() + " " + at.getZ() + " bookshelf");
                checkUpdate(at, Blocks.BOOKSHELF);
                message("Changed the block at 44, " + at.getY() + ", " + at.getZ());
            }
            switchMode(GameType.SURVIVAL, "Survival", true);
        }
        var hit = new BlockHitResult(new Vec3(42.5, 64.75, 40.5), Direction.UP, table, false);
        send(server, new ServerboundUseItemOnPacket(InteractionHand.MAIN_HAND, hit, 32));
        var open = next(ClientboundOpenScreenPacket.class);
        enchantingId = open.getContainerId();
        check(open.getType() == MenuType.ENCHANTMENT && enchantingId > 0
            && open.getTitle().equals(net.minecraft.network.chat.Component.translatable("container.enchant")),
            "wrong enchanting menu or localized title");
        var data = next(ClientboundContainerSetContentPacket.class);
        check(data.containerId() == enchantingId && data.items().size() == 38
            && data.items().get(0).isEmpty() && data.items().get(1).isEmpty(), "wrong enchanting inputs");
        checkBlockAck(32);
        check(Arrays.equals(offers, new int[]{0, 0, 0, offers[3], -1, -1, -1, -1, -1, -1}), "offers without input");
        if (restart) {
            Bootstrap.realStdoutPrintln("TRACE restored table seed " + offers[3]);
            command("setblock 42 64 40 air");
            checkUpdate(table, Blocks.AIR);
            message("Changed the block at 42, 64, 40");
            check(next(ClientboundContainerClosePacket.class).getContainerId() == enchantingId, "stale enchanting menu");
            checkQuiet(1223);
            return;
        }

        check(offers[3] == 8921, "wrong enchanting seed");
        click(enchantingId, -1, 2, 0, ContainerInput.QUICK_MOVE);
        data = next(ClientboundContainerSetContentPacket.class);
        var book = data.items().get(0);
        check(book.is(Items.BOOK) && book.getCount() == 1 && data.items().get(2).getCount() == 1, "split input book");
        var random = new net.minecraft.world.level.levelgen.LegacyRandomSource(0);
        int[] costs = new int[3], clues = new int[3], levels = new int[3];
        net.minecraft.world.inventory.EnchantmentMenu.fillEnchantmentOffers(random, 8921, 3, book, registries, costs, clues, levels);
        for (int i = 0; i < 3; i++) {
            check(offers[i] == costs[i] && offers[4+i] == clues[i] && offers[7+i] == levels[i],
                "unexpected offer " + i + " " + Arrays.toString(offers));
        }
        var choices = net.minecraft.world.inventory.EnchantmentMenu.getEnchantmentList(registries, book, 2, costs[2], random, 8921);
        check(!choices.isEmpty(), "no top offer for fixture");
        send(server, new ServerboundContainerButtonClickPacket(enchantingId, 2));
        checkQuiet(1213); // Missing lapis
        click(enchantingId, -1, 3, 0, ContainerInput.QUICK_MOVE);
        data = next(ClientboundContainerSetContentPacket.class);
        check(data.items().get(1).is(Items.LAPIS_LAZULI) && data.items().get(1).getCount() == 3, "missing lapis");
        send(server, new ServerboundContainerButtonClickPacket(enchantingId + 1, 2));
        checkQuiet(1215); // Wrong menu
        send(server, new ServerboundContainerButtonClickPacket(enchantingId, 2));
        var result = next(ClientboundContainerSetSlotPacket.class);
        check(result.getContainerId() == enchantingId && result.getSlot() == 0 && result.getItem().is(Items.ENCHANTED_BOOK),
            "wrong enchanting result");
        var enchantments = result.getItem().get(DataComponents.STORED_ENCHANTMENTS);
        check(enchantments.size() == choices.size() && choices.stream().allMatch(
            choice -> enchantments.getLevel(choice.enchantment()) == choice.level()), "wrong stored enchantments");
        var lapis = next(ClientboundContainerSetSlotPacket.class);
        check(lapis.getContainerId() == enchantingId && lapis.getSlot() == 1 && lapis.getItem().isEmpty(), "lapis not spent");
        var xp = next(ClientboundSetExperiencePacket.class);
        check(xp.getExperienceLevel() == 27 && xp.getExperienceProgress() == 0.5f && xp.getTotalExperience() == 1024, "XP cost");
        check(Arrays.equals(offers, new int[]{0, 0, 0, offers[3], -1, -1, -1, -1, -1, -1}), "stale offers");
        Bootstrap.realStdoutPrintln("TRACE new table seed " + offers[3]);
        send(server, new ServerboundContainerButtonClickPacket(enchantingId, 2));
        checkQuiet(1218); // Replaying the button must not spend twice.
        // Disconnect with the new book still in the table.
    }

    private ClientboundContainerSetContentPacket brewShift(int slot) throws Exception {
        click(brewingId, -1, slot, 0, ContainerInput.QUICK_MOVE);
        var data = next(ClientboundContainerSetContentPacket.class);
        check(data.containerId() == brewingId && data.items().size() == 41, "brewing resync");
        return data;
    }

    private void brew(boolean restart) throws Exception {
        var teleport = restart ? join(SPAWN, GameType.SURVIVAL, GameType.CREATIVE) : join(SPAWN);
        initialView(false);
        accept(teleport);
        var pos = TARGET.west().above();
        var bottles = List.of(Items.POTION, Items.SPLASH_POTION, Items.LINGERING_POTION);
        if (!restart) {
            give(36, Items.BREWING_STAND, 1);
            for (int i = 0; i < bottles.size(); i++) {
                give(9 + i, bottles.get(i), 1, DataComponentPatch.builder()
                    .set(DataComponents.POTION_CONTENTS, new PotionContents(Potions.AWKWARD)).build());
            }
            give(12, Items.MAGMA_CREAM, 1);
            give(13, Items.BLAZE_POWDER, 1);
            var placement = new BlockHitResult(new Vec3(41.5, 64, 40.5), Direction.UP, pos.below(), false);
            send(server, new ServerboundUseItemOnPacket(InteractionHand.MAIN_HAND, placement, 95));
            checkUpdate(pos, Blocks.BREWING_STAND);
            checkBlockAck(95);
            switchMode(GameType.SURVIVAL, "Survival", true);
        } else {
            checkSlot(0, Items.BREWING_STAND, 1);
        }
        var hit = new BlockHitResult(new Vec3(41.5, 64.875, 40.5), Direction.UP, pos, false);
        send(server, new ServerboundUseItemOnPacket(InteractionHand.MAIN_HAND, hit, 96));
        var open = next(ClientboundOpenScreenPacket.class);
        brewingId = open.getContainerId();
        check(open.getType() == MenuType.BREWING_STAND && brewingId > 0
            && open.getTitle().equals(net.minecraft.network.chat.Component.translatable("container.brewing")),
            "wrong brewing screen");
        var data = next(ClientboundContainerSetContentPacket.class);
        check(data.containerId() == brewingId && data.items().size() == 41, "brewing layout");
        checkBlockAck(96);
        if (!restart) {
            check(Arrays.equals(timer, new int[4]), "fresh brewing stand timers");
            for (int i = 0; i < 3; i++) {
                var bottle = brewShift(5 + i).items().get(i);
                check(bottle.is(bottles.get(i)) && bottle.get(DataComponents.POTION_CONTENTS).is(Potions.AWKWARD),
                    "input potion lost on shift");
            }
            check(brewShift(8).items().get(3).is(Items.MAGMA_CREAM), "brewing reagent slot");
            check(brewShift(9).items().get(4).is(Items.BLAZE_POWDER), "brewing fuel slot");
            var fuel = next(ClientboundContainerSetSlotPacket.class);
            check(fuel.getSlot() == 4 && fuel.getItem().isEmpty(), "blaze powder not consumed");
            checkQuiet(1330);
            check(bottleBits == 7 && timer[0] > 0 && timer[1] == 19 && timer[2] == 400 && timer[3] == 20,
                "wrong starting brewing state " + bottleBits + " " + Arrays.toString(timer));
            return;
        }
        check(timer[0] > 0 && timer[0] < 400 && timer[1] == 19 && timer[2] == 400 && timer[3] == 20,
            "lost brewing timers " + Arrays.toString(timer));
        for (int i=0; i<3; ++i) {
            var output = next(ClientboundContainerSetSlotPacket.class);
            check(output.getSlot() == i && output.getItem().is(bottles.get(i))
                && output.getItem().get(DataComponents.POTION_CONTENTS).is(Potions.FIRE_RESISTANCE),
                "wrong brewing result");
        }
        var spent = next(ClientboundContainerSetSlotPacket.class);
        check(spent.getSlot() == 3 && spent.getItem().isEmpty() && timer[0] == 0, "ingredient not spent");
        for (int i=0; i<3; ++i) {
            var moved = brewShift(i).items();
            check(moved.get(i).isEmpty() && moved.get(40-i).is(bottles.get(i)), "brewing transfer");
        }
        send(server, new ServerboundContainerClosePacket(brewingId));
        // A pong can arrive before the next block tick. Wait for the
        // stand's own notifications, allowing adjacent removals to coalesce.
        for (int remaining=3; bottleBits!=0 && remaining>0; --remaining) {
            int previous = bottleBits < 0 ? 7 : bottleBits;
            next(ClientboundBlockUpdatePacket.class);
            check(bottleBits != previous && (bottleBits & previous) == bottleBits,
                "withdrawal restored a bottle flag");
        }
        check(bottleBits == 0, "empty stand kept bottle flags");
        checkQuiet(1332);
    }

    private List<ItemStack> copiedMenu(int x, Block block, MenuType<?> type, boolean saved) throws Exception {
        var pos = new BlockPos(x, 64, 40);
        boolean stand = type == MenuType.BREWING_STAND;
        var hit = new BlockHitResult(Vec3.atBottomCenterOf(pos).add(0, stand ? 0.875 : 1, 0), Direction.UP, pos, false);
        send(server, new ServerboundUseItemOnPacket(InteractionHand.MAIN_HAND, hit, x));
        var open = next(ClientboundOpenScreenPacket.class);
        int id = open.getContainerId();
        check(open.getType() == type && id > 0, "wrong copied menu at " + pos);
        Arrays.fill(timer, -1);
        furnaceId = stand ? -1 : id;
        brewingId = stand ? id : -1;
        var data = next(ClientboundContainerSetContentPacket.class);
        check(data.containerId() == id && data.items().size() == (stand ? 41 : 39), "copied menu layout");
        var correction = checkBlockAck(x);
        check(correction.clicked().is(block) && correction.adjacent().isAir(), "copied block correction at " + pos);
        if (stand) {
            var flags = net.minecraft.world.level.block.BrewingStandBlock.HAS_BOTTLE;
            check(correction.clicked().getValue(flags[0]) == !saved && !correction.clicked().getValue(flags[1])
                && !correction.clicked().getValue(flags[2]), "copied bottle flags");
        } else {
            check(correction.clicked().getValue(BlockStateProperties.LIT), "copied furnace lost fuel");
        }
        return data.items();
    }

    private static boolean goldRecipe(ClientboundRecipeBookAddPacket.Entry entry) {
        return displays(entry, Items.GOLD_INGOT)
            && entry.contents().display() instanceof FurnaceRecipeDisplay cooking
            && cooking.craftingStation() instanceof SlotDisplay.ItemSlotDisplay icon
            && icon.item().value() == Items.BLAST_FURNACE && cooking.fuel() instanceof SlotDisplay.AnyFuel
            && cooking.duration() == 200 && cooking.experience() == 1.0f;
    }

    private void checkCookingBook(boolean saved, boolean mixed) {
        check(bookSettings != null && initialRecipes != null, "no cooking book on join");
        var settings = bookSettings.bookSettings();
        check(settings.isOpen(RecipeBookType.BLAST_FURNACE) == saved
            && settings.isFiltering(RecipeBookType.BLAST_FURNACE) == saved
            && !settings.isOpen(RecipeBookType.FURNACE), "blast furnace tab not saved");
        var known = initialRecipes.entries();
        check(known.size() == (saved ? (mixed ? 2 : 1) : 0), "wrong saved recipe count " + known);
        if (saved) {
            check(known.stream().anyMatch(e -> goldRecipe(e) && !e.highlight()), "lost cooking discovery or seen state");
            if (mixed) check(known.stream().anyMatch(e -> displays(e, Items.OAK_PLANKS) && e.highlight()),
                "crafting and cooking discoveries did not survive together");
        }
    }

    private void learnedGold() throws Exception {
        check(recipeAwards.size() == 1, "first cooking take must unlock one recipe");
        var entry = recipeAwards.getFirst();
        check(goldRecipe(entry) && entry.notification() && entry.highlight(), "incorrect blasting recipe");
        send(server, new ServerboundRecipeBookSeenRecipePacket(entry.contents().id()));
        send(server, new ServerboundRecipeBookChangeSettingsPacket(RecipeBookType.BLAST_FURNACE, true, true));
    }

    private void copiedFurnace(int x, Block block, MenuType<?> type, Item raw, Item cooked, boolean saved) throws Exception {
        var items = copiedMenu(x, block, type, saved);
        boolean ordinary = type == MenuType.FURNACE;
        int fuel = ordinary ? 1400 : 700, progress = ordinary ? 80 : 30;
        check(items.get(1).isEmpty() && timer[0] > 0 && timer[0] <= fuel && timer[1] == (ordinary ? 1600 : 800)
            && timer[3] == (ordinary ? 200 : 100), "copied cooking timers " + Arrays.toString(timer));
        var output = items.get(2);
        // All four machines tick together. Later menus may already have finished.
        if (!items.getFirst().isEmpty()) {
            check(!saved && items.getFirst().is(raw) && items.getFirst().getCount() == 1 && output.isEmpty()
                && timer[2] >= progress && timer[2] < timer[3] && timer[0] + timer[2] == fuel + progress,
                "copied cooking input or progress " + Arrays.toString(timer));
            var spent = next(ClientboundContainerSetSlotPacket.class);
            var result = next(ClientboundContainerSetSlotPacket.class);
            check(spent.getContainerId() == furnaceId && spent.getSlot() == 0 && spent.getItem().isEmpty()
                && result.getContainerId() == furnaceId && result.getSlot() == 2, "copied cooking completion");
            output = result.getItem();
        }
        boolean take = type == MenuType.BLAST_FURNACE;
        check(timer[2] == 0 && timer[0] <= fuel - (timer[3] - progress), "unfinished copied furnace");
        check(take && saved ? output.isEmpty() : output.is(cooked) && output.getCount() == 1, "copied output at " + x);
        if (take && !saved) {
            var moved = shiftFurnace(2).items();
            check(moved.get(2).isEmpty() && moved.getLast().is(cooked) && moved.getLast().getCount() == 1,
                "copied gold withdrawal");
            learnedGold();
        }
        send(server, new ServerboundContainerClosePacket(furnaceId));
        if (take && !saved) checkExperience(1, 1);
    }

    private static boolean fireResistance(ItemStack bottle) {
        return bottle.is(Items.POTION) && bottle.getCount() == 1 && bottle.get(DataComponents.POTION_CONTENTS).is(Potions.FIRE_RESISTANCE);
    }

    private static void copiedSignTag(CompoundTag tag, boolean editFront, boolean edited) {
        check(tag != null && tag.keySet().equals(Set.of("front_text", "back_text", "is_waxed"))
            && !tag.getBoolean("is_waxed").orElseThrow(), "unexpected copied sign tag " + tag);
        for (boolean front : new boolean[]{true, false}) {
            var side = tag.getCompound(front ? "front_text" : "back_text").orElseThrow();
            var text = SignText.CODEC.parse(NbtOps.INSTANCE, side).getOrThrow();
            check(text.hasGlowingText() == front && text.getColor() == (front ? DyeColor.CYAN : DyeColor.RED),
                "copied sign lost style " + tag);
            for (boolean filtered : new boolean[]{true, false}) {
                String second = edited && front == editFront ? "Rewritten" : filtered ? "filtered" : "raw";
                var lines = text.getMessages(filtered).stream().map(Component::getString).toList();
                check(lines.equals(List.of(front ? "Front" : "Back", second, "世界", "")),
                    "wrong copied sign lines " + lines);
            }
        }
    }

    private void copiedSigns(boolean saved) throws Exception {
        var opaque = new BlockPos(37, 64, 42);
        var front = new BlockPos(40, 64, 42);
        var back = new BlockPos(43, 64, 42);
        check(restoredSigns.keySet().equals(Set.of(opaque, front, back)) && restoredSigns.get(opaque) == null,
            "unexpected copied sign data " + restoredSigns);
        for (var pos : List.of(front, back)) {
            boolean first = pos.equals(front);
            copiedSignTag(restoredSigns.get(pos), first, saved);
            if (saved) continue;
            var side = first ? SignTextSlot.FRONT : SignTextSlot.BACK;
            int sequence = first ? 71 : 72;
            signUse(pos, Direction.UP, sequence);
            signEditor(pos, side);
            check(checkBlockAck(sequence).clicked().is(Blocks.OAK_SIGN), "copied sign correction");
            sendSign(pos, side, List.of(first ? "Front" : "Back", "Rewritten", "世界", ""));
            checkUpdate(pos, Blocks.OAK_SIGN);
            copiedSignTag(signData(pos), first, true);
        }
        // Unknown metadata may neither open an editor nor be disclosed by a forged submission.
        signUse(opaque, Direction.UP, 73);
        var slot = next(ClientboundContainerSetSlotPacket.class);
        check(slot.getContainerId() == 0 && slot.getSlot() == 36 && slot.getItem().isEmpty(),
            "opaque sign hand correction");
        check(checkBlockAck(73).clicked().is(Blocks.OAK_SIGN), "opaque sign correction");
        sendSign(opaque, SignTextSlot.FRONT, List.of("forged", "", "", ""));
        checkQuiet(1342);
    }

    private void copiedMachines(boolean saved) throws Exception {
        var teleport = join(SPAWN);
        restoredSigns = new HashMap<>();
        mixedSignChunk = true;
        initialView(false);
        accept(teleport);
        checkCookingBook(saved, false);
        if (saved) {
            var slot = next(ClientboundSetPlayerInventoryPacket.class);
            check(slot.slot() == 7 && fireResistance(slot.contents()), "lost copied potion");
            checkSlot(8, Items.GOLD_INGOT, 1);
            checkExperience(1, 1);
        }
        copiedFurnace(42, Blocks.BLAST_FURNACE, MenuType.BLAST_FURNACE, Items.RAW_GOLD, Items.GOLD_INGOT, saved);
        copiedFurnace(39, Blocks.SMOKER, MenuType.SMOKER, Items.BEEF, Items.COOKED_BEEF, saved);
        copiedFurnace(38, Blocks.FURNACE, MenuType.FURNACE, Items.RAW_IRON, Items.IRON_INGOT, saved);
        check(recipeAwards.size() == (saved ? 0 : 1), "idle furnaces granted recipes");
        var items = copiedMenu(41, Blocks.BREWING_STAND, MenuType.BREWING_STAND, saved);
        check(timer[0] >= 0 && timer[0] <= 200 && timer[1] == 19 && timer[2] == 400 && timer[3] == 20
            && items.get(1).isEmpty() && items.get(2).isEmpty() && items.get(4).isEmpty(), "copied brewing timers");
        var bottle = items.getFirst();
        if (timer[0] > 0) {
            check(!saved && bottle.is(Items.POTION) && bottle.get(DataComponents.POTION_CONTENTS).is(Potions.AWKWARD)
                && items.get(3).is(Items.MAGMA_CREAM) && items.get(3).getCount() == 1, "copied brewing inputs");
            var result = next(ClientboundContainerSetSlotPacket.class);
            var spent = next(ClientboundContainerSetSlotPacket.class);
            check(result.getContainerId() == brewingId && result.getSlot() == 0 && spent.getContainerId() == brewingId
                && spent.getSlot() == 3 && spent.getItem().isEmpty() && timer[0] == 0, "copied brewing completion");
            bottle = result.getItem();
        } else check(items.get(3).isEmpty(), "copied ingredient not spent");
        check(saved ? bottle.isEmpty() : fireResistance(bottle), "copied brewing result");
        if (!saved) {
            var moved = brewShift(0).items();
            check(moved.getFirst().isEmpty() && fireResistance(moved.get(39)) && moved.get(40).is(Items.GOLD_INGOT),
                "copied potion withdrawal");
            if (bottleBits != 0) next(ClientboundBlockUpdatePacket.class);
            check(bottleBits == 0, "copied stand still shows a bottle");
        }
        send(server, new ServerboundContainerClosePacket(brewingId));
        checkQuiet(1340);
        brewingId = -1;
        copiedSigns(saved);
    }

    private void smelt(String phase) throws Exception {
        var teleport = join(SPAWN);
        initialView(false);
        accept(teleport);
        boolean saved = phase.equals("smelted");
        checkCookingBook(saved, true);
        if (saved) {
            checkSlot(8, Items.GOLD_INGOT, 1);
            checkSlot(9, Items.OAK_PLANKS, 4);
            checkExperience(1, 1);
            give(10, Items.RAW_GOLD, 2);
        }
        var pos = TARGET.above();
        boolean fresh = phase.equals("smelt");
        if (fresh) {
            command("setblock 42 64 40 blast_furnace");
            checkUpdate(pos, Blocks.BLAST_FURNACE);
            message("Changed the block at 42, 64, 40");
            give(9, Items.RAW_GOLD, 1);
            give(10, Items.COAL, 1);
        }
        var hit = new BlockHitResult(new Vec3(42.5, 65, 40.5), Direction.UP, pos, false);
        send(server, new ServerboundUseItemOnPacket(InteractionHand.MAIN_HAND, hit, 32));
        var open = next(ClientboundOpenScreenPacket.class);
        furnaceId = open.getContainerId();
        check(open.getType() == MenuType.BLAST_FURNACE && furnaceId > 0, "wrong furnace type");
        var data = next(ClientboundContainerSetContentPacket.class);
        check(data.containerId() == furnaceId && data.items().size() == 39, "wrong furnace layout");
        checkBlockAck(32);
        if (saved) {
            var learned = initialRecipes.entries().stream().filter(LocalClient::goldRecipe).findFirst().orElseThrow();
            send(server, new ServerboundPlaceRecipePacket(furnaceId, learned.contents().id(), true));
            placedRecipeSlot(furnaceId, 0, Items.RAW_GOLD, 2);
            placedRecipeSlot(furnaceId, 4, Items.AIR, 0);
            check(recipeAwards.isEmpty(), "placement granted another cooking discovery");
            send(server, new ServerboundContainerClosePacket(furnaceId));
            checkQuiet(914);
            return;
        } else if (fresh) {
            check(timer[0] == 0 && timer[2] == 0, "new furnace has progress");
            check(shiftFurnace(3).items().get(0).is(Items.RAW_GOLD), "furnace input");
            check(shiftFurnace(4).items().get(1).is(Items.COAL), "furnace fuel");
            var fuel = next(ClientboundContainerSetSlotPacket.class);
            check(fuel.getSlot() == 1 && fuel.getItem().isEmpty(), "fuel was not consumed");
            var lit = next(ClientboundBlockUpdatePacket.class);
            check(lit.getPos().equals(pos) && lit.getBlockState().is(Blocks.BLAST_FURNACE)
                && lit.getBlockState().getValue(net.minecraft.world.level.block.state.properties.BlockStateProperties.LIT),
                "furnace did not light");
            checkQuiet(908);
            var light = lights.get(new ChunkPos(pos.getX() >> 4, pos.getZ() >> 4));
            check(light != null && nibble(light.blockYMask(), light.blockUpdates(), pos) == 13, "furnace block light");
            check(timer[0] > 0 && timer[1] == 800 && timer[2] > 0 && timer[3] == 100, "incorrect cooking timers");
        } else {
            check(data.items().get(0).is(Items.RAW_GOLD) && data.items().get(1).isEmpty(), "lost cooking state");
            check(timer[0] < 800 && timer[0] > 700 && timer[1] == 800 && timer[2] > 0 && timer[3] == 100,
                "lost furnace timers " + Arrays.toString(timer));
            var input = next(ClientboundContainerSetSlotPacket.class);
            var result = next(ClientboundContainerSetSlotPacket.class);
            check(input.getSlot() == 0 && input.getItem().isEmpty() && result.getSlot() == 2
                && result.getItem().is(Items.GOLD_INGOT) && timer[2] == 0, "wrong cooked item");
            check(recipeAwards.isEmpty(), "finishing a furnace tick unlocked the output early");
            var take = shiftFurnace(2);
            check(take.items().get(2).isEmpty() && take.items().getLast().is(Items.GOLD_INGOT), "output transfer");
            learnedGold();
            send(server, new ServerboundPlaceRecipePacket(furnaceId, recipeAwards.getFirst().contents().id(), true));
            var ghost = next(ClientboundPlaceGhostRecipePacket.class);
            check(ghost.containerId() == furnaceId && ghost.recipeDisplay() instanceof FurnaceRecipeDisplay,
                "expected cooking ghost for missing raw gold");
        }
        send(server, new ServerboundContainerClosePacket(furnaceId));
        if (!fresh) {
            checkExperience(1, 1);
            give(9, Items.OAK_LOG, 1);
            fullClick(0, 9, 0, ContainerInput.PICKUP);
            fullClick(0, 1, 0, ContainerInput.PICKUP);
            fullClick(0, 0, 0, ContainerInput.PICKUP);
            fullClick(0, 9, 0, ContainerInput.PICKUP);
            check(recipeAwards.size() == 2 && displays(recipeAwards.getLast(), Items.OAK_PLANKS),
                "crafting award after furnace take");
        }
        checkQuiet(910);
    }

    void checkFlags(int flags) throws Exception {
        checkUseFlags(entityId, flags);
    }

    private void checkUseFlags(int user, int flags) throws Exception {
        var packet = next(ClientboundSetEntityDataPacket.class);
        check(packet.id() == user && packet.packedItems().size() == 1
            && packet.packedItems().getFirst().id() == 8 && packet.packedItems().getFirst().value().equals((byte)flags),
            "unexpected use flags " + packet);
    }

    private void checkFood(int food, float saturation) throws Exception {
        var hp = next(ClientboundSetHealthPacket.class);
        check(hp.getHealth() == 20 && hp.getFood() == food && Math.abs(saturation - hp.getSaturation()) < 1e-5,
            "food " + hp.getFood() + ", saturation " + hp.getSaturation());
    }

    private void checkFoodEffect(net.minecraft.core.Holder<net.minecraft.world.effect.MobEffect> effect,
                                 int duration, int amp) throws Exception {
        var packet = next(ClientboundUpdateMobEffectPacket.class);
        check(packet.getEntityId() == entityId && packet.getEffect().equals(effect)
            && packet.getEffectAmplifier() == amp && packet.shouldBlend()
            && packet.getEffectDurationTicks() == duration, "incorrect " + effect + " application");
    }

    void checkFoodSounds(SoundEvent consume, Vec3 position) throws Exception {
        var sound = next(ClientboundSoundPacket.class);
        check(sound.getSound().value().equals(consume) && sound.getSource() == SoundSource.NEUTRAL
            && sound.getVolume() == 1 && sound.getPitch() >= 0.6f && sound.getPitch() <= 1.4f
            && new Vec3(sound.getX(), sound.getY(), sound.getZ()).equals(position), "food consumption sound");
        var burp = next(ClientboundSoundPacket.class);
        check(burp.getSound().value().equals(SoundEvents.PLAYER_BURP) && burp.getSource() == SoundSource.PLAYERS
            && burp.getVolume() == 0.5f && burp.getPitch() >= 0.9f && burp.getPitch() <= 1.0f
            && new Vec3(burp.getX(), burp.getY(), burp.getZ()).equals(position), "food burp");
    }

    private void consumeFood(int slot, int food, float saturation) throws Exception {
        send(server, new ServerboundSetCarriedItemPacket(slot));
        send(server, new ServerboundUseItemPacket(InteractionHand.MAIN_HAND, 86 + slot, 0, 0));
        checkFlags(1);
        checkBlockAck(86 + slot);
        check(next(ClientboundEntityEventPacket.class).getEventId() == 9, "food effect completion");
        checkFood(food, saturation);
        var changed = next(ClientboundSetPlayerInventoryPacket.class);
        check(changed.slot() == slot && (slot == 2 ? changed.contents().is(Items.GLASS_BOTTLE)
            : changed.contents().isEmpty()), "wrong food remainder");
    }

    private void chorus() throws Exception {
        var start = new Vec3(40,72,40);
        var teleport = join(start);
        initialView(false);
        accept(teleport);
        checkFood(10, 0);
        give(36, Items.CHORUS_FRUIT, 2);
        switchMode(GameType.SURVIVAL, "Survival", true);
        send(server, new ServerboundUseItemPacket(InteractionHand.MAIN_HAND, 91, 15, 5));
        checkFlags(1);
        checkBlockAck(91);
        check(next(ClientboundEntityEventPacket.class).getEventId() == 9, "fruit completion");
        checkFood(14, 2.4f);
        var move = next(ClientboundPlayerPositionPacket.class);
        var end = move.change().position();
        check(move.id() != teleport.id() && move.change().yRot() == 15 && move.change().xRot() == 5
            && end.x >= 32 && end.x < 48 && end.z >= 32 && end.z < 48 && end.y >= 64 && end.y < 65,
            "invalid chorus destination " + end);
        accept(move);
        check(next(ClientboundEntityEventPacket.class).getEventId() == 46, "missing teleport signal");
        var sound = next(ClientboundSoundPacket.class);
        check(sound.getSound().value() == net.minecraft.sounds.SoundEvents.CHORUS_FRUIT_TELEPORT
            && sound.getSource() == net.minecraft.sounds.SoundSource.PLAYERS, "wrong chorus sound");
        var particles = next(ClientboundLevelEventPacket.class);
        check(particles.getType() == 2017 && particles.getPos().equals(BlockPos.containing(start))
            && particles.getData() == net.minecraft.util.BlockUtil.clampedPackDifferenceInPosition(
                BlockPos.containing(start),BlockPos.containing(end),127,127,127), "missing chorus particles");
        var cooldown = next(ClientboundCooldownPacket.class);
        check(cooldown.duration() == 20 && cooldown.cooldownGroup().toString().equals("minecraft:chorus_fruit"),
            "incorrect chorus cooldown");
        checkSlot(0, Items.CHORUS_FRUIT, 1);
        checkFlags(0);
        checkFoodSounds(SoundEvents.GENERIC_EAT.value(), start);
        send(server, new ServerboundUseItemPacket(InteractionHand.MAIN_HAND, 92, 15, 5));
        checkBlockAck(92);
        var cleared = next(ClientboundCooldownPacket.class);
        check(cleared.duration() == 0 && cleared.cooldownGroup().equals(cooldown.cooldownGroup()), "cooldown expiry");
        checkQuiet(824);
    }

    private void foodEffects() throws Exception {
        var teleport = join(SPAWN);
        initialView(false);
        accept(teleport);
        checkFood(10, 0);
        checkingFoodEffects = true;
        give(36, Items.ENCHANTED_GOLDEN_APPLE, 1);
        give(37, Items.PUFFERFISH, 1);
        give(38, Items.HONEY_BOTTLE, 1);
        switchMode(GameType.SURVIVAL, "Survival", true);
        consumeFood(0, 14, 9.6f);
        checkFoodEffect(net.minecraft.world.effect.MobEffects.REGENERATION, 400, 1);
        checkFoodEffect(net.minecraft.world.effect.MobEffects.RESISTANCE, 6000, 0);
        checkFoodEffect(net.minecraft.world.effect.MobEffects.FIRE_RESISTANCE, 6000, 0);
        checkFoodEffect(net.minecraft.world.effect.MobEffects.ABSORPTION, 2400, 3);
        var attributes = next(ClientboundUpdateAttributesPacket.class);
        var entry = attributes.getValues().getFirst();
        check(attributes.getEntityId() == entityId && entry.attribute().equals(
            net.minecraft.world.entity.ai.attributes.Attributes.MAX_ABSORPTION)
            && entry.base() == 0 && entry.modifiers().iterator().next().amount() == 16, "missing absorption attribute");
        checkFlags(0);
        checkFoodSounds(SoundEvents.GENERIC_EAT.value(), SPAWN);
        checkQuiet(822); // Passive absorption metadata follows the use flags.
        check(extraHealth == 16, "missing absorption points");
        consumeFood(1, 15, 9.8f);
        checkFoodEffect(net.minecraft.world.effect.MobEffects.POISON, 1200, 1);
        checkFoodEffect(net.minecraft.world.effect.MobEffects.HUNGER, 300, 2);
        checkFoodEffect(net.minecraft.world.effect.MobEffects.NAUSEA, 300, 0);
        checkFlags(0);
        checkFoodSounds(SoundEvents.GENERIC_EAT.value(), SPAWN);
        consumeFood(2, 20, 11.0f);
        var remove = next(ClientboundRemoveMobEffectPacket.class);
        check(remove.entityId() == entityId && remove.effect().equals(net.minecraft.world.effect.MobEffects.POISON),
            "honey failed to cure poison");
        checkFlags(0);
        checkFoodSounds(SoundEvents.HONEY_DRINK.value(), SPAWN);
        checkQuiet(821);
        check(poisonHits >= 3 && Math.abs(extraHealth - (16 - poisonHits * 0.8f)) < 0.001,
            "poison damage or resistance incorrect " + poisonHits + " " + extraHealth);
    }

    private void checkPotion(boolean added) throws Exception {
        var packet = next(ClientboundUpdateMobEffectPacket.class);
        check(packet.getEntityId() == entityId && packet.getEffect().equals(net.minecraft.world.effect.MobEffects.FIRE_RESISTANCE)
            && packet.getEffectAmplifier() == 0 && packet.shouldBlend() == added
            && packet.effectShowsIcon() && packet.isEffectVisible() && !packet.isEffectAmbient(),
            "wrong active potion metadata");
        int ticks = packet.getEffectDurationTicks();
        check(added ? ticks == 3600 : ticks > 0 && ticks < 3600, "incorrect potion duration " + ticks);
    }

    private void checkBadOmen(boolean added) throws Exception {
        var badOmen = net.minecraft.world.effect.MobEffects.BAD_OMEN;
        var effect = next(ClientboundUpdateMobEffectPacket.class);
        int remaining = effect.getEffectDurationTicks();
        check(effect.getEntityId() == entityId && effect.getEffect().equals(badOmen)
            && effect.getEffectAmplifier() == 0 && effect.shouldBlend() == added && effect.effectShowsIcon()
            && !effect.isEffectAmbient() && !effect.isEffectVisible(), "incorrect Bad Omen metadata");
        check(added ? remaining == 120000 : remaining > 0 && remaining < 120000, "Bad Omen duration " + remaining);
    }

    private void ominous(boolean saved) throws Exception {
        var teleport = saved ? join(SPAWN, GameType.SURVIVAL, GameType.CREATIVE) : join(SPAWN);
        initialView(false, () -> {
            if (saved) checkBadOmen(false);
        });
        accept(teleport);
        if (saved) {
            checkSlot(0, Items.MILK_BUCKET, 1);
            checkSlot(40, Items.OMINOUS_BOTTLE, 1);
        } else {
            give(36, Items.MILK_BUCKET, 1);
            give(45, Items.OMINOUS_BOTTLE, 2);
            switchMode(GameType.SURVIVAL, "Survival", true);
            send(server, new ServerboundUseItemPacket(InteractionHand.OFF_HAND, 92, 0, 0));
            checkFlags(3);
            checkBlockAck(92);
            check(next(ClientboundEntityEventPacket.class).getEventId() == 9, "bottle completion");
        }
        var badOmen = net.minecraft.world.effect.MobEffects.BAD_OMEN;
        if (!saved) checkBadOmen(true);
        if (saved) {
            send(server, new ServerboundUseItemPacket(InteractionHand.MAIN_HAND, 93, 0, 0));
            checkFlags(1);
            checkBlockAck(93);
            check(next(ClientboundEntityEventPacket.class).getEventId() == 9, "milk completion");
            checkSlot(0, Items.BUCKET, 1);
            var removal = next(ClientboundRemoveMobEffectPacket.class);
            check(removal.entityId() == entityId && removal.effect().equals(badOmen), "milk left Bad Omen active");
            checkFlags(0);
        } else {
            checkOmenSound(next(ClientboundSoundPacket.class), SoundEvents.APPLY_EFFECT_BAD_OMEN);
            var dispose = next(ClientboundSoundPacket.class);
            check(dispose.getSound().equals(SoundEvents.OMINOUS_BOTTLE_DISPOSE)
                && dispose.getSource() == SoundSource.PLAYERS && dispose.getPitch() == 1 && dispose.getVolume() == 1
                && new Vec3(dispose.getX(), dispose.getY(), dispose.getZ()).equals(SPAWN.add(0, 0.5, 0)), "bottle disposal");
            checkSlot(40, Items.OMINOUS_BOTTLE, 1);
            checkFlags(2);
            // Let the owner tick the new effect before closing this connection.
            long until = gameTime + 40;
            while (gameTime < until) next(ClientboundSetTimePacket.class);
        }
        checkQuiet(840);
    }

    private void drink(boolean restart) throws Exception {
        var teleport = restart ? join(SPAWN, GameType.SURVIVAL, GameType.CREATIVE) : join(SPAWN);
        initialView(false, () -> {
            if (restart) checkPotion(false);
        });
        accept(teleport);
        if (restart) {
            checkSlot(0, Items.GLASS_BOTTLE, 1);
            checkSlot(1, Items.MILK_BUCKET, 1);
            checkSlot(40, Items.GLASS_BOTTLE, 1);
            check(next(ClientboundSetHealthPacket.class).getHealth() == 18, "lost instant heal");
            send(server, new ServerboundSetCarriedItemPacket(1));
            send(server, new ServerboundUseItemPacket(InteractionHand.MAIN_HAND, 84, 0, 0));
            checkFlags(1);
            checkBlockAck(84);
            check(next(ClientboundEntityEventPacket.class).getEventId() == 9, "milk completion");
            checkSlot(1, Items.BUCKET, 1);
            var remove = next(ClientboundRemoveMobEffectPacket.class);
            check(remove.entityId() == entityId && remove.effect().equals(net.minecraft.world.effect.MobEffects.FIRE_RESISTANCE),
                "milk failed to clear fire resistance");
            checkFlags(0);
            checkQuiet(819);
            return;
        }
        check(next(ClientboundSetHealthPacket.class).getHealth() == 10, "initial damaged player");
        give(36, Items.POTION, 1, DataComponentPatch.builder()
            .set(DataComponents.POTION_CONTENTS, new PotionContents(Potions.FIRE_RESISTANCE)).build());
        give(37, Items.MILK_BUCKET, 1);
        give(45, Items.POTION, 1, DataComponentPatch.builder()
            .set(DataComponents.POTION_CONTENTS, new PotionContents(Potions.STRONG_HEALING)).build());
        switchMode(GameType.SURVIVAL, "Survival", true);
        send(server, new ServerboundUseItemPacket(InteractionHand.MAIN_HAND, 81, 0, 0));
        checkFlags(1);
        checkBlockAck(81);
        send(server, new ServerboundPlayerActionPacket(ServerboundPlayerActionPacket.Action.RELEASE_USE_ITEM,
            BlockPos.ZERO, Direction.DOWN, 0));
        checkFlags(0);
        send(server, new ServerboundUseItemPacket(InteractionHand.MAIN_HAND, 82, 0, 0));
        checkFlags(1);
        checkBlockAck(82);
        check(next(ClientboundEntityEventPacket.class).getEventId() == 9, "potion completion");
        checkPotion(true);
        checkSlot(0, Items.GLASS_BOTTLE, 1);
        checkFlags(0);
        send(server, new ServerboundUseItemPacket(InteractionHand.OFF_HAND, 83, 0, 0));
        checkFlags(3);
        checkBlockAck(83);
        check(next(ClientboundEntityEventPacket.class).getEventId() == 9, "offhand potion completion");
        checkSlot(40, Items.GLASS_BOTTLE, 1);
        checkFlags(2);
        check(next(ClientboundSetHealthPacket.class).getHealth() == 18, "instant health II");
        checkQuiet(820);
    }

    private void eat(boolean restart) throws Exception {
        var teleport = restart ? join(SPAWN, GameType.SURVIVAL, GameType.CREATIVE) : join(SPAWN);
        initialView(false);
        accept(teleport);
        if (restart) {
            checkSlot(0, Items.BREAD, 1);
            checkSlot(40, Items.BOWL, 1);
            checkFood(20, 13.2f);
            checkQuiet(818);
            return;
        }
        checkFood(10, 0);
        give(36, Items.BREAD, 2);
        give(45, Items.MUSHROOM_STEW, 1);
        switchMode(GameType.SURVIVAL, "Survival", true);

        send(server, new ServerboundUseItemPacket(InteractionHand.MAIN_HAND, 50, 0, 0));
        checkFlags(1);
        checkBlockAck(50);
        send(server, new ServerboundPlayerActionPacket(ServerboundPlayerActionPacket.Action.RELEASE_USE_ITEM,
            BlockPos.ZERO, Direction.DOWN, 0));
        checkFlags(0);
        send(server, new ServerboundUseItemPacket(InteractionHand.MAIN_HAND, 51, 0, 0));
        checkFlags(1);
        checkBlockAck(51);
        send(server, new ServerboundSetCarriedItemPacket(1));
        checkFlags(0);
        send(server, new ServerboundSetCarriedItemPacket(0));

        send(server, new ServerboundUseItemPacket(InteractionHand.MAIN_HAND, 52, 0, 0));
        checkFlags(1);
        checkBlockAck(52);
        check(next(ClientboundEntityEventPacket.class).getEventId() == 9, "bread completion");
        checkFood(15, 6);
        checkSlot(0, Items.BREAD, 1);
        checkFlags(0);
        checkFoodSounds(SoundEvents.GENERIC_EAT.value(), SPAWN);

        send(server, new ServerboundUseItemPacket(InteractionHand.OFF_HAND, 53, 0, 0));
        checkFlags(3);
        checkBlockAck(53);
        check(next(ClientboundEntityEventPacket.class).getEventId() == 9, "stew completion");
        checkFood(20, 13.2f);
        checkSlot(40, Items.BOWL, 1);
        checkFlags(2);
        checkFoodSounds(SoundEvents.GENERIC_EAT.value(), SPAWN);
        send(server, new ServerboundUseItemPacket(InteractionHand.MAIN_HAND, 54, 0, 0));
        checkBlockAck(54);
        checkQuiet(816);
    }

    void sprintAction(boolean sprinting) throws Exception {
        playerCommand(sprinting ? ServerboundPlayerCommandPacket.Action.START_SPRINTING
            : ServerboundPlayerCommandPacket.Action.STOP_SPRINTING);
    }

    void playerCommand(ServerboundPlayerCommandPacket.Action action) throws Exception {
        var buffer = new FriendlyByteBuf(Unpooled.buffer());
        try {
            buffer.writeVarInt(entityId);
            buffer.writeEnum(action);
            buffer.writeVarInt(0);
            send(server, ServerboundPlayerCommandPacket.STREAM_CODEC.decode(buffer));
        } finally {
            buffer.release();
        }
    }

    private void movementInputs() throws Exception {
        var teleport = join(SPAWN);
        initialView(false);
        checkFood(10, 0);
        accept(teleport);
        // Keep water and powder snow from changing the grass under the probe.
        hazardBlock(63, "stone", Blocks.STONE);
        switchMode(GameType.SURVIVAL, "Survival", true);
        var shift = new net.minecraft.world.entity.player.Input(false, false, false, false, false, true, false);
        send(server, new ServerboundPlayerInputPacket(shift));
        next(ClientboundSetEntityDataPacket.class);
        check(stance == net.minecraft.world.entity.Pose.CROUCHING && sharedFlags == 2, "crouch with shift");
        hazardBlock(65, "stone_slab[type=top]", Blocks.STONE_SLAB);
        send(server, new ServerboundPlayerInputPacket(net.minecraft.world.entity.player.Input.EMPTY));
        next(ClientboundSetEntityDataPacket.class);
        check(stance == net.minecraft.world.entity.Pose.CROUCHING && sharedFlags == 0, "ceiling keeps crouch");
        hazardBlock(65, "stone", Blocks.STONE);
        // The first suffocation check precedes Player.updatePlayerPose.
        hazardHit(net.minecraft.world.damagesource.DamageTypes.IN_WALL, 19);
        while (stance != net.minecraft.world.entity.Pose.SWIMMING) next(ClientboundSetEntityDataPacket.class);
        check(sharedFlags == 0, "crawl without swimming");
        hazardBlock(65, "air", Blocks.AIR);
        while (stance != net.minecraft.world.entity.Pose.STANDING) next(ClientboundSetEntityDataPacket.class);
        sprintAction(true);
        next(ClientboundSetEntityDataPacket.class);
        check(sharedFlags == 8, "sprint state");
        send(server, new ServerboundMovePlayerPacket.PosRot(SPAWN.add(1, 0, 0), 0, 0, true, false));
        send(server, new ServerboundMovePlayerPacket.PosRot(SPAWN, 0, 0, true, false));
        hazardBlock(64, "water", Blocks.WATER);
        hazardBlock(65, "water", Blocks.WATER);
        while (stance != net.minecraft.world.entity.Pose.SWIMMING) next(ClientboundSetEntityDataPacket.class);
        check(sharedFlags == 24, "swim while sprinting");
        sprintAction(false);
        while (stance != net.minecraft.world.entity.Pose.STANDING) next(ClientboundSetEntityDataPacket.class);
        check(sharedFlags == 0, "leave swim");
        hazardBlock(65, "air", Blocks.AIR);
        hazardBlock(64, "powder_snow", Blocks.POWDER_SNOW);
        hazardHit(net.minecraft.world.damagesource.DamageTypes.FREEZE, 18);
        check(frozenTicks == 140, "fully frozen");
        hazardBlock(64, "air", Blocks.AIR);
        while (frozenTicks > 0) next(ClientboundSetEntityDataPacket.class);
        check(airSupply == 300 && frozenTicks == 0, "recovered air and temperature");
        checkQuiet(1210);
    }

    void attributes(int defense, int toughness) throws Exception {
        var packet = next(ClientboundUpdateAttributesPacket.class);
        check(packet.getEntityId() == entityId && packet.getValues().size() == 2, "armor attribute update");
        var amounts = new HashMap<Object, Double>();
        for (var value : packet.getValues()) {
            check(value.base() == 0., "unexpected armor attribute base");
            amounts.put(value.attribute(), value.modifiers().stream().mapToDouble(m -> m.amount()).sum());
        }
        check(amounts.get(net.minecraft.world.entity.ai.attributes.Attributes.ARMOR) == defense
            && amounts.get(net.minecraft.world.entity.ai.attributes.Attributes.ARMOR_TOUGHNESS) == toughness, "armor amounts");
    }

    private void equip(InteractionHand hand, int sequence, SoundEvent expected) throws Exception {
        send(server, new ServerboundUseItemPacket(hand, sequence, 0, 0));
        var sound = next(ClientboundSoundPacket.class);
        check(sound.getSound().value() == expected && sound.getSource() == SoundSource.PLAYERS
            && sound.getPitch() == 1 && sound.getVolume() == 1
            && new Vec3(sound.getX(), sound.getY(), sound.getZ()).equals(SPAWN), "wrong equipment sound");
    }

    private void armor() throws Exception {
        var teleport = join(SPAWN);
        initialView(false);
        checkFood(10, 0);
        accept(teleport);
        var inventory = new HiddenInventory();
        give(45, Items.IRON_CHESTPLATE, 1);
        equip(InteractionHand.OFF_HAND, 75, SoundEvents.ARMOR_EQUIP_IRON.value());
        check(inventory.personalSlot(6).is(Items.IRON_CHESTPLATE), "creative equip");
        checkBlockAck(75);
        attributes(6, 0);
        // Creative kept the held stack. An identical swap is a no-op.
        send(server, new ServerboundUseItemPacket(InteractionHand.OFF_HAND, 76, 0, 0));
        checkBlockAck(76);
        give(45, Items.DIAMOND_CHESTPLATE, 1);
        var worn = Items.IRON_HELMET.getDefaultInstance().getMaxDamage() - 1;
        give(36, Items.IRON_HELMET, 1, DataComponentPatch.builder().set(DataComponents.DAMAGE, worn).build());
        command("gamerule keep_inventory true");
        check(next(ClientboundSystemChatPacket.class).content().getString().contains("keep_inventory"), "keep inventory");
        // Keep the damage source supported and prevent random cactus age
        // updates from interleaving with the armor and health packets.
        plotRule("random_tick_speed", "0");
        hazardBlock(63, "sand", Blocks.SAND);
        switchMode(GameType.SURVIVAL, "Survival", true);
        equip(InteractionHand.OFF_HAND, 77, SoundEvents.ARMOR_EQUIP_DIAMOND.value());
        check(inventory.personalSlot(6).is(Items.DIAMOND_CHESTPLATE)
            && inventory.personalSlot(45).is(Items.IRON_CHESTPLATE), "survival offhand swap");
        checkBlockAck(77);
        attributes(8, 2);
        equip(InteractionHand.MAIN_HAND, 78, SoundEvents.ARMOR_EQUIP_IRON.value());
        var helmet = inventory.personalSlot(5);
        check(helmet.is(Items.IRON_HELMET) && helmet.getDamageValue() == worn
            && inventory.personalSlot(36).isEmpty(), "survival damaged helmet equip");
        checkBlockAck(78);
        attributes(10, 2);
        hazardBlock(64, "cactus", Blocks.CACTUS);
        check(next(ClientboundEntityEventPacket.class).getEventId() == 49, "helmet break");
        var wornPlate = next(ClientboundSetPlayerInventoryPacket.class);
        check(wornPlate.slot() == 38 && wornPlate.contents().is(Items.DIAMOND_CHESTPLATE)
            && wornPlate.contents().getDamageValue() == 1, "chestplate wear");
        var broken = next(ClientboundSetPlayerInventoryPacket.class);
        check(broken.slot() == 39 && broken.contents().isEmpty(), "remove broken helmet");
        var hit = next(ClientboundDamageEventPacket.class);
        check(hit.sourceType().is(net.minecraft.world.damagesource.DamageTypes.CACTUS), "cactus hit");
        float expected = 20 - net.minecraft.world.damagesource.CombatRules.getDamageAfterAbsorb(null, 1,
            new net.minecraft.world.damagesource.DamageSource(hit.sourceType()), 10, 2);
        check(next(ClientboundSetHealthPacket.class).getHealth() == expected, "mitigation before helmet breaks");
        attributes(8, 2);
        hazardBlock(64, "air", Blocks.AIR);
        long until = gameTime + 40;
        while (gameTime < until) next(ClientboundSetTimePacket.class);
        command("tp ~ -130 ~");
        accept(checkPosition(new Vec3(40.5, -130, 40.5)));
        while (expected > 0) {
            var voidHit = next(ClientboundDamageEventPacket.class);
            check(voidHit.sourceType().is(net.minecraft.world.damagesource.DamageTypes.FELL_OUT_OF_WORLD), "void hit");
            expected = Math.max(0, expected - 4);
            if (expected == 0) check(deathScreen().contains(name), "void death");
            check(next(ClientboundSetHealthPacket.class).getHealth() == expected, "void should bypass armor");
        }
        var menu = respawn(new Vec3(40.5, -130, 40.5));
        check(menu.items().get(5).isEmpty() && menu.items().get(6).is(Items.DIAMOND_CHESTPLATE)
            && menu.items().get(6).getDamageValue() == 1 && menu.items().get(36).isEmpty()
            && menu.items().get(45).is(Items.IRON_CHESTPLATE), "keep_inventory after void death");
        attributes(8, 2);
        checkQuiet(1190);
    }

    private static void checkSpawnerTag(CompoundTag tag, String mob) {
        var expected = new CompoundTag();
        expected.putShort("Delay", (short)20);
        expected.putShort("MinSpawnDelay", Short.MAX_VALUE);
        expected.putShort("MaxSpawnDelay", Short.MAX_VALUE);
        expected.putInt("Paper.MinSpawnDelay", 40000);
        expected.putInt("Paper.MaxSpawnDelay", 50000);
        expected.putShort("SpawnCount", (short)4);
        expected.putShort("MaxNearbyEntities", (short)6);
        expected.putShort("RequiredPlayerRange", (short)1);
        expected.putShort("SpawnRange", (short)4);
        if (mob != null) {
            var spawn = new CompoundTag();
            var data = new CompoundTag();
            data.putString("id", mob);
            spawn.put("entity", data);
            expected.put("SpawnData", spawn);
        }
        check(expected.equals(tag), "incorrect spawner display tag " + tag);
    }

    private void checkEggUpdate(BlockPos pos, String mob, int sequence) throws Exception {
        checkUpdate(pos, Blocks.SPAWNER);
        checkSpawnerUpdate(pos, mob);
        var states = checkBlockAck(sequence);
        check(states.clicked().is(Blocks.SPAWNER) && states.adjacent().isAir(), "egg changed blocks");
    }

    private void checkSpawnerUpdate(BlockPos pos, String mob) throws Exception {
        var data = next(ClientboundBlockEntityDataPacket.class);
        check(data.getType() == BlockEntityTypes.MOB_SPAWNER && data.getPos().equals(pos), "wrong spawner update");
        checkSpawnerTag(data.getTag(), mob);
    }

    private void spawners(boolean restart) throws Exception {
        var first = new BlockPos(40, 64, 43);
        var second = new BlockPos(40, 64, 42);
        if (restart) {
            var teleport = join(SPAWN, GameType.SURVIVAL, GameType.CREATIVE);
            restoredSpawners = new HashMap<>(Map.of(first, "minecraft:cow", second, "minecraft:pig"));
            initialView(false);
            check(restoredSpawners.isEmpty(), "missing saved spawner tags");
            checkSlot(0, Items.COW_SPAWN_EGG, 2);
            checkSlot(1, Items.SPAWNER, 1);
            checkSlot(40, Items.PIG_SPAWN_EGG, 1);
            accept(teleport);
            checkQuiet(3201);
            return;
        }
        var teleport = join(SPAWN);
        initialView(false);
        accept(teleport);
        command("setblock 40 64 43 spawner");
        checkUpdate(first, Blocks.SPAWNER);
        checkSpawnerUpdate(first, null);
        message("Changed the block at 40, 64, 43");
        give(36, Items.COW_SPAWN_EGG, 2);
        give(37, Items.SPAWNER, 2);
        give(45, Items.PIG_SPAWN_EGG, 2);
        var top = new BlockHitResult(Vec3.atBottomCenterOf(first.above()), Direction.UP, first, false);
        send(server, new ServerboundUseItemOnPacket(InteractionHand.MAIN_HAND, top, 101));
        checkEggUpdate(first, "minecraft:cow", 101);

        switchMode(GameType.SURVIVAL, "Survival", true);
        send(server, new ServerboundSetCarriedItemPacket(1));
        var floor = new BlockHitResult(Vec3.atBottomCenterOf(second), Direction.UP, second.below(), false);
        send(server, new ServerboundUseItemOnPacket(InteractionHand.MAIN_HAND, floor, 102));
        checkUpdate(second, Blocks.SPAWNER);
        checkSpawnerUpdate(second, null);
        checkSlot(1, Items.SPAWNER, 1);
        checkBlockAck(102);

        var hit = new BlockHitResult(Vec3.atBottomCenterOf(second.above()), Direction.UP, second, false);
        command("gamerule spawner_blocks_work false");
        check(next(ClientboundSystemChatPacket.class).content().getString().contains("spawner_blocks_work"), "disable spawners");
        send(server, new ServerboundUseItemOnPacket(InteractionHand.OFF_HAND, hit, 103));
        var denied = next(ClientboundSystemChatPacket.class);
        check(!denied.overlay() && denied.content().equals(net.minecraft.network.chat.Component.translatable("advMode.notEnabled.spawner")),
            "missing disabled spawner message");
        var correction = next(ClientboundContainerSetSlotPacket.class);
        check(correction.getContainerId() == 0 && correction.getSlot() == 45
            && correction.getItem().is(Items.PIG_SPAWN_EGG) && correction.getItem().getCount() == 2, "denied egg consumed");
        checkBlockAck(103);
        command("gamerule spawner_blocks_work true");
        check(next(ClientboundSystemChatPacket.class).content().getString().contains("spawner_blocks_work"), "enable spawners");
        send(server, new ServerboundUseItemOnPacket(InteractionHand.OFF_HAND, hit, 104));
        var consumed = next(ClientboundContainerSetSlotPacket.class);
        check(consumed.getContainerId() == 0 && consumed.getSlot() == 45
            && consumed.getItem().is(Items.PIG_SPAWN_EGG) && consumed.getItem().getCount() == 1, "offhand egg was not consumed");
        checkEggUpdate(second, "minecraft:pig", 104);
        checkQuiet(3203);
    }

    private void mobs(boolean restart) throws Exception {
        var teleport = join(SPAWN);
        initialView(false);
        accept(teleport);
        if (!restart) {
            give(36, Items.PIG_SPAWN_EGG, 1);
            var pos = new BlockPos(40, 64, 42);
            var floor = new BlockHitResult(Vec3.atBottomCenterOf(pos), Direction.UP, pos.below(), false);
            send(server, new ServerboundUseItemOnPacket(InteractionHand.MAIN_HAND, floor, 100));
        }

        int pig = -1, chicken = -1;
        UUID pigUuid = null;
        boolean pigHealth = false, pigPosition = false, paired = false;
        boolean summoned = false, feedback = false, chickenHealth = false, hit = false, sound = false;
        boolean dead = false, death = false, poof = false, removed = false, meat = false, xp = false;
        var drops = new HashSet<Integer>();
        long chargedAt = -1;
        long deadline = System.nanoTime() + 30_000_000_000L;
        while (System.nanoTime() < deadline && !(restart ? paired : removed)) {
            var packet = receiveGameplay();
            if (packet instanceof ClientboundKeepAlivePacket ping) {
                send(server, new ServerboundKeepAlivePacket(ping.getId()));
            } else if (packet instanceof ClientboundAddEntityPacket entity) {
                if (entity.getType() == EntityTypes.PIG) {
                    check(pig < 0, "duplicate pig pairing");
                    pig = entity.getId();
                    pigUuid = entity.getUUID();
                    if (!restart) give(36, Items.DIAMOND_SWORD, 1);
                    // The pong follows the initial snapshot and the held-item change.
                    send(server, new ServerboundPingRequestPacket(3101));
                } else if (entity.getType() == EntityTypes.CHICKEN) {
                    check(!restart && summoned && chicken < 0, "unexpected chicken pairing");
                    chicken = entity.getId();
                    send(server, new ServerboundAttackPacket(chicken));
                } else if (entity.getType() == EntityTypes.ITEM) {
                    drops.add(entity.getId());
                } else if (entity.getType() == EntityTypes.EXPERIENCE_ORB) {
                    xp = true;
                }
            } else if (packet instanceof ClientboundEntityPositionSyncPacket pos && pos.id() == pig) {
                pigPosition = Double.isFinite(pos.position().endPosition().length());
            } else if (packet instanceof ClientboundPongResponsePacket pong && pong.time() == 3101) {
                check(pigHealth && pigPosition, "incomplete pig pairing");
                paired = true;
            } else if (packet instanceof ClientboundSetTimePacket time && paired && !summoned) {
                // Let the sword recharge on the server clock before summoning a moving target.
                if (chargedAt < 0) chargedAt = time.gameTime() + 20;
                if (time.gameTime() >= chargedAt) {
                    command("summon minecraft:chicken 41.5 64 41.5");
                    summoned = true;
                }
            } else if (packet instanceof ClientboundSystemChatPacket chat && summoned) {
                feedback |= chat.content().getContents() instanceof net.minecraft.network.chat.contents.TranslatableContents text
                    && text.getKey().equals("commands.summon.success");
            } else if (packet instanceof ClientboundDamageEventPacket damage && damage.entityId() == chicken) {
                hit = damage.sourceType().is(net.minecraft.world.damagesource.DamageTypes.PLAYER_ATTACK)
                    && damage.sourceCauseId() == entityId && damage.sourceDirectId() == entityId;
            } else if (packet instanceof ClientboundSetEntityDataPacket meta) {
                for (var field : meta.packedItems()) {
                    if (field.id() == 9 && field.value() instanceof Float hp) {
                        if (meta.id() == pig) pigHealth = hp == 10.0f;
                        if (meta.id() == chicken) {
                            chickenHealth |= hp == 4.0f;
                            dead |= hp == 0.0f;
                        }
                    }
                    if (drops.contains(meta.id()) && field.id() == 8 && field.value() instanceof ItemStack stack) {
                        meat |= stack.is(Items.CHICKEN) && stack.getCount() == 1;
                    }
                }
            } else if (packet instanceof ClientboundSoundPacket audio) {
                sound |= audio.getSound().value() == SoundEvents.PLAYER_ATTACK_STRONG;
            } else if (packet instanceof ClientboundEntityEventPacket event && chicken > 0) {
                death |= event.getEventId() == net.minecraft.world.entity.EntityEvent.DEATH;
                poof |= event.getEventId() == net.minecraft.world.entity.EntityEvent.POOF;
            } else if (packet instanceof ClientboundRemoveEntitiesPacket gone && gone.entityIds().contains(chicken)) {
                removed = true;
            }
        }
        check(paired && pigUuid != null, "missing pig");
        Bootstrap.realStdoutPrintln("TRACE mob pig " + pigUuid);
        if (!restart) {
            check(feedback && chickenHealth, "missing chicken summon feedback or initial health");
            check(hit && sound && dead && death, "missing attack, sound or death");
            check(meat && xp, "missing chicken drop or XP");
            check(poof && removed, "missing chicken death particles or removal");
        }
    }

    private void husbandry(boolean restart) throws Exception {
        var wool = net.minecraft.world.entity.animal.sheep.Sheep.class.getDeclaredField("DATA_WOOL_ID");
        wool.setAccessible(true);
        int woolId = ((net.minecraft.network.syncher.EntityDataAccessor<?>)wool.get(null)).id();
        int red = net.minecraft.world.item.DyeColor.RED.getId();
        var teleport = restart ? join(SPAWN, GameType.SURVIVAL, GameType.CREATIVE) : join(SPAWN);
        initialView(false);
        accept(teleport);
        if (!restart) {
            give(36, Items.SHEEP_SPAWN_EGG, 1);
            give(37, Items.DYE.red(), 2);
            give(38, Items.SHEARS, 1);
            give(45, Items.BUCKET, 1);
            switchMode(GameType.SURVIVAL, "Survival", true);
            var pos = new BlockPos(40, 64, 42);
            var floor = new BlockHitResult(Vec3.atBottomCenterOf(pos), Direction.UP, pos.below(), false);
            send(server, new ServerboundUseItemOnPacket(InteractionHand.MAIN_HAND, floor, 100));
        }

        int sheep = -1, cow = -1, drops = 0;
        UUID sheepUuid = null;
        var items = new HashSet<Integer>();
        var hit = new Vec3(0, 0.75, 0);
        boolean dyed = false, sheared = false, sound = false, swing = false;
        boolean eggUsed = false, dyeUsed = false, worn = false, milk = false;
        long shearAt = -1;
        long deadline = System.nanoTime() + 12_000_000_000L;
        while (System.nanoTime() < deadline) {
            var packet = receiveGameplay();
            if (packet instanceof ClientboundKeepAlivePacket ping) {
                send(server, new ServerboundKeepAlivePacket(ping.getId()));
            } else if (packet instanceof ClientboundAddEntityPacket spawn) {
                if (spawn.getType() == EntityTypes.SHEEP) {
                    check(sheep < 0, "duplicate sheep");
                    sheep = spawn.getId();
                    sheepUuid = spawn.getUUID();
                    if (!restart) {
                        send(server, new ServerboundSetCarriedItemPacket(1));
                        send(server, new ServerboundInteractPacket(sheep, InteractionHand.MAIN_HAND, hit, false));
                    }
                } else if (spawn.getType() == EntityTypes.COW) {
                    check(cow < 0, "duplicate cow");
                    cow = spawn.getId();
                    if (!restart) send(server, new ServerboundInteractPacket(cow, InteractionHand.OFF_HAND, hit, false));
                } else if (spawn.getType() == EntityTypes.ITEM) {
                    items.add(spawn.getId());
                }
            } else if (packet instanceof ClientboundSetTimePacket time && dyed && !sheared) {
                // Wait out the predicted dye swing before starting another main-hand swing.
                if (shearAt < 0) shearAt = time.gameTime() + 5;
                if (time.gameTime() >= shearAt) {
                    send(server, new ServerboundSetCarriedItemPacket(2));
                    send(server, new ServerboundInteractPacket(sheep, InteractionHand.MAIN_HAND, hit, false));
                    shearAt = Long.MAX_VALUE;
                }
            } else if (packet instanceof ClientboundSetEntityDataPacket meta) {
                for (var field : meta.packedItems()) {
                    if (meta.id() == sheep && field.id() == woolId && field.value() instanceof Byte flags) {
                        // Wait for the dye delta before shearing so both updates reach the peer.
                        if (!restart && flags == red && !dyed) {
                            dyed = true;
                        } else if (flags == (red | 16) && !sheared) {
                            sheared = true;
                            if (!restart) command("summon minecraft:cow 42.5 64 40.5");
                        }
                    }
                    if (!restart && field.id() == 8 && field.value() instanceof ItemStack stack && items.remove(meta.id())) {
                        check(stack.is(Items.WOOL.red()), "wrong shearing drop " + stack);
                        drops += stack.getCount();
                    }
                }
            } else if (packet instanceof ClientboundSetPlayerInventoryPacket slot) {
                var stack = slot.contents();
                if (slot.slot() == 0 && stack.isEmpty()) eggUsed = true;
                if (slot.slot() == 1) dyeUsed = stack.is(Items.DYE.red()) && stack.getCount() == 1;
                if (slot.slot() == 2) worn = stack.is(Items.SHEARS) && stack.getDamageValue() == 1;
                if (slot.slot() == 40) milk = stack.is(Items.MILK_BUCKET) && stack.getCount() == 1;
            } else if (!restart && packet instanceof ClientboundContainerSetSlotPacket slot
                    && slot.getContainerId() == 0 && slot.getSlot() == 36) {
                check(!eggUsed && slot.getItem().isEmpty(), "spawn egg was not consumed exactly once");
                eggUsed = true;
            } else if (packet instanceof ClientboundSoundPacket audio) {
                sound |= audio.getSound().value() == SoundEvents.SHEEP_SHEAR && audio.getSource() == SoundSource.PLAYERS;
            } else if (packet instanceof ClientboundSwingAnimationPacket action) {
                swing |= dyed && action.entityId() == entityId && action.hand() == InteractionHand.MAIN_HAND;
            }
            if (cow > 0 && sheared && dyeUsed && worn && milk
                && (restart || (eggUsed && dyed && sound && swing && drops > 0))) break;
        }
        check(sheepUuid != null && sheared && cow > 0, "missing red sheared sheep or cow");
        check(dyeUsed && worn && milk, "inventory dye=" + dyeUsed + " wear=" + worn + " milk=" + milk);
        if (!restart) {
            check(eggUsed && dyed && sound && swing, "egg=" + eggUsed + " dye=" + dyed + " sound=" + sound + " swing=" + swing);
            check(drops >= 1 && drops <= 3, "red wool count " + drops);
        }
        Bootstrap.realStdoutPrintln("TRACE mob sheep " + sheepUuid);
    }

    private void breeding(String visit) throws Exception {
        boolean restart = !visit.equals("breeding"), unlock = visit.equals("breedingLocked");
        var field = net.minecraft.world.entity.AgeableMob.class.getDeclaredField("DATA_BABY_ID");
        field.setAccessible(true);
        var baby = (net.minecraft.network.syncher.EntityDataAccessor<?>)field.get(null);
        var lockField = net.minecraft.world.entity.AgeableMob.class.getDeclaredField("AGE_LOCKED");
        lockField.setAccessible(true);
        var lock = (net.minecraft.network.syncher.EntityDataAccessor<?>)lockField.get(null);
        var teleport = restart ? join(SPAWN, GameType.SURVIVAL, GameType.CREATIVE) : join(SPAWN);
        initialView(false);
        accept(teleport);
        if (!restart) {
            give(36, Items.WHEAT, 4);
            give(37, Items.GOLDEN_DANDELION, 3);
            give(45, Items.BUCKET, 1);
            switchMode(GameType.SURVIVAL, "Survival", true);
            command("summon minecraft:cow 40 64 42");
            command("summon minecraft:cow 41 64 42");
        }

        var cows = new HashMap<Integer,UUID>();
        var paired = new HashSet<Integer>();
        var hearts = new ArrayList<Integer>();
        int calf = -1, wheat = restart ? -1 : 4;
        boolean bucket = false, fed = false, corrected = false, pending = false;
        boolean flowers = false, restoredLock = false, happy = false;
        long deadline = System.nanoTime() + 15_000_000_000L;
        while (System.nanoTime() < deadline) {
            var packet = receiveGameplay();
            if (packet instanceof ClientboundKeepAlivePacket ping) {
                send(server, new ServerboundKeepAlivePacket(ping.getId()));
            } else if (packet instanceof ClientboundAddEntityPacket spawn && spawn.getType() == EntityTypes.COW) {
                check(cows.put(spawn.getId(), spawn.getUUID()) == null && cows.size() <= 3, "duplicate cow");
            } else if (packet instanceof ClientboundSetEntityDataPacket meta && cows.containsKey(meta.id())) {
                for (var value : meta.packedItems()) {
                    if (value.id() == baby.id()) {
                        check(value.serializer() == baby.serializer() && Boolean.TRUE.equals(value.value())
                            && calf < 0 && !paired.contains(meta.id()), "invalid calf pairing metadata");
                        calf = meta.id();
                    } else if (value.id() == lock.id()) {
                        check(unlock && !restoredLock && meta.id() == calf && !paired.contains(calf)
                            && value.serializer() == lock.serializer() && Boolean.TRUE.equals(value.value()), "wrong restored lock");
                        restoredLock = true;
                    }
                }
            } else if (packet instanceof ClientboundEntityPositionSyncPacket pos && cows.containsKey(pos.id())) {
                if (paired.add(pos.id()) && !restart && paired.size() <= 2) {
                    check(calf < 0, "summon produced a calf");
                    send(server, new ServerboundInteractPacket(pos.id(), InteractionHand.MAIN_HAND, new Vec3(0, .7, 0), false));
                }
            } else if (packet instanceof ClientboundEntityEventPacket event
                    && event.getEventId() == net.minecraft.world.entity.EntityEvent.IN_LOVE_HEARTS) {
                int id = eventTarget(event);
                check(!restart && paired.contains(id) && id != calf && hearts.size() < 3, "unexpected heart event " + id);
                hearts.add(id);
            } else if (packet instanceof ClientboundSetPlayerInventoryPacket slot) {
                if (slot.slot() == 0) {
                    int expected = wheat < 0 ? (unlock ? 1 : 2) : wheat - 1;
                    wheat = slot.contents().getCount();
                    check(slot.contents().is(Items.WHEAT) && wheat == expected, "wrong wheat count " + wheat);
                } else if (slot.slot() == 1) {
                    check(slot.contents().is(Items.GOLDEN_DANDELION) && slot.contents().getCount() == (unlock ? 2 : 3),
                        "wrong golden dandelion count");
                    flowers = true;
                } else if (slot.slot() == 40) {
                    check(slot.contents().is(Items.BUCKET) && slot.contents().getCount() == 1, "calf produced milk");
                    bucket = true;
                }
            } else if (packet instanceof ClientboundContainerSetSlotPacket slot) {
                check(fed && !corrected && slot.getContainerId() == 0 && slot.getSlot() == 45
                    && slot.getItem().is(Items.BUCKET) && slot.getItem().getCount() == 1, "wrong bucket correction");
                corrected = true;
            } else if (packet instanceof ClientboundLevelParticlesPacket fx && fx.particle() == ParticleTypes.HAPPY_VILLAGER) {
                check(fed && fx.count() == 1, "unexpected feeding particle");
                happy = true;
            } else if (packet instanceof ClientboundPongResponsePacket pong && pong.time() == 3401) {
                check(pending && wheat == (restart ? 1 : 2), "missing feed update");
                if (restart) toggleCalf(calf, lock, unlock);
                Bootstrap.realStdoutPrintln("TRACE mob calf " + cows.get(calf));
                return;
            }
            if (paired.size() != 3 || calf < 0 || pending) continue;
            if (restart && !unlock && !fed && bucket && wheat == 2) {
                fed = true;
                var hit = new Vec3(0, .35, 0);
                send(server, new ServerboundInteractPacket(calf, InteractionHand.MAIN_HAND, hit, false));
                send(server, new ServerboundInteractPacket(calf, InteractionHand.OFF_HAND, hit, false));
            }
            if (restart ? flowers && bucket && wheat == 1 && (unlock ? restoredLock : corrected && happy)
                    : hearts.size() == 3 && wheat == 2) {
                // Two distinct parents fall in love. One signals the birth.
                if (!restart) check(!hearts.get(0).equals(hearts.get(1)), "missing second parent hearts");
                send(server, new ServerboundPingRequestPacket(3401));
                pending = true;
            }
        }
        throw new AssertionError("cow pairing " + paired + " calf=" + calf + " hearts=" + hearts
            + " wheat=" + wheat + " bucket=" + bucket + " corrected=" + corrected + " lock=" + restoredLock + " happy=" + happy);
    }

    private void toggleCalf(int calf, net.minecraft.network.syncher.EntityDataAccessor<?> lock, boolean unlock) throws Exception {
        int remaining = unlock ? 1 : 2;
        send(server, new ServerboundSetCarriedItemPacket(1));
        var use = new ServerboundInteractPacket(calf, InteractionHand.MAIN_HAND, new Vec3(0, .35, 0), false);
        send(server, use);
        send(server, use); // Rejected during the forty-tick cooldown.
        send(server, new ServerboundSetCarriedItemPacket(0));
        send(server, new ServerboundPingRequestPacket(3402));
        boolean debited = false, corrected = false, sound = false, metadata = false, particle = false, pong = false;
        long deadline = System.nanoTime() + 6_000_000_000L;
        while (System.nanoTime() < deadline) {
            var packet = receiveGameplay();
            if (packet instanceof ClientboundKeepAlivePacket ping) {
                send(server, new ServerboundKeepAlivePacket(ping.getId()));
            } else if (packet instanceof ClientboundSetPlayerInventoryPacket slot && slot.slot() == 1) {
                check(sound && !debited && slot.contents().is(Items.GOLDEN_DANDELION)
                    && slot.contents().getCount() == remaining, "wrong flower debit");
                debited = true;
            } else if (packet instanceof ClientboundContainerSetSlotPacket slot) {
                check(debited && !corrected && slot.getContainerId() == 0 && slot.getSlot() == 37
                    && slot.getItem().is(Items.GOLDEN_DANDELION) && slot.getItem().getCount() == remaining, "wrong cooldown correction");
                corrected = true;
            } else if (packet instanceof ClientboundSoundPacket audio
                    && (audio.getSound().value() == SoundEvents.GOLDEN_DANDELION_USE
                        || audio.getSound().value() == SoundEvents.GOLDEN_DANDELION_UNUSE)) {
                check(!sound && audio.getSound().value() == (unlock ? SoundEvents.GOLDEN_DANDELION_UNUSE : SoundEvents.GOLDEN_DANDELION_USE)
                    && audio.getSource() == SoundSource.PLAYERS && audio.getVolume() == 1 && audio.getPitch() == 1,
                    "wrong age lock sound");
                sound = true;
            } else if (packet instanceof ClientboundSetEntityDataPacket meta && meta.id() == calf) {
                for (var value : meta.packedItems()) if (value.id() == lock.id()) {
                    check(!metadata && value.serializer() == lock.serializer() && Boolean.valueOf(!unlock).equals(value.value()),
                        "wrong lock metadata");
                    metadata = true;
                }
            } else if (packet instanceof ClientboundLevelParticlesPacket fx
                    && (fx.particle() == ParticleTypes.PAUSE_MOB_GROWTH || fx.particle() == ParticleTypes.RESET_MOB_GROWTH)) {
                check(fx.particle() == (unlock ? ParticleTypes.RESET_MOB_GROWTH : ParticleTypes.PAUSE_MOB_GROWTH)
                    && fx.count() == 1 && fx.xDist() == 0 && fx.yDist() == 0 && fx.zDist() == 0, "wrong age particle");
                particle = true;
            } else if (packet instanceof ClientboundPongResponsePacket ack && ack.time() == 3402) {
                pong = true;
            }
            if (corrected && metadata && particle && pong) return;
        }
        throw new AssertionError("age lock update sound=" + sound + " debit=" + debited + " corrected=" + corrected
            + " metadata=" + metadata + " particle=" + particle);
    }

    // The inventory change, effects and block broadcast may be interleaved.
    // Finish each use only after both actor corrections and its own ack.
    private BlockState farmUse(int sequence, int slot, Item item, int remaining) throws Exception {
        return farmUse(sequence, slot, item, remaining, PLACED);
    }

    // Expected is the hoe's damage or the remaining stack size.
    private BlockState farmUse(int sequence, int slot, Item item, int expected, BlockPos crop) throws Exception {
        return farmUse(sequence, slot, item, expected, crop, Direction.UP);
    }

    private BlockState farmUse(int sequence, int slot, Item item, int expected, BlockPos crop, Direction face) throws Exception {
        boolean hoe = item == Items.IRON_HOE, meal = item == Items.BONE_MEAL, picking = item == Items.AIR;
        boolean planting = !hoe && !meal && !picking;
        var target = livePlot == null ? null : livePlot.get(crop);
        boolean tracked = item == Items.BAMBOO || meal && target != null && (target.getBlock() instanceof SaplingBlock
            || target.is(Blocks.BAMBOO_SAPLING) || target.is(Blocks.BAMBOO));
        var hand = slot == 40 ? InteractionHand.OFF_HAND : InteractionHand.MAIN_HAND;
        var clicked = meal || picking ? crop : crop.relative(face.getOpposite());
        var hit = new BlockHitResult(Vec3.atCenterOf(clicked).relative(face, 0.5), face, clicked, false);
        send(server, new ServerboundUseItemOnPacket(hand, hit, sequence));
        var blocks = new ArrayList<ClientboundBlockUpdatePacket>();
        boolean spent = false, growth = false, picked = false, berries = false, acked = false;
        int drop = -1;
        for (int i = 0; i < (tracked ? livePlot.size() + 64 : 64); ++i) {
            var packet = receiveGameplay();
            if (heldSpeed(packet)) {
                var speed = (ClientboundUpdateAttributesPacket)packet;
                var mods = speed.getValues().getFirst().modifiers();
                check(speed.getEntityId() == entityId && (mods.isEmpty()
                    || mods.iterator().next().amount() == -1.), "wrong iron hoe speed " + mods);
                continue;
            }
            if (packet instanceof ClientboundKeepAlivePacket ping) {
                send(server, new ServerboundKeepAlivePacket(ping.getId()));
            } else if (packet instanceof ClientboundLightUpdatePacket light) {
                checkLight(light.lightData());
            } else if (packet instanceof ClientboundBlockUpdatePacket change) {
                blocks.add(change);
            } else if (packet instanceof ClientboundSetPlayerInventoryPacket update) {
                var stack = update.contents();
                check(!picking && !spent && update.slot() == slot && stack.is(item)
                    && (hoe ? stack.getCount() == 1 && stack.getDamageValue() == expected : stack.getCount() == expected),
                    "incorrect farm inventory " + update);
                spent = true;
            } else if (packet instanceof ClientboundLevelEventPacket event) {
                check(meal && !growth && event.getType() == 1505 && event.getPos().equals(crop)
                    && event.getData() == 15 && !event.isGlobalEvent(), "incorrect bone meal event");
                growth = true;
            } else if (packet instanceof ClientboundSoundPacket sound) {
                check(sound.getSource() == SoundSource.BLOCKS, "unexpected farming sound category");
                if (picking) {
                    check(!picked && sound.getSound().value() == SoundEvents.SWEET_BERRY_BUSH_PICK_BERRIES
                        && sound.getVolume() == 1 && sound.getPitch() >= 0.8F && sound.getPitch() <= 1.2F,
                        "incorrect berry pick sound");
                    picked = true;
                } else check(!meal && item != Items.SWEET_BERRIES && sound.getSound().value()
                    == (planting ? SoundEvents.CROP_PLANTED : SoundEvents.HOE_TILL), "unexpected farming sound");
            } else if (picking && packet instanceof ClientboundAddEntityPacket spawn) {
                check(drop < 0 && spawn.getType() == EntityTypes.ITEM, "unexpected berry drop");
                drop = spawn.getId();
            } else if (picking && packet instanceof ClientboundSetEntityDataPacket meta) {
                check(!berries && drop >= 0 && meta.id() == drop && meta.packedItems().size() == 1
                    && meta.packedItems().getFirst().id() == 8 && meta.packedItems().getFirst().value() instanceof ItemStack stack
                    && stack.is(Items.SWEET_BERRIES) && stack.getCount() >= 1 && stack.getCount() <= 2, "wrong berry yield");
                berries = true;
            } else if (picking && packet instanceof ClientboundEntityPositionSyncPacket sync) {
                check(sync.id() == drop, "unexpected berry position sync");
            } else if (packet instanceof ClientboundSwingAnimationPacket swing) {
                check(swing.entityId() == entityId && swing.hand() == hand, "wrong farming swing");
            } else if (packet instanceof ClientboundBlockChangedAckPacket ack) {
                check(!acked && ack.sequence() == sequence && spent == !picking && growth == meal
                    && (tracked ? blocks.size() >= 2 : blocks.size() == 3),
                    "incomplete farm use " + sequence + " updates=" + blocks + " spent=" + spent + " growth=" + growth);
                pendingUse = null;
                acked = true;
                if (tracked) {
                    // Separate a whole tree or stalk column from the two actor corrections.
                    var adjacent = blocks.removeLast();
                    var base = blocks.removeLast();
                    for (var change : blocks)
                        check(livePlot.replace(change.getPos(), change.getBlockState()) != null,
                            "edit outside plot " + change.getPos());
                    var neighbor = clicked.relative(face);
                    check(base.getPos().equals(clicked) && base.getBlockState() == livePlot.get(clicked)
                        && adjacent.getPos().equals(neighbor) && adjacent.getBlockState() == livePlot.get(neighbor),
                        "farm corrections disagree with visible edits");
                    return livePlot.get(crop);
                }
                var edited = blocks.getFirst();
                var soil = item == Items.SWEET_BERRIES || item instanceof BlockItem block && block.getBlock() instanceof SaplingBlock
                    ? Blocks.GRASS_BLOCK : Blocks.FARMLAND;
                check(edited.getPos().equals(planting ? clicked.above() : clicked)
                    && blocks.get(1).getPos().equals(clicked) && blocks.get(2).getPos().equals(clicked.above())
                    && blocks.get(planting ? 2 : 1).getBlockState() == edited.getBlockState()
                    && (planting ? blocks.get(1).getBlockState().is(soil) : blocks.get(2).getBlockState().isAir()),
                    "wrong farming correction " + sequence);
            } else check(packet instanceof ClientboundSetTimePacket || packet instanceof ClientboundPlayerInfoUpdatePacket,
                "unexpected farming packet " + packet.type());
            if (acked && (!picking || picked && berries)) return blocks.getFirst().getBlockState();
        }
        throw new AssertionError("incomplete farm use " + sequence + " ack=" + acked + " sound=" + picked + " berries=" + berries);
    }

    private void plotBlock(BlockPos pos, String state) throws Exception {
        command("setblock " + pos.getX() + " " + pos.getY() + " " + pos.getZ() + " " + state);
        message("Changed the block at " + pos.toShortString());
    }

    private void plotRule(String key, String value) throws Exception {
        command("gamerule " + key + " " + value);
        check(next(ClientboundSystemChatPacket.class).content().getString().contains(key), "failed to set " + key);
    }

    // One tick can publish several changes. Wait for the stable result
    // using server clock updates as bounded barriers.
    private void awaitPlot(Map<BlockPos,BlockState> expected) throws Exception {
        for (int i = 0; i < 20 && !livePlot.entrySet().containsAll(expected.entrySet()); ++i) {
            next(ClientboundSetTimePacket.class);
        }
        check(livePlot.entrySet().containsAll(expected.entrySet()), "expected " + expected + ", received " + livePlot);
    }

    private void bamboo(boolean restart) throws Exception {
        var root = new BlockPos(40, 64, 42);
        var other = root.east();
        var shoot = Blocks.BAMBOO_SAPLING.defaultBlockState();
        var stalk = Blocks.BAMBOO.defaultBlockState();
        var tip = stalk.setValue(BlockStateProperties.BAMBOO_LEAVES, BambooLeaves.SMALL);
        livePlot = new HashMap<>();
        for (var pos : BlockPos.betweenClosed(root.below(), other.above(3))) livePlot.put(pos.immutable(), null);
        var teleport = restart ? join(SPAWN, GameType.SURVIVAL, GameType.CREATIVE) : join(SPAWN);
        initialView(false);
        accept(teleport);
        if (restart) {
            checkSlot(0, Items.BAMBOO, 1);
            checkSlot(40, Items.BONE_MEAL, 1);
        } else {
            plotRule("random_tick_speed", "0");
            plotBlock(other.below(), "gravel");
            give(36, Items.BAMBOO, 5);
            give(45, Items.BONE_MEAL, 2);
            switchMode(GameType.SURVIVAL, "Survival", true);
            check(farmUse(181, 0, Items.BAMBOO, 4, root) == shoot, "missing grass shoot");
            check(farmUse(182, 0, Items.BAMBOO, 3, other, Direction.EAST) == shoot, "side click over gravel");
            check(farmUse(183, 0, Items.BAMBOO, 2, root.above()) == stalk && livePlot.get(root) == stalk,
                "stacking did not convert the shoot");
            check(farmUse(184, 0, Items.BAMBOO, 1, root.above(2)) == stalk, "missing upper stalk");
            check(farmUse(185, 40, Items.BONE_MEAL, 1, other) == stalk, "bone meal did not convert the shoot");
        }
        checkQuiet(3680);
        check(livePlot.get(root.below()).is(Blocks.GRASS_BLOCK) && livePlot.get(other.below()).is(Blocks.GRAVEL)
            && livePlot.get(root) == stalk && livePlot.get(root.above()) == stalk && livePlot.get(root.above(2)) == stalk
            && livePlot.get(root.above(3)).isAir() && livePlot.get(other) == stalk && livePlot.get(other.above()) == tip
            && livePlot.get(other.above(2)).isAir(), "wrong bamboo columns " + livePlot);
    }

    private void saplings(String visit) throws Exception {
        boolean restart = visit.endsWith("Saved"), jungle = visit.startsWith("jungle"), square = !visit.startsWith("birch");
        var root = new BlockPos(47, 64, square ? 47 : 40);
        var player = square ? new Vec3(45.5, 64, 46.5) : new Vec3(44.5, 64, 40.5);
        var sapling = jungle ? Blocks.JUNGLE_SAPLING : square ? Blocks.PALE_OAK_SAPLING : Blocks.BIRCH_SAPLING;
        var item = sapling.asItem();
        var planted = sapling.defaultBlockState();
        var log = (jungle ? Blocks.JUNGLE_LOG : square ? Blocks.PALE_OAK_LOG : Blocks.BIRCH_LOG).defaultBlockState();
        var roots = square ? List.of(root, root.east(), root.south(), root.south().east()) : List.of(root);
        var trigger = roots.getLast();
        livePlot = new HashMap<>();
        // Mega jungle branches end at offsets -2..5, plus three leaves and a vine.
        var min = jungle ? root.offset(-6, -1, -6) : square ? root.offset(-5, -1, -5) : root.offset(-2, -1, -2);
        var max = jungle ? root.offset(9, 31, 9) : square ? root.offset(6, 10, 6) : root.offset(2, 8, 2);
        for (var pos : BlockPos.betweenClosed(min, max))
            livePlot.put(pos.immutable(), null);
        var teleport = restart ? join(player, GameType.SURVIVAL, GameType.CREATIVE) : join(SPAWN);
        initialView(false);
        accept(teleport);
        int meals = 64;
        if (restart) {
            check(initialSlot == 1, "lost selected bone meal");
            checkSlot(0, item, 1);
            var stack = next(ClientboundSetPlayerInventoryPacket.class);
            check(stack.slot() == 1 && stack.contents().is(Items.BONE_MEAL), "lost saved bone meal");
            meals = stack.contents().getCount();
        } else {
            plotRule("random_tick_speed", "0");
            for (var entry : livePlot.entrySet())
                check(entry.getValue().is(entry.getKey().getY() == 63 ? Blocks.GRASS_BLOCK : Blocks.AIR),
                    "obstructed sapling plot " + entry);
            send(server, new ServerboundMovePlayerPacket.PosRot(player, 0, 0, true, false));
            int remaining = roots.size() + 1;
            give(36, item, remaining);
            give(37, Items.BONE_MEAL, meals);
            switchMode(GameType.SURVIVAL, "Survival", true);
            int sequence = 150;
            for (var pos : roots) {
                check(farmUse(++sequence, 0, item, --remaining, pos) == planted, "expected stage-zero sapling at " + pos);
                livePlot.put(pos, planted);
            }
            send(server, new ServerboundSetCarriedItemPacket(1));
            for (var expected : List.of(planted.setValue(BlockStateProperties.STAGE, 1), log)) {
                var previous = livePlot.get(trigger);
                do {
                    check(meals > 1, "sapling did not advance past " + previous);
                    farmUse(++sequence, 1, Items.BONE_MEAL, --meals, trigger);
                } while (livePlot.get(trigger) == previous);
                for (var pos : roots) {
                    var state = pos.equals(trigger) || expected == log ? expected : planted;
                    check(livePlot.get(pos) == state, "expected " + state + " at " + pos + " got " + livePlot.get(pos));
                }
            }
        }
        if (square) {
            checkQuiet(3602);
            for (var pos : roots) {
                check(livePlot.get(pos.below()).is(Blocks.DIRT), "missing tree soil at " + pos);
                for (int y = 0; y < (jungle ? 9 : 3); ++y)
                    check(livePlot.get(pos.above(y)) == log, "missing trunk at " + pos.above(y));
            }
            var leaves = jungle ? Blocks.JUNGLE_LEAVES : Blocks.PALE_OAK_LEAVES;
            if (jungle) {
                int height = 0;
                while (livePlot.get(root.above(height)) == log) ++height;
                check(height >= 10 && height <= 31 && livePlot.get(root.above(height)).is(leaves),
                    "wrong mega jungle crown at height " + height);
            }
            var vine = Blocks.VINE.defaultBlockState();
            var faces = Map.of(vine.setValue(VineBlock.NORTH, true), 'N', vine.setValue(VineBlock.EAST, true), 'E',
                vine.setValue(VineBlock.SOUTH, true), 'S', vine.setValue(VineBlock.WEST, true), 'W');
            // Encode air runs as counts. Keep every log, leaf and vine face in
            // traversal order, ignoring only transient leaf distances.
            var shape = new StringBuilder();
            int air = 0, vines = 0;
            for (var pos : BlockPos.betweenClosed(min.above(), max)) {
                var state = livePlot.get(pos);
                if (state.isAir()) {
                    ++air;
                    continue;
                }
                if (air > 0) shape.append(air);
                air = 0;
                if (state == log) shape.append('L');
                else if (jungle && faces.containsKey(state)) {
                    shape.append(faces.get(state));
                    ++vines;
                } else {
                    check(state.is(leaves) && !state.getValue(BlockStateProperties.PERSISTENT)
                        && !state.getValue(BlockStateProperties.WATERLOGGED), "unexpected tree block " + pos + " " + state);
                    shape.append('F');
                }
            }
            check(shape.indexOf("F") >= 0 && (!jungle || vines > 0), "missing foliage or vines");
            Bootstrap.realStdoutPrintln("TRACE " + (jungle ? "jungle" : "paleOak") + " " + meals + " " + shape);
            return;
        }
        int height = 0;
        while (height < 8 && livePlot.get(root.above(height)) == Blocks.BIRCH_LOG.defaultBlockState()) ++height;
        check(height >= 5 && height <= 7 && livePlot.get(root.below()).is(Blocks.DIRT), "wrong birch trunk or soil");
        // StraightTrunkPlacer and BlobFoliagePlacer leave only the twelve lower corners random.
        int corners = 0;
        var settled = new HashMap<BlockPos,BlockState>();
        for (int y = 0; y <= 8; ++y) {
            int radius = y >= height - 1 ? 1 : 2;
            for (int x = -2; x <= 2; ++x) for (int z = -2; z <= 2; ++z) {
                var pos = root.offset(x, y, z);
                var state = livePlot.get(pos);
                int dx = Math.abs(x), dz = Math.abs(z);
                if (dx + dz == 0 && y < height) continue;
                boolean leaf = y >= height - 3 && y <= height && dx <= radius && dz <= radius;
                if (leaf && dx == radius && dz == radius) {
                    leaf = y < height && !state.isAir();
                    if (y < height) corners = corners * 2 + (leaf ? 1 : 0);
                }
                var expected = leaf ? Blocks.BIRCH_LEAVES.defaultBlockState()
                    .setValue(BlockStateProperties.DISTANCE, dx + dz + (y == height ? 1 : 0)) : Blocks.AIR.defaultBlockState();
                // TreeFeature.updateLeaves may queue one leaf at multiple distances.
                // Shape updates schedule LeavesBlock.tick even with random ticks off.
                settled.put(pos, expected);
                if (!restart && leaf && state.is(Blocks.BIRCH_LEAVES)) {
                    int distance = state.getValue(BlockStateProperties.DISTANCE);
                    check(distance >= expected.getValue(BlockStateProperties.DISTANCE) && distance < 7
                        && state == expected.setValue(BlockStateProperties.DISTANCE, distance),
                        "invalid generated birch leaf at " + pos + " got " + state);
                } else check(state == expected, "birch at " + pos + " expected " + expected + " got " + state);
            }
        }
        if (!restart) awaitPlot(settled);
        checkQuiet(3600);
        check(livePlot.entrySet().containsAll(settled.entrySet()), "birch changed after settling");
        Bootstrap.realStdoutPrintln("TRACE birch " + meals + " " + height + " " + corners);
    }

    private void leaves(boolean restart) throws Exception {
        var log = TARGET.above();
        var placed = PLACED.south();
        var stone = PLACED.east();
        var glass = PLACED.west();
        var natural = Blocks.OAK_LEAVES.defaultBlockState();
        var persistent = natural.setValue(BlockStateProperties.PERSISTENT, true);
        var grass = Blocks.GRASS_BLOCK.defaultBlockState();
        var saved = Map.of(log, Blocks.AIR.defaultBlockState(), PLACED, Blocks.AIR.defaultBlockState(),
            placed, persistent, stone, Blocks.STONE.defaultBlockState(), stone.below(), Blocks.DIRT.defaultBlockState(),
            glass, Blocks.GLASS.defaultBlockState(), glass.below(), grass);
        livePlot = new HashMap<>();
        for (var pos : saved.keySet()) livePlot.put(pos, null);
        var teleport = join(SPAWN);
        initialView(false);
        if (restart) {
            check(livePlot.equals(saved), "wrong saved leaf plot " + livePlot);
            checkSlot(0, Items.OAK_LEAVES, 2);
        }
        accept(teleport);
        if (restart) {
            checkQuiet(3400);
            check(livePlot.equals(saved), "leaf plot changed after reload " + livePlot);
            return;
        }
        plotRule("random_tick_speed", "0");
        plotRule("block_drops", "false");
        plotBlock(stone, "stone");
        plotBlock(glass, "glass");
        plotBlock(PLACED, "oak_leaves[distance=7,persistent=false]");
        check(livePlot.get(PLACED) == natural, "missing natural leaves");
        plotBlock(log, "oak_log");
        awaitPlot(Map.of(log, Blocks.OAK_LOG.defaultBlockState(), PLACED, natural.setValue(BlockStateProperties.DISTANCE, 1)));

        give(36, Items.OAK_LEAVES, 2);
        var hit = new BlockHitResult(Vec3.atBottomCenterOf(placed), Direction.UP, placed.below(), false);
        send(server, new ServerboundUseItemOnPacket(InteractionHand.MAIN_HAND, hit, 131));
        checkUpdate(placed, Blocks.OAK_LEAVES);
        var correction = checkBlockAck(131);
        check(correction.clicked() == grass && correction.adjacent() == persistent.setValue(BlockStateProperties.DISTANCE, 2),
            "player leaves did not inherit support through the natural leaf " + correction);
        send(server, new ServerboundPlayerActionPacket(ServerboundPlayerActionPacket.Action.START_DESTROY_BLOCK,
            log, Direction.UP, 132));
        checkBlockAck(132);
        awaitPlot(Map.of(log, Blocks.AIR.defaultBlockState(), PLACED, natural, placed, persistent,
            stone.below(), grass, glass.below(), grass));
        plotRule("random_tick_speed", "4096");
        awaitPlot(saved);
        plotRule("random_tick_speed", "0");
        checkQuiet(3402);
        check(livePlot.equals(saved), "persistent leaves or glass-covered grass decayed " + livePlot);
    }

    private void placeSnow(BlockPos pos, int layers, int sequence) throws Exception {
        var clicked = layers == 1 ? pos.below() : pos;
        var hit = new BlockHitResult(Vec3.atBottomCenterOf(pos).add(0, (layers - 1) / 8.0, 0), Direction.UP, clicked, false);
        send(server, new ServerboundUseItemOnPacket(InteractionHand.MAIN_HAND, hit, sequence));
        var expected = Blocks.SNOW.defaultBlockState().setValue(BlockStateProperties.LAYERS, layers);
        var change = next(ClientboundBlockUpdatePacket.class);
        check(change.getPos().equals(pos) && change.getBlockState() == expected, "wrong snow layer update " + change);
        var correction = checkBlockAck(sequence);
        check(correction.clicked() == (layers == 1 ? Blocks.STONE.defaultBlockState() : expected)
            && correction.adjacent() == (layers == 1 ? expected : Blocks.AIR.defaultBlockState()),
            "wrong snow placement corrections " + correction);
    }

    private void snow(boolean restart) throws Exception {
        var loose = PLACED.south();
        var lamp = PLACED.east();
        // Ice replaces the surface beneath the lamp, enclosing the resulting
        // water source. The controls see daylight but much less block light.
        var ice = lamp.below();
        var control = PLACED.west(5);
        var otherIce = control.west().below();
        var air = Blocks.AIR.defaultBlockState();
        var snowy = Blocks.GRASS_BLOCK.defaultBlockState().setValue(BlockStateProperties.SNOWY, true);
        var saved = Map.of(PLACED, air, PLACED.below(), Blocks.STONE.defaultBlockState(),
            loose, air, loose.below(), air, lamp, Blocks.GLOWSTONE.defaultBlockState(),
            ice, Blocks.WATER.defaultBlockState(), control, Blocks.SNOW.defaultBlockState(),
            control.below(), snowy, otherIce, Blocks.ICE.defaultBlockState());
        livePlot = new HashMap<>();
        for (var pos : saved.keySet()) livePlot.put(pos, null);
        var teleport = join(SPAWN);
        initialView(false);
        if (restart) {
            check(livePlot.equals(saved), "wrong saved snow plot " + livePlot);
            checkSlot(0, Items.SNOW, 4);
        }
        accept(teleport);
        if (!restart) {
            plotRule("random_tick_speed", "0");
            plotRule("block_drops", "false");
            plotBlock(PLACED.below(), "stone");
            plotBlock(loose.below(), "stone");
            plotBlock(ice, "ice");
            plotBlock(otherIce, "ice");
            plotBlock(control, "snow");
            awaitPlot(Map.of(control.below(), snowy));
            give(36, Items.SNOW, 4);
            placeSnow(PLACED, 1, 141);
            placeSnow(PLACED, 2, 142);
            placeSnow(loose, 1, 143);
            unsupportedSnow = loose;
            send(server, new ServerboundPlayerActionPacket(ServerboundPlayerActionPacket.Action.START_DESTROY_BLOCK,
                loose.below(), Direction.UP, 144));
            checkBlockAck(144);
            awaitPlot(Map.of(loose, air, loose.below(), air));
            plotBlock(lamp, "glowstone");
            var light = lights.get(new ChunkPos(2, 2));
            check(light != null && nibble(light.blockYMask(), light.blockUpdates(), PLACED) > 11
                && nibble(light.blockYMask(), light.blockUpdates(), ice) > 11, "missing snow and ice illumination");
            check(livePlot.get(PLACED).getValue(BlockStateProperties.LAYERS) == 2
                && livePlot.get(ice).is(Blocks.ICE), "melted while random ticks were paused");
            plotRule("random_tick_speed", "4096");
            awaitPlot(saved);
            plotRule("random_tick_speed", "0");
        }
        checkQuiet(3500);
        check(livePlot.equals(saved), "unstable snow or water after melt " + livePlot);
    }

    private void fruit() throws Exception {
        var teleport = join(SPAWN);
        initialView(false);
        accept(teleport);
        command("gamerule random_tick_speed 0");
        check(next(ClientboundSystemChatPacket.class).content().getString().contains("random_tick_speed"), "disable crop ticks");
        give(36, Items.IRON_HOE, 1);
        give(37, Items.PUMPKIN_SEEDS, 2);
        give(38, Items.MELON_SEEDS, 2);
        give(39, Items.SWEET_BERRIES, 2);
        give(40, Items.BONE_MEAL, 3);
        switchMode(GameType.SURVIVAL, "Survival", true);
        var melon = PLACED.west();
        var bush = PLACED.east();
        check(farmUse(121, 0, Items.IRON_HOE, 1) == Blocks.FARMLAND.defaultBlockState(), "pumpkin soil");
        check(farmUse(122, 0, Items.IRON_HOE, 2, melon) == Blocks.FARMLAND.defaultBlockState(), "melon soil");
        send(server, new ServerboundSetCarriedItemPacket(1));
        check(farmUse(123, 1, Items.PUMPKIN_SEEDS, 1) == Blocks.PUMPKIN_STEM.defaultBlockState(), "pumpkin stem");
        send(server, new ServerboundSetCarriedItemPacket(2));
        check(farmUse(124, 2, Items.MELON_SEEDS, 1, melon) == Blocks.MELON_STEM.defaultBlockState(), "melon stem");
        send(server, new ServerboundSetCarriedItemPacket(3));
        var fresh = Blocks.SWEET_BERRY_BUSH.defaultBlockState();
        check(farmUse(125, 3, Items.SWEET_BERRIES, 1, bush) == fresh, "berry planting on grass");
        send(server, new ServerboundSetCarriedItemPacket(4));
        for (int age = 1; age <= 2; age++) {
            check(farmUse(125 + age, 4, Items.BONE_MEAL, 3 - age, bush) == fresh.setValue(BlockStateProperties.AGE_3, age),
                "berry growth to age " + age);
        }
        send(server, new ServerboundSetCarriedItemPacket(5));
        check(farmUse(128, 5, Items.AIR, 0, bush) == fresh.setValue(BlockStateProperties.AGE_3, 1), "berry harvest reset");
    }

    private void farming(boolean restart) throws Exception {
        var teleport = restart ? join(SPAWN, GameType.SURVIVAL, GameType.CREATIVE) : join(SPAWN);
        initialLevel(SPAWN, lastLogin.commonPlayerSpawnInfo().gameType());
        batch(grid(2), Blocks.GRASS_BLOCK, restart ? Blocks.WHEAT : Blocks.AIR);
        int meals = 6;
        if (restart) {
            var hoe = next(ClientboundSetPlayerInventoryPacket.class);
            check(hoe.slot() == 0 && hoe.contents().is(Items.IRON_HOE) && hoe.contents().getDamageValue() == 1, "saved hoe wear");
            var stack = next(ClientboundSetPlayerInventoryPacket.class);
            check(stack.slot() == 1 && stack.contents().is(Items.BONE_MEAL), "missing saved bone meal");
            meals = stack.contents().getCount();
            checkSlot(40, Items.WHEAT_SEEDS, 1);
        }
        accept(teleport);
        if (!restart) {
            command("gamerule random_tick_speed 0");
            check(next(ClientboundSystemChatPacket.class).content().getString().contains("random_tick_speed"), "disable crop ticks");
        }
        send(server, new ServerboundClientCommandPacket(ServerboundClientCommandPacket.Action.REQUEST_GAMERULE_VALUES));
        var speed = BuiltInRegistries.GAME_RULE.getResourceKey(GameRules.RANDOM_TICK_SPEED).orElseThrow();
        check("0".equals(next(ClientboundGameRuleValuesPacket.class).values().get(speed)), "random tick speed changed");
        if (!restart) {
            give(36, Items.IRON_HOE, 1);
            give(37, Items.BONE_MEAL, meals);
            give(45, Items.WHEAT_SEEDS, 2);
            switchMode(GameType.SURVIVAL, "Survival", true);
            check(farmUse(111, 0, Items.IRON_HOE, 1) == Blocks.FARMLAND.defaultBlockState(), "tilling grass");
            check(farmUse(112, 40, Items.WHEAT_SEEDS, 1) == Blocks.WHEAT.defaultBlockState(), "planting wheat");
            send(server, new ServerboundSetCarriedItemPacket(1));
            int age = 0, sequence = 112;
            while (age < 7) {
                var crop = farmUse(++sequence, 1, Items.BONE_MEAL, --meals);
                check(crop.is(Blocks.WHEAT), "lost wheat during growth");
                int nextAge = crop.getValue(BlockStateProperties.AGE_7);
                check(nextAge >= Math.min(7, age + 2) && nextAge <= Math.min(7, age + 5),
                    "invalid wheat growth " + age + " to " + nextAge);
                age = nextAge;
            }
        }
        checkQuiet(3301);
        Bootstrap.realStdoutPrintln("TRACE farming bone meal " + meals);
    }

    private static void checkBanner(ItemStack stack, BannerPatternLayers patterns) {
        check(stack.is(Items.BANNER.pick(DyeColor.WHITE)) && stack.getCount() == 1, "wrong banner stack");
        check(patterns.equals(stack.get(DataComponents.BANNER_PATTERNS)), "wrong banner layers");
    }

    private List<ItemStack> loomContents(int id) throws Exception {
        var data = next(ClientboundContainerSetContentPacket.class);
        check(data.containerId() == id && data.items().size() == 40 && data.carriedItem().isEmpty(), "loom layout");
        return data.items();
    }

    private void loomSelection(int id, int expected) throws Exception {
        var field = next(ClientboundContainerSetDataPacket.class);
        check(field.getContainerId() == id && field.getId() == 0 && field.getValue() == expected,
            "loom selection " + field.getValue() + " expected " + expected);
    }

    private void loom(boolean saved) throws Exception {
        var pos = TARGET.west().above();
        var loom = Blocks.LOOM.defaultBlockState().setValue(BlockStateProperties.HORIZONTAL_FACING, Direction.NORTH);
        var pattern = registries.getOrThrow(BannerPatterns.RHOMBUS_MIDDLE);
        var expected = new BannerPatternLayers.Builder().add(pattern, DyeColor.BLUE).build();
        if (saved) {
            livePlot = new HashMap<>();
            livePlot.put(pos, null);
        }
        var teleport = saved ? join(SPAWN, GameType.SURVIVAL, GameType.CREATIVE) : join(SPAWN);
        initialView(false);
        accept(teleport);
        check(initialSlot == 0, "loom hand changed");
        if (saved) {
            check(livePlot.get(pos) == loom, "loom missing after restart");
            checkSlot(0, Items.LOOM, 1);
            var slot = next(ClientboundSetPlayerInventoryPacket.class);
            check(slot.slot() == 8, "loom result moved after restart");
            checkBanner(slot.contents(), expected);
            checkQuiet(1340);
        brewingId = -1;
            return;
        }
        var banner = Items.BANNER.pick(DyeColor.WHITE);
        var dye = Items.DYE.pick(DyeColor.BLUE);
        give(36, Items.LOOM, 1);
        give(9, banner, 1);
        give(10, dye, 1);
        var floor = new BlockHitResult(Vec3.atBottomCenterOf(pos), Direction.UP, pos.below(), false);
        send(server, new ServerboundUseItemOnPacket(InteractionHand.MAIN_HAND, floor, 85));
        var placed = next(ClientboundBlockUpdatePacket.class);
        check(placed.getPos().equals(pos) && placed.getBlockState() == loom, "loom placement or facing");
        checkBlockAck(85);
        switchMode(GameType.SURVIVAL, "Survival", true);
        var hit = new BlockHitResult(Vec3.atBottomCenterOf(pos.above()), Direction.UP, pos, false);
        send(server, new ServerboundUseItemOnPacket(InteractionHand.MAIN_HAND, hit, 86));
        var open = next(ClientboundOpenScreenPacket.class);
        int id = open.getContainerId();
        check(id > 0 && open.getType() == MenuType.LOOM
            && open.getTitle().equals(net.minecraft.network.chat.Component.translatable("container.loom")), "loom title");
        var initial = loomContents(id);
        check(initial.get(4).is(banner) && initial.get(5).is(dye) && initial.get(31).is(Items.LOOM), "loom inventory");
        loomSelection(id, 0);
        checkBlockAck(86);
        click(id, -1, 4, 0, ContainerInput.QUICK_MOVE);
        loomSelection(id, -1);
        var first = loomContents(id);
        check(first.get(0).is(banner) && first.get(4).isEmpty() && first.get(3).isEmpty(), "loom banner input");
        click(id, -1, 5, 0, ContainerInput.QUICK_MOVE);
        var inputs = loomContents(id);
        check(inputs.get(0).is(banner) && inputs.get(1).is(dye) && inputs.get(5).isEmpty()
            && inputs.get(2).isEmpty() && inputs.get(3).isEmpty(), "loom dye input");
        var choices = registries.lookupOrThrow(Registries.BANNER_PATTERN)
            .getOrThrow(net.minecraft.tags.BannerPatternTags.NO_ITEM_REQUIRED).stream().toList();
        int choice = choices.indexOf(pattern);
        check(choice >= 0, "missing loom pattern from synchronized tags");
        send(server, new ServerboundContainerButtonClickPacket(id, choice));
        check(loomContents(id).get(3).isEmpty(), "stale result in pre-selection sync");
        loomSelection(id, -1);
        var preview = next(ClientboundContainerSetSlotPacket.class);
        check(preview.getContainerId() == id && preview.getSlot() == 3, "loom preview slot");
        checkBanner(preview.getItem(), expected);
        loomSelection(id, choice);
        takingLoomResult = true;
        click(id, -1, 3, 0, ContainerInput.QUICK_MOVE);
        loomSelection(id, -1);
        var result = loomContents(id);
        check(result.subList(0, 6).stream().allMatch(ItemStack::isEmpty), "loom inputs or result not cleared");
        checkBanner(result.get(39), expected);
        send(server, new ServerboundContainerClosePacket(id));
        checkQuiet(1342);
        checkContainerSound(1, SoundEvents.UI_LOOM_TAKE_RESULT, Vec3.atCenterOf(pos));
    }

    private void bannerWash(boolean saved) throws Exception {
        var pos = new BlockPos(40, 64, 42);
        var water = Blocks.WATER_CAULDRON.defaultBlockState().setValue(BlockStateProperties.LEVEL_CAULDRON, 2);
        var banner = Items.BANNER.pick(DyeColor.WHITE);
        var patterns = new BannerPatternLayers.Builder()
            .add(registries.getOrThrow(BannerPatterns.STRIPE_BOTTOM), DyeColor.CYAN)
            .add(registries.getOrThrow(BannerPatterns.RHOMBUS_MIDDLE), DyeColor.RED)
            .add(registries.getOrThrow(BannerPatterns.CREEPER), DyeColor.PURPLE)
            .build();
        if (saved) {
            livePlot = new HashMap<>();
            livePlot.put(pos, null);
        }
        var teleport = saved ? join(SPAWN, GameType.SURVIVAL, GameType.CREATIVE) : join(SPAWN);
        initialView(false);
        accept(teleport);
        check(initialSlot == 0, "banner hand changed");
        if (saved) {
            check(livePlot.get(pos) == water, "lost water level after banner wash");
        } else {
            command("setblock 40 64 42 water_cauldron[level=3]");
            var full = next(ClientboundBlockUpdatePacket.class);
            check(full.getPos().equals(pos) && full.getBlockState().is(Blocks.WATER_CAULDRON)
                && full.getBlockState().getValue(BlockStateProperties.LEVEL_CAULDRON) == 3, "expected full cauldron");
            message("Changed the block at 40, 64, 42");
            give(36, banner, 1, DataComponentPatch.builder().set(DataComponents.BANNER_PATTERNS, patterns).build());
            switchMode(GameType.SURVIVAL, "Survival", true);
            var hit = new BlockHitResult(Vec3.atCenterOf(pos).add(0, 0.5, 0), Direction.UP, pos, false);
            send(server, new ServerboundUseItemOnPacket(InteractionHand.MAIN_HAND, hit, 1));
            var change = next(ClientboundBlockUpdatePacket.class);
            check(change.getPos().equals(pos) && change.getBlockState() == water, "banner wash water level");
        }
        var slot = next(ClientboundSetPlayerInventoryPacket.class);
        check(slot.slot() == 0, "wrong washed banner slot");
        checkBanner(slot.contents(), patterns.removeLast());
        if (!saved) {
            var correction = checkBlockAck(1);
            check(correction.clicked() == water && correction.adjacent().isAir(), "incorrect banner wash correction");
        }
        checkQuiet(1212);
    }

    private void mudBottles() throws Exception {
        var teleport = join(SPAWN);
        initialView(false);
        accept(teleport);
        plotRule("random_tick_speed", "0");
        var soil = List.of(Blocks.DIRT, Blocks.COARSE_DIRT, Blocks.ROOTED_DIRT, Blocks.DIRT);
        var names = List.of("dirt", "coarse_dirt", "rooted_dirt", "dirt");
        for (int i = 0; i < soil.size(); ++i) {
            var pos = new BlockPos(39 + i, 63, 42);
            command("setblock " + pos.getX() + " 63 42 " + names.get(i));
            checkUpdate(pos, soil.get(i));
            message("Changed the block at " + pos.getX() + ", 63, 42");
        }
        var water = DataComponentPatch.builder()
            .set(DataComponents.POTION_CONTENTS, new PotionContents(Potions.WATER)).build();
        give(36, Items.POTION, 1, water);
        give(45, Items.SPLASH_POTION, 1, water);
        give(37, Items.LINGERING_POTION, 1, water);
        for (int i = 0; i < soil.size(); ++i) {
            if (i == 1) switchMode(GameType.SURVIVAL, "Survival", true);
            if (i == 3) send(server, new ServerboundSetCarriedItemPacket(1));
            var hand = i == 2 ? InteractionHand.OFF_HAND : InteractionHand.MAIN_HAND;
            var pos = new BlockPos(39 + i, 63, 42);
            var hit = new BlockHitResult(Vec3.atBottomCenterOf(pos.above()), Direction.UP, pos, false);
            interactionSoundPos = pos;
            interactionSound = SoundEvents.GENERIC_SPLASH;
            send(server, new ServerboundUseItemOnPacket(hand, hit, 211 + i));
            next(ClientboundSoundPacket.class);
            check(interactionSound == null, "missing mud splash");
            for (int n = 0; n < 5; ++n) {
                var fx = next(ClientboundLevelParticlesPacket.class);
                check(fx.particle() == ParticleTypes.SPLASH && fx.count() == 1
                    && !fx.overrideLimiter() && !fx.alwaysShow()
                    && fx.randomizationType() == ClientboundLevelParticlesPacket.RandomizationType.DEFAULT
                    && fx.xDist() == 0 && fx.yDist() == 0 && fx.zDist() == 0
                    && fx.xMaxSpeed() == 1 && fx.yMaxSpeed() == 1 && fx.zMaxSpeed() == 1
                    && fx.x() >= pos.getX() && fx.x() < pos.getX() + 1 && fx.y() == 64
                    && fx.z() >= 42 && fx.z() < 43, "wrong mud particle " + fx);
            }
            interactionSound = SoundEvents.BOTTLE_EMPTY;
            next(ClientboundSoundPacket.class);
            check(interactionSound == null, "missing empty bottle sound");
            checkUpdate(pos, Blocks.MUD);
            // Creative keeps the same bottle for the second conversion.
            if (i == 1) checkSlot(0, Items.GLASS_BOTTLE, 1);
            if (i >= 2) {
                var spent = next(ClientboundSetPlayerInventoryPacket.class);
                check(spent.slot() == (i == 2 ? 40 : 1) && spent.contents().isEmpty(),
                    "throwable water bottle remainder " + spent);
            }
            var correction = checkBlockAck(211 + i);
            check(correction.clicked().is(Blocks.MUD) && correction.adjacent().isAir(),
                "stale mud correction " + correction);
        }
        checkQuiet(1214);
    }

    SoundEvent expectedCauldronSound;
    private void cauldron() throws Exception {
        var teleport = join(SPAWN);
        initialView(false);
        accept(teleport);
        var pos = new BlockPos(40, 64, 42);
        give(36, Items.CAULDRON, 1);
        give(37, Items.WATER_BUCKET, 1);
        give(38, Items.LAVA_BUCKET, 1);
        give(39, Items.POWDER_SNOW_BUCKET, 1);
        give(40, Items.OMINOUS_BOTTLE, 1);
        give(41, Items.WATER_BUCKET, 1);
        give(45, Items.GLASS_BOTTLE, 1);
        var floor = new BlockHitResult(Vec3.atBottomCenterOf(pos), Direction.UP, pos.below(), false);
        send(server, new ServerboundUseItemOnPacket(InteractionHand.MAIN_HAND, floor, 100));
        checkUpdate(pos, Blocks.CAULDRON);
        checkBlockAck(100);
        switchMode(GameType.SURVIVAL, "Survival", true);
        var empty = Blocks.CAULDRON.defaultBlockState();
        var water = Blocks.WATER_CAULDRON.defaultBlockState();
        var full = water.setValue(BlockStateProperties.LEVEL_CAULDRON, 3);
        var partial = water.setValue(BlockStateProperties.LEVEL_CAULDRON, 2);
        var snow = Blocks.POWDER_SNOW_CAULDRON.defaultBlockState().setValue(BlockStateProperties.LEVEL_CAULDRON, 3);
        var hit = new BlockHitResult(Vec3.atCenterOf(pos).add(0, 0.5, 0), Direction.UP, pos, false);
        record Step(int slot, BlockState next, Item result) {}
        int sequence = 100;
        var sounds = List.of(SoundEvents.BUCKET_EMPTY, SoundEvents.BUCKET_EMPTY, SoundEvents.BOTTLE_FILL, SoundEvents.BOTTLE_EMPTY,
            SoundEvents.BUCKET_FILL, SoundEvents.BUCKET_EMPTY_LAVA, SoundEvents.BUCKET_FILL_LAVA,
            SoundEvents.BUCKET_EMPTY_POWDER_SNOW, SoundEvents.BUCKET_FILL_POWDER_SNOW,
            SoundEvents.BUCKET_EMPTY, SoundEvents.BOTTLE_FILL);
        for (var step : List.of(new Step(1, full, Items.BUCKET), new Step(5, full, Items.BUCKET),
                new Step(40, partial, Items.POTION),
                new Step(40, full, Items.GLASS_BOTTLE), new Step(1, empty, Items.WATER_BUCKET),
                new Step(2, Blocks.LAVA_CAULDRON.defaultBlockState(), Items.BUCKET),
                new Step(2, empty, Items.LAVA_BUCKET), new Step(3, snow, Items.BUCKET),
                new Step(3, empty, Items.POWDER_SNOW_BUCKET), new Step(1, full, Items.BUCKET),
                new Step(40, partial, Items.POTION))) {
            var hand = step.slot == 40 ? InteractionHand.OFF_HAND : InteractionHand.MAIN_HAND;
            if (step.slot != 40) send(server, new ServerboundSetCarriedItemPacket(step.slot));
            boolean interrupt = sequence == 102;
            if (interrupt) {
                // Offhand use on the cauldron must stop the main-hand drink.
                send(server, new ServerboundSetCarriedItemPacket(4));
                send(server, new ServerboundUseItemPacket(InteractionHand.MAIN_HAND, 200, 0, 0));
                checkFlags(1);
                checkBlockAck(200);
            }
            expectedCauldronSound = sounds.get(sequence - 100);
            send(server, new ServerboundUseItemOnPacket(hand, hit, ++sequence));
            if (interrupt) checkFlags(0);
            // Refilling a full cauldron has no change to broadcast.
            if (step.slot != 5) {
                var change = next(ClientboundBlockUpdatePacket.class);
                check(change.getPos().equals(pos) && change.getBlockState() == step.next, "cauldron state " + change.getBlockState());
            }
            var slot = next(ClientboundSetPlayerInventoryPacket.class);
            var stack = slot.contents();
            check(slot.slot() == step.slot && stack.is(step.result) && stack.getCount() == 1, "cauldron exchange " + slot);
            if (step.result == Items.POTION) {
                check(new PotionContents(Potions.WATER).equals(stack.get(DataComponents.POTION_CONTENTS)), "water bottle contents");
            }
            var correction = checkBlockAck(sequence);
            check(correction.clicked() == step.next && correction.adjacent().isAir(), "incorrect cauldron correction");
            check(expectedCauldronSound == null, "missing cauldron sound");
        }
        checkQuiet(1210);
    }

    private void buckets() throws Exception {
        var teleport = join(SPAWN);
        initialView(false);
        accept(teleport);
        plotRule("random_tick_speed", "0");
        var cell = new BlockPos(40, 63, 42);
        breakBlock(cell, 1);
        give(36, Items.WATER_BUCKET, 1);
        give(45, Items.LAVA_BUCKET, 1);
        switchMode(GameType.SURVIVAL, "Survival", true);
        // The item packet contains a rotation only. The server must find the
        // hole, then select the fluid surface instead of the floor below it.
        for (int i = 0; i < 4; i++) {
            boolean water = i < 2;
            boolean pour = i % 2 == 0;
            var hand = water ? InteractionHand.MAIN_HAND : InteractionHand.OFF_HAND;
            send(server, new ServerboundUseItemPacket(hand, 2+i, 0, 46.5f));
            checkUpdate(cell, !pour ? Blocks.AIR : water ? Blocks.WATER : Blocks.LAVA);
            checkSlot(water ? 0 : 40, pour ? Items.BUCKET : water ? Items.WATER_BUCKET : Items.LAVA_BUCKET, 1);
            checkBlockAck(2+i);
        }
        command("setblock 40 63 42 stone_slab[type=bottom]");
        checkUpdate(cell, Blocks.STONE_SLAB);
        message("Changed the block at 40, 63, 42");
        send(server, new ServerboundUseItemPacket(InteractionHand.MAIN_HAND, 6, 0, 46.5f));
        var wet = next(ClientboundBlockUpdatePacket.class);
        check(wet.getPos().equals(cell) && wet.getBlockState().is(Blocks.STONE_SLAB)
            && wet.getBlockState().getFluidState().isSource(), "waterlogged slab");
        checkSlot(0, Items.BUCKET, 1);
        checkBlockAck(6);
        switchMode(GameType.CREATIVE, "Creative", true);
        give(36, Items.BUCKET, 2);
        switchMode(GameType.SURVIVAL, "Survival", true);
        send(server, new ServerboundUseItemPacket(InteractionHand.MAIN_HAND, 7, 0, 46.5f));
        var dry = next(ClientboundBlockUpdatePacket.class);
        check(dry.getPos().equals(cell) && dry.getBlockState().is(Blocks.STONE_SLAB)
            && dry.getBlockState().getFluidState().isEmpty(), "water pickup destroyed the slab");
        checkSlot(0, Items.BUCKET, 1);
        checkSlot(1, Items.WATER_BUCKET, 1);
        checkBlockAck(7);
        send(server, new ServerboundUseItemPacket(InteractionHand.MAIN_HAND, 8, 0, -90));
        checkBlockAck(8);
        checkQuiet(1203);
    }

    private void ignition(boolean saved) throws Exception {
        var fire = new BlockPos(40, 64, 42);
        var soul = new BlockPos(40, 64, 38);
        var plot = Map.of(fire, Blocks.FIRE.defaultBlockState(), fire.below(), Blocks.NETHERRACK.defaultBlockState(),
            soul, Blocks.SOUL_FIRE.defaultBlockState(), soul.below(), Blocks.SOUL_SOIL.defaultBlockState());
        livePlot = new HashMap<>();
        for (var pos : plot.keySet()) livePlot.put(pos, null);
        var teleport = saved ? join(SPAWN, GameType.SURVIVAL, GameType.CREATIVE) : join(SPAWN);
        initialView(false);
        accept(teleport);
        check(initialSlot == 0, "selected ignition tool");
        var hit = new BlockHitResult(Vec3.atBottomCenterOf(fire), Direction.UP, fire.below(), false);
        if (saved) {
            check(livePlot.equals(plot), "lost fire or changed its age after restart " + livePlot);
        } else {
            // Keep the initial age stable while testing the placement packets.
            plotRule("fire_spread_radius_around_player", "0");
            plotBlock(fire.below(), "netherrack");
            plotBlock(soul.below(), "soul_soil");
            give(36, Items.FLINT_AND_STEEL, 1);
            give(45, Items.FIRE_CHARGE, 3);
            switchMode(GameType.SURVIVAL, "Survival", true);
            send(server, new ServerboundUseItemOnPacket(InteractionHand.MAIN_HAND, hit, 171));
            checkUpdate(fire, Blocks.FIRE);
        }
        livePlot = null;
        var tool = next(ClientboundSetPlayerInventoryPacket.class);
        check(tool.slot() == 0 && tool.contents().is(Items.FLINT_AND_STEEL)
            && tool.contents().getCount() == 1 && tool.contents().getDamageValue() == 1, "ignition tool wear");
        if (!saved) {
            var first = checkBlockAck(171);
            check(first.clicked() == plot.get(fire.below()) && first.adjacent() == plot.get(fire), "ordinary fire corrections");
            var other = new BlockHitResult(Vec3.atBottomCenterOf(soul), Direction.UP, soul.below(), false);
            send(server, new ServerboundUseItemOnPacket(InteractionHand.OFF_HAND, other, 172));
            var sound = next(ClientboundSoundPacket.class);
            check(sound.getSound().value() == SoundEvents.FIRECHARGE_USE && sound.getSource() == SoundSource.BLOCKS
                && sound.getVolume() == 1F && sound.getPitch() >= 0.8F && sound.getPitch() <= 1.2F
                && new Vec3(sound.getX(), sound.getY(), sound.getZ()).equals(Vec3.atCenterOf(soul)), "fire charge sound");
            checkUpdate(soul, Blocks.SOUL_FIRE);
        }
        checkSlot(40, Items.FIRE_CHARGE, 2);
        if (!saved) {
            var second = checkBlockAck(172);
            check(second.clicked() == plot.get(soul.below()) && second.adjacent() == plot.get(soul), "soul fire corrections");
            send(server, new ServerboundUseItemOnPacket(InteractionHand.MAIN_HAND, hit, 173));
            var denied = next(ClientboundContainerSetSlotPacket.class);
            check(denied.getContainerId() == 0 && denied.getSlot() == 36
                && ItemStack.matches(denied.getItem(), tool.contents()), "already burning block cost durability");
            var retry = checkBlockAck(173);
            check(retry.clicked() == plot.get(fire.below()) && retry.adjacent() == plot.get(fire), "existing fire changed");
        }
        checkQuiet(3700);
    }

    private void liquidChannel() throws Exception {
        var teleport = join(SPAWN);
        initialView(false);
        accept(teleport);
        // Exposed dirt can turn to grass between excavation and pouring.
        // Scheduled flow and lava contact still run at random tick speed 0.
        plotRule("random_tick_speed", "0");
        var source = new BlockPos(42, 63, 41);
        var target = source.east();
        command("setblock 43 63 41 air");
        checkUpdate(target, Blocks.AIR);
        message("Changed the block at 43, 63, 41");
        command("setblock 42 63 41 water");
        checkUpdate(source, Blocks.WATER);
        message("Changed the block at 42, 63, 41");
        var spread = next(ClientboundBlockUpdatePacket.class);
        check(spread.getPos().equals(target) && spread.getBlockState().is(Blocks.WATER)
            && spread.getBlockState().getFluidState().getAmount() == 7, "incorrect water spread");
        command("setblock 43 63 41 lava");
        checkUpdate(target, Blocks.LAVA);
        checkUpdate(target, Blocks.OBSIDIAN);
        var event = next(ClientboundLevelEventPacket.class);
        check(event.getType() == 1501 && event.getPos().equals(target)
            && !event.isGlobalEvent() && event.getData() == 0, "lava fizz");
        message("Changed the block at 43, 63, 41");
        checkQuiet(1188);
    }

    private void hazardBlock(int y, String id, Block block) throws Exception {
        command("setblock 40 " + y + " 40 " + id);
        checkUpdate(new BlockPos(40, y, 40), block);
        message("Changed the block at 40, " + y + ", 40");
    }

    private void hazardHit(net.minecraft.resources.ResourceKey<net.minecraft.world.damagesource.DamageType> cause,
                           int hp) throws Exception {
        var damage = next(ClientboundDamageEventPacket.class);
        check(damage.entityId() == entityId && damage.sourceType().is(cause), "wrong damage source " + damage);
        var after = next(ClientboundSetHealthPacket.class);
        check(after.getHealth() == hp && after.getFood() == 10, "unexpected contact health " + after.getHealth());
    }

    private void submerge() throws Exception {
        var teleport = join(SPAWN);
        initialView(false);
        checkFood(10, 0);
        check(airSupply == 20, "custom max air on login");
        accept(teleport);
        switchMode(GameType.SURVIVAL, "Survival", true);
        hazardBlock(65, "water", Blocks.WATER);
        check(next(ClientboundEntityEventPacket.class).getEventId() == 67, "drowning event");
        check(lowestAir >= -19 && lowestAir < 0, "signed air values " + lowestAir);
        hazardHit(net.minecraft.world.damagesource.DamageTypes.DROWN, 18);
        hazardBlock(65, "air", Blocks.AIR);
        while (airSupply < 20) next(ClientboundSetEntityDataPacket.class);
        check(airSupply == 20, "refill above maximum");
        // Block the feet too so the server cannot move to a crawling pose.
        hazardBlock(64, "stone", Blocks.STONE);
        hazardBlock(65, "stone", Blocks.STONE);
        hazardHit(net.minecraft.world.damagesource.DamageTypes.IN_WALL, 17);
        hazardBlock(65, "air", Blocks.AIR);
        hazardBlock(64, "air", Blocks.AIR);
        // Wait on the server clock for the previous hit cooldown.
        long until = gameTime + 40;
        while (gameTime < until) next(ClientboundSetTimePacket.class);
        hazardBlock(64, "lava", Blocks.LAVA);
        hazardHit(net.minecraft.world.damagesource.DamageTypes.LAVA, 13);
        hazardBlock(64, "water", Blocks.WATER);
        while (burning) next(ClientboundSetEntityDataPacket.class);
        check(ignited && !burning && airSupply == 20, "lava ignition, extinguish and dry eyes");
        checkQuiet(942);
    }

    String deathScreen() throws Exception {
        var killed = next(ClientboundPlayerCombatKillPacket.class);
        check(killed.playerId() == entityId, "death screen for the wrong player");
        var event = next(ClientboundEntityEventPacket.class);
        check(event.getEventId() == net.minecraft.world.entity.EntityEvent.DEATH, "missing death animation");
        check(eventTarget(event) == entityId, "wrong death animation target");
        return killed.message().getString();
    }

    private int eventTarget(ClientboundEntityEventPacket event) {
        // The entity id has no accessor without a Level. Recover it with
        // the client's own codec as for relative movement.
        var bytes = Unpooled.buffer();
        try {
            client.codec().encode(bytes, event);
            check(VarInt.read(bytes) == 34, "wrong entity event id");
            return bytes.readInt();
        } finally {
            bytes.release();
        }
    }

    private void checkFall(float expected) throws Exception {
        var damage = next(ClientboundDamageEventPacket.class);
        check(damage.entityId() == entityId && damage.sourceType().is(net.minecraft.world.damagesource.DamageTypes.FALL)
            && damage.sourcePosition().isEmpty() && damage.sourceCauseId() == -1 && damage.sourceDirectId() == -1,
            "incorrect fall damage source");
        if (expected == 0) check(deathScreen().contains(name), "death message");
        var after = next(ClientboundSetHealthPacket.class);
        check(after.getHealth() == expected, "unexpected landing health " + after.getHealth());
    }

    ClientboundContainerSetContentPacket respawn(Vec3 death) throws Exception {
        return respawn(death, true);
    }

    private ClientboundContainerSetContentPacket respawn(Vec3 death, boolean acknowledgeLoad) throws Exception {
        return respawnAt(death, SPAWN, 0, 0, acknowledgeLoad);
    }

    ClientboundContainerSetContentPacket respawnAt(Vec3 death, Vec3 landing, float yaw, float pitch,
                                                   boolean acknowledgeLoad) throws Exception {
        return respawnAt(death, landing, yaw, pitch, acknowledgeLoad, null, false);
    }

    private ClientboundContainerSetContentPacket respawnAt(Vec3 death, Vec3 landing, float yaw, float pitch,
                boolean acknowledgeLoad, ClientboundPlayerPositionPacket superseded, boolean missingBed) throws Exception {
        send(server, new ServerboundClientCommandPacket(ServerboundClientCommandPacket.Action.PERFORM_RESPAWN));
        if (missingBed) {
            var event = next(ClientboundGameEventPacket.class);
            check(event.getEvent() == ClientboundGameEventPacket.NO_RESPAWN_BLOCK_AVAILABLE && event.getParam() == 0,
                "missing unavailable respawn block notification");
        }
        // Canvas removes the old chunk loader even when dying at spawn.
        forget(grid(BlockPos.containing(death).getX() >> 4));
        if (superseded != null) {
            var removed = next(ClientboundRemoveMobEffectPacket.class);
            check(removed.entityId() == entityId && removed.effect().equals(net.minecraft.world.effect.MobEffects.FIRE_RESISTANCE),
                "missing death effect removal");
        }
        var respawn = next(ClientboundRespawnPacket.class);
        loadingWorld = true;
        var info = respawn.commonPlayerSpawnInfo();
        check(info.seaLevel() == -63, "wrong flat respawn sea level " + info.seaLevel());
        check(respawn.dataToKeep() == 0 && info.dimension() == Level.OVERWORLD && info.gameType() == GameType.SURVIVAL
            && info.lastDeathLocation().orElseThrow().equals(GlobalPos.of(Level.OVERWORLD, BlockPos.containing(death))),
            "incorrect respawn data");
        var spawn = next(ClientboundSetDefaultSpawnPositionPacket.class).respawnData();
        check(spawn.globalPos().equals(GlobalPos.of(Level.OVERWORLD, BlockPos.containing(SPAWN)))
            && spawn.yaw() == 0 && spawn.pitch() == 0, "respawn compass target");
        var difficulty = next(ClientboundChangeDifficultyPacket.class);
        check(difficulty.difficulty() == expectedDifficulty && !difficulty.locked(), "respawn difficulty");
        int beforeXp = experiencePackets;
        var placement = next(ClientboundSetExperiencePacket.class);
        checkEmptyPostEffects();
        checkLevelInfo(SPAWN);
        var level = next(ClientboundEntityEventPacket.class).getEventId();
        check(level >= 24 && level <= 28, "respawn permissions");
        next(ClientboundCommandsPacket.class);
        check(next(ClientboundSetChunkCacheRadiusPacket.class).getRadius() == 2, "respawn radius");
        check(next(ClientboundSetSimulationDistancePacket.class).simulationDistance() == 2, "respawn simulation distance");
        int center = BlockPos.containing(landing).getX() >> 4;
        checkCenter(center);
        var teleport = checkPosition(landing);
        check(teleport.change().yRot() == yaw && teleport.change().xRot() == pitch, "respawn rotation");
        var menu = next(ClientboundContainerSetContentPacket.class);
        check(menu.containerId() == 0 && menu.items().size() == 46 && menu.carriedItem().isEmpty(), "respawn menu");
        check(next(ClientboundSetHeldSlotPacket.class).slot() == 0, "respawn selection");
        check(next(ClientboundEntityEventPacket.class).getEventId() == 23, "respawn debug info");
        var immediate = next(ClientboundGameEventPacket.class);
        check(immediate.getEvent() == ClientboundGameEventPacket.IMMEDIATE_RESPAWN && immediate.getParam() == 0,
            "respawn death screen rule");
        checkAbilities(GameType.SURVIVAL);
        checkFood(20, 5);
        // Withhold teleport acceptance until the complete new view arrives.
        batch(grid(center), Blocks.GRASS_BLOCK, Blocks.AIR);
        if (superseded != null) {
            var firstTick = next(ClientboundSetExperiencePacket.class);
            check(experiencePackets == beforeXp + 2 && firstTick.getExperienceLevel() == placement.getExperienceLevel()
                && firstTick.getTotalExperience() == placement.getTotalExperience()
                && firstTick.getExperienceProgress() == placement.getExperienceProgress(), "respawn XP sync");
            acceptOnly(superseded);
        }
        if (acknowledgeLoad) {
            accept(teleport);
        } else {
            acceptOnly(teleport);
            loadingWorld = false;
        }
        return menu;
    }

    private void fatalFall(Vec3 landing) throws Exception {
        fatalFall(landing, true);
    }

    private void fallAndDie(Vec3 landing) throws Exception {
        command("tp ~ ~32 ~");
        accept(checkPosition(landing.add(0, 32, 0)));
        for (int y = 24; y >= 0; y -= 8) {
            send(server, new ServerboundMovePlayerPacket.PosRot(landing.add(0, y, 0), 0, 0, y == 0, false));
        }
        checkFall(0);
    }

    void fatalFall(Vec3 landing, boolean acknowledgeLoad) throws Exception {
        fallAndDie(landing);
        int beforeXp = experiencePackets;
        var menu = respawn(landing, acknowledgeLoad);
        check(menu.items().stream().allMatch(x -> x.isEmpty()), "respawn inventory");
        checkQuiet(810);
        check(experiencePackets == beforeXp + 2, "missing or duplicated XP at respawn");
    }

    private void spawnpoint() throws Exception {
        var teleport = join(SPAWN);
        initialView(false);
        accept(teleport);
        switchMode(GameType.SURVIVAL, "Survival", true);
        command("spawnpoint @s 41 64 40 123.5 -22.25");
        var reply = next(ClientboundSystemChatPacket.class);
        var key = "commands.spawnpoint.success.single";
        var expected = Component.translatable(key, 41, 64, 40, 123.5F, -22.25F, "minecraft:overworld", name);
        check(!reply.overlay() && reply.content().getContents() instanceof TranslatableContents text
            && text.getKey().equals(key) && text.getArgs().length == 7
            && reply.content().getString().equals(expected.getString()), "wrong spawnpoint feedback " + reply);
        fallAndDie(SPAWN);
        // Forced air spawns use the block center plus 0.1 Y. Canvas resets only the live pitch.
        respawnAt(SPAWN, new Vec3(41.5, 64.1, 40.5), 123.5F, 0, true);
        checkQuiet(819);
    }

    private void deadLogin(String visit) throws Exception {
        if (visit.equals("deadDisconnect")) {
            var teleport = join(SPAWN);
            initialView(false, () -> checkPotion(false));
            accept(teleport);
            switchMode(GameType.SURVIVAL, "Survival", true);
            travel("tp 1576.5 64 40.5", DISTANT, 2, 98, true);
            fallAndDie(DISTANT);
            return;
        }
        var teleport = join(DISTANT, GameType.SURVIVAL, GameType.CREATIVE);
        check(lastDeath.orElseThrow().equals(GlobalPos.of(Level.OVERWORLD, BlockPos.containing(DISTANT))),
            "lost death location before respawn");
        initialLevel(SPAWN, GameType.SURVIVAL, 98, () -> checkPotion(false));
        // Paper sends a standalone EmptyLevelChunk before the real terrain.
        var empty = next(ClientboundLevelChunkWithLightPacket.class);
        check(empty.x() == 98 && empty.z() == 2, "dead login used spawn instead of death chunk");
        var palettes = PalettedContainerFactory.create(registries);
        var data = empty.chunkData().getReadBuffer();
        try {
            for (int y = -4; y < 20; ++y) {
                var section = new LevelChunkSection(palettes, null, null, y);
                section.read(data);
                check(section.hasOnlyAir() && section.getNoiseBiome(0, 0, 0).is(Biomes.PLAINS),
                    "invalid dead login fallback");
            }
            check(!data.isReadable(), "trailing dead login section data");
        } finally {
            data.release();
        }
        check(next(ClientboundSetHealthPacket.class).getHealth() == 0, "revived without request");
        batch(grid(98), Blocks.GRASS_BLOCK, Blocks.AIR);
        var xp = next(ClientboundSetExperiencePacket.class);
        check(xp.getTotalExperience() == 160 && xp.getExperienceLevel() == 10
            && xp.getExperienceProgress() == 0.5f, "applied respawn XP before request");
        if (visit.equals("deadWait")) {
            accept(teleport);
            checkQuiet(991);
            return;
        }
        // The client may request immediate respawn without first
        // acknowledging the saved death location.
        var menu = respawnAt(DISTANT, SPAWN, 0, 0, true, teleport, false);
        check(menu.items().stream().allMatch(x -> x.isEmpty()), "respawn inventory");
        check(experience == 27, "missing queued respawn XP");
        checkQuiet(992);
    }

    private void loadGate() throws Exception {
        var initial = join(SPAWN);
        initialView(false);
        acceptOnly(initial);
        // Position confirmation alone cannot authorize play. Use a ping
        // barrier so any correction, acknowledgement or edit fails here.
        send(server, new ServerboundMovePlayerPacket.PosRot(SPAWN.add(8,0,0), 30,0,true,false));
        send(server, new ServerboundPlayerActionPacket(ServerboundPlayerActionPacket.Action.START_DESTROY_BLOCK,
            TARGET, Direction.UP, 21));
        send(server, new ServerboundUseItemOnPacket(InteractionHand.MAIN_HAND,
            new BlockHitResult(Vec3.atCenterOf(TARGET), Direction.UP, TARGET, false), 22));
        send(server, new ServerboundUseItemPacket(InteractionHand.MAIN_HAND, 23, 0,0));
        checkQuiet(911);
        send(server, new ServerboundPlayerLoadedPacket());
        send(server, new ServerboundPlayerLoadedPacket());
        loadingWorld = false;
        breakBlock(TARGET, 24);
        send(server, new ServerboundMovePlayerPacket.PosRot(SAVED, 45,-7.5F,true,false));
        checkQuiet(913);
    }

    private static Map<BlockPos, BlockState> bedStates(BlockPos head) {
        var foot = head.north();
        var red = Blocks.BED.red().defaultBlockState().setValue(BlockStateProperties.HORIZONTAL_FACING, Direction.SOUTH)
            .setValue(BlockStateProperties.OCCUPIED, false);
        return Map.of(foot, red.setValue(BlockStateProperties.BED_PART, BedPart.FOOT),
            head, red.setValue(BlockStateProperties.BED_PART, BedPart.HEAD));
    }

    private void signUse(BlockPos against, Direction face, int sequence) throws Exception {
        var hit = new BlockHitResult(Vec3.atCenterOf(against).relative(face, 0.5), face, against, false);
        send(server, new ServerboundUseItemOnPacket(InteractionHand.MAIN_HAND, hit, sequence));
    }

    private void signChange(BlockPos pos, Block block, List<String> front, List<String> back) throws Exception {
        checkUpdate(pos, block);
        checkSign(signData(pos), front, back);
    }

    private void signs(int port, boolean saved) throws Exception {
        var standing = new BlockPos(40, 64, 42);
        var wall = new BlockPos(42, 65, 42);
        var blank = List.of("", "", "", "");
        var front = List.of("Café", "こんにちは", "Green", "x".repeat(79) + "🌳");
        var back = List.of("Back", "", "🦊", "Fin");
        var wallText = List.of("North", "Exit", "→", "");
        var initial = join(SPAWN);
        if (saved) {
            restoredSigns = new HashMap<>();
            livePlot = new HashMap<>();
            for (var pos : List.of(standing, wall)) livePlot.put(pos, null);
            initialView(false);
            check(livePlot.get(standing).is(Blocks.OAK_SIGN) && livePlot.get(standing).getValue(BlockStateProperties.ROTATION_16) == 8
                && livePlot.get(wall).is(Blocks.OAK_WALL_SIGN) && livePlot.get(wall).getValue(BlockStateProperties.HORIZONTAL_FACING) == Direction.NORTH,
                "restored sign states " + livePlot);
            livePlot = null;
            check(restoredSigns.keySet().equals(Set.of(standing, wall)), "restored signs " + restoredSigns);
            checkSign(restoredSigns.get(standing), front, back);
            checkSign(restoredSigns.get(wall), wallText, blank);
            checkSlot(0, Items.OAK_SIGN, 1);
            accept(initial);
            int sequence = 0;
            for (var pos : List.of(standing, wall)) {
                send(server, new ServerboundPlayerActionPacket(ServerboundPlayerActionPacket.Action.START_DESTROY_BLOCK,
                    pos, Direction.UP, ++sequence));
                checkUpdate(pos, Blocks.AIR);
                checkBlockAck(sequence);
                sendSign(pos, SignTextSlot.FRONT, wallText);
                checkQuiet(7340 + sequence * 2);
            }
            return;
        }
        initialView(false);
        LocalClient peer;
        try (Socket second = new Socket()) {
            peer = new LocalClient(second, port, "RustoliaGuest", this);
            var other = peer.join(SPAWN);
            peer.initialView(false);
            accept(initial);
            checkQuiet(7300);
            peer.accept(other);
            checkTabEntry(peer);
            checkSpawn(peer);
            peer.checkTabEntry(this);
            peer.checkSpawn(this);
            give(36, Items.OAK_SIGN, 1);
            peer.equipment(this, EquipmentSlot.MAINHAND, Items.OAK_SIGN);
            peer.expectPlacementSound(standing.below(), Blocks.OAK_SIGN.defaultBlockState());
            signUse(standing.below(), Direction.UP, 1);
            signChange(standing, Blocks.OAK_SIGN, blank, blank);
            signEditor(standing, SignTextSlot.FRONT);
            checkBlockAck(1);
            peer.signChange(standing, Blocks.OAK_SIGN, blank, blank);

            // Neither another player nor the opposite side owns this editor.
            peer.sendSign(standing, SignTextSlot.FRONT, back);
            checkSign(peer.signData(standing), blank, blank);
            sendSign(standing, SignTextSlot.BACK, back);
            checkSign(signData(standing), blank, blank);
            sendSign(standing, SignTextSlot.FRONT, List.of(front.get(0), front.get(1), "§aGreen", front.get(3) + "!"));
            for (var viewer : List.of(this, peer)) viewer.signChange(standing, Blocks.OAK_SIGN, front, blank);
            sendSign(standing, SignTextSlot.FRONT, back);
            checkSign(signData(standing), front, blank);
            peer.checkQuiet(7302);
            check(peer.interactionSound == null, "missing sign placement sound");
        }
        checkRemoval(peer);
        check(next(ClientboundPlayerInfoRemovePacket.class).profileIds().equals(List.of(peer.uuid)), "wrong viewer left");

        // Returning to the same chunk position does not restore an abandoned editor.
        send(server, new ServerboundSetCarriedItemPacket(1));
        signUse(standing, Direction.NORTH, 2);
        signEditor(standing, SignTextSlot.FRONT);
        checkBlockAck(2);
        send(server, new ServerboundMovePlayerPacket.PosRot(SPAWN.add(0, 0, -8), 0, 0, true, false));
        checkQuiet(7304);
        send(server, new ServerboundMovePlayerPacket.PosRot(SPAWN, 0, 0, true, false));
        sendSign(standing, SignTextSlot.FRONT, back);
        checkSign(signData(standing), front, blank);
        send(server, new ServerboundMovePlayerPacket.PosRot(SPAWN.add(0, 0, 4), 180, 0, true, false));
        signUse(standing, Direction.SOUTH, 3);
        signEditor(standing, SignTextSlot.BACK);
        checkBlockAck(3);
        sendSign(standing, SignTextSlot.BACK, back);
        signChange(standing, Blocks.OAK_SIGN, front, back);

        send(server, new ServerboundMovePlayerPacket.PosRot(SPAWN, 0, 0, true, false));
        send(server, new ServerboundSetCarriedItemPacket(0));
        command("setblock 42 65 43 stone");
        checkUpdate(wall.south(), Blocks.STONE);
        message("Changed the block at 42, 65, 43");
        signUse(wall.south(), Direction.NORTH, 4);
        signChange(wall, Blocks.OAK_WALL_SIGN, blank, blank);
        signEditor(wall, SignTextSlot.FRONT);
        checkBlockAck(4);
        sendSign(wall, SignTextSlot.FRONT, wallText);
        signChange(wall, Blocks.OAK_WALL_SIGN, wallText, blank);
        checkQuiet(7306);
    }

    private void hangingSigns(boolean saved) throws Exception {
        signType = BlockEntityTypes.HANGING_SIGN;
        var upper = new BlockPos(40, 66, 42);
        var lower = upper.below();
        var wall = new BlockPos(42, 65, 42);
        var ceiling = Blocks.OAK_HANGING_SIGN.defaultBlockState().setValue(BlockStateProperties.ROTATION_16, 8)
            .setValue(BlockStateProperties.ATTACHED, false);
        var bracket = Blocks.OAK_WALL_HANGING_SIGN.defaultBlockState().setValue(BlockStateProperties.HORIZONTAL_FACING, Direction.NORTH);
        var states = Map.of(upper, ceiling, lower, ceiling, wall, bracket);
        var blank = List.of("", "", "", "");
        var labels = Map.of(upper, List.of("Ceiling", "↓", "", ""), lower, List.of("Below", "↑", "", ""),
            wall, List.of("Side", "→", "", ""));
        var initial = join(SPAWN);
        if (saved) {
            restoredSigns = new HashMap<>();
            livePlot = new HashMap<>();
            for (var pos : states.keySet()) livePlot.put(pos, null);
            initialView(false);
            check(livePlot.equals(states) && restoredSigns.keySet().equals(states.keySet()), "restored hanging signs " + livePlot);
            livePlot = null;
            for (var pos : states.keySet()) checkSign(restoredSigns.get(pos), labels.get(pos), blank);
            checkSlot(0, Items.OAK_HANGING_SIGN, 1);
            accept(initial);

            // The front remains editable while the player holds another hanging sign.
            signUse(wall, Direction.NORTH, 1);
            signEditor(wall, SignTextSlot.FRONT);
            checkBlockAck(1);
            sendSign(wall, SignTextSlot.FRONT, blank);
            signChange(wall, Blocks.OAK_WALL_HANGING_SIGN, blank, blank);
        } else {
            initialView(false);
            accept(initial);
            give(36, Items.OAK_HANGING_SIGN, 1);
            for (var support : List.of(upper.above(), wall.east())) {
                command("setblock " + support.getX() + " " + support.getY() + " " + support.getZ() + " stone");
                checkUpdate(support, Blocks.STONE);
                message("Changed the block at " + support.toShortString());
            }
            int sequence = 0;
            for (var pos : List.of(upper, lower, wall)) {
                Direction face = pos.equals(wall) ? Direction.WEST : Direction.DOWN;
                var expected = states.get(pos);
                signUse(pos.relative(face.getOpposite()), face, ++sequence);
                signChange(pos, expected.getBlock(), blank, blank);
                signEditor(pos, SignTextSlot.FRONT);
                check(checkBlockAck(sequence).adjacent() == expected, "wrong hanging sign attachment at " + pos);
                sendSign(pos, SignTextSlot.FRONT, labels.get(pos));
                signChange(pos, expected.getBlock(), labels.get(pos), blank);
            }
        }
        checkQuiet(7380);
    }

    void placeBed(BlockPos head) throws Exception {
        placeBed(head, null);
    }

    private void placeBed(BlockPos head, LocalClient viewer) throws Exception {
        var foot = head.north();
        var expected = bedStates(head);
        livePlot = new HashMap<>();
        expected.forEach((pos, state) -> livePlot.put(pos, null));
        expectGrant(Items.BED.red(), 1);
        if (viewer != null) viewer.expectGrant(Items.BED.red(), 1);
        command("give @s red_bed 1");
        grantSlot(36, 1, 0);
        giveReply(this, Items.BED.red(), 1);
        finishGrant();
        if (viewer != null) {
            viewer.equipment(this, EquipmentSlot.MAINHAND, Items.BED.red());
            viewer.finishGrant();
        }
        var floor = new BlockHitResult(Vec3.atBottomCenterOf(foot), Direction.UP, foot.below(), false);
        send(server, new ServerboundUseItemOnPacket(InteractionHand.MAIN_HAND, floor, 1));
        var spent = next(ClientboundSetPlayerInventoryPacket.class);
        check(spent.slot() == 0 && spent.contents().isEmpty() && livePlot.equals(expected), "bed placement " + livePlot);
        var placed = checkBlockAck(1);
        check(placed.clicked().is(Blocks.GRASS_BLOCK) && placed.adjacent() == expected.get(foot), "bed placement corrections");
        if (viewer != null) {
            viewer.expectPlacementSound(foot.below(), expected.get(foot));
            viewer.checkQuiet(825);
            check(viewer.interactionSound == null, "missing bed placement sound");
        }
    }

    private void bed(String visit, int port) throws Exception {
        var head = TARGET.above();
        var foot = head.north();
        var expected = bedStates(head);
        livePlot = new HashMap<>(expected);
        livePlot.replaceAll((pos, state) -> null);
        var teleport = join(SPAWN, GameType.SURVIVAL, null);
        initialView(false);
        accept(teleport);
        if (!visit.equals("bedSaved")) {
            boolean night = visit.equals("sleep");
            command(night ? "time set midnight" : "time set 6000");
            message(night ? "Set the time to 18000" : "Set the time to 6000");
            placeBed(head);
            if (night) {
                sleep(port, head);
                return;
            }
            // Both halves resolve to the head. Reusing it does not repeat the spawn notification.
            int sequence = 2;
            for (var pos : List.of(head, foot)) {
                var hit = new BlockHitResult(Vec3.atBottomCenterOf(pos).add(0, 9.0 / 16, 0), Direction.UP, pos, false);
                send(server, new ServerboundUseItemOnPacket(InteractionHand.MAIN_HAND, hit, sequence));
                if (pos.equals(head)) {
                    var set = next(ClientboundSystemChatPacket.class);
                    check(!set.overlay() && set.content().equals(Component.translatable("block.minecraft.set_spawn")),
                        "wrong bed spawn confirmation " + set);
                }
                var denied = next(ClientboundSystemChatPacket.class);
                check(denied.overlay() && denied.content().equals(Component.translatable("block.minecraft.bed.no_sleep")),
                    "wrong daytime bed overlay " + denied);
                checkInteractionSwing(InteractionHand.MAIN_HAND);
                check(checkBlockAck(sequence++).clicked() == expected.get(pos), "occupied daytime bed");
            }
            checkQuiet(815);
            return;
        }
        check(livePlot.equals(expected), "saved bed halves " + livePlot);
        fallAndDie(SPAWN);
        livePlot.replaceAll((pos, state) -> null);
        // With yaw zero and a south-facing bed the first safe offset is west of the head.
        var standing = Vec3.atBottomCenterOf(head.west());
        var menu = respawnAt(SPAWN, standing, -90, 0, true);
        check(menu.items().stream().allMatch(ItemStack::isEmpty) && livePlot.equals(expected), "bed respawn world");
        checkQuiet(817);
        switchMode(GameType.CREATIVE, "Creative", true);
        send(server, new ServerboundPlayerActionPacket(ServerboundPlayerActionPacket.Action.START_DESTROY_BLOCK,
            head, Direction.UP, 4));
        checkBlockAck(4);
        check(livePlot.values().stream().allMatch(BlockState::isAir), "bed half survived breaking the head");
        switchMode(GameType.SURVIVAL, "Survival", true);
        fallAndDie(standing);
        livePlot.replaceAll((pos, state) -> null);
        respawnAt(standing, SPAWN, 0, 0, true, null, true);
        check(livePlot.values().stream().allMatch(BlockState::isAir), "bed returned after fallback respawn");
        checkQuiet(819);
    }

    private void sleep(int port, BlockPos head) throws Exception {
        expectGrant(Items.STONE, 2);
        command("give @s stone 2");
        grantSlot(36, 2, 0);
        giveReply(this, Items.STONE, 2);
        finishGrant();
        check(worldTime >= 18000 && worldTime < 18100, "not midnight");
        try (Socket second = new Socket()) {
            var peer = new LocalClient(second, port, "BedGuest", this);
            var join = peer.join(SPAWN, GameType.SURVIVAL, null);
            peer.initialView(false);
            peer.accept(join);
            checkTabEntry(peer, GameType.SURVIVAL);
            checkSpawn(peer);
            peer.checkTabEntry(this, GameType.SURVIVAL);
            peer.checkSpawn(this);
            peer.equipment(this, EquipmentSlot.MAINHAND, Items.STONE);
            var other = head.west(4);
            peer.placeBed(other, this);

            // One vote leaves the clock running. Manually wake the guest, then vote again.
            var partial = Component.translatable("sleep.players_sleeping", 1, 2);
            peer.enterBed(this, other, 2, partial);
            peer.playerCommand(ServerboundPlayerCommandPacket.Action.STOP_SLEEPING);
            var guest = Map.of(peer.entityId, other);
            peer.watchBed(uuid, guest, null, false, -1);
            watchBed(peer.uuid, guest, null, false, -1);
            peer.send(peer.server, new ServerboundMovePlayerPacket.Rot(0, 0, true, false));
            enterBed(peer, head, 2, partial);
            long start = Math.max(gameTime, peer.gameTime);
            peer.enterBed(this, other, 3, Component.translatable("sleep.skipping_night"));
            var both = Map.of(entityId, head, peer.entityId, other);
            watchBed(peer.uuid, both, null, false, start);
            peer.watchBed(uuid, both, null, false, start);
            send(server, new ServerboundMovePlayerPacket.PosRot(SPAWN, 0, 0, true, false));
            var floor = new BlockHitResult(Vec3.atBottomCenterOf(PLACED), Direction.UP, PLACED.below(), false);
            send(server, new ServerboundUseItemOnPacket(InteractionHand.MAIN_HAND, floor, 3));
            checkSlot(0, Items.STONE, 1);
            check(checkBlockAck(3).adjacent().is(Blocks.STONE), "could not place stone after waking");
            checkQuiet(824);
        }
    }

    private void enterBed(LocalClient peer, BlockPos head, int sequence, Component vote) throws Exception {
        var hit = new BlockHitResult(Vec3.atBottomCenterOf(head).add(0, 9.0 / 16, 0), Direction.UP, head, false);
        send(server, new ServerboundUseItemOnPacket(InteractionHand.MAIN_HAND, hit, sequence));
        var actor = Map.of(entityId, head);
        watchBed(peer.uuid, actor, vote, sequence == 2, -1);
        peer.watchBed(uuid, actor, vote, false, -1);
    }

    // Owner, peer and global time publish independently. Match transitions by entity ID.
    private void watchBed(UUID peer, Map<Integer, BlockPos> actors, Component vote, boolean spawn, long start) throws Exception {
        var own = actors.get(entityId);
        boolean wake = vote == null, morning = start >= 0;
        boolean teleported = false, overlay = false, notified = false, turned = false;
        var metadata = new HashSet<Integer>();
        var animations = new HashSet<Integer>();
        var swings = new HashSet<Integer>();
        long deadline = gameTime + 180;
        for (int i = 0; i < 100 && gameTime < deadline; ++i) {
            var packet = receiveGameplay();
            if (packet instanceof ClientboundKeepAlivePacket ping) {
                send(server, new ServerboundKeepAlivePacket(ping.getId()));
            } else if (packet instanceof ClientboundTrackedWaypointPacket locator) {
                // Bed entry and waking move the peer. The locator update can
                // arrive before or after pose metadata on the next owner tick.
                check(locator.waypoint().id().left().filter(peer::equals).isPresent(),
                    "unexpected sleep locator " + locator);
            } else if (packet instanceof ClientboundSetTimePacket time) {
                check(time.gameTime() >= gameTime, "sleep clock reversed");
                gameTime = time.gameTime();
                for (var clock : time.clockUpdates().entrySet())
                    if (clock.getKey().is(WorldClocks.OVERWORLD)) worldTime = clock.getValue().totalTicks();
            } else if (packet instanceof ClientboundSystemChatPacket chat) {
                if (chat.overlay()) {
                    check(!overlay && chat.content().equals(vote), "sleep overlay " + chat);
                    overlay = true;
                } else {
                    check(spawn && !notified && chat.content().equals(Component.translatable("block.minecraft.set_spawn")),
                        "sleep spawn " + chat);
                    notified = true;
                }
            } else if (packet instanceof ClientboundSetEntityDataPacket data) {
                var fields = data.packedItems();
                var pose = wake ? net.minecraft.world.entity.Pose.STANDING : net.minecraft.world.entity.Pose.SLEEPING;
                check(actors.containsKey(data.id()) && metadata.add(data.id()) && fields.size() == 2
                    && (!wake || data.id() != entityId || animations.contains(entityId))
                    && fields.getFirst().id() == 6 && fields.getFirst().value() == pose
                    && fields.getLast().id() == 14 && fields.getLast().value().equals(wake ? Optional.empty() : Optional.of(actors.get(data.id()))),
                    "sleep metadata " + data);
            } else if (packet instanceof ClientboundPlayerPositionPacket tp) {
                check(own != null && !teleported, "unexpected bed teleport");
                var destination = wake ? Vec3.atBottomCenterOf(own.west()) : Vec3.atBottomCenterOf(own).add(0, 11.0 / 16, 0);
                check(tp.id() != teleportId && tp.relatives().isEmpty() && tp.change().position().equals(destination)
                    && tp.change().yRot() == (wake ? -90 : 0) && tp.change().xRot() == 0, "bed teleport " + tp);
                teleportId = tp.id();
                teleported = true;
                accept(tp);
            } else if (packet instanceof ClientboundBlockUpdatePacket change) {
                livePlot.replace(change.getPos(), change.getBlockState());
            } else if (packet instanceof ClientboundBlockChangedAckPacket ack) {
                check(pendingUse != null && ack.sequence() == pendingUse.sequence(), "sleep acknowledgement");
                pendingUse = null;
            } else if (packet instanceof ClientboundSwingAnimationPacket swing) {
                check(!wake && actors.containsKey(swing.entityId()) && swings.add(swing.entityId())
                    && swing.hand() == InteractionHand.MAIN_HAND
                    && swing.animation().equals(net.minecraft.world.item.component.SwingAnimation.DEFAULT),
                    "sleep interaction swing");
            } else if (packet instanceof ClientboundAnimatePacket animation) {
                check(wake && actors.containsKey(animation.getId()) && animations.add(animation.getId())
                    && animation.getAction() == ClientboundAnimatePacket.WAKE_UP, "wake animation " + animation);
                if (animation.getId() == entityId) check(livePlot.values().stream()
                    .allMatch(state -> state.getValue(BlockStateProperties.OCCUPIED)), "bed cleared before wake");
            } else if (packet instanceof ClientboundRotateHeadPacket turn) {
                turned = turn.getYHeadRot() == -90;
            } else check(packet instanceof ClientboundPlayerInfoUpdatePacket || packet instanceof ClientboundMoveEntityPacket
                || packet instanceof ClientboundEntityPositionSyncPacket || packet instanceof ClientboundSetEquipmentPacket,
                "unexpected sleep packet " + packet.type());

            if (metadata.size() != actors.size() || wake && animations.size() != actors.size() || notified != spawn
                || overlay != (vote != null) || pendingUse != null || morning && (!turned || worldTime < 24000)) continue;
            if (own != null) {
                if (!teleported) continue;
                if (wake ? !livePlot.equals(bedStates(own))
                        : livePlot.values().stream().anyMatch(state -> !state.getValue(BlockStateProperties.OCCUPIED))) continue;
            }
            check(morning ? worldTime < 24100 && gameTime - start >= 100 && gameTime - start < 180 : worldTime < 24000,
                "wrong sleep time " + worldTime + " after " + (gameTime - start) + " ticks");
            return;
        }
        throw new AssertionError(name + " incomplete bed transition " + metadata + " wake " + animations + " time " + worldTime);
    }

    private void vitals(boolean restart) throws Exception {
        var teleport = restart ? join(SPAWN, GameType.SURVIVAL, GameType.CREATIVE) : join(SPAWN);
        initialView(false);
        var health = next(ClientboundSetHealthPacket.class);
        check(health.getHealth() == 20 && health.getFood() == 20 && health.getSaturation() == 5, "initial vitals");
        var initialXp = next(ClientboundSetExperiencePacket.class);
        check(experiencePackets == 1 && (restart || initialXp.getTotalExperience() == 0), "initial XP sync");
        accept(teleport);
        if (restart) {
            var death = GlobalPos.of(Level.OVERWORLD, BlockPos.containing(DISTANT));
            check(lastDeath.orElseThrow().equals(death), "lost death location on restart");
            checkQuiet(814);
            return;
        }
        check(lastDeath.isEmpty(), "new player already has a death location");
        switchMode(GameType.SURVIVAL, "Survival", true);
        command("tp ~ ~8 ~");
        accept(checkPosition(SPAWN.add(0, 8, 0)));
        send(server, new ServerboundMovePlayerPacket.PosRot(SPAWN, 0, 0, true, false));
        checkFall(15);
        var healed = next(ClientboundSetHealthPacket.class);
        check(healed.getHealth() == 15 + 5 / 6.0f, "incorrect saturated healing");
        fatalFall(SPAWN);
        travel("tp 1576.5 64 40.5", DISTANT, 2, 98);
        fatalFall(DISTANT);
    }

    private void stew(boolean saved) throws Exception {
        var teleport = join(SPAWN);
        initialView(false);
        accept(teleport);
        var fire = net.minecraft.world.effect.MobEffects.FIRE_RESISTANCE;
        if (!saved) {
            checkFood(10, 0);
            var inputs = List.of(Items.ALLIUM, Items.BOWL, Items.BROWN_MUSHROOM, Items.RED_MUSHROOM);
            for (int i = 0; i < inputs.size(); ++i) give(9 + i, inputs.get(i), 1);
            for (int i = 0; i < inputs.size(); ++i) {
                fullClick(0, 9 + i, 0, ContainerInput.PICKUP);
                var preview = fullClick(0, 1 + i, 0, ContainerInput.PICKUP);
                if (i == 0) check(preview.items().getFirst().is(Items.DYE.magenta()), "allium dye preview");
                else if (i < 3) check(preview.items().getFirst().isEmpty(), "early stew result");
                else check(preview.items().getFirst().is(Items.SUSPICIOUS_STEW), "missing stew");
            }
            var batch = fullClick(0, 0, 0, ContainerInput.QUICK_MOVE);
            check(batch.items().get(44).is(Items.SUSPICIOUS_STEW)
                && batch.items().subList(0, 5).stream().allMatch(ItemStack::isEmpty), "stew quick transfer");
            send(server, new ServerboundContainerClosePacket(0));
        } else {
            var result = next(ClientboundSetPlayerInventoryPacket.class);
            var effects = result.contents().get(DataComponents.SUSPICIOUS_STEW_EFFECTS);
            check(result.slot() == 8 && result.contents().is(Items.SUSPICIOUS_STEW) && effects != null
                && effects.effects().size() == 1 && effects.effects().getFirst().effect().equals(fire)
                && effects.effects().getFirst().duration() == 60, "lost flower effect");
            checkFood(10, 0);
            switchMode(GameType.SURVIVAL, "Survival", true);
            send(server, new ServerboundSetCarriedItemPacket(8));
            send(server, new ServerboundUseItemPacket(InteractionHand.MAIN_HAND, 94, 0, 0));
            checkFlags(1);
            checkBlockAck(94);
            check(next(ClientboundEntityEventPacket.class).getEventId() == 9, "stew completion");
            checkFoodEffect(fire, 60, 0);
            checkFood(16, 7.2F);
            checkSlot(8, Items.BOWL, 1);
            checkFlags(0);
            checkFoodSounds(SoundEvents.GENERIC_EAT.value(), SPAWN);
        }
        checkQuiet(741);
    }

    private List<ItemStack> fullMove(int id, int source, int target) throws Exception {
        var held = fullClick(id, source, 0, ContainerInput.PICKUP).carriedItem();
        var placed = fullClick(id, target, 0, ContainerInput.PICKUP);
        check(!held.isEmpty() && placed.carriedItem().isEmpty() && ItemStack.matches(held, placed.items().get(target)),
            "inventory transfer from " + source + " to " + target);
        return placed.items();
    }

    private static void checkMapStack(ItemStack stack, int id, boolean preview) {
        checkMapStack(stack, id, 1, preview ? MapPostProcessing.SCALE : null);
    }

    private static void checkMapStack(ItemStack stack, int id, int count, MapPostProcessing processing) {
        check(stack.is(Items.FILLED_MAP) && stack.getCount() == count
            && new MapId(id).equals(stack.get(DataComponents.MAP_ID))
            && stack.get(DataComponents.MAP_POST_PROCESSING) == processing,
            "wrong map ID or scaling component " + stack);
    }

    private static void checkMapUpdate(ClientboundMapItemDataPacket map, int id, int scale, boolean locked) {
        check(map.mapId().id() == id && map.scale() == scale && map.locked() == locked, "map identity, scale or lock");
        map.colorPatch().ifPresent(patch -> check(patch.width() > 0 && patch.height() > 0
            && patch.startX() >= 0 && patch.startY() >= 0 && patch.startX() + patch.width() <= 128
            && patch.startY() + patch.height() <= 128 && patch.mapColors().length == patch.width() * patch.height(),
            "map patch bounds"));
    }

    private byte[] initialMap(int id, int coordinate) throws Exception {
        return checkInitialMap(next(ClientboundMapItemDataPacket.class), id, id, false, coordinate);
    }

    private static byte[] checkInitialMap(ClientboundMapItemDataPacket map, int id, int scale, boolean locked, int coordinate) {
        checkMapUpdate(map, id, scale, locked);
        var patch = map.colorPatch().orElseThrow();
        check(patch.width() == 128 && patch.height() == 128, "partial first map update");
        var markers = map.decorations().orElseThrow();
        var player = markers.getFirst();
        check(markers.size() == 1 && player.type().equals(MapDecorationTypes.PLAYER)
            && player.x() == coordinate && player.y() == coordinate && player.name().isEmpty(),
            "map player marker " + markers);
        return patch.mapColors();
    }

    private ClientboundOpenScreenPacket createMapAndOpenTable() throws Exception {
        give(36, Items.MAP, 1);
        switchMode(GameType.SURVIVAL, "Survival", true);
        send(server, new ServerboundUseItemPacket(InteractionHand.MAIN_HAND, 1, 0, 0));
        var sound = next(ClientboundSoundEntityPacket.class);
        check(sound.getId() == entityId && sound.getSound().value() == SoundEvents.UI_CARTOGRAPHY_TABLE_TAKE_RESULT
            && sound.getSource() == SoundSource.PLAYERS && sound.getVolume() == 1 && sound.getPitch() == 1,
            "map creation sound");
        var hand = next(ClientboundContainerSetSlotPacket.class);
        check(hand.getContainerId() == 0 && hand.getSlot() == 36, "map hand replacement");
        checkMapStack(hand.getItem(), 0, false);
        checkBlockAck(1);
        check(!Arrays.equals(initialMap(0, 81), new byte[128 * 128]), "empty held map");
        paintingMap = 0;
        var hit = new BlockHitResult(new Vec3(42.5, 65, 40.5), Direction.UP, TARGET.above(), false);
        send(server, new ServerboundUseItemOnPacket(InteractionHand.MAIN_HAND, hit, 2));
        return next(ClientboundOpenScreenPacket.class);
    }

    private static void reportMapColors(byte[] colors) {
        var crc = new CRC32();
        crc.update(colors);
        System.out.println("TRACE map crc " + crc.getValue());
    }

    private void maps(boolean saved) throws Exception {
        var teleport = saved ? join(SPAWN, GameType.SURVIVAL, GameType.CREATIVE) : join(SPAWN);
        initialView(false);
        accept(teleport);
        check(initialSlot == 0, "map hotbar selection");
        if (saved) {
            var slot = next(ClientboundSetPlayerInventoryPacket.class);
            check(slot.slot() == 8, "restored map slot");
            checkMapStack(slot.contents(), 1, false);
            reportMapColors(initialMap(1, -23));
            checkQuiet(715);
            return;
        }
        command("setblock 42 64 40 crafting_table");
        checkUpdate(TARGET.above(), Blocks.CRAFTING_TABLE);
        message("Changed the block at 42, 64, 40");
        give(9, Items.PAPER, 8);
        var open = createMapAndOpenTable();
        int id = open.getContainerId();
        var table = next(ClientboundContainerSetContentPacket.class);
        check(open.getType() == MenuType.CRAFTING && table.containerId() == id && table.items().size() == 46
            && table.items().get(10).is(Items.PAPER) && table.items().get(10).getCount() == 8, "map workbench");
        checkMapStack(table.items().get(37), 0, false);
        checkBlockAck(2);
        checkMapStack(fullMove(id, 37, 5).get(5), 0, false);
        paintingMap = -1;
        fullClick(id, 10, 0, ContainerInput.PICKUP);
        for (int i : new int[]{1, 2, 3, 4, 6, 7, 8, 9}) {
            var grid = fullClick(id, i, 1, ContainerInput.PICKUP);
            check(grid.items().get(i).is(Items.PAPER) && grid.items().get(i).getCount() == 1, "map paper");
            if (i == 9) checkMapStack(grid.items().getFirst(), 0, true);
            else check(grid.items().getFirst().isEmpty(), "incomplete map recipe");
        }
        var result = fullClick(id, 0, 0, ContainerInput.QUICK_MOVE);
        checkMapStack(result.items().get(45), 1, false);
        check(result.carriedItem().isEmpty() && result.items().subList(0, 45).stream().allMatch(ItemStack::isEmpty),
            "map extension left ingredients");
        send(server, new ServerboundContainerClosePacket(id));
        check(Arrays.equals(initialMap(1, -23), new byte[128 * 128]), "scaled map copied old pixels");
        paintingMap = 1;
        send(server, new ServerboundSetCarriedItemPacket(8));
        var colors = next(ClientboundMapItemDataPacket.class).colorPatch().orElseThrow().mapColors();
        check(!Arrays.equals(colors, new byte[colors.length]), "scaled map failed to paint");
        send(server, new ServerboundSetCarriedItemPacket(0));
        checkQuiet(713);
    }

    private List<ItemStack> cartographyContents(int id) throws Exception {
        var table = next(ClientboundContainerSetContentPacket.class);
        check(table.containerId() == id && table.items().size() == 39 && table.carriedItem().isEmpty(),
            "cartography table contents");
        return table.items();
    }

    private List<ItemStack> cartographyShift(int id, int slot) throws Exception {
        if (slot == 2) takingCartographyResult = true;
        click(id, -1, slot, 0, ContainerInput.QUICK_MOVE);
        return cartographyContents(id);
    }

    private void cartographySound(int number) throws Exception {
        // CartographyTableMenu plays only one sound per game tick.
        if (number < 3) next(ClientboundSetTimePacket.class);
        checkQuiet(720 + 2 * number);
        checkContainerSound(number, SoundEvents.UI_CARTOGRAPHY_TABLE_TAKE_RESULT, Vec3.atCenterOf(TARGET.above()));
    }

    private static void checkCartographyMap(ClientboundMapItemDataPacket map, int id) {
        check(id == 1 || id == 2, "unexpected cartography map " + id);
        boolean locked = id == 1;
        var colors = checkInitialMap(map, id, locked ? 0 : 1, locked, locked ? 81 : -23);
        check(Arrays.equals(colors, new byte[128 * 128]) != locked, "wrong pixels after locking or scaling");
        if (locked) reportMapColors(colors);
    }

    private void cartography(boolean saved) throws Exception {
        var teleport = saved ? join(SPAWN, GameType.SURVIVAL, GameType.CREATIVE) : join(SPAWN);
        initialView(false);
        accept(teleport);
        check(initialSlot == 0, "cartography hotbar selection");
        if (saved) {
            for (int slot : new int[]{7, 8}) {
                var stack = next(ClientboundSetPlayerInventoryPacket.class);
                check(stack.slot() == slot, "restored cartography slot");
                checkMapStack(stack.contents(), slot == 7 ? 2 : 1, false);
            }
            var first = next(ClientboundMapItemDataPacket.class);
            var second = next(ClientboundMapItemDataPacket.class);
            check(!first.mapId().equals(second.mapId()), "duplicate restored cartography map");
            checkCartographyMap(first, first.mapId().id());
            checkCartographyMap(second, second.mapId().id());
            checkQuiet(728);
            return;
        }
        command("setblock 42 64 40 cartography_table");
        checkUpdate(TARGET.above(), Blocks.CARTOGRAPHY_TABLE);
        message("Changed the block at 42, 64, 40");
        give(9, Items.MAP, 1);
        give(10, Items.GLASS_PANE, 1);
        give(11, Items.PAPER, 1);
        var open = createMapAndOpenTable();
        int id = open.getContainerId();
        check(id > 0 && open.getType() == MenuType.CARTOGRAPHY_TABLE
            && open.getTitle().equals(Component.translatable("container.cartography_table")), "cartography title");
        var start = cartographyContents(id);
        check(start.get(3).is(Items.MAP) && start.get(4).is(Items.GLASS_PANE) && start.get(5).is(Items.PAPER),
            "cartography ingredients");
        checkMapStack(start.get(30), 0, false);
        checkBlockAck(2);
        var input = cartographyShift(id, 30);
        checkMapStack(input.get(0), 0, false);
        check(input.get(2).isEmpty() && input.get(30).isEmpty(), "premature map preview");
        checkMapStack(cartographyShift(id, 3).get(2), 0, 2, null);
        var copies = cartographyShift(id, 2);
        checkMapStack(copies.get(38), 0, 2, null);
        check(copies.subList(0, 4).stream().allMatch(ItemStack::isEmpty), "map copy inputs retained");
        cartographySound(1);

        checkMapStack(cartographyShift(id, 38).get(0), 0, 2, null);
        paintingMap = -1;
        checkMapStack(cartographyShift(id, 4).get(2), 0, 1, MapPostProcessing.LOCK);
        var locked = cartographyShift(id, 2);
        checkMapStack(locked.get(0), 0, false);
        checkMapStack(locked.get(38), 1, false);
        check(locked.get(1).isEmpty() && locked.get(2).isEmpty(), "map lock inputs retained");
        checkCartographyMap(next(ClientboundMapItemDataPacket.class), 1);
        cartographySound(2);

        checkMapStack(cartographyShift(id, 5).get(2), 0, true);
        var scaled = cartographyShift(id, 2);
        checkMapStack(scaled.get(37), 2, false);
        checkMapStack(scaled.get(38), 1, false);
        check(scaled.subList(0, 37).stream().allMatch(ItemStack::isEmpty), "cartography left ingredients");
        checkCartographyMap(next(ClientboundMapItemDataPacket.class), 2);
        send(server, new ServerboundContainerClosePacket(id));
        cartographySound(3);
    }

    private ItemStack editBook(int slot, List<String> pages, String title) throws Exception {
        send(server, new ServerboundEditBookPacket(slot, pages, Optional.ofNullable(title)));
        var edit = next(ClientboundContainerSetSlotPacket.class);
        check(edit.getContainerId() == 0 && edit.getSlot() == (slot == 40 ? 45 : 36 + slot), "book edit slot");
        return edit.getItem();
    }

    private void useBook(InteractionHand hand, int sequence, boolean written) throws Exception {
        send(server, new ServerboundUseItemPacket(hand, sequence, 0, 0));
        if (written) check(next(ClientboundOpenBookPacket.class).hand() == hand, "wrong book hand");
        checkBlockAck(sequence);
    }

    private static void checkDraft(ItemStack item, List<String> pages) {
        var draft = new WritableBookContent(pages.stream().map(Filterable::passThrough).toList());
        check(item.is(Items.WRITABLE_BOOK) && item.getCount() == 1
            && draft.equals(item.get(DataComponents.WRITABLE_BOOK_CONTENT)), "wrong book draft");
    }

    private static void checkWritten(ItemStack item, int count, WrittenBookContent expected) {
        check(item.is(Items.WRITTEN_BOOK) && item.getCount() == count && !item.has(DataComponents.WRITABLE_BOOK_CONTENT)
            && expected.equals(item.get(DataComponents.WRITTEN_BOOK_CONTENT)), "wrong signed book " + item);
    }

    void lecternEvents() throws Exception {
        var reader = new LecternReader(new BlockPos(40, 64, 38));
        send(server, new ServerboundMovePlayerPacket.Rot(0, 0, true, false));
        send(server, new ServerboundSetCarriedItemPacket(0));
        reader.place(true);
        reader.open(0);
        // Each veto keeps this menu active without changing its data, inventory or power.
        for (int button : new int[]{2, 3}) {
            send(server, new ServerboundContainerButtonClickPacket(reader.id, button));
            checkQuiet(7440 + button * 2);
            check(reader.updates.isEmpty() && reader.turns == 0, "lectern changed on veto");
            send(server, new ServerboundContainerButtonClickPacket(reader.id, button));
            if (button == 2) reader.turn(2);
            else reader.taken(true);
        }
    }

    private LecternReader lectern;

    private final class LecternReader {
        private final BlockPos pos;
        private static final List<String> PAGES = List.of("Field notes", "Tracks in snow 雪", "Last page 🌙");
        private static final BlockState EMPTY = Blocks.LECTERN.defaultBlockState();
        private static final BlockState FULL = EMPTY.setValue(BlockStateProperties.HAS_BOOK, true);
        private final List<BlockState> updates = new ArrayList<>();
        private int id, inventoryState, turns;

        LecternReader() { this(new BlockPos(40, 64, 42)); }

        LecternReader(BlockPos pos) { this.pos = pos; }

        // Menu synchronization and world broadcasts reach each viewer independently.
        boolean collect(Packet<?> packet) {
            if (packet instanceof ClientboundBlockUpdatePacket update && update.getPos().equals(pos)) {
                updates.add(update.getBlockState());
            } else if (packet instanceof ClientboundLevelEventPacket event && event.getType() == 1043) {
                check(event.getPos().equals(pos) && event.getData() == 0 && !event.isGlobalEvent(), "page turn event");
                ++turns;
            } else return false;
            return true;
        }

        private void use(BlockPos pos, int sequence) throws IOException {
            var hit = new BlockHitResult(Vec3.atBottomCenterOf(pos.above()), Direction.UP, pos, false);
            send(server, new ServerboundUseItemOnPacket(InteractionHand.MAIN_HAND, hit, sequence));
        }

        private void spent(int index) throws Exception {
            var slot = next(ClientboundSetPlayerInventoryPacket.class);
            check(slot.slot() == index && slot.contents().isEmpty(), "lectern inventory debit " + slot);
        }

        private void place(boolean events) throws Exception {
            give(36, Items.LECTERN, 1);
            give(37, Items.WRITABLE_BOOK, 1);
            switchMode(GameType.SURVIVAL, "Survival", true);
            use(pos.below(), 1);
            checkUpdate(pos, Blocks.LECTERN);
            spent(0);
            check(checkBlockAck(1).adjacent() == EMPTY, "lectern placement");
            send(server, new ServerboundSetCarriedItemPacket(1));
            useBook(InteractionHand.MAIN_HAND, 2, false);
            var draft = events ? List.of("Seed") : PAGES;
            checkDraft(editBook(1, draft, null), draft);
            if (events) {
                use(pos, 3);
                var correction = next(ClientboundContainerSetSlotPacket.class);
                check(correction.getContainerId() == 0 && correction.getSlot() == 37, "denied lectern hand");
                checkDraft(correction.getItem(), draft);
                check(checkBlockAck(3).clicked() == EMPTY, "veto inserted book");
            }
            use(pos, 4);
            var sound = next(ClientboundSoundPacket.class);
            check(sound.getSound().value() == SoundEvents.BOOK_PUT && sound.getVolume() == 1F && sound.getPitch() == 1F
                && new Vec3(sound.getX(), sound.getY(), sound.getZ()).equals(Vec3.atCenterOf(pos)), "book insertion sound");
            checkUpdate(pos, Blocks.LECTERN);
            spent(1);
            check(checkBlockAck(4).clicked() == FULL, "lectern did not acquire the book");
        }

        private void page(int expected) throws Exception {
            var data = next(ClientboundContainerSetDataPacket.class);
            check(data.getContainerId() == id && data.getId() == 0 && data.getValue() == expected, "lectern page " + data);
        }

        private void open(int expected) throws Exception {
            use(pos, 5);
            var screen = next(ClientboundOpenScreenPacket.class);
            id = screen.getContainerId();
            check(id > 0 && screen.getType() == MenuType.LECTERN
                && screen.getTitle().equals(Component.translatable("container.lectern")), "lectern screen");
            var content = next(ClientboundContainerSetContentPacket.class);
            check(content.containerId() == id && content.stateId() == 1 && content.carriedItem().isEmpty()
                && content.items().size() == 1, "lectern content");
            checkDraft(content.items().getFirst(), PAGES);
            page(expected);
            var offhand = next(ClientboundContainerSetSlotPacket.class);
            check(offhand.getContainerId() == 0 && offhand.getSlot() == 45 && offhand.getItem().isEmpty(), "offhand sync");
            inventoryState = offhand.getStateId();
            check(checkBlockAck(5).clicked() == FULL, "opened lectern state");
            lectern = this;
        }

        private void turn(int expected) throws Exception {
            page(expected);
            if (turns == 0) next(ClientboundLevelEventPacket.class);
            for (int i = updates.size(); i < 2; ++i) next(ClientboundBlockUpdatePacket.class);
            check(turns == 1 && updates.equals(List.of(FULL.setValue(BlockStateProperties.POWERED, true), FULL)),
                "lectern pulse " + updates);
            turns = 0;
            updates.clear();
        }

        private void taken(boolean actor) throws Exception {
            var empty = next(ClientboundContainerSetSlotPacket.class);
            check(empty.getContainerId() == id && empty.getStateId() == 2 && empty.getSlot() == 0 && empty.getItem().isEmpty(),
                "lectern take " + empty);
            page(0);
            check(next(ClientboundContainerClosePacket.class).getContainerId() == id, "lectern close");
            if (actor) {
                var received = next(ClientboundContainerSetSlotPacket.class);
                check(received.getContainerId() == 0 && received.getStateId() == inventoryState + 1
                    && received.getSlot() == 36, "take book slot");
                checkDraft(received.getItem(), PAGES);
            }
            if (updates.isEmpty()) next(ClientboundBlockUpdatePacket.class);
            check(updates.equals(List.of(EMPTY)) && turns == 0, "lectern reset " + updates);
            lectern = null;
            send(server, new ServerboundContainerButtonClickPacket(id, 3));
            checkQuiet(7430);
        }

        void visit(int port, boolean saved) throws Exception {
            var initial = saved ? join(SPAWN, GameType.SURVIVAL, GameType.CREATIVE) : join(SPAWN);
            initialView(false);
            accept(initial);
            if (!saved) {
                place(false);
                open(0);
                send(server, new ServerboundContainerButtonClickPacket(id, 2));
                turn(1);
                send(server, new ServerboundContainerClosePacket(id));
                checkQuiet(7420);
                return;
            }
            check(initialSlot == 1, "restored hand");
            try (Socket second = new Socket()) {
                var peer = new LocalClient(second, port, "RustoliaGuest", LocalClient.this);
                var other = peer.join(SPAWN);
                peer.initialView(false);
                peer.accept(other);
                checkTabEntry(peer);
                checkSpawn(peer);
                peer.checkTabEntry(LocalClient.this, GameType.SURVIVAL);
                peer.checkSpawn(LocalClient.this);
                open(1);
                var viewer = peer.new LecternReader();
                viewer.open(1);
                send(server, new ServerboundContainerButtonClickPacket(id + 1, 3));
                checkQuiet(7422);
                peer.send(peer.server, new ServerboundContainerButtonClickPacket(viewer.id, 102));
                turn(2);
                viewer.turn(2);
                send(server, new ServerboundContainerButtonClickPacket(id, 3));
                taken(true);
                viewer.taken(false);
            }
        }
    }

    private static final BlockPos SHELF = new BlockPos(40, 64, 42);
    private SoundEvent interactionSound;
    private BlockPos interactionSoundPos;
    private float interactionPitch = 1F;

    private void expectPlacementSound(BlockPos support, BlockState state) {
        var profile = state.getSoundType();
        interactionSoundPos = support;
        interactionSound = profile.getPlaceSound();
        interactionPitch = profile.getPitch() * 0.8F;
    }

    private static BlockState shelfState(int mask) {
        var state = Blocks.CHISELED_BOOKSHELF.defaultBlockState();
        for (int i = 0; i < 6; ++i) {
            state = state.setValue(ChiseledBookShelfBlock.SLOT_OCCUPIED_PROPERTIES.get(i), (mask & (1 << i)) != 0);
        }
        return state;
    }

    private void shelfHit(int slot, InteractionHand hand, int sequence) throws Exception {
        double x = 1 - (slot % 3 + 0.5) / 3;
        var point = Vec3.atLowerCornerOf(SHELF).add(x, slot < 3 ? 0.75 : 0.25, 0);
        var hit = new BlockHitResult(point, Direction.NORTH, SHELF, false);
        check(((ChiseledBookShelfBlock) Blocks.CHISELED_BOOKSHELF).getHitSlot(hit, Direction.NORTH).orElseThrow() == slot,
            "Canvas shelf hit " + slot);
        send(server, new ServerboundUseItemOnPacket(hand, hit, sequence));
    }

    private void shelfUpdate(int mask, SoundEvent sound) throws Exception {
        checkInteractionUpdate(SHELF, shelfState(mask), sound);
    }

    void checkInteractionUpdate(BlockPos pos, BlockState state, SoundEvent sound) throws Exception {
        interactionSoundPos = pos;
        interactionSound = sound;
        var update = next(ClientboundBlockUpdatePacket.class);
        check(update.getPos().equals(pos) && update.getBlockState() == state, "interaction update " + update);
        if (interactionSound != null) next(ClientboundSoundPacket.class);
        check(interactionSound == null, "missing interaction sound");
    }

    private void shelf(int port, boolean saved) throws Exception {
        var initial = saved ? join(SPAWN, GameType.SURVIVAL, GameType.CREATIVE) : join(SPAWN);
        livePlot = new HashMap<>();
        livePlot.put(SHELF, null);
        initialView(false);
        check(livePlot.get(SHELF) == (saved ? shelfState(33) : Blocks.AIR.defaultBlockState()), "saved shelf " + livePlot);
        livePlot = null;
        accept(initial);
        if (!saved) {
            give(36, Items.CHISELED_BOOKSHELF, 1);
            give(37, Items.STONE, 2);
            give(38, Items.BOOK, 3);
            give(45, Items.ENCHANTED_BOOK, 1);
            switchMode(GameType.SURVIVAL, "Survival", true);
            signUse(SHELF.below(), Direction.UP, 1);
            shelfUpdate(0, null);
            var spent = next(ClientboundSetPlayerInventoryPacket.class);
            check(spent.slot() == 0 && spent.contents().isEmpty(), "shelf placement debit");
            check(checkBlockAck(1).adjacent() == shelfState(0), "shelf facing");

            // An empty front slot consumes the click. The top face permits placement.
            send(server, new ServerboundSetCarriedItemPacket(1));
            shelfHit(2, InteractionHand.MAIN_HAND, 2);
            var blocked = checkBlockAck(2);
            check(blocked.clicked() == shelfState(0) && blocked.adjacent().isAir(), "placed through shelf face");
            signUse(SHELF, Direction.UP, 3);
            checkUpdate(SHELF.above(), Blocks.STONE);
            checkSlot(1, Items.STONE, 1);
            checkBlockAck(3);

            send(server, new ServerboundSetCarriedItemPacket(2));
            shelfHit(0, InteractionHand.MAIN_HAND, 4);
            shelfUpdate(1, SoundEvents.CHISELED_BOOKSHELF_INSERT);
            checkSlot(2, Items.BOOK, 2);
            checkBlockAck(4);
            shelfHit(4, InteractionHand.MAIN_HAND, 5);
            shelfUpdate(17, SoundEvents.CHISELED_BOOKSHELF_INSERT);
            checkSlot(2, Items.BOOK, 1);
            checkBlockAck(5);
            shelfHit(4, InteractionHand.MAIN_HAND, 6);
            shelfUpdate(1, SoundEvents.CHISELED_BOOKSHELF_PICKUP);
            checkSlot(2, Items.BOOK, 2);
            checkBlockAck(6);
            shelfHit(5, InteractionHand.OFF_HAND, 7);
            shelfUpdate(33, SoundEvents.CHISELED_BOOKSHELF_INSERT_ENCHANTED);
            var offhand = next(ClientboundSetPlayerInventoryPacket.class);
            check(offhand.slot() == 40 && offhand.contents().isEmpty(), "shelf offhand debit");
            checkBlockAck(7);
            send(server, new ServerboundSetCarriedItemPacket(0));
            checkQuiet(7500);
            return;
        }
        checkSlot(1, Items.STONE, 1);
        checkSlot(2, Items.BOOK, 2);
        LocalClient peer;
        try (var socket = new Socket()) {
            peer = new LocalClient(socket, port, "RustoliaGuest", this);
            var other = peer.join(SPAWN);
            peer.initialView(false);
            peer.accept(other);
            checkTabEntry(peer);
            checkSpawn(peer);
            peer.checkTabEntry(this, GameType.SURVIVAL);
            peer.checkSpawn(this);
            shelfHit(0, InteractionHand.MAIN_HAND, 1);
            for (var viewer : List.of(this, peer)) viewer.shelfUpdate(32, SoundEvents.CHISELED_BOOKSHELF_PICKUP);
            checkSlot(2, Items.BOOK, 3);
            checkBlockAck(1);
            peer.checkQuiet(7502);
        }
        checkRemoval(peer);
        check(next(ClientboundPlayerInfoRemovePacket.class).profileIds().equals(List.of(peer.uuid)), "shelf viewer left");

        // Fill the remaining inventory. The last removal must drop one enchanted book.
        switchMode(GameType.CREATIVE, "Creative", true);
        for (int i = 9; i <= 44; ++i) if (i != 37 && i != 38) give(i, Items.STONE, 64);
        switchMode(GameType.SURVIVAL, "Survival", true);
        shelfHit(5, InteractionHand.MAIN_HAND, 2);
        shelfUpdate(0, SoundEvents.CHISELED_BOOKSHELF_PICKUP_ENCHANTED);
        checkBlockAck(2);
        itemSpawn(Items.ENCHANTED_BOOK, 1);
        checkQuiet(7504);
    }

    private void books(boolean saved) throws Exception {
        var teleport = saved ? join(SPAWN, GameType.SURVIVAL, GameType.CREATIVE) : join(SPAWN);
        initialView(false);
        accept(teleport);
        var draft = List.of("Field notes\nDay 1", "", "Tracks in the snow 雪");
        var title = "Moonrise";
        var pages = List.of("At the lake 🌙", "The ice is clear.\nThe reeds are still.");
        var original = new WrittenBookContent(Filterable.passThrough(title), name, 0,
            pages.stream().map(text -> Filterable.<Component>passThrough(Component.literal(text))).toList(), true);
        var first = original.craftCopy();
        var second = first.craftCopy();
        if (saved) {
            for (int index : new int[]{0, 7, 8, 40}) {
                var slot = next(ClientboundSetPlayerInventoryPacket.class);
                check(slot.slot() == index, "unexpected saved book in " + slot.slot());
                if (index == 0) checkDraft(slot.contents(), draft);
                else if (index == 7) checkWritten(slot.contents(), 2, first);
                else checkWritten(slot.contents(), 1, index == 8 ? second : original);
            }
            useBook(InteractionHand.MAIN_HAND, 1, false);
            send(server, new ServerboundSetCarriedItemPacket(8));
            useBook(InteractionHand.MAIN_HAND, 2, true);
            useBook(InteractionHand.OFF_HAND, 3, true);
            checkQuiet(718);
            return;
        }
        for (int slot : new int[]{36, 45, 9, 10, 11}) give(slot, Items.WRITABLE_BOOK, 1);
        switchMode(GameType.SURVIVAL, "Survival", true);
        useBook(InteractionHand.MAIN_HAND, 1, false);
        checkDraft(editBook(0, draft, null), draft);
        // Canvas measures one real second between edits, independent of ticks.
        Thread.sleep(1000);
        useBook(InteractionHand.OFF_HAND, 2, false);
        checkDraft(editBook(40, List.of("Rough draft"), null), List.of("Rough draft"));
        Thread.sleep(1000);
        checkWritten(editBook(40, pages, title), 1, original);
        useBook(InteractionHand.OFF_HAND, 3, true);

        fullMove(0, 45, 1);
        fullMove(0, 9, 2);
        checkWritten(fullMove(0, 10, 3).getFirst(), 2, first);
        var copies = fullClick(0, 0, 0, ContainerInput.QUICK_MOVE).items();
        checkWritten(copies.get(1), 1, original);
        checkWritten(copies.get(44), 2, first);
        fullMove(0, 1, 45);
        fullMove(0, 44, 1);
        checkWritten(fullMove(0, 11, 2).getFirst(), 1, second);
        copies = fullClick(0, 0, 0, ContainerInput.QUICK_MOVE).items();
        checkWritten(copies.get(1), 2, first);
        checkWritten(copies.get(44), 1, second);
        fullMove(0, 1, 43);
        fullMove(0, 44, 1);
        check(fullMove(0, 36, 2).getFirst().isEmpty(), "third generation preview");
        var rejected = fullClick(0, 0, 0, ContainerInput.QUICK_MOVE).items();
        checkWritten(rejected.get(1), 1, second);
        checkDraft(rejected.get(2), draft);
        fullMove(0, 2, 36);
        fullMove(0, 1, 44);
        send(server, new ServerboundContainerClosePacket(0));
        checkQuiet(716);
    }

    private ItemStack fireworkPreview(int id, int... sources) throws Exception {
        ItemStack preview = ItemStack.EMPTY;
        for (int i = 0; i < sources.length; ++i) {
            if (sources[i] == 0) continue; // Keep the previous stars in the grid.
            preview = fullMove(id, sources[i], i + 1).getFirst();
        }
        return preview;
    }

    private static void checkStar(ItemStack stack, int count, FireworkExplosion expected) {
        check(stack.is(Items.FIREWORK_STAR) && stack.getCount() == count
            && expected.equals(stack.get(DataComponents.FIREWORK_EXPLOSION)), "wrong firework star " + stack);
    }

    private static void checkRockets(ItemStack stack, int duration, List<FireworkExplosion> stars) {
        check(stack.is(Items.FIREWORK_ROCKET) && stack.getCount() == 3
            && new Fireworks(duration, stars).equals(stack.get(DataComponents.FIREWORKS)), "wrong rockets " + stack);
    }

    private void fireworkCrafts(boolean saved) throws Exception {
        var teleport = saved ? join(SPAWN, GameType.SURVIVAL, GameType.CREATIVE) : join(SPAWN);
        initialView(false);
        accept(teleport);
        var star = new FireworkExplosion(FireworkExplosion.Shape.STAR,
            IntList.of(DyeColor.RED.getFireworkColor(), DyeColor.LIGHT_BLUE.getFireworkColor()), IntList.of(), true, true);
        var faded = star.withFadeColors(IntList.of(DyeColor.PURPLE.getFireworkColor(), DyeColor.WHITE.getFireworkColor()));
        var burst = new FireworkExplosion(FireworkExplosion.Shape.BURST,
            IntList.of(DyeColor.LIME.getFireworkColor()), IntList.of(), false, false);
        var stars = List.of(faded, burst);
        if (saved) {
            for (int i = 6; i <= 8; ++i) {
                var slot = next(ClientboundSetPlayerInventoryPacket.class);
                check(slot.slot() == i, "restored firework slot " + slot.slot());
                if (i == 6) checkStar(slot.contents(), 1, faded);
                else checkRockets(slot.contents(), 10 - i, stars);
            }
            checkQuiet(712);
            return;
        }

        command("setblock 42 64 40 crafting_table");
        checkUpdate(TARGET.above(), Blocks.CRAFTING_TABLE);
        message("Changed the block at 42, 64, 40");
        // Supply only raw ingredients. The table, previews and all result
        // takes use survival mode and the server's authoritative slots.
        var ingredients = List.of(
            Items.GUNPOWDER, Items.DYE.red(), Items.DYE.pick(DyeColor.LIGHT_BLUE), Items.GOLD_NUGGET,
            Items.DIAMOND, Items.GLOWSTONE_DUST, Items.DYE.pick(DyeColor.PURPLE), Items.DYE.pick(DyeColor.WHITE),
            Items.GUNPOWDER, Items.DYE.pick(DyeColor.LIME), Items.FEATHER,
            Items.PAPER, Items.GUNPOWDER, Items.GUNPOWDER,
            Items.PAPER, Items.GUNPOWDER, Items.GUNPOWDER, Items.GUNPOWDER);
        for (int i = 0; i < ingredients.size(); ++i) give(9 + i, ingredients.get(i), i < 8 ? 3 : i < 11 ? 2 : 1);
        switchMode(GameType.SURVIVAL, "Survival", true);
        var hit = new BlockHitResult(new Vec3(42.5, 65, 40.5), Direction.UP, TARGET.above(), false);
        send(server, new ServerboundUseItemOnPacket(InteractionHand.MAIN_HAND, hit, 25));
        var open = next(ClientboundOpenScreenPacket.class);
        int id = open.getContainerId();
        var table = next(ClientboundContainerSetContentPacket.class);
        check(open.getType() == MenuType.CRAFTING && id > 0 && table.containerId() == id
            && table.items().size() == 46 && table.carriedItem().isEmpty(), "firework workbench");
        checkBlockAck(25);
        checkStar(fireworkPreview(id, 10, 11, 12, 13, 14, 15), 1, star);
        checkStar(fullClick(id, 0, 0, ContainerInput.QUICK_MOVE).items().get(45), 3, star);
        checkStar(fireworkPreview(id, 45, 16, 17), 1, faded);
        checkStar(fullClick(id, 0, 0, ContainerInput.QUICK_MOVE).items().get(45), 3, faded);
        checkStar(fireworkPreview(id, 18, 19, 20), 1, burst);
        checkStar(fullClick(id, 0, 0, ContainerInput.QUICK_MOVE).items().get(44), 2, burst);

        checkRockets(fireworkPreview(id, 21, 22, 23, 45, 44), 2, stars);
        var first = fullClick(id, 0, 0, ContainerInput.QUICK_MOVE).items();
        checkRockets(first.get(45), 2, stars);
        checkStar(first.get(4), 2, faded);
        checkStar(first.get(5), 1, burst);
        checkRockets(fireworkPreview(id, 24, 25, 26, 0, 0, 27), 3, stars);
        var second = fullClick(id, 0, 0, ContainerInput.QUICK_MOVE).items();
        checkRockets(second.get(44), 3, stars);
        checkRockets(second.get(45), 2, stars);
        checkStar(fullClick(id, 4, 0, ContainerInput.PICKUP).carriedItem(), 1, faded);
        var done = fullClick(id, 43, 0, ContainerInput.PICKUP);
        checkStar(done.items().get(43), 1, faded);
        check(done.carriedItem().isEmpty() && done.items().subList(0, 43).stream().allMatch(ItemStack::isEmpty),
            "unconsumed workbench ingredients");
        send(server, new ServerboundContainerClosePacket(id));
        checkQuiet(714);
    }

    private static boolean displays(ClientboundRecipeBookAddPacket.Entry entry, Item result) {
        return entry.contents().display().result() instanceof SlotDisplay.ItemStackSlotDisplay slot
            && slot.stack().item().value() == result;
    }

    private void placedRecipeSlot(int id, int slot, Item item, int count) throws Exception {
        var update = next(ClientboundContainerSetSlotPacket.class);
        var value = update.getItem();
        check(update.getContainerId() == id && update.getSlot() == slot &&
            (count == 0 ? value.isEmpty() : value.is(item) && value.getCount() == count),
            "unexpected recipe placement at " + id + "/" + slot + " " + value);
    }

    private void crafting(boolean restart) throws Exception {
        var teleport = join(SPAWN, GameType.CREATIVE, restart ? GameType.SURVIVAL : null);
        initialView(false);
        accept(teleport);
        check(bookSettings != null && initialRecipes != null, "no recipe book on join");
        var settings = bookSettings.bookSettings();
        check(settings.isOpen(RecipeBookType.CRAFTING) == restart
            && settings.isFiltering(RecipeBookType.CRAFTING) == restart
            && !settings.isOpen(RecipeBookType.FURNACE), "recipe book settings not saved");
        var known = initialRecipes.entries();
        if (restart) {
            check(known.size() == 2 && known.stream().anyMatch(e -> displays(e,Items.OAK_PLANKS) && !e.highlight())
                && known.stream().anyMatch(e -> displays(e,Items.IRON_BLOCK) && e.highlight()), "saved recipe highlights");
            checkSlot(0,Items.COBBLESTONE,5);
            checkSlot(8,Items.IRON_BLOCK,3);
            checkSlot(10,Items.OAK_PLANKS,20);
            checkSlot(40,Items.COBBLESTONE,64);
            checkQuiet(710);
            return;
        }
        check(known.isEmpty(), "new player has recipes");
        send(server,new ServerboundRecipeBookChangeSettingsPacket(RecipeBookType.CRAFTING,true,true));
        give(9,Items.OAK_LOG,2);
        fullClick(0,9,0,ContainerInput.PICKUP);
        var preview = fullClick(0,1,0,ContainerInput.PICKUP);
        check(craftingUpdates.size() == 1, "missing personal recipe update");
        var planks = preview.items().getFirst();
        check(recipeAwards.isEmpty(), "preview unlocked a recipe");
        check(planks.is(Items.OAK_PLANKS) && planks.getCount() == 4
            && preview.items().get(1).getCount() == 2, "player recipe preview");
        var first = fullClick(0,0,1,ContainerInput.PICKUP);
        check(recipeAwards.size() == 1 && displays(recipeAwards.getFirst(),Items.OAK_PLANKS)
            && recipeAwards.getFirst().notification() && recipeAwards.getFirst().highlight(), "first recipe award");
        send(server,new ServerboundRecipeBookSeenRecipePacket(recipeAwards.getFirst().contents().id()));
        check(craftingUpdates.size() == 1 && craftingUpdates.getFirst().getItem().getCount() == 4,
            "unchanged result must still be sent");
        check(first.carriedItem().getCount() == 4 && first.items().get(1).getCount() == 1, "right-click result");
        var second = fullClick(0,0,0,ContainerInput.PICKUP);
        check(second.carriedItem().getCount() == 8 && second.items().get(1).isEmpty()
            && second.items().getFirst().isEmpty(), "result did not consume ingredients");
        fullClick(0,10,0,ContainerInput.PICKUP);
        give(11,Items.OAK_LOG,3);
        var planksId = recipeAwards.getFirst().contents().id();
        for (int count = 1; count <= 3; count++) {
            send(server,new ServerboundPlaceRecipePacket(0,planksId,count == 3));
            // InventoryMenu.setItem notifies for all four cleared slots.
            for (int i=0;i<4;i++) placedRecipeSlot(0,0,Items.AIR,0);
            placedRecipeSlot(0,0,Items.OAK_PLANKS,4);
            placedRecipeSlot(0,1,Items.OAK_LOG,count);
            placedRecipeSlot(0,11,Items.OAK_LOG,3-count);
        }
        send(server,new ServerboundPlaceRecipePacket(0,planksId,true));
        checkQuiet(719);
        var batch = fullClick(0,0,0,ContainerInput.QUICK_MOVE);
        check(craftingUpdates.stream().map(p -> p.getItem().getCount()).toList().equals(List.of(4, 4, 0)),
            "shift craft skipped an intermediate result");
        check(batch.items().get(1).isEmpty() && batch.items().get(10).getCount() == 20, "repeated quick craft");
        check(recipeAwards.size() == 1, "duplicate unlock");
        send(server,new ServerboundPlaceRecipePacket(0,planksId,false));
        for (int i=0;i<4;i++) placedRecipeSlot(0,0,Items.AIR,0);
        var ghost = next(ClientboundPlaceGhostRecipePacket.class);
        check(ghost.containerId() == 0 && ghost.recipeDisplay().result() instanceof SlotDisplay.ItemStackSlotDisplay missing
            && missing.stack().item().value() == Items.OAK_PLANKS, "wrong ghost recipe");
        send(server,new ServerboundContainerClosePacket(0));
        command("setblock 42 64 40 crafting_table");
        checkUpdate(TARGET.above(),Blocks.CRAFTING_TABLE);
        message("Changed the block at 42, 64, 40");
        give(9,Items.IRON_INGOT,9);
        give(11,Items.COBBLESTONE,9);
        give(12,Items.IRON_INGOT,18);
        give(45,Items.COBBLESTONE,60);
        switchMode(GameType.SURVIVAL, "Survival", true);
        var hit = new BlockHitResult(new Vec3(42.5,65,40.5),Direction.UP,TARGET.above(),false);
        send(server,new ServerboundUseItemOnPacket(InteractionHand.MAIN_HAND,hit,25));
        var open = next(ClientboundOpenScreenPacket.class);
        check(open.getType() == MenuType.CRAFTING, "wrong workbench type");
        int id = open.getContainerId();
        var table = next(ClientboundContainerSetContentPacket.class);
        check(table.containerId() == id && table.items().size() == 46 && table.items().get(10).getCount() == 9, "workbench layout");
        checkBlockAck(25);
        fullClick(id,10,0,ContainerInput.PICKUP);
        for (int i=1;i<=9;i++) {
            var grid = fullClick(id,i,1,ContainerInput.PICKUP);
            check(grid.items().get(i).is(Items.IRON_INGOT) && grid.carriedItem().getCount() == 9-i,"workbench ingredient");
            if (i == 9) check(grid.items().getFirst().is(Items.IRON_BLOCK), "workbench preview");
        }
        var result = fullClick(id,0,0,ContainerInput.QUICK_MOVE);
        check(craftingUpdates.size() == 9 && craftingUpdates.get(7).getItem().is(Items.IRON_NUGGET),
            "missing intermediate single-ingot recipe");
        check(recipeAwards.size() == 2 && displays(recipeAwards.getLast(),Items.IRON_BLOCK)
            && recipeAwards.getLast().notification() && recipeAwards.getLast().highlight(), "workbench recipe award");
        check(result.items().get(45).is(Items.IRON_BLOCK) && result.items().subList(0,10).stream()
            .allMatch(stack -> stack.isEmpty()), "workbench consumption or output");
        var ironId = recipeAwards.getLast().contents().id();
        send(server,new ServerboundPlaceRecipePacket(0,ironId,true)); // stale menu
        checkQuiet(721);
        send(server,new ServerboundPlaceRecipePacket(id,ironId,true));
        placedRecipeSlot(id,0,Items.IRON_BLOCK,1);
        for (int i=1;i<=9;i++) placedRecipeSlot(id,i,Items.IRON_INGOT,2);
        placedRecipeSlot(id,13,Items.AIR,0);
        var blocks = fullClick(id,0,0,ContainerInput.QUICK_MOVE);
        check(blocks.items().get(45).is(Items.IRON_BLOCK) && blocks.items().get(45).getCount() == 3
            && recipeAwards.size() == 2, "workbench max placement");
        // Leave one ingredient in each of two cells and seven on the cursor.
        // A forced close first fills the offhand, then returns the grid.
        fullClick(id,12,0,ContainerInput.PICKUP);
        fullClick(id,1,1,ContainerInput.PICKUP);
        fullClick(id,2,1,ContainerInput.PICKUP);
        send(server,new ServerboundMovePlayerPacket.PosRot(new Vec3(33.5,64,40.5),0,0,true,false));
        check(next(ClientboundContainerClosePacket.class).getContainerId() == id, "workbench out of range");
        checkSlot(40,Items.COBBLESTONE,64);
        for (int n=3;n<=5;n++) checkSlot(0,Items.COBBLESTONE,n);
        send(server,new ServerboundMovePlayerPacket.PosRot(SPAWN,0,0,true,false));
        switchMode(GameType.CREATIVE, "Creative", true);
        checkQuiet(711);
    }

    void checkExperience(int min, int max) throws Exception {
        long deadline = System.nanoTime() + 8_000_000_000L;
        do {
            checkQuiet(916);
            if (experience >= min && orbs.isEmpty()) break;
            Thread.sleep(30);
        } while (System.nanoTime() < deadline);
        check(experience >= min && experience <= max && orbs.isEmpty(),
            "unexpected experience " + experience + " with remaining orbs " + orbs);
        Bootstrap.realStdoutPrintln("TRACE collected XP " + experience);
    }

    ItemEnchantments giveMendingPickaxe(int slot, int damage) throws IOException {
        var levels = new ItemEnchantments.Mutable(ItemEnchantments.EMPTY);
        levels.set(registries.getOrThrow(Enchantments.MENDING), 1);
        var enchanted = levels.toImmutable();
        give(slot, Items.IRON_PICKAXE, 1, DataComponentPatch.builder()
            .set(DataComponents.ENCHANTMENTS, enchanted).set(DataComponents.DAMAGE, damage).build());
        return enchanted;
    }

    private void enchantedTool(ItemStack tool, boolean upgraded) {
        var expected = new ItemEnchantments.Mutable(ItemEnchantments.EMPTY);
        expected.set(registries.getOrThrow(Enchantments.MENDING), 1);
        expected.set(registries.getOrThrow(Enchantments.UNBREAKING), 3);
        if (upgraded) expected.set(registries.getOrThrow(Enchantments.EFFICIENCY), 6);
        check(tool.is(Items.IRON_PICKAXE) && tool.getCount() == 1 && tool.getDamageValue() == 7
            && expected.toImmutable().equals(tool.get(DataComponents.ENCHANTMENTS)), "wrong enchanted pickaxe " + tool);
    }

    private void enchantCommand(boolean restart) throws Exception {
        var teleport = join(SPAWN);
        initialView(false);
        accept(teleport);
        check(permissionLevel == 2 && initialSlot == 0, "enchant command setup");
        if (restart) {
            var restored = next(ClientboundSetPlayerInventoryPacket.class);
            check(restored.slot() == 0, "wrong restored tool slot");
            enchantedTool(restored.contents(), false);
        } else {
            commandSuggestions(576, "/enchant @s unbr", "minecraft:unbreaking");
            command("enchant @s unbreaking");
            globalFailure(next(ClientboundSystemChatPacket.class), Component.translatable("commands.enchant.failed.itemless", name));
            giveMendingPickaxe(36, 7);
        }

        // The level check runs before the target task and retains its translation.
        int limit = restart ? 255 : 5;
        command("enchant @s efficiency " + (limit + 1));
        var rejected = next(ClientboundSystemChatPacket.class);
        var error = Component.translatable("commands.enchant.failed.level", limit + 1, limit);
        check(!rejected.overlay() && rejected.content().equals(Component.empty().append(error).withStyle(ChatFormatting.RED)),
            "wrong enchant cap " + rejected);

        // The command refused above becomes legal when Canvas raises the limit on restart.
        command(restart ? "enchant @s efficiency 6" : "enchant @s minecraft:unbreaking 3");
        var fullName = Enchantment.getFullname(registries.getOrThrow(
            restart ? Enchantments.EFFICIENCY : Enchantments.UNBREAKING), restart ? 6 : 3);
        var reply = next(ClientboundSystemChatPacket.class);
        var key = "commands.enchant.success.single";
        check(!reply.overlay() && reply.content().getContents() instanceof TranslatableContents text
            && text.getKey().equals(key) && text.getArgs().length == 2 && fullName.equals(text.getArgs()[0])
            && reply.content().getString().equals(Component.translatable(key, fullName, name).getString()),
            "wrong enchant success " + reply);
        var slot = next(ClientboundContainerSetSlotPacket.class);
        check(slot.getContainerId() == 0 && slot.getSlot() == 36, "wrong enchanted slot");
        enchantedTool(slot.getItem(), restart);
        if (restart) checkEfficiency(37);
        command("enchant @s unbreaking");
        globalFailure(next(ClientboundSystemChatPacket.class), Component.translatable(
            "commands.enchant.failed.incompatible", Component.translatable("item.minecraft.iron_pickaxe").getString()));
        checkQuiet(578);
    }

    private void checkEfficiency(double expected) throws Exception {
        var attrs = next(ClientboundUpdateAttributesPacket.class);
        check(attrs.getEntityId() == entityId && attrs.getValues().stream().anyMatch(a ->
             a.attribute().equals(net.minecraft.world.entity.ai.attributes.Attributes.MINING_EFFICIENCY)
             && a.modifiers().size() == 1 && a.modifiers().iterator().next().amount() == expected),
             "missing efficiency attribute");
    }

    private void enchantedMining() throws Exception {
        var teleport = join(SPAWN);
        initialView(false);
        accept(teleport);
        send(server, new ServerboundMovePlayerPacket.PosRot(SPAWN, 0, 0, true, false));
        var levels = new ItemEnchantments.Mutable(ItemEnchantments.EMPTY);
        levels.set(registries.getOrThrow(Enchantments.EFFICIENCY), 10);
        levels.set(registries.getOrThrow(Enchantments.MENDING), 1);
        var enchanted = levels.toImmutable();
        give(36, Items.IRON_PICKAXE, 1, DataComponentPatch.builder()
             .set(DataComponents.ENCHANTMENTS, enchanted).set(DataComponents.DAMAGE, 1).build());
        checkEfficiency(101);
        command("setblock 42 64 41 diamond_ore");
        checkUpdate(PLACED, Blocks.DIAMOND_ORE);
        message("Changed the block at 42, 64, 41");
        switchMode(GameType.SURVIVAL, "Survival", true);
        // This creative-supplied level produces an instant break even on
        // diamond ore. No STOP_DESTROY_BLOCK is sent.
        send(server, new ServerboundPlayerActionPacket(ServerboundPlayerActionPacket.Action.START_DESTROY_BLOCK,
             PLACED, Direction.UP, 60));
        checkUpdate(PLACED, Blocks.AIR);
        var tool = next(ClientboundSetPlayerInventoryPacket.class);
        check(tool.slot() == 0 && tool.contents().getDamageValue() == 2
            && enchanted.equals(tool.contents().get(DataComponents.ENCHANTMENTS)), "enchanted mining wear");
        checkBlockAck(60);
        repairExpected = enchanted;
        itemSpawn(Items.DIAMOND, 1);
        send(server, new ServerboundMovePlayerPacket.PosRot(new Vec3(42.5,64,41.5), 0, 0, true, false));
        checkSlot(1, Items.DIAMOND, 1);
        collect(1);
        checkExperience(2, 6);
        check(repaired, "missing Mending before XP credit");
        send(server, new ServerboundSetCarriedItemPacket(1));
        var reset = next(ClientboundUpdateAttributesPacket.class);
        check(reset.getValues().stream().allMatch(a -> a.modifiers().isEmpty()), "stale tool attributes");
        checkQuiet(918);
    }

    private void harvest(boolean restart) throws Exception {
        var teleport = restart ? join(SPAWN,GameType.SURVIVAL,GameType.CREATIVE) : join(SPAWN);
        initialView(false);
        accept(teleport);
        if (!restart) {
            send(server,new ServerboundMovePlayerPacket.PosRot(SPAWN,0,0,true,false));
            give(36,Items.IRON_PICKAXE,1);
            command("setblock 42 64 41 diamond_ore");
            checkUpdate(PLACED, Blocks.DIAMOND_ORE);
            message("Changed the block at 42, 64, 41");
            switchMode(GameType.SURVIVAL,"Survival",true);
            send(server,new ServerboundPlayerActionPacket(ServerboundPlayerActionPacket.Action.START_DESTROY_BLOCK,
                PLACED,Direction.UP,50));
            checkBlockAck(50);
            send(server,new ServerboundPlayerActionPacket(ServerboundPlayerActionPacket.Action.STOP_DESTROY_BLOCK,
                PLACED,Direction.UP,51));
            checkBlockAck(51);
            checkUpdate(PLACED,Blocks.AIR);
        }
        var tool = next(ClientboundSetPlayerInventoryPacket.class);
        check(tool.slot() == 0 && tool.contents().is(Items.IRON_PICKAXE) && tool.contents().getDamageValue() == 1,
            "one use of pre-harvest pickaxe");
        if (!restart) {
            itemSpawn(Items.DIAMOND,1);
            send(server,new ServerboundMovePlayerPacket.PosRot(new Vec3(42.5,64,41.5),0,0,true,false));
        }
        checkSlot(1,Items.DIAMOND,1);
        if (!restart) {
            collect(1);
            checkExperience(3, 7);
            check(orbSpawns > 0, "no visible experience drops from diamond ore");
            send(server,new ServerboundMovePlayerPacket.PosRot(SPAWN,0,0,true,false));
        }
        if (restart) checkExperience(3, 7);
        checkQuiet(911);
    }

    private void ground(String phase) throws Exception {
        if (phase.equals("pickedUp")) {
            var teleport = join(SPAWN);
            initialView(false);
            checkSlot(0,Items.DIAMOND,13);
            accept(teleport);
            checkQuiet(383);
            return;
        }
        var teleport = join(SPAWN);
        initialView(false);
        accept(teleport);
        if (phase.equals("throw") || phase.equals("regionPickup")) {
            give(36,Items.DIAMOND,13);
            send(server,new ServerboundPlayerActionPacket(ServerboundPlayerActionPacket.Action.DROP_ALL_ITEMS,
                BlockPos.ZERO,Direction.DOWN,0));
            var slot = next(ClientboundSetPlayerInventoryPacket.class);
            check(slot.slot() == 0 && slot.contents().isEmpty(), "hotbar stack still present");
            itemSpawn(Items.DIAMOND,13);
            check(itemPosition.y > 65 && itemPosition.z >= 40.5, "throw position");
            boolean floor = false;
            for (int i = 0; i < 50 && !floor; i++) {
                floor = next(ClientboundEntityPositionSyncPacket.class).onGround();
            }
            check(floor && Math.abs(itemPosition.y-64) < 0.0001 && itemPosition.z > 42, "ground collision");
            checkQuiet(381);
            if (phase.equals("throw")) return;

            int original = trackedItem;
            travel("tp 1576.5 64 40.5", DISTANT, 2, 98, original);
            trackedItem = -1;
            checkQuiet(384);
            command("spawn");
            accept(checkTransfer(SPAWN, false));
            view(2, 98, Blocks.GRASS_BLOCK, Blocks.AIR);
            itemSpawn(Items.DIAMOND,13);
            check(trackedItem == original, "drop was replaced on owner transfer");
        } else {
            itemSpawn(Items.DIAMOND,13);
        }
        check(itemPosition.z > 42 && itemPosition.y >= 63.9999, "saved ground position");
        var near = new Vec3(itemPosition.x,64,itemPosition.z+0.5);
        send(server,new ServerboundMovePlayerPacket.PosRot(near,0,0,true,false));
        checkSlot(0,Items.DIAMOND,13);
        collect(13);
        send(server,new ServerboundMovePlayerPacket.PosRot(SPAWN,0,0,true,false));
        checkQuiet(382);
    }

    private void mounted(String visit) throws Exception {
        var parts = visit.split(",");
        boolean nether = parts[0].equals("mountedNether");
        var compass = new Vec3(Integer.parseInt(parts[1]) + .5, Integer.parseInt(parts[2]), Integer.parseInt(parts[3]) + .5);
        lastLogin = next(ClientboundLoginPacket.class);
        entityId = lastLogin.playerId();
        var info = lastLogin.commonPlayerSpawnInfo();
        switchLevel(info);
        var type = info.dimensionType().value();
        check(lastLogin.levels().equals(Set.of(Level.OVERWORLD, Level.NETHER, Level.END)), "mounted level keys");
        check(!info.isFlat() && info.dimension() == (nether ? Level.NETHER : Level.END)
            && info.seaLevel() == (nether ? 32 : 0) && info.portalCooldown() == 300
            && type.height() == 256 && type.minY() == 0 && type.hasSkyLight() != nether, "mounted spawn data " + info);
        initialState(GameType.CREATIVE);
        initialCommands();
        int centerX = 6;
        var teleport = checkPosition(new Vec3(104.5, 150, 40.5));
        initialLevel(compass, GameType.CREATIVE, centerX, () -> {});
        var remaining = grid(centerX);
        var palettes = PalettedContainerFactory.create(registries);
        boolean expectedStone = false;
        int total = 0;
        while (!remaining.isEmpty()) {
            next(ClientboundChunkBatchStartPacket.class);
            int batchCount = 0;
            while (true) {
                var packet = next(ClientboundLevelChunkWithLightPacket.class, ClientboundChunkBatchFinishedPacket.class);
                if (packet instanceof ClientboundChunkBatchFinishedPacket finish) {
                    check(batchCount > 0 && finish.batchSize() == batchCount, "mounted batch");
                    send(server, new ServerboundChunkBatchReceivedPacket(10.0f));
                    break;
                }
                var chunk = (ClientboundLevelChunkWithLightPacket) packet;
                check(remaining.remove(new ChunkPos(chunk.x(), chunk.z())), "wrong mounted chunk");
                var light = chunk.lightData();
                checkLayers(light.blockYMask(), light.emptyBlockYMask(), light.blockUpdates(), 18);
                checkLayers(light.skyYMask(), light.emptySkyYMask(), light.skyUpdates(), nether ? 0 : 18);
                if (nether) check(light.skyUpdates().isEmpty(), "skylight in Nether");
                var data = chunk.chunkData().getReadBuffer();
                try {
                    for (int y = 0; y < 16; y++) {
                        var section = new LevelChunkSection(palettes, null, null, y);
                        section.read(data);
                        expectedStone |= section.maybeHas(state -> state.is(nether ? Blocks.NETHERRACK : Blocks.END_STONE));
                    }
                    check(!data.isReadable(), "trailing dimension section bytes");
                } finally {
                    data.release();
                }
                ++batchCount;
            }
            total += batchCount;
        }
        check(expectedStone && remaining.isEmpty(), "missing dimension terrain");
        check(total == 25, "mounted chunk count");
        chunkCenter = new ChunkPos(centerX, 2);
        chunkRadius = 2;
        accept(teleport);
        send(server, new ServerboundSetCarriedItemPacket(4));
        if (!nether) {
            var boss = new ClientboundBossEventPacket.Handler() {
                boolean added;

                @Override public void add(UUID id, Component title, float progress, BossEvent.BossBarColor color,
                        BossEvent.BossBarOverlay overlay, boolean darken, boolean music, boolean fog) {
                    check(title.equals(Component.translatable("entity.minecraft.ender_dragon")) && progress == 1
                        && color == BossEvent.BossBarColor.PINK && overlay == BossEvent.BossBarOverlay.PROGRESS
                        && !darken && music && fog, "incorrect Ender Dragon boss bar");
                    added = true;
                }
            };
            next(ClientboundBossEventPacket.class).dispatch(boss);
            check(boss.added, "missing Ender Dragon boss bar add");
        }
        checkQuiet(947);
    }

    private void terrain(boolean reopened) throws Exception {
        var login = next(ClientboundLoginPacket.class);
        entityId = login.playerId();
        var info = login.commonPlayerSpawnInfo();
        check(!info.isFlat() && info.dimension() == Level.OVERWORLD
            && info.seed() == net.minecraft.world.level.biome.BiomeManager.obfuscateSeed(-123456789L),
            "terrain join seed");
        initialState(GameType.CREATIVE);
        initialCommands();
        var teleport = next(ClientboundPlayerPositionPacket.class);
        var spawn = teleport.change().position();
        check(spawn.x == 40.5 && spawn.z == 40.5 && spawn.y == Math.floor(spawn.y) && spawn.y >= 0 && spawn.y <= 300, "terrain spawn " + spawn);
        int top = (int)spawn.y;
        var edit = new BlockPos(42,top+3,40);
        initialLevel(spawn, GameType.CREATIVE);
        var remaining = grid(2);
        var palettes = PalettedContainerFactory.create(registries);
        boolean biome = false;
        boolean ore = false;
        boolean vegetation = false;
        var heights = new HashSet<Integer>();
        int total = 0;
        while (!remaining.isEmpty()) {
            next(ClientboundChunkBatchStartPacket.class);
            int batchCount = 0;
            while (true) {
                var packet = next(ClientboundLevelChunkWithLightPacket.class, ClientboundChunkBatchFinishedPacket.class);
                if (packet instanceof ClientboundChunkBatchFinishedPacket finish) {
                    check(batchCount > 0 && finish.batchSize() == batchCount, "terrain batch");
                    send(server, new ServerboundChunkBatchReceivedPacket(10.0f));
                    break;
                }
                var chunk = (ClientboundLevelChunkWithLightPacket) packet;
                check(remaining.remove(new ChunkPos(chunk.x(),chunk.z())), "unexpected terrain chunk");
                checkLight(chunk.lightData());
                var data = chunk.chunkData().getReadBuffer();
                int surface = -65;
                try {
                    for (int y = -4; y < 20; ++y) {
                        var section = new LevelChunkSection(palettes, null, null, y);
                        section.read(data);
                        biome |= !section.getNoiseBiome(0,0,0).is(Biomes.PLAINS);
                        vegetation |= section.maybeHas(state -> state.is(Blocks.SHORT_GRASS) || state.is(Blocks.FERN)
                            || state.is(Blocks.TALL_GRASS) || state.is(Blocks.POPPY) || state.is(Blocks.DANDELION));
                        ore |= section.maybeHas(state -> state.is(Blocks.COAL_ORE) || state.is(Blocks.DEEPSLATE_DIAMOND_ORE));
                        if (y == -4) check(section.getBlockState(8,0,8).is(Blocks.BEDROCK), "missing bottom bedrock");
                        for (int k = 0; k < 16; ++k) {
                            if (!section.getBlockState(8,k,8).isAir()) surface = y*16+k;
                        }
                        if (chunk.x() == 2 && chunk.z() == 2 && y == edit.getY() >> 4) {
                            check(section.getBlockState(10,edit.getY() & 15,8).is(Blocks.GOLD_BLOCK) == reopened,
                                  "saved preview edit");
                        }
                    }
                    check(!data.isReadable(), "trailing terrain bytes");
                } finally {
                    data.release();
                }
                heights.add(surface);
                if (chunk.x() == 2 && chunk.z() == 2) {
                    check(surface + 1 == top, "spawn height does not match terrain");
                    check(sky(chunk.lightData(), new BlockPos(40,top,40)) == 15, "dark surface");
                }
                ++batchCount;
            }
            total += batchCount;
        }
        check(remaining.isEmpty() && vegetation && ore && biome && heights.size() > 1, "flat or incomplete terrain");
        check(total == 25, "terrain chunk count");
        accept(teleport);
        command("seed");
        message("Seed: [-123456789]");
        if (!reopened) {
            command("setblock ~2 ~3 ~ gold_block");
            checkUpdate(edit, Blocks.GOLD_BLOCK);
            message("Changed the block at 42, " + edit.getY() + ", 40");
        }
        checkQuiet(226);
    }

    private void checkClocksAfterRestart() throws Exception {
        var teleport = join(new Vec3(39.5,65,40.5));
        initialView(false);
        accept(teleport);
        checkQuiet(180);
        check(worldTime >= 49000 && gameTime >= 0, "world clocks lost on restart");
    }

    private void playerLatency() throws Exception {
        var initial = join(SPAWN);
        initialView(false);
        accept(initial);
        var info = next(ClientboundPlayerInfoUpdatePacket.class);
        check(info.entries().size() == 1 && info.entries().getFirst().profileId().equals(uuid), "initial player latency");
        // Hold one challenge until the next one arrives to make its round trip
        // observable even on loopback. Reply in order for the normal listener.
        var first = next(ClientboundKeepAlivePacket.class);
        var second = next(ClientboundKeepAlivePacket.class);
        send(server, new ServerboundKeepAlivePacket(first.getId()));
        send(server, new ServerboundKeepAlivePacket(second.getId()));
        for (int i = 0; i < 6; ++i) {
            var update = next(ClientboundPlayerInfoUpdatePacket.class);
            check(update.actions().equals(EnumSet.of(ClientboundPlayerInfoUpdatePacket.Action.UPDATE_LATENCY))
                && update.entries().size() == 1 && update.entries().getFirst().profileId().equals(uuid),
                "player list update");
            if (update.entries().getFirst().latency() > 0) return;
        }
        throw new AssertionError("no latency measured after two keepalive replies");
    }

    private List<ClientboundTrackedWaypointPacket> waypoints;

    private void expectWaypoint(ClientboundTrackedWaypointPacket expected) throws Exception {
        var actual = waypoints.isEmpty() ? next(ClientboundTrackedWaypointPacket.class) : waypoints.removeFirst();
        // The operation enum and concrete waypoint data are private in Canvas.
        var observed = Unpooled.buffer();
        var reference = Unpooled.buffer();
        try {
            client.codec().encode(observed, actual);
            client.codec().encode(reference, expected);
            check(observed.equals(reference), name + " unexpected locator packet " + actual);
        } finally {
            observed.release();
            reference.release();
        }
    }

    private static void movementTracking(int port) throws Exception {
        try (Socket first = new Socket(); Socket second = new Socket()) {
            var a = new LocalClient(first, port, "RustoliaA", null);
            var initialA = a.join(SPAWN);
            a.initialView(false);
            var b = new LocalClient(second, port, "RustoliaB", a);
            var initialB = b.join(SPAWN);
            b.initialView(false);
            a.waypoints = new ArrayList<>();
            b.waypoints = new ArrayList<>();
            a.accept(initialA);
            a.checkQuiet(100);
            b.accept(initialB);
            a.checkTabEntry(b);
            boolean grounded = a.checkSpawn(b);
            b.checkTabEntry(a);
            b.checkSpawn(a);

            var markA = ClientboundTrackedWaypointPacket.addWaypointPosition(a.uuid, Waypoint.Icon.NULL, BlockPos.containing(SPAWN));
            var markB = ClientboundTrackedWaypointPacket.addWaypointPosition(b.uuid, Waypoint.Icon.NULL, BlockPos.containing(SPAWN));
            a.expectWaypoint(markB);
            b.expectWaypoint(markA);
            b.send(b.server, new ServerboundMovePlayerPacket.Rot(90, -45, grounded, false));
            var rot = a.next(ClientboundMoveEntityPacket.Rot.class);
            check(!rot.hasPosition() && rot.hasRotation() && rot.getYRot() == 90 && rot.getXRot() == -45
                && rot.isOnGround() == grounded, "body turn");
            check(a.next(ClientboundRotateHeadPacket.class).getYHeadRot() == 90, "head turn");

            var target = SPAWN.add(.625, 0, -.25);
            b.send(b.server, new ServerboundMovePlayerPacket.Pos(target, grounded, false));
            var move = a.next(ClientboundMoveEntityPacket.Pos.class);
            check(!move.hasRotation() && move.getPositionDelta() instanceof VecDelta.Linear d
                && d.xa() == 2560 && d.ya() == 0 && d.za() == -1024, "linear delta");
            a.expectWaypoint(ClientboundTrackedWaypointPacket.updateWaypointPosition(b.uuid, Waypoint.Icon.NULL, BlockPos.containing(target)));

            b.send(b.server, new ServerboundMovePlayerPacket.PosRot(SPAWN, 0, 0, grounded, false));
            var both = a.next(ClientboundMoveEntityPacket.PosRot.class);
            check(both.getYRot() == 0 && both.getXRot() == 0 && both.getPositionDelta() instanceof VecDelta.Linear d
                && d.xa() == -2560 && d.ya() == 0 && d.za() == 1024, "combined move and turn");
            check(a.next(ClientboundRotateHeadPacket.class).getYHeadRot() == 0, "head reset");
            a.expectWaypoint(ClientboundTrackedWaypointPacket.updateWaypointPosition(b.uuid, Waypoint.Icon.NULL, BlockPos.containing(SPAWN)));

            b.send(b.server, new ServerboundMovePlayerPacket.StatusOnly(!grounded, false));
            var sync = a.next(ClientboundEntityPositionSyncPacket.class);
            check(sync.id() == b.entityId && sync.onGround() != grounded
                && sync.position().endPosition().equals(SPAWN), "ground state resync");
            a.plotRule("locator_bar", "false");
            a.expectWaypoint(ClientboundTrackedWaypointPacket.removeWaypoint(b.uuid));
            b.expectWaypoint(ClientboundTrackedWaypointPacket.removeWaypoint(a.uuid));
            a.plotRule("locator_bar", "true");
            a.expectWaypoint(markB);
            b.expectWaypoint(markA);
            a.checkQuiet(200);
            b.checkQuiet(202);
            check(a.waypoints.isEmpty() && b.waypoints.isEmpty(), "duplicate locator updates");
        }
    }

    private static void multiplayer(int port) throws Exception {
        try (Socket first = new Socket()) {
            var a = new LocalClient(first, port, "RustoliaA", null);
            var initialA = a.join(SPAWN);
            a.initialView(false);
            LocalClient b;
            try (Socket second = new Socket()) {
                b = new LocalClient(second, port, "RustoliaB", a);
                var initialB = b.join(SPAWN);
                b.initialView(false);
                check(a.entityId != b.entityId && !a.uuid.equals(b.uuid), "duplicate player identity");
                // Neither player has acknowledged the initial teleport yet.
                a.checkQuiet(10);
                b.checkQuiet(20);
                a.accept(initialA);
                a.checkQuiet(25);
                b.accept(initialB);
                a.checkTabEntry(b);
                a.checkSpawn(b);
                b.checkTabEntry(a);
                b.checkSpawn(a);

                a.give(36, Items.STONE, 1);
                b.equipment(a, EquipmentSlot.MAINHAND, Items.STONE);
                a.command("list");
                a.message("There are 2 of a max of 4 players online: RustoliaA, RustoliaB");
                b.command("say Hello, world!");
                a.unsignedChat(b.name, ChatType.SAY_COMMAND, "Hello, world!", "[RustoliaB] Hello, world!");
                b.unsignedChat(b.name, ChatType.SAY_COMMAND, "Hello, world!", "[RustoliaB] Hello, world!");
                a.breakBlock(TARGET, 17);
                var particles = b.next(ClientboundLevelEventPacket.class);
                check(particles.getType() == net.minecraft.world.level.block.LevelEvent.PARTICLES_AND_SOUND_DESTROY_BLOCK
                    && particles.getPos().equals(TARGET) && particles.getData() == Block.getId(Blocks.GRASS_BLOCK.defaultBlockState())
                    && !particles.isGlobalEvent(), "incorrect observed block break particles " + particles.getType()
                        + " at " + particles.getPos() + " with data " + particles.getData());
                b.checkUpdate(TARGET, Blocks.AIR);
                b.travel("tp 1576.5 64 40.5", DISTANT, 2, 98, a);
                a.checkRemoval(b);
                b.breakBlock(REMOTE_TARGET, 29);
                a.checkQuiet(30);

                b.travel("spawn", SPAWN, 98, 2);
                b.checkSpawn(a);
                b.equipment(a, EquipmentSlot.MAINHAND, Items.STONE);
                a.checkSpawn(b);
            }
            a.checkRemoval(b);
            var info = a.next(ClientboundPlayerInfoRemovePacket.class);
            check(info.profileIds().equals(List.of(b.uuid)), "wrong profile left the tab list");
            a.checkQuiet(40);
        }
    }

    static void bootstrap() {
        SharedConstants.tryDetectVersion();
        // Bootstrap redirects stderr through an asynchronous logger. Keep
        // failures in the Gradle test output even on an immediate JVM exit.
        PrintStream errors = System.err;
        Thread.currentThread().setUncaughtExceptionHandler((thread, error) -> {
            error.printStackTrace(errors);
            errors.flush();
        });
        Bootstrap.bootStrap();
    }

    public static void main(String[] args) throws Exception {
        bootstrap();
        int port = Integer.parseInt(args[0]);
        if (args[1].equals("scoreboard") || args[1].equals("scoreboardSaved")) {
            boolean saved = args[1].equals("scoreboardSaved");
            scoreboard(port, saved);
            Bootstrap.realStdoutPrintln("TRACE LocalClient " + args[1] + " verified " + (saved ? "25 chunks" : "2 players, 50 chunks"));
        } else if (Set.of("duel", "duelSaved", "duelFlush", "duelFilter", "duelShield", "duelSword", "duelSwordOff").contains(args[1])) {
            duel(port, args[1]);
            Bootstrap.realStdoutPrintln("TRACE LocalClient " + args[1] + " verified 2 players, 50 chunks");
        } else if (Set.of("thrownSurvival", "thrownCreative", "pearl").contains(args[1])) {
            thrown(port, args[1]);
            Bootstrap.realStdoutPrintln("TRACE LocalClient " + args[1] + " verified 2 players, 50 chunks");
        } else if (args[1].equals("xpBottle")) {
            try (Socket socket = new Socket()) {
                new LocalClient(socket, port, "RustoliaProbe", null).experienceBottle();
            }
            Bootstrap.realStdoutPrintln("TRACE LocalClient xpBottle verified 25 chunks");
        } else if (args[1].equals("cloudSaved")) {
            restoredCloud(port);
            Bootstrap.realStdoutPrintln("TRACE LocalClient cloudSaved verified 25 chunks");
        } else if (Set.of("splash", "splashSaved", "cloud").contains(args[1])) {
            splash(port, args[1]);
            Bootstrap.realStdoutPrintln("TRACE LocalClient " + args[1] + " verified 2 players, 50 chunks");
        } else if (args[1].equals("teams") || args[1].equals("teamsSaved")) {
            boolean saved = args[1].equals("teamsSaved");
            teams(port, saved);
            Bootstrap.realStdoutPrintln("TRACE LocalClient " + args[1] + " verified 2 players, " + (saved ? 50 : 75) + " chunks");
        } else if (args[1].equals("signs") || args[1].equals("signsSaved")) {
            boolean saved = args[1].equals("signsSaved");
            try (Socket socket = new Socket()) {
                new LocalClient(socket, port, "RustoliaProbe", null).signs(port, saved);
            }
            Bootstrap.realStdoutPrintln("TRACE LocalClient " + args[1] + " verified " + (saved ? "25 chunks" : "2 players, 50 chunks"));
        } else if (args[1].equals("bossbar") || args[1].equals("bossbarSaved")) {
            bossbar(port, args[1].equals("bossbarSaved"));
            Bootstrap.realStdoutPrintln("TRACE LocalClient " + args[1] + " verified 2 players, 50 chunks");
        } else if (args[1].equals("regionbar") || args[1].equals("regionbarSaved")) {
            try (Socket socket = new Socket()) {
                new LocalClient(socket, port, "RustoliaProbe", null).regionbar(args[1].equals("regionbarSaved"));
            }
            Bootstrap.realStdoutPrintln("TRACE LocalClient " + args[1] + " verified 25 chunks");
        } else if (args[1].equals("worldSpawn") || args[1].equals("worldSpawnSaved")) {
            boolean saved = args[1].equals("worldSpawnSaved");
            worldSpawn(port, saved);
            Bootstrap.realStdoutPrintln("TRACE LocalClient " + args[1] + " verified " + (saved ? "25 chunks" : "2 players, 50 chunks"));
        } else if (args[1].equals("triggerSaved")) {
            triggerSaved(port);
            Bootstrap.realStdoutPrintln("TRACE LocalClient triggerSaved verified 25 chunks");
        } else if (Set.of("xp", "clear", "give", "trigger", "effect", "effectSaved").contains(args[1])) {
            playerCommands(port, args[1]);
            Bootstrap.realStdoutPrintln("TRACE LocalClient " + args[1] + " verified 2 players, 50 chunks");
        } else if (args[1].equals("difficulty") || args[1].equals("difficultySaved")) {
            boolean restart = args[1].equals("difficultySaved");
            difficulty(port, restart);
            Bootstrap.realStdoutPrintln("TRACE LocalClient " + args[1] + " verified " + (restart ? "25 chunks" : "2 players, 50 chunks"));
        } else if (args[1].equals("containers") || args[1].equals("hopper")) {
            containers(port, args[1].equals("hopper"));
            Bootstrap.realStdoutPrintln("TRACE LocalClient " + args[1] + " verified 2 viewers, 50 chunks");
        } else if (args[1].equals("movementTracking")) {
            movementTracking(port);
            Bootstrap.realStdoutPrintln("TRACE LocalClient movementTracking verified 2 players, relative poses and head turns");
        } else if (args[1].equals("multiplayer")) {
            multiplayer(port);
            Bootstrap.realStdoutPrintln("TRACE LocalClient multiplayer verified 2 players, 100 chunks, 50 forgotten");
        } else {
            try (Socket socket = new Socket()) {
                var probe = new LocalClient(socket, port, "RustoliaProbe", null);
                probe.expectedTickRate = switch (args[1]) {
                    case "movementInputs" -> 60.0f;
                    case "brew", "brewed", "drink", "drank" -> 80.0f;
                    default -> 20.0f;
                };
                if (Set.of("copyFresh", "copyReopen", "copyMachines", "copyMachinesSaved").contains(args[1])) {
                    // SaveFixture omits difficulty_settings. Use the pinned
                    // level fallback, independent of the flat lab settings.
                    probe.expectedDifficulty = net.minecraft.world.level.LevelSettings.DifficultySettings.DEFAULT.difficulty();
                    if (args[1].startsWith("copyMachines")) probe.copiedMachines(args[1].equals("copyMachinesSaved"));
                    else probe.play(args[1].equals("copyReopen"));
                }
                else if (args[1].startsWith("mounted")) probe.mounted(args[1]);
                else if (args[1].equals("weather") || args[1].equals("weatherSaved")) probe.weather(args[1].equals("weatherSaved"));
                else if (args[1].equals("commands")) probe.commands();
                else if (args[1].equals("hiddenInventory")) probe.new HiddenInventory().run();
                else if (args[1].equals("stopwatch") || args[1].equals("stopwatchSaved"))
                    probe.stopwatch(args[1].equals("stopwatchSaved"));
                else if (args[1].equals("loadGate")) probe.loadGate();
                else if (args[1].equals("playerLatency")) probe.playerLatency();
                else if (Set.of("throw","pickup","pickedUp","regionPickup").contains(args[1])) probe.ground(args[1]);
                else if (args[1].equals("harvest") || args[1].equals("mined")) probe.harvest(args[1].equals("mined"));
                else if (args[1].equals("craft") || args[1].equals("crafted")) probe.crafting(args[1].equals("crafted"));
                else if (args[1].equals("hangingSigns") || args[1].equals("hangingSignsSaved"))
                    probe.hangingSigns(args[1].equals("hangingSignsSaved"));
                else if (args[1].equals("lectern") || args[1].equals("lecternSaved"))
                    probe.new LecternReader().visit(port, args[1].equals("lecternSaved"));
                else if (args[1].equals("shelf") || args[1].equals("shelfSaved"))
                    probe.shelf(port, args[1].equals("shelfSaved"));
                else if (args[1].equals("books") || args[1].equals("booksSaved")) probe.books(args[1].equals("booksSaved"));
                else if (args[1].equals("maps") || args[1].equals("mapsSaved")) probe.maps(args[1].equals("mapsSaved"));
                else if (args[1].equals("cartography") || args[1].equals("cartographySaved"))
                    probe.cartography(args[1].equals("cartographySaved"));
                else if (args[1].equals("fireworks") || args[1].equals("fireworksSaved"))
                    probe.fireworkCrafts(args[1].equals("fireworksSaved"));
                else if (args[1].equals("stew") || args[1].equals("stewSaved")) probe.stew(args[1].equals("stewSaved"));
                else if (args[1].equals("brew") || args[1].equals("brewed")) probe.brew(args[1].equals("brewed"));
                else if (args[1].equals("stonecutter") || args[1].equals("stonecut")) probe.stonecutter(args[1].equals("stonecut"));
                else if (args[1].equals("smithing") || args[1].equals("smithed")) probe.smithing(args[1].equals("smithed"));
                else if (args[1].equals("grindstone") || args[1].equals("groundBook")) probe.grindstone(args[1].equals("groundBook"));
                else if (args[1].equals("anvil") || args[1].equals("anvilSaved")) probe.anvil(args[1].equals("anvilSaved"));
                else if (args[1].equals("table") || args[1].equals("tableSaved")) probe.enchantingTable(args[1].equals("tableSaved"));
                else if (args[1].startsWith("smelt")) probe.smelt(args[1]);
                else if (args[1].equals("chorus")) probe.chorus();
                else if (args[1].equals("foodEffects")) probe.foodEffects();
                else if (args[1].equals("drink") || args[1].equals("drank")) probe.drink(args[1].equals("drank"));
                else if (args[1].equals("ominous") || args[1].equals("omenSaved")) probe.ominous(args[1].equals("omenSaved"));
                else if (args[1].equals("eat") || args[1].equals("fed")) probe.eat(args[1].equals("fed"));
                else if (args[1].equals("movementInputs")) probe.movementInputs();
                else if (args[1].equals("enchant") || args[1].equals("enchantSaved")) probe.enchantCommand(args[1].equals("enchantSaved"));
                else if (args[1].equals("enchantedMining")) probe.enchantedMining();
                else if (args[1].equals("armor")) probe.armor();
                else if (args[1].equals("spawnpoint")) probe.spawnpoint();
                else if (args[1].equals("buckets")) probe.buckets();
                else if (args[1].equals("spawners") || args[1].equals("spawnersSaved")) probe.spawners(args[1].equals("spawnersSaved"));
                else if (args[1].equals("mobs") || args[1].equals("mobsSaved")) probe.mobs(args[1].equals("mobsSaved"));
                else if (args[1].equals("husbandry") || args[1].equals("husbandrySaved")) probe.husbandry(args[1].equals("husbandrySaved"));
                else if (args[1].startsWith("breeding")) probe.breeding(args[1]);
                else if (args[1].equals("farming") || args[1].equals("farmingSaved")) probe.farming(args[1].equals("farmingSaved"));
                else if (args[1].equals("fruit")) probe.fruit();
                else if (args[1].equals("bamboo") || args[1].equals("bambooSaved")) probe.bamboo(args[1].equals("bambooSaved"));
                else if (Set.of("birch", "birchSaved", "paleOak", "paleOakSaved", "jungle", "jungleSaved").contains(args[1]))
                    probe.saplings(args[1]);
                else if (args[1].equals("leaves") || args[1].equals("leavesSaved")) probe.leaves(args[1].equals("leavesSaved"));
                else if (args[1].equals("snow") || args[1].equals("snowSaved")) probe.snow(args[1].equals("snowSaved"));
                else if (args[1].equals("cauldron")) probe.cauldron();
                else if (args[1].equals("mudBottles")) probe.mudBottles();
                else if (args[1].equals("bannerWash") || args[1].equals("bannerWashSaved")) probe.bannerWash(args[1].equals("bannerWashSaved"));
                else if (args[1].equals("loom") || args[1].equals("loomSaved")) probe.loom(args[1].equals("loomSaved"));
                else if (args[1].equals("ignition") || args[1].equals("ignitionSaved")) probe.ignition(args[1].equals("ignitionSaved"));
                else if (args[1].equals("liquid")) probe.liquidChannel();
                else if (args[1].equals("submerge")) probe.submerge();
                else if (args[1].startsWith("dead")) probe.deadLogin(args[1]);
                else if (Set.of("bed", "bedSaved", "sleep").contains(args[1])) probe.bed(args[1], port);
                else if (args[1].equals("vitals") || args[1].equals("respawned")) probe.vitals(args[1].equals("respawned"));
                else if (args[1].startsWith("doubleChest")) probe.doubleChest(args[1].equals("doubleChestSaved"));
                else if (args[1].startsWith("barrel")) probe.barrel(args[1].equals("barrelSaved"));
                else if (args[1].startsWith("chestLid")) probe.chestLid(args[1].equals("chestLidOverride"));
                else if (args[1].equals("torches")) probe.new TorchCircuit().run();
                else if (args[1].equals("doors") || args[1].equals("doorsSaved")) probe.doors(args[1].equals("doorsSaved"));
                else if (args[1].equals("gates") || args[1].equals("gatesSaved")) probe.gates(args[1].equals("gatesSaved"));
                else if (args[1].startsWith("redstone") || args[1].startsWith("repeater")
                    || args[1].startsWith("comparator")) probe.redstone(args[1]);
                else if (args[1].equals("chestSaved")) probe.savedChest();
                else if (args[1].equals("hopperSaved")) probe.savedHopper();
                else if (args[1].equals("clocks")) probe.checkClocksAfterRestart();
                else if (args[1].equals("modes") || args[1].equals("survival")) probe.modes(args[1].equals("survival"));
                else if (args[1].startsWith("terrain")) probe.terrain(args[1].equals("terrainSaved"));
                else probe.play(args[1].equals("reopen"));
            }
            int chunks = switch (args[1]) {
                case "lecternSaved", "shelfSaved" -> 50;
                case "spawnpoint" -> 50;
                case "commands" -> 35;
                case "armor" -> 50;
                case "regionPickup" -> 75;
                case "vitals" -> 100;
                case "bedSaved" -> 75;
                case "sleep" -> 50;
                case "deadDisconnect" -> 50;
                case "deadWait" -> 26;
                case "deadLogin" -> 51;
                default -> 25;
            };
            Bootstrap.realStdoutPrintln("TRACE LocalClient " + args[1] + " verified " + chunks + " chunks"
                + (args[1].equals("reopen") ? ", restored pose and selected stone" : ""));
        }
    }
}
