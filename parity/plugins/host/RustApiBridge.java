import java.lang.foreign.Arena;
import java.lang.foreign.FunctionDescriptor;
import java.lang.foreign.Linker;
import java.lang.foreign.MemorySegment;
import java.lang.foreign.SymbolLookup;
import java.lang.invoke.MethodHandle;
import java.lang.invoke.MethodHandles;
import java.nio.ByteBuffer;
import java.nio.charset.StandardCharsets;
import java.util.Arrays;
import java.util.ArrayList;
import java.util.List;
import java.util.UUID;
import java.util.function.BooleanSupplier;
import java.util.function.Consumer;
import java.util.function.IntBinaryOperator;
import java.util.function.IntUnaryOperator;
import org.bukkit.plugin.PluginLoadOrder;

import static java.lang.foreign.ValueLayout.ADDRESS;
import static java.lang.foreign.ValueLayout.JAVA_BYTE;
import static java.lang.foreign.ValueLayout.JAVA_DOUBLE;
import static java.lang.foreign.ValueLayout.JAVA_FLOAT;
import static java.lang.foreign.ValueLayout.JAVA_INT;
import static java.lang.foreign.ValueLayout.JAVA_LONG;

/** Synchronous Java bindings for the Rust plugin API. */
final class RustApiBridge {
    static final int HEIGHT_WRONG_OWNER = Integer.MIN_VALUE;
    static final int HEIGHT_UNAVAILABLE = Integer.MIN_VALUE + 1;
    static final int CACHE_ENTITY_TYPES = 1;
    static final int TILE_ENTITY_SNAPSHOTS = 1 << 1;
    record ChunkTicket(int x, int z, int plugin) {}
    enum ChunkTicketOperation { ADD, REMOVE, REMOVE_ALL }
    enum ChunkForceOperation { QUERY, CLEAR, SET }
    enum ChunkTicketRows { AT_CHUNK, ALL_PLUGINS, FORCE_LOADED }

    record Descriptor(byte[] paper, byte[] bukkit) {}
    record PreflightResult(int status, List<Integer> order) {}

    private static final FunctionDescriptor READ_DESCRIPTOR = FunctionDescriptor.of(JAVA_INT, JAVA_INT, JAVA_INT, JAVA_INT);
    private static final FunctionDescriptor VISIT = FunctionDescriptor.ofVoid(JAVA_INT);
    private static final FunctionDescriptor READ_BYTE = FunctionDescriptor.of(JAVA_INT, JAVA_INT);
    private static final FunctionDescriptor READ_KEY = FunctionDescriptor.of(JAVA_INT, JAVA_INT, JAVA_INT);

    static final int ADMISSION_UNAVAILABLE = -2;
    enum AdmissionControl { AVAILABLE, HAS_WHITELIST, SET_WHITELIST, ENFORCED, SET_ENFORCED, RELOAD }
    enum AdmissionEdit { WHITELISTED, WHITELIST, UNWHITELIST, BANNED, BAN, PARDON }
    enum AdmissionList {
        WHITELIST(-1), NAME(0), PROFILE(1), IP(2);

        final int code;

        AdmissionList(int code) {
            this.code = code;
        }
    }

    record AdmissionRow(UUID uuid, String target, long created, Long expiration, String reason, String source) {}

    private final MethodHandle admissionControl, admissionEdit, admissionEntries, receiveAdmission;

    private final Linker linker = Linker.nativeLinker();
    private final MethodHandle preflight, blockState, blockAt, blockSet, worldExchange, registry, health;
    private final MethodHandle advancementDefinition, advancementProgress, advancementChange;
    private final MethodHandle playerRecipe, playerRecipeKeys, playerRespawn, playerSetRespawn;
    private final MethodHandle worldChunkGenerated, worldChunkAsync;
    private final MethodHandle biome, playerCooldown, decideInt, updateInventory;
    private final MethodHandle changeGameMode, previousGameMode, selectSlot, setStacks;
    private final MethodHandle playerState, editPlayerState, playerEffects, editPlayerEffect;
    private final MethodHandle projectedPlayerHealth, damagePlayer, checkMobOwner, setMobHealth, damageMob;
    private final MethodHandle playerVelocity, playerPing, checkPlayerOwner, setPlayerVelocity, swingPlayer;
    private final MethodHandle receiveEffect, decideEffect;
    private final MethodHandle menuOpen, menuClose, menuWord, menuSnapshot, inventoryWord, menuCursor;
    enum PersistentHolder { PLAYER, ENTITY, CHUNK, WORLD, EVENT, TAGS, LIGHTNING }
    static final int PDC_LIMIT = 1024 * 1024;
    private final MethodHandle pdcRead, pdcWrite, tileRead, tileWrite;

    private final MethodHandle containerRead, containerWrite, receiveContainer;
    private final MethodHandle entityViews, entityViewsInChunk, entityViewsInBox, nearbyPlayers, playersInChunk, editEntity;
    private static final FunctionDescriptor CHUNK_TICKET_ROW =
        FunctionDescriptor.ofVoid(JAVA_INT, JAVA_INT, JAVA_INT);
    private final MethodHandle unloadCheck, unloadWorld, chunkTicket, chunkForce, chunkTicketRows, receiveChunkTicket;
    private final MethodHandle chunkSnapshot, entityUuid, prepareEntityTeleport, enqueueEntityTeleport;
    private final java.util.concurrent.ConcurrentHashMap<Long, EntityTransfer> entityTransfers = new java.util.concurrent.ConcurrentHashMap<>();
    private final java.util.concurrent.atomic.AtomicLong entityTransferId = new java.util.concurrent.atomic.AtomicLong();
    private volatile MemorySegment entityTransferCallback;
    private volatile boolean entityTransfersClosed;

    private final MethodHandle worldChunkLoaded, entityCheckOwner, teleportEntity, mobEquipmentRead, mobEquipmentWrite;
    private static final FunctionDescriptor CONTAINER_WORD =
        FunctionDescriptor.ofVoid(JAVA_INT, JAVA_INT, JAVA_LONG);
    private static final FunctionDescriptor ENTITY_ROW = FunctionDescriptor.ofVoid(ADDRESS, JAVA_INT);
    private static final ThreadLocal<EntityViewDispatcher> ENTITY_VIEW_DISPATCH =
        ThreadLocal.withInitial(EntityViewDispatcher::new);
    private static final MemorySegment RECEIVE_ENTITY_STUB = createEntityVisitor();
    private static final int[] NO_PLAYERS = new int[0];
    private static final ThreadLocal<MemorySegment> PLAYER_IDS = ThreadLocal.withInitial(() ->
        Arena.ofAuto().allocate(JAVA_INT, 64));
    private static final FunctionDescriptor MENU_WORD = FunctionDescriptor.of(JAVA_LONG, JAVA_INT);
    private static final FunctionDescriptor RECEIVE_EFFECT = FunctionDescriptor.ofVoid(JAVA_INT, JAVA_INT, JAVA_INT);
    private static final FunctionDescriptor DECIDE_EFFECT = FunctionDescriptor.of(JAVA_INT, JAVA_INT, JAVA_INT);
    private final MethodHandle sendMessage, hasPermission, setGameMode, setItem, setStack, setVitals, removeEntity, configFlags;
    private final MethodHandle dropItem, dropStack, itemPosition, strikeLightning, createExplosion, highestBlockY, highestBlockYMap, setDifficulty;
    private final MethodHandle readDescriptor, visit, readKey, receivePosition;
    private static final FunctionDescriptor RECEIVE_POSITION =
        FunctionDescriptor.ofVoid(JAVA_DOUBLE, JAVA_DOUBLE, JAVA_DOUBLE);

    RustApiBridge(SymbolLookup symbols) throws ReflectiveOperationException {
        advancementDefinition = linker.downcallHandle(symbols.findOrThrow("rustolia_plugin_api_advancement_definition"),
            FunctionDescriptor.of(JAVA_INT, JAVA_INT, ADDRESS, ADDRESS));
        advancementProgress = linker.downcallHandle(symbols.findOrThrow("rustolia_plugin_api_advancement_progress"),
            FunctionDescriptor.of(JAVA_INT, JAVA_INT, JAVA_INT, ADDRESS, ADDRESS));
        advancementChange = linker.downcallHandle(symbols.findOrThrow("rustolia_plugin_api_advancement_change"),
            FunctionDescriptor.of(JAVA_INT, JAVA_INT, JAVA_INT, JAVA_INT, JAVA_INT, ADDRESS));
        playerRecipe = linker.downcallHandle(symbols.findOrThrow("rustolia_plugin_api_player_recipe"),
            FunctionDescriptor.of(JAVA_INT, JAVA_INT, JAVA_INT, JAVA_INT, ADDRESS, ADDRESS));
        playerRecipeKeys = linker.downcallHandle(symbols.findOrThrow("rustolia_plugin_api_player_recipe_keys"),
            FunctionDescriptor.of(JAVA_INT, JAVA_INT, ADDRESS));
        playerRespawn = linker.downcallHandle(symbols.findOrThrow("rustolia_plugin_api_player_respawn"),
            FunctionDescriptor.of(JAVA_INT, JAVA_INT, ADDRESS));
        playerSetRespawn = linker.downcallHandle(symbols.findOrThrow("rustolia_plugin_api_player_set_respawn"),
            FunctionDescriptor.of(JAVA_INT, JAVA_INT, JAVA_INT, JAVA_INT, JAVA_INT, JAVA_INT, JAVA_FLOAT, JAVA_FLOAT, JAVA_INT));
        worldChunkGenerated = linker.downcallHandle(symbols.findOrThrow("rustolia_plugin_api_world_chunk_generated"),
            FunctionDescriptor.of(JAVA_INT, JAVA_INT, JAVA_INT, JAVA_INT));
        worldChunkAsync = linker.downcallHandle(symbols.findOrThrow("rustolia_plugin_api_world_chunk_async"),
            FunctionDescriptor.of(JAVA_INT, JAVA_INT, JAVA_INT, JAVA_INT, JAVA_INT, JAVA_LONG, ADDRESS));
        biome = linker.downcallHandle(symbols.findOrThrow("rustolia_plugin_api_biome"),
            FunctionDescriptor.of(JAVA_INT, JAVA_INT, JAVA_INT, JAVA_INT, JAVA_INT, JAVA_INT));
        playerCooldown = linker.downcallHandle(symbols.findOrThrow("rustolia_plugin_api_player_cooldown"),
            FunctionDescriptor.of(JAVA_INT, JAVA_INT, JAVA_INT, JAVA_INT, ADDRESS, ADDRESS));
        decideInt = MethodHandles.lookup().findVirtual(UnaryDecision.class, "apply",
            READ_BYTE.toMethodType());
        updateInventory = linker.downcallHandle(symbols.findOrThrow("rustolia_plugin_api_player_update_inventory"),
            FunctionDescriptor.of(JAVA_INT, JAVA_INT));
        unloadCheck = linker.downcallHandle(symbols.findOrThrow("rustolia_plugin_api_world_unload_check"),
            FunctionDescriptor.of(JAVA_INT, JAVA_INT));
        unloadWorld = linker.downcallHandle(symbols.findOrThrow("rustolia_plugin_api_world_unload"),
            FunctionDescriptor.of(JAVA_INT, JAVA_INT, JAVA_INT, JAVA_LONG, ADDRESS));
        chunkTicket = linker.downcallHandle(symbols.findOrThrow("rustolia_plugin_api_world_chunk_ticket"),
            FunctionDescriptor.of(JAVA_INT, JAVA_INT, JAVA_INT, JAVA_INT, JAVA_INT, JAVA_INT));
        chunkForce = linker.downcallHandle(symbols.findOrThrow("rustolia_plugin_api_world_chunk_force"),
            FunctionDescriptor.of(JAVA_INT, JAVA_INT, JAVA_INT, JAVA_INT, JAVA_INT));
        chunkTicketRows = linker.downcallHandle(symbols.findOrThrow("rustolia_plugin_api_world_chunk_ticket_rows"),
            FunctionDescriptor.of(JAVA_INT, JAVA_INT, JAVA_INT, JAVA_INT, JAVA_INT, ADDRESS));
        receiveChunkTicket = MethodHandles.lookup().findStatic(RustApiBridge.class, "receiveChunkTicket",
            CHUNK_TICKET_ROW.toMethodType().insertParameterTypes(0, List.class));
        entityUuid = linker.downcallHandle(symbols.findOrThrow("rustolia_live_world_entity_uuid"),
            FunctionDescriptor.of(JAVA_INT, JAVA_INT, JAVA_LONG, JAVA_LONG));
        prepareEntityTeleport = linker.downcallHandle(symbols.findOrThrow("rustolia_live_entity_teleport_prepare"),
            FunctionDescriptor.of(JAVA_INT, JAVA_INT, JAVA_INT, JAVA_LONG, JAVA_LONG, JAVA_LONG, ADDRESS));
        enqueueEntityTeleport = linker.downcallHandle(symbols.findOrThrow("rustolia_live_entity_teleport_enqueue"),
            FunctionDescriptor.of(JAVA_INT, JAVA_INT, JAVA_INT, JAVA_LONG, JAVA_LONG, JAVA_INT,
                JAVA_DOUBLE, JAVA_DOUBLE, JAVA_DOUBLE, JAVA_FLOAT, JAVA_FLOAT, JAVA_LONG, ADDRESS));
        chunkSnapshot = linker.downcallHandle(symbols.findOrThrow("rustolia_live_chunk_snapshot"),
            FunctionDescriptor.of(JAVA_INT, JAVA_INT, JAVA_INT, JAVA_INT, JAVA_INT, ADDRESS, JAVA_INT));
        worldChunkLoaded = linker.downcallHandle(symbols.findOrThrow("rustolia_plugin_api_world_chunk_loaded"),
            FunctionDescriptor.of(JAVA_INT, JAVA_INT, JAVA_INT, JAVA_INT));
        entityCheckOwner = linker.downcallHandle(symbols.findOrThrow("rustolia_plugin_api_entity_check_owner"),
            FunctionDescriptor.of(JAVA_INT, JAVA_INT, JAVA_INT));
        teleportEntity = linker.downcallHandle(symbols.findOrThrow("rustolia_plugin_api_teleport_entity"),
            FunctionDescriptor.of(JAVA_INT, JAVA_INT, JAVA_INT, JAVA_DOUBLE, JAVA_DOUBLE, JAVA_DOUBLE, JAVA_FLOAT, JAVA_FLOAT));
        mobEquipmentRead = linker.downcallHandle(symbols.findOrThrow("rustolia_plugin_api_mob_equipment_read"),
            FunctionDescriptor.of(JAVA_INT, JAVA_INT, JAVA_INT, JAVA_INT, ADDRESS));
        mobEquipmentWrite = linker.downcallHandle(symbols.findOrThrow("rustolia_plugin_api_mob_equipment_write"),
            FunctionDescriptor.of(JAVA_INT, JAVA_INT, JAVA_INT, JAVA_INT, JAVA_INT, ADDRESS));
        admissionControl = linker.downcallHandle(symbols.findOrThrow("rustolia_plugin_api_admission_control"),
            FunctionDescriptor.of(JAVA_INT, JAVA_INT, JAVA_INT));
        admissionEdit = linker.downcallHandle(symbols.findOrThrow("rustolia_plugin_api_admission_edit"),
            FunctionDescriptor.of(JAVA_INT, JAVA_INT, JAVA_INT, JAVA_INT, ADDRESS));
        admissionEntries = linker.downcallHandle(symbols.findOrThrow("rustolia_plugin_api_admission_entries"),
            FunctionDescriptor.of(JAVA_INT, JAVA_INT, ADDRESS));
        preflight = linker.downcallHandle(symbols.findOrThrow("rustolia_plugin_api_preflight"),
            FunctionDescriptor.of(JAVA_INT, JAVA_INT, JAVA_INT, ADDRESS, ADDRESS));
        blockState = linker.downcallHandle(symbols.findOrThrow("rustolia_plugin_api_block_state"),
            FunctionDescriptor.of(JAVA_INT, JAVA_INT, ADDRESS));
        blockAt = linker.downcallHandle(symbols.findOrThrow("rustolia_plugin_api_block_at"),
            FunctionDescriptor.of(JAVA_INT, JAVA_INT, JAVA_INT, JAVA_INT, JAVA_INT));
        blockSet = linker.downcallHandle(symbols.findOrThrow("rustolia_plugin_api_block_set"),
            FunctionDescriptor.of(JAVA_INT, JAVA_INT, JAVA_INT, JAVA_INT, JAVA_INT, JAVA_INT));
        pdcRead = linker.downcallHandle(symbols.findOrThrow("rustolia_plugin_api_pdc_read"),
            FunctionDescriptor.of(JAVA_INT, JAVA_INT, JAVA_INT, JAVA_INT, JAVA_INT, ADDRESS));
        pdcWrite = linker.downcallHandle(symbols.findOrThrow("rustolia_plugin_api_pdc_write"),
            FunctionDescriptor.of(JAVA_INT, JAVA_INT, JAVA_INT, JAVA_INT, JAVA_INT, JAVA_INT, ADDRESS));
        tileRead = linker.downcallHandle(symbols.findOrThrow("rustolia_plugin_api_tile_read"),
            FunctionDescriptor.of(JAVA_INT, JAVA_INT, JAVA_INT, JAVA_INT, JAVA_INT, JAVA_INT, ADDRESS));
        tileWrite = linker.downcallHandle(symbols.findOrThrow("rustolia_plugin_api_tile_write"),
            FunctionDescriptor.of(JAVA_INT, JAVA_INT, JAVA_INT, JAVA_INT, JAVA_INT, JAVA_INT, JAVA_INT,
                JAVA_INT, ADDRESS));
        containerRead = linker.downcallHandle(symbols.findOrThrow("rustolia_plugin_api_container_read"),
            FunctionDescriptor.of(JAVA_INT, JAVA_INT, JAVA_INT, JAVA_INT, JAVA_INT, JAVA_INT, ADDRESS));
        containerWrite = linker.downcallHandle(symbols.findOrThrow("rustolia_plugin_api_container_write"),
            FunctionDescriptor.of(JAVA_INT, JAVA_INT, JAVA_INT, JAVA_INT, JAVA_INT, JAVA_INT, JAVA_INT, JAVA_INT,
                JAVA_INT, ADDRESS));
        projectedPlayerHealth = linker.downcallHandle(symbols.findOrThrow("rustolia_plugin_api_player_projected_health"),
            FunctionDescriptor.of(JAVA_DOUBLE, JAVA_INT));
        damagePlayer = linker.downcallHandle(symbols.findOrThrow("rustolia_plugin_api_player_damage"),
            FunctionDescriptor.of(JAVA_INT, JAVA_INT, JAVA_DOUBLE, JAVA_INT));
        checkMobOwner = linker.downcallHandle(symbols.findOrThrow("rustolia_plugin_api_mob_check_owner"),
            FunctionDescriptor.of(JAVA_INT, JAVA_INT, JAVA_INT));
        setMobHealth = linker.downcallHandle(symbols.findOrThrow("rustolia_plugin_api_mob_set_health"),
            FunctionDescriptor.of(JAVA_INT, JAVA_INT, JAVA_INT, JAVA_DOUBLE));
        damageMob = linker.downcallHandle(symbols.findOrThrow("rustolia_plugin_api_mob_damage"),
            FunctionDescriptor.of(JAVA_INT, JAVA_INT, JAVA_INT, JAVA_DOUBLE, JAVA_INT));
        entityViews = linker.downcallHandle(symbols.findOrThrow("rustolia_plugin_api_entity_views"),
            FunctionDescriptor.of(JAVA_INT, JAVA_INT, JAVA_INT, ADDRESS, ADDRESS));
        entityViewsInChunk = linker.downcallHandle(symbols.findOrThrow("rustolia_plugin_api_entity_views_in_chunk"),
            FunctionDescriptor.of(JAVA_INT, JAVA_INT, JAVA_INT, JAVA_INT, ADDRESS, ADDRESS));
        entityViewsInBox = linker.downcallHandle(symbols.findOrThrow("rustolia_plugin_api_entity_views_in_box"),
            FunctionDescriptor.of(JAVA_INT, JAVA_INT, JAVA_DOUBLE, JAVA_DOUBLE, JAVA_DOUBLE,
                JAVA_DOUBLE, JAVA_DOUBLE, JAVA_DOUBLE, ADDRESS, ADDRESS));
        nearbyPlayers = linker.downcallHandle(symbols.findOrThrow("rustolia_plugin_api_nearby_players"),
            FunctionDescriptor.of(JAVA_INT, JAVA_INT, JAVA_DOUBLE, JAVA_DOUBLE, JAVA_DOUBLE, JAVA_DOUBLE,
                ADDRESS, JAVA_INT));
        playersInChunk = linker.downcallHandle(symbols.findOrThrow("rustolia_plugin_api_players_in_chunk"),
            FunctionDescriptor.of(JAVA_INT, JAVA_INT, JAVA_INT, JAVA_INT, ADDRESS, JAVA_INT));
        editEntity = linker.downcallHandle(symbols.findOrThrow("rustolia_plugin_api_edit_entity"),
            FunctionDescriptor.of(JAVA_INT, JAVA_INT, JAVA_INT, JAVA_INT, JAVA_INT, ADDRESS));
        worldExchange = linker.downcallHandle(symbols.findOrThrow("rustolia_plugin_api_world_exchange"),
            FunctionDescriptor.of(JAVA_INT, JAVA_INT, JAVA_DOUBLE, JAVA_DOUBLE, JAVA_DOUBLE, JAVA_FLOAT, JAVA_FLOAT,
                JAVA_INT, JAVA_INT, ADDRESS, ADDRESS, ADDRESS, ADDRESS));
        dropItem = linker.downcallHandle(symbols.findOrThrow("rustolia_plugin_api_drop_item"),
            FunctionDescriptor.of(JAVA_INT, JAVA_INT, JAVA_DOUBLE, JAVA_DOUBLE, JAVA_DOUBLE, JAVA_INT, JAVA_INT,
                JAVA_INT, ADDRESS));
        dropStack = linker.downcallHandle(symbols.findOrThrow("rustolia_plugin_api_drop_stack"),
            FunctionDescriptor.of(JAVA_INT, JAVA_INT, JAVA_DOUBLE, JAVA_DOUBLE, JAVA_DOUBLE, JAVA_INT,
                JAVA_INT, ADDRESS));
        itemPosition = linker.downcallHandle(symbols.findOrThrow("rustolia_plugin_api_item_position"),
            FunctionDescriptor.of(JAVA_INT, JAVA_INT, JAVA_INT, ADDRESS));
        strikeLightning = linker.downcallHandle(symbols.findOrThrow("rustolia_plugin_api_strike_lightning"),
            FunctionDescriptor.of(JAVA_INT, JAVA_INT, JAVA_DOUBLE, JAVA_DOUBLE, JAVA_DOUBLE, JAVA_INT));
        createExplosion = linker.downcallHandle(symbols.findOrThrow("rustolia_plugin_api_create_explosion"),
            FunctionDescriptor.of(JAVA_INT, JAVA_INT, JAVA_DOUBLE, JAVA_DOUBLE, JAVA_DOUBLE, JAVA_FLOAT,
                JAVA_INT, JAVA_INT, JAVA_INT, JAVA_LONG, JAVA_LONG, JAVA_INT, JAVA_INT, JAVA_LONG, JAVA_LONG));
        highestBlockY = linker.downcallHandle(symbols.findOrThrow("rustolia_plugin_api_highest_block_y"),
            FunctionDescriptor.of(JAVA_INT, JAVA_INT, JAVA_INT, JAVA_INT));
        highestBlockYMap = linker.downcallHandle(symbols.findOrThrow("rustolia_plugin_api_highest_block_y_map"),
            FunctionDescriptor.of(JAVA_INT, JAVA_INT, JAVA_INT, JAVA_INT, JAVA_INT));
        setDifficulty = linker.downcallHandle(symbols.findOrThrow("rustolia_plugin_api_set_difficulty"),
            FunctionDescriptor.of(JAVA_INT, JAVA_INT, JAVA_INT));
        removeEntity = linker.downcallHandle(symbols.findOrThrow("rustolia_plugin_api_remove_entity"),
            FunctionDescriptor.of(JAVA_INT, JAVA_INT, JAVA_INT));
        registry = linker.downcallHandle(symbols.findOrThrow("rustolia_plugin_api_registry_id"),
            FunctionDescriptor.of(JAVA_INT, JAVA_INT, JAVA_INT, ADDRESS));
        playerState = linker.downcallHandle(symbols.findOrThrow("rustolia_plugin_api_player_state"),
            FunctionDescriptor.of(JAVA_LONG, JAVA_INT, JAVA_INT));
        editPlayerState = linker.downcallHandle(symbols.findOrThrow("rustolia_plugin_api_player_edit_state"),
            FunctionDescriptor.of(JAVA_INT, JAVA_INT, JAVA_INT, JAVA_INT));
        playerVelocity = linker.downcallHandle(symbols.findOrThrow("rustolia_plugin_api_player_velocity"),
            FunctionDescriptor.of(JAVA_INT, JAVA_INT, ADDRESS));
        playerPing = linker.downcallHandle(symbols.findOrThrow("rustolia_plugin_api_player_ping"),
            FunctionDescriptor.of(JAVA_INT, JAVA_INT));
        checkPlayerOwner = linker.downcallHandle(symbols.findOrThrow("rustolia_plugin_api_player_check_owner"),
            FunctionDescriptor.of(JAVA_INT, JAVA_INT));
        setPlayerVelocity = linker.downcallHandle(symbols.findOrThrow("rustolia_plugin_api_player_set_velocity"),
            FunctionDescriptor.of(JAVA_INT, JAVA_INT, JAVA_DOUBLE, JAVA_DOUBLE, JAVA_DOUBLE));
        swingPlayer = linker.downcallHandle(symbols.findOrThrow("rustolia_plugin_api_player_swing"),
            FunctionDescriptor.of(JAVA_INT, JAVA_INT, JAVA_INT));
        playerEffects = linker.downcallHandle(symbols.findOrThrow("rustolia_plugin_api_player_effects"),
            FunctionDescriptor.of(JAVA_INT, JAVA_INT, JAVA_INT, ADDRESS));
        editPlayerEffect = linker.downcallHandle(symbols.findOrThrow("rustolia_plugin_api_player_edit_effect"),
            FunctionDescriptor.of(JAVA_INT, JAVA_INT, JAVA_INT, JAVA_INT, JAVA_INT, JAVA_INT, ADDRESS));
        health = linker.downcallHandle(symbols.findOrThrow("rustolia_plugin_api_player_health"),
            FunctionDescriptor.of(JAVA_DOUBLE, JAVA_INT));
        var playerText = FunctionDescriptor.of(JAVA_INT, JAVA_INT, JAVA_INT, ADDRESS);
        sendMessage = linker.downcallHandle(symbols.findOrThrow("rustolia_plugin_api_player_send_message"), playerText);
        hasPermission = linker.downcallHandle(symbols.findOrThrow("rustolia_plugin_api_player_has_permission"), playerText);
        changeGameMode = linker.downcallHandle(symbols.findOrThrow("rustolia_plugin_api_player_change_gamemode"),
            FunctionDescriptor.of(JAVA_INT, JAVA_INT, JAVA_INT, ADDRESS));
        previousGameMode = linker.downcallHandle(symbols.findOrThrow("rustolia_plugin_api_player_previous_gamemode"),
            FunctionDescriptor.of(JAVA_INT, JAVA_INT));
        selectSlot = linker.downcallHandle(symbols.findOrThrow("rustolia_plugin_api_player_select_slot"),
            FunctionDescriptor.of(JAVA_INT, JAVA_INT, JAVA_INT));
        setStacks = linker.downcallHandle(symbols.findOrThrow("rustolia_plugin_api_player_set_stacks"),
            FunctionDescriptor.of(JAVA_INT, JAVA_INT, JAVA_LONG, JAVA_INT, JAVA_INT, ADDRESS));
        setGameMode = linker.downcallHandle(symbols.findOrThrow("rustolia_plugin_api_player_set_gamemode"),
            FunctionDescriptor.of(JAVA_INT, JAVA_INT, JAVA_INT));
        setItem = linker.downcallHandle(symbols.findOrThrow("rustolia_plugin_api_player_set_item"),
            FunctionDescriptor.of(JAVA_INT, JAVA_INT, JAVA_INT, JAVA_INT, JAVA_INT, ADDRESS));
        setStack = linker.downcallHandle(symbols.findOrThrow("rustolia_plugin_api_player_set_stack"),
            FunctionDescriptor.of(JAVA_INT, JAVA_INT, JAVA_INT, JAVA_INT, ADDRESS));
        setVitals = linker.downcallHandle(symbols.findOrThrow("rustolia_plugin_api_player_set_vitals"),
            FunctionDescriptor.of(JAVA_INT, JAVA_INT, JAVA_INT, JAVA_DOUBLE));
        configFlags = configFlagsHandle(symbols);

        menuSnapshot = linker.downcallHandle(symbols.findOrThrow("rustolia_live_menu"),
            FunctionDescriptor.of(JAVA_INT, JAVA_INT, JAVA_INT));
        inventoryWord = linker.downcallHandle(symbols.findOrThrow("rustolia_live_inventory_word"),
            FunctionDescriptor.of(JAVA_LONG, JAVA_INT));
        menuCursor = linker.downcallHandle(symbols.findOrThrow("rustolia_plugin_api_menu_cursor"),
            FunctionDescriptor.of(JAVA_INT, JAVA_INT, JAVA_INT, JAVA_INT, ADDRESS));
        menuOpen = linker.downcallHandle(symbols.findOrThrow("rustolia_plugin_api_menu_open"),
            FunctionDescriptor.of(JAVA_INT, JAVA_INT, JAVA_INT, JAVA_INT, JAVA_INT, JAVA_INT, ADDRESS, ADDRESS));
        menuClose = linker.downcallHandle(symbols.findOrThrow("rustolia_plugin_api_menu_close"),
            FunctionDescriptor.of(JAVA_INT, JAVA_INT, JAVA_INT));
        var lookup = MethodHandles.lookup();
        menuWord = lookup.findStatic(RustApiBridge.class, "menuWord", MENU_WORD.toMethodType()
            .insertParameterTypes(0, byte[].class));
        receiveAdmission = lookup.findVirtual(AdmissionRows.class, "receive", CONTAINER_WORD.toMethodType());
        receiveContainer = lookup.findVirtual(ContainerBytes.class, "receive", CONTAINER_WORD.toMethodType());
        readDescriptor = lookup.findVirtual(PreflightCallbacks.class, "read", READ_DESCRIPTOR.toMethodType());
        visit = lookup.findVirtual(PreflightCallbacks.class, "visit", VISIT.toMethodType());
        readKey = lookup.findVirtual(TextReader.class, "read", READ_KEY.toMethodType());
        receiveEffect = lookup.findVirtual(EffectSnapshot.class, "receive", RECEIVE_EFFECT.toMethodType());
        decideEffect = lookup.findVirtual(EffectDecision.class, "decide", DECIDE_EFFECT.toMethodType());
        receivePosition = lookup.findVirtual(Coordinates.class, "receive", RECEIVE_POSITION.toMethodType());
    }

    private static long menuWord(byte[] payload, int offset) {
        long word = 0;
        for (int n = 0; n < Math.min(Long.BYTES, payload.length - offset); n++) {
            word |= Byte.toUnsignedLong(payload[offset + n]) << (56 - n * 8);
        }
        return word;
    }

    int admissionControl(AdmissionControl op, boolean value) {
        try {
            return (int) admissionControl.invokeExact(op.ordinal(), value ? 1 : 0);
        } catch (Throwable error) {
            throw new IllegalStateException("Rust admission control failed", error);
        }
    }

    int admissionEdit(AdmissionEdit op, AdmissionList kind, AdmissionRow row) {
        byte[] target = admissionText(row.target());
        boolean ban = op == AdmissionEdit.BAN;
        byte[] reason = ban && row.reason() != null ? admissionText(row.reason()) : null;
        byte[] source = ban ? admissionText(row.source()) : null;
        UUID id = row.uuid();
        int size = 1 + (id == null ? 0 : 16) + 4 + target.length;
        if (ban) size += 24 + (reason == null ? 0 : reason.length) + source.length;
        var data = ByteBuffer.allocate(size);
        data.put((byte) (id == null ? 0 : 1));
        if (id != null) data.putLong(id.getMostSignificantBits()).putLong(id.getLeastSignificantBits());
        data.putInt(target.length).put(target);
        if (ban) {
            data.putLong(row.created()).putLong(row.expiration() == null ? Long.MIN_VALUE : row.expiration());
            data.putInt(reason == null ? -1 : reason.length);
            if (reason != null) data.put(reason);
            data.putInt(source.length).put(source);
        }
        try (var arena = Arena.ofConfined()) {
            var read = linker.upcallStub(menuWord.bindTo(data.array()), MENU_WORD, arena);
            int code = kind == AdmissionList.WHITELIST ? AdmissionList.PROFILE.code : kind.code;
            return (int) admissionEdit.invokeExact(op.ordinal(), code, size, read);
        } catch (Throwable error) {
            throw new IllegalStateException("Rust admission edit failed", error);
        }
    }

    private static byte[] admissionText(String value) {
        byte[] data = value.getBytes(StandardCharsets.UTF_8);
        if (data.length > 32767) throw new IllegalArgumentException("Admission text exceeds 32767 UTF-8 bytes");
        return data;
    }

    private static final class AdmissionRows {
        final AdmissionList kind;
        final List<AdmissionRow> rows = new ArrayList<>();
        final ContainerBytes row = new ContainerBytes();
        RuntimeException failure;

        AdmissionRows(AdmissionList kind) {
            this.kind = kind;
        }

        void receive(int length, int offset, long word) {
            if (failure != null) return;
            try {
                row.receive(length, offset, word);
                if (offset + Long.BYTES < length) return;
                var buf = row.bytes.limit(length);
                UUID id = buf.get() == 0 ? null : new UUID(buf.getLong(), buf.getLong());
                String target = EntityViews.text(buf);
                if (kind == AdmissionList.WHITELIST) {
                    rows.add(new AdmissionRow(id, target, 0, null, null, null));
                } else {
                    long created = buf.getLong();
                    long expires = buf.getLong();
                    rows.add(new AdmissionRow(id, target, created, expires == Long.MIN_VALUE ? null : expires,
                        EntityViews.text(buf), EntityViews.text(buf)));
                }
            } catch (RuntimeException error) {
                failure = error;
            }
        }
    }

    List<AdmissionRow> admissionEntries(AdmissionList kind) {
        var rows = new AdmissionRows(kind);
        int status;
        try (var arena = Arena.ofConfined()) {
            var visit = linker.upcallStub(receiveAdmission.bindTo(rows), CONTAINER_WORD, arena);
            status = (int) admissionEntries.invokeExact(kind.code, visit);
        } catch (Throwable error) {
            throw new IllegalStateException("Rust admission list failed", error);
        }
        if (rows.failure != null) throw rows.failure;
        if (status == ADMISSION_UNAVAILABLE) return List.of();
        if (status != 0) throw new IllegalStateException("Rust admission list failed");
        return rows.rows;
    }

    byte[] menuSnapshot(int id, boolean opening) {
        try {
            int length = (int) menuSnapshot.invokeExact(id, opening ? 1 : 0);
            if (length <= 0) return null;
            if (length > PluginMenus.LIMIT) throw new IllegalStateException("Oversized menu snapshot");
            var bytes = ByteBuffer.allocate((length + 7) & ~7);
            for (int i = 0; i < length; i += 8) bytes.putLong((long) inventoryWord.invokeExact(i));
            return Arrays.copyOf(bytes.array(), length);
        } catch (Throwable failure) {
            throw new IllegalStateException("Live menu read failed", failure);
        }
    }

    int setMenuCursor(int id, int token, byte[] payload) {
        return editMenu(id, token, payload, payload.length);
    }

    int setMenuSlots(int id, int token, byte[] payload) {
        return editMenu(id, token, payload, -payload.length);
    }

    private int editMenu(int id, int token, byte[] payload, int length) {
        try (var arena = Arena.ofConfined()) {
            var read = linker.upcallStub(menuWord.bindTo(payload), MENU_WORD, arena);
            return (int) menuCursor.invokeExact(id, token, length, read);
        } catch (Throwable failure) {
            throw new IllegalStateException("Live cursor edit failed", failure);
        }
    }

    int openMenu(int id, int token, int kind, int size, byte[] payload, MemorySegment dispatch) {
        try (var arena = Arena.ofConfined()) {
            var read = linker.upcallStub(menuWord.bindTo(payload), MENU_WORD, arena);
            return (int) menuOpen.invokeExact(id, token, kind, size, payload.length, read, dispatch);
        } catch (Throwable failure) {
            throw new IllegalStateException(failure);
        }
    }

    int closeMenu(int id, int token) {
        try {
            return (int) menuClose.invokeExact(id, token);
        } catch (Throwable failure) {
            throw new IllegalStateException(failure);
        }
    }

    private static final class PreflightCallbacks {
        final List<Descriptor> descriptors;
        final List<Integer> order = new ArrayList<>();
        Throwable failure;

        PreflightCallbacks(List<Descriptor> descriptors) {
            this.descriptors = List.copyOf(descriptors);
        }

        int read(int index, int kind, int offset) {
            try {
                var descriptor = descriptors.get(index);
                byte[] bytes = switch (kind) {
                    case 0 -> descriptor.paper();
                    case 1 -> descriptor.bukkit();
                    default -> throw new IllegalArgumentException("Unknown descriptor kind " + kind);
                };
                if (bytes == null) return -1;
                return offset == -1 ? bytes.length : Byte.toUnsignedInt(bytes[offset]);
            } catch (Throwable error) {
                failure = error;
                return -1;
            }
        }

        void visit(int index) {
            try {
                order.add(index);
            } catch (Throwable error) {
                failure = error;
            }
        }
    }

    private static final class TextReader {
        final byte[] first;
        final byte[] second;
        Throwable failure;

        TextReader(String first, String second) {
            this(first.getBytes(StandardCharsets.UTF_8), second == null ? null : second.getBytes(StandardCharsets.UTF_8));
        }

        TextReader(byte[] first, byte[] second) {
            this.first = first;
            this.second = second;
        }

        int read(int index, int offset) {
            try {
                byte[] bytes = switch (index) {
                    case 0 -> first;
                    case 1 -> second;
                    default -> throw new IllegalArgumentException("Unknown key index " + index);
                };
                return Byte.toUnsignedInt(bytes[offset]);
            } catch (Throwable error) {
                failure = error;
                return -1;
            }
        }
    }

    PreflightResult preflight(List<Descriptor> descriptors, PluginLoadOrder phase) {
        int dependencyPhase = switch (phase) {
            case STARTUP -> 0;   // Paper bootstrap dependencies
            case POSTWORLD -> 1; // Server dependencies
        };
        var callbacks = new PreflightCallbacks(descriptors);
        try (var arena = Arena.ofConfined()) {
            var read = linker.upcallStub(readDescriptor.bindTo(callbacks), READ_DESCRIPTOR, arena);
            var accept = linker.upcallStub(visit.bindTo(callbacks), VISIT, arena);
            int status = (int) preflight.invokeExact(callbacks.descriptors.size(), dependencyPhase, read, accept);
            if (callbacks.failure != null) throw callbacks.failure;
            return new PreflightResult(status, List.copyOf(callbacks.order));
        } catch (Throwable error) {
            throw new IllegalStateException("Rust plugin preflight call failed", error);
        }
    }

    int blockStateId(String blockState) {
        var reader = new TextReader(blockState, null);
        try (var arena = Arena.ofConfined()) {
            var read = linker.upcallStub(MethodHandles.insertArguments(readKey.bindTo(reader), 0, 0), READ_BYTE, arena);
            int state = (int) this.blockState.invokeExact(reader.first.length, read);
            if (reader.failure != null) throw reader.failure;
            return state;
        } catch (Throwable error) {
            throw new IllegalStateException("Rust block state lookup failed", error);
        }
    }

    int blockStateAt(int dimension, int x, int y, int z) {
        try {
            return (int) blockAt.invokeExact(dimension, x, y, z);
        } catch (Throwable error) {
            throw new IllegalStateException("Rust block lookup failed", error);
        }
    }

    int blockSet(int dimension, int x, int y, int z, int stateId) {
        try {
            return (int) blockSet.invokeExact(dimension, x, y, z, stateId);
        } catch (Throwable error) {
            throw new IllegalStateException("Rust block write failed", error);
        }
    }

    ByteBuffer chunkSnapshot(int dimension, int x, int z, int flags, int length) {
        try (var arena = Arena.ofConfined()) {
            var data = arena.allocate(length);
            int status = (int) chunkSnapshot.invokeExact(dimension, x, z, flags, data, length);
            if (status != 1) throw new IllegalStateException("Chunk snapshot unavailable for " + x + ", " + z);
            return ByteBuffer.wrap(data.toArray(JAVA_BYTE));
        } catch (RuntimeException | Error failure) {
            throw failure;
        } catch (Throwable failure) {
            throw new IllegalStateException("Rust chunk snapshot failed", failure);
        }
    }

    private static final class ContainerBytes {
        ByteBuffer bytes;

        void receive(int length, int offset, long word) {
            if (offset == 0) bytes = ByteBuffer.allocate((length + 7) & ~7);
            bytes.putLong(offset, word);
        }
    }

    int unloadCheck(int dimension) {
        try {
            return (int) unloadCheck.invokeExact(dimension);
        } catch (Throwable error) {
            throw new IllegalStateException(error);
        }
    }

    int unloadWorld(int dimension, boolean save, long token, MemorySegment complete) {
        try {
            return (int) unloadWorld.invokeExact(dimension, save ? 1 : 0, token, complete);
        } catch (Throwable error) {
            throw new IllegalStateException(error);
        }
    }

    boolean chunkTicket(int dimension, int x, int z, ChunkTicketOperation operation, int plugin) {
        try {
            return (int) chunkTicket.invokeExact(dimension, x, z, operation.ordinal(), plugin) == 1;
        } catch (Throwable error) {
            throw new IllegalStateException(error);
        }
    }

    boolean chunkForce(int dimension, int x, int z, ChunkForceOperation operation) {
        try {
            return (int) chunkForce.invokeExact(dimension, x, z, operation.ordinal()) == 1;
        } catch (Throwable error) {
            throw new IllegalStateException(error);
        }
    }

    private static void receiveChunkTicket(List<ChunkTicket> rows, int x, int z, int plugin) {
        rows.add(new ChunkTicket(x, z, plugin));
    }

    List<ChunkTicket> chunkTicketRows(int dimension, int x, int z, ChunkTicketRows kind) {
        try (var arena = Arena.ofConfined()) {
            var rows = new ArrayList<ChunkTicket>();
            var visit = linker.upcallStub(receiveChunkTicket.bindTo(rows), CHUNK_TICKET_ROW, arena);
            int result = (int) chunkTicketRows.invokeExact(dimension, x, z, kind.ordinal(), visit);
            return result == 0 ? rows : List.of();
        } catch (Throwable error) {
            throw new IllegalStateException(error);
        }
    }

    byte[] advancementDefinition(String key) {
        return readAdvancement(-1, key);
    }

    List<String> advancementKeys() {
        var bytes = advancementDefinition(null);
        return bytes == null || bytes.length == 0 ? List.of()
            : List.of(new String(bytes, StandardCharsets.UTF_8).split("\n"));
    }

    byte[] advancementProgress(int id, String key) {
        return readAdvancement(id, key);
    }

    private byte[] readAdvancement(int id, String key) {
        var receiver = new ContainerBytes();
        var reader = key == null ? null : new TextReader(key, null);
        int result;
        try (var arena = Arena.ofConfined()) {
            var visit = linker.upcallStub(receiveContainer.bindTo(receiver), CONTAINER_WORD, arena);
            var read = reader == null ? MemorySegment.NULL :
                linker.upcallStub(MethodHandles.insertArguments(readKey.bindTo(reader), 0, 0), READ_BYTE, arena);
            int length = reader == null ? 0 : reader.first.length;
            result = id < 0 ? (int) advancementDefinition.invokeExact(length, read, visit)
                : (int) advancementProgress.invokeExact(id, length, read, visit);
        } catch (Throwable error) {
            throw new IllegalStateException("Rust advancement read failed", error);
        }
        if (id >= 0 && result < 0) requirePlayerAction(result, "Player advancement progress is unavailable");
        if (result < 0) return null;
        return result == 0 ? new byte[0] : Arrays.copyOf(receiver.bytes.array(), result);
    }

    boolean changeAdvancement(int id, String key, String criterion, boolean grant) {
        var reader = new TextReader(key, criterion);
        int result;
        try (var arena = Arena.ofConfined()) {
            var read = linker.upcallStub(readKey.bindTo(reader), READ_KEY, arena);
            result = (int) advancementChange.invokeExact(id, grant ? 1 : 0, reader.first.length, reader.second.length, read);
        } catch (Throwable error) {
            throw new IllegalStateException("Rust advancement change failed", error);
        }
        if (result < 0) requirePlayerAction(result, "Player advancement progress is unavailable");
        return result == 1;
    }

    enum RecipeAction { HAS, DISCOVER, UNDISCOVER }

    boolean playerRecipe(int id, RecipeAction action, String key, IntUnaryOperator listener) {
        int status = storageAction(id, action.ordinal(), key, listener);
        if (status < 0) requirePlayerAction(status, "Player recipe book is unavailable");
        return status == 1;
    }

    private int storageAction(int id, int action, String input, IntUnaryOperator listener) {
        var reader = new TextReader(input, null);
        var decision = listener == null ? null : new UnaryDecision(listener);
        int status;
        try (var arena = Arena.ofConfined()) {
            var read = linker.upcallStub(MethodHandles.insertArguments(readKey.bindTo(reader), 0, 0), READ_BYTE, arena);
            var decide = decision == null ? MemorySegment.NULL
                : linker.upcallStub(decideInt.bindTo(decision), READ_BYTE, arena);
            status = (int) playerRecipe.invokeExact(id, action, reader.first.length, read, decide);
        } catch (Throwable error) {
            throw new IllegalStateException("Rust storage action failed", error);
        }
        if (decision != null && decision.failure != null) {
            throw new IllegalStateException("Player recipe discover event failed", decision.failure);
        }
        return status;
    }

    enum ServerRecipeAction {
        ADD(3), REMOVE(4), CLEAR(5), RESET(6), SYNCHRONIZE(7), REVISION(8), SYNCHRONIZE_RESOURCES(12);

        final int code;

        ServerRecipeAction(int code) {
            this.code = code;
        }
    }

    int serverRecipeAction(ServerRecipeAction action, String input) {
        return storageAction(-1, action.code, input, null);
    }

    int createMapData(int dimension, int x, int z, byte scale, int flags) {
        return storageAction(-2, 9, dimension + " " + x + " " + z + " " + scale + " " + flags, null);
    }

    boolean updateMapData(int id, int x, int z, byte scale, int flags, String dimension) {
        return storageAction(-2, 10, id + " " + x + " " + z + " " + scale + " " + flags + " " + dimension, null) == 1;
    }

    void trackMapRenderers(int id, boolean enabled) {
        storageAction(-2, 11, id + (enabled ? " 1" : " 0"), null);
    }

    byte[] serverRecipes() {
        return readPlayerStorage(playerRecipeKeys, -1, "Server recipe registry is unavailable");
    }

    byte[] mapSnapshot(int id) {
        if (id < 0) return new byte[0];
        return readPlayerStorage(playerRespawn, ~id, "Map storage is unavailable");
    }

    List<String> playerRecipeKeys(int id) {
        var bytes = readPlayerStorage(playerRecipeKeys, id, "Player recipe book is unavailable");
        return new String(bytes, StandardCharsets.UTF_8).lines().toList();
    }

    record RespawnPoint(int dimension, int x, int y, int z, float yaw, float pitch, boolean forced) {}

    RespawnPoint playerRespawn(int id) {
        var bytes = readPlayerStorage(playerRespawn, id, "Player respawn location is unavailable");
        if (bytes.length == 0) return null;
        var input = ByteBuffer.wrap(bytes);
        return new RespawnPoint(input.get(), input.getInt(), input.getInt(), input.getInt(),
            input.getFloat(), input.getFloat(), input.get() != 0);
    }

    boolean bedThreat(int id, int dimension, int x, int y, int z) {
        int status;
        try {
            status = (int) playerSetRespawn.invokeExact(id, -3, x, y, z, 0F, 0F, dimension);
        } catch (Throwable error) {
            throw new IllegalStateException("Rust bed safety check failed", error);
        }
        if (status == 2) return true;
        requirePlayerAction(status, "Bed safety check is unavailable");
        return false;
    }

    boolean sleep(int id, int x, int y, int z, boolean force) {
        int status;
        try {
            status = (int) playerSetRespawn.invokeExact(id, -2, x, y, z, 0F, 0F, force ? 1 : 0);
        } catch (Throwable error) {
            throw new IllegalStateException("Rust bed entry failed", error);
        }
        if (status == 0) return false;
        requirePlayerAction(status, "Player bed entry is unavailable");
        return true;
    }

    void setPlayerRespawn(int id, RespawnPoint point) {
        int status;
        try {
            status = point == null ? (int) playerSetRespawn.invokeExact(id, -1, 0, 0, 0, 0F, 0F, 0)
                : (int) playerSetRespawn.invokeExact(id, point.dimension(), point.x(), point.y(), point.z(),
                    point.yaw(), point.pitch(), point.forced() ? 1 : 0);
        } catch (Throwable error) {
            throw new IllegalStateException("Rust player respawn edit failed", error);
        }
        requirePlayerAction(status, "Player respawn location is unavailable");
    }

    private byte[] readPlayerStorage(MethodHandle read, int id, String unavailable) {
        var receiver = new ContainerBytes();
        int result;
        try (var arena = Arena.ofConfined()) {
            var visit = linker.upcallStub(receiveContainer.bindTo(receiver), CONTAINER_WORD, arena);
            result = (int) read.invokeExact(id, visit);
        } catch (Throwable error) {
            throw new IllegalStateException(unavailable, error);
        }
        if (result < 0) requirePlayerAction(result, unavailable);
        return result == 0 ? new byte[0] : Arrays.copyOf(receiver.bytes.array(), result);
    }

    enum WorldOperation {
        GAME_EVENT, BLOCK_EXPERIENCE, TREE, BIOME, STRUCTURE, UNEXPLORED_STRUCTURE,
        POI_ANY, POI_HAS_SPACE, POI_OCCUPIED, SETTINGS, GENERATED_STRUCTURES, GENERATION_PROPERTIES, SOURCE_BIOMES, DRAGON_BATTLE
    }

    record WorldResult(boolean success, ByteBuffer rows) {}

    WorldResult worldOperation(int dimension, WorldOperation operation, int x, int y, int z, int parameter,
                               byte[] request) {
        var data = new ContainerBytes();
        try (var arena = Arena.ofConfined()) {
            var input = ByteBuffer.allocate(4 + request.length).putInt(parameter).put(request).array();
            var read = linker.upcallStub(menuWord.bindTo(input), MENU_WORD, arena);
            var visit = linker.upcallStub(receiveContainer.bindTo(data), CONTAINER_WORD, arena);
            int status = (int) worldExchange.invokeExact(dimension, (double) x, (double) y, (double) z,
                0.0F, 0.0F, 16 + operation.ordinal(), input.length, read, visit, MemorySegment.NULL, MemorySegment.NULL);
            if (status < 0) throw new IllegalStateException(status == -2
                ? "World operation requires the region owner" : "World operation is unavailable");
            var rows = data.bytes == null ? ByteBuffer.allocate(0) : data.bytes.limit(status);
            return new WorldResult(status != 0, rows);
        } catch (RuntimeException | Error failure) {
            throw failure;
        } catch (Throwable failure) {
            throw new IllegalStateException("Rust world operation failed", failure);
        }
    }

    enum SyncChunk { GET, LOAD_EXISTING, LOAD_GENERATE, REFRESH, UNLOAD_REQUEST, UNLOAD_SAVE, UNLOAD_DISCARD }

    boolean worldChunkSync(int dimension, int x, int z, SyncChunk operation) {
        try {
            int status = (int) worldChunkAsync.invokeExact(dimension, x, z, 4 + operation.ordinal(),
                0L, MemorySegment.NULL);
            if (status < 0) throw new IllegalStateException(status == -2
                ? "Synchronous chunk operation requires the region owner" : "Synchronous chunk operation failed");
            return status == 1;
        } catch (RuntimeException | Error failure) {
            throw failure;
        } catch (Throwable failure) {
            throw new IllegalStateException("Rust synchronous chunk operation failed", failure);
        }
    }

    boolean worldChunkGenerated(int dimension, int x, int z) {
        try {
            return (int) worldChunkGenerated.invokeExact(dimension, x, z) == 1;
        } catch (Throwable error) {
            throw new IllegalStateException("Rust chunk generation check failed", error);
        }
    }

    boolean worldChunkAsync(int dimension, int x, int z, boolean gen, boolean urgent, long token, MemorySegment complete) {
        int flags = (gen ? 1 : 0) | (urgent ? 2 : 0);
        try {
            return (int) worldChunkAsync.invokeExact(dimension, x, z, flags, token, complete) == 1;
        } catch (Throwable error) {
            throw new IllegalStateException("Rust async chunk request failed", error);
        }
    }

    boolean worldChunkLoaded(int dimension, int x, int z) {
        try {
            return (int) worldChunkLoaded.invokeExact(dimension, x, z) == 1;
        } catch (Throwable error) {
            throw new IllegalStateException("Rust chunk status query failed", error);
        }
    }

    int checkEntityOwner(int dimension, int id) {
        try {
            return (int) entityCheckOwner.invokeExact(dimension, id);
        } catch (Throwable error) {
            throw new IllegalStateException("Rust entity ownership check failed", error);
        }
    }

    private record EntityTransfer(int dimension, int id, UUID uuid, EntityDestination destination,
                                  java.util.function.Supplier<EntityDestination> prepare,
                                  java.util.function.BiFunction<EntityDestination, Integer, Runnable> publish,
                                  Consumer<Runnable> onOwner,
                                  java.util.concurrent.CompletableFuture<Boolean> result) {}
    record EntityDestination(int dimension, double x, double y, double z, float yaw, float pitch,
                             BooleanSupplier owned) {}

    void bindEntityTransfers(Arena arena) throws ReflectiveOperationException {
        var signature = FunctionDescriptor.ofVoid(JAVA_LONG, JAVA_INT);
        entityTransferCallback = linker.upcallStub(MethodHandles.lookup().findVirtual(RustApiBridge.class,
            "finishEntityTransfer", signature.toMethodType()).bindTo(this), signature, arena);
    }

    void closeEntityTransfers() {
        entityTransfersClosed = true;
        entityTransfers.forEach((token, transfer) -> finishEntityTransfer(token, 0));
    }

    int entityId(int dimension, UUID uuid) {
        try {
            return (int) entityUuid.invokeExact(dimension, uuid.getMostSignificantBits(), uuid.getLeastSignificantBits());
        } catch (Throwable failure) {
            throw new IllegalStateException("Rust entity UUID lookup failed", failure);
        }
    }

    java.util.concurrent.CompletableFuture<Boolean> teleportEntityAsync(int dimension, EntityView entity, Consumer<Runnable> onOwner,
            java.util.function.Supplier<EntityDestination> prepare,
            java.util.function.BiFunction<EntityDestination, Integer, Runnable> publish) {
        var result = new java.util.concurrent.CompletableFuture<Boolean>();
        if (entityTransfersClosed || entityTransferCallback == null) {
            result.complete(false);
            return result;
        }
        long token = entityTransferId.incrementAndGet();
        var uuid = entity.uuid();
        entityTransfers.put(token, new EntityTransfer(dimension, entity.id(), uuid, null, prepare, publish, onOwner, result));
        try {
            if (entityTransfersClosed || (int) prepareEntityTeleport.invokeExact(dimension, entity.id(),
                    uuid.getMostSignificantBits(), uuid.getLeastSignificantBits(), token, entityTransferCallback) != 1) {
                finishEntityTransfer(token, 0);
            }
        } catch (Throwable failure) {
            entityTransfers.remove(token);
            result.completeExceptionally(failure);
        }
        return result;
    }

    private void finishEntityTransfer(long token, int status) {
        var request = entityTransfers.get(token);
        if (request == null) return;
        try {
            var target = request.destination();
            if (status > 0 && target != null && !entityTransfersClosed && !target.owned().getAsBoolean()) {
                // Cross-region placement reports success on the transfer worker.
                // Reuse the UUID-checked owner queue before entering plugin code.
                var uuid = request.uuid();
                var arrival = new EntityTransfer(target.dimension(), status, uuid, target,
                    null, request.publish(), request.onOwner(), request.result());
                if (!entityTransfers.replace(token, request, arrival)) return;
                if ((int) prepareEntityTeleport.invokeExact(target.dimension(), status,
                        uuid.getMostSignificantBits(), uuid.getLeastSignificantBits(), token, entityTransferCallback) == 1) return;
            } else if (status != 0 && !entityTransfersClosed) {
                request.onOwner().accept(() -> advanceEntityTransfer(token, status, request));
                return;
            }
            if (entityTransfers.remove(token) != null) request.result().complete(false);
        } catch (Throwable failure) {
            entityTransfers.remove(token);
            request.result().completeExceptionally(failure);
        }
    }

    private void advanceEntityTransfer(long token, int status, EntityTransfer request) {
        try {
            var uuid = request.uuid();
            var target = request.destination();
            if (status == -2 && target == null && !entityTransfersClosed) {
                target = request.prepare().get();
                if (target != null && !entityTransfersClosed) {
                    var publication = new EntityTransfer(request.dimension(), request.id(), uuid, target,
                        null, request.publish(), request.onOwner(), request.result());
                    if (!entityTransfers.replace(token, request, publication)) return;
                    if ((int) enqueueEntityTeleport.invokeExact(request.dimension(), request.id(),
                            uuid.getMostSignificantBits(), uuid.getLeastSignificantBits(), target.dimension(),
                            target.x(), target.y(), target.z(), target.yaw(), target.pitch(), token, entityTransferCallback) == 1) return;
                }
                status = 0;
            } else if (target != null && status == -2) {
                status = request.id();
            }
            var completed = entityTransfers.remove(token);
            if (completed == null) return;
            Runnable post = status > 0 && target != null && !entityTransfersClosed
                ? completed.publish().apply(target, status) : null;
            completed.result().complete(post != null);
            if (post != null) post.run();
        } catch (Throwable failure) {
            entityTransfers.remove(token);
            if (!request.result().completeExceptionally(failure)) {
                org.bukkit.Bukkit.getLogger().log(java.util.logging.Level.SEVERE, "Entity post-teleport event failed", failure);
            }
        }
    }

    int teleportEntity(int dimension, int id, double x, double y, double z, float yaw, float pitch) {
        try {
            return (int) teleportEntity.invokeExact(dimension, id, x, y, z, yaw, pitch);
        } catch (Throwable error) {
            throw new IllegalStateException("Rust entity teleport failed", error);
        }
    }

    byte[] mobEquipment(int dimension, int id, int slot) {
        var receiver = new ContainerBytes();
        int length;
        try (var arena = Arena.ofConfined()) {
            var visit = linker.upcallStub(receiveContainer.bindTo(receiver), CONTAINER_WORD, arena);
            length = (int) mobEquipmentRead.invokeExact(dimension, id, slot, visit);
        } catch (Throwable error) {
            throw new IllegalStateException("Rust mob equipment read failed", error);
        }
        if (length == -2) throw new IllegalStateException("Not on entity owner");
        if (length < 1) throw new UnsupportedOperationException("Entity equipment is unavailable");
        return Arrays.copyOf(receiver.bytes.array(), length);
    }

    int writeMobEquipment(int dimension, int id, int slot, byte[] payload) {
        try (var arena = Arena.ofConfined()) {
            var read = linker.upcallStub(menuWord.bindTo(payload), MENU_WORD, arena);
            return (int) mobEquipmentWrite.invokeExact(dimension, id, slot, payload.length, read);
        } catch (Throwable error) {
            throw new IllegalStateException("Rust mob equipment write failed", error);
        }
    }

    byte[] persistentData(PersistentHolder holder, int dimension, int x, int z) {
        var data = persistentDataIfAvailable(holder, dimension, x, z);
        if (data == null) throw new IllegalStateException("Live persistent data is unavailable");
        return data;
    }

    byte[] persistentDataIfAvailable(PersistentHolder holder, int dimension, int x, int z) {
        var receiver = new ContainerBytes();
        int length;
        try (var arena = Arena.ofConfined()) {
            var visit = linker.upcallStub(receiveContainer.bindTo(receiver), CONTAINER_WORD, arena);
            length = (int) pdcRead.invokeExact(holder.ordinal(), dimension, x, z, visit);
        } catch (Throwable error) {
            throw new IllegalStateException("Rust persistent data read failed", error);
        }
        if (length == -1) return null;
        if (length < 2 || length > PDC_LIMIT || receiver.bytes == null)
            throw new IllegalStateException("Invalid live persistent data payload");
        return Arrays.copyOf(receiver.bytes.array(), length);
    }

    void setPersistentData(PersistentHolder holder, int dimension, int x, int z, byte[] payload) {
        if (payload.length < 2 || payload.length > PDC_LIMIT) {
            throw new IllegalArgumentException("Invalid persistent data length");
        }
        int result;
        try (var arena = Arena.ofConfined()) {
            var read = linker.upcallStub(menuWord.bindTo(payload), MENU_WORD, arena);
            result = (int) pdcWrite.invokeExact(holder.ordinal(), dimension, x, z, payload.length, read);
        } catch (Throwable error) {
            throw new IllegalStateException("Rust persistent data write failed", error);
        }
        if (result == -2) throw new IllegalStateException("Wrong persistent data owner");
        if (result != 1) throw new IllegalStateException("Live persistent data write rejected");
    }

    byte[] tileData(int dimension, int x, int y, int z, int stateId) {
        var receiver = new ContainerBytes();
        int length;
        try (var arena = Arena.ofConfined()) {
            var visit = linker.upcallStub(receiveContainer.bindTo(receiver), CONTAINER_WORD, arena);
            length = (int) tileRead.invokeExact(dimension, x, y, z, stateId, visit);
        } catch (Throwable error) {
            throw new IllegalStateException("Rust tile read failed", error);
        }
        if (length == -2) throw new IllegalStateException("Wrong block owner");
        if (length < 2 || length > PDC_LIMIT || receiver.bytes == null) {
            throw new IllegalStateException("Live tile data is unavailable");
        }
        return Arrays.copyOf(receiver.bytes.array(), length);
    }

    boolean writeTile(int dimension, int x, int y, int z, int stateId, int update, byte[] payload) {
        int result;
        try (var arena = Arena.ofConfined()) {
            var read = linker.upcallStub(menuWord.bindTo(payload), MENU_WORD, arena);
            result = (int) tileWrite.invokeExact(dimension, x, y, z, stateId, update, payload.length, read);
        } catch (Throwable error) {
            throw new IllegalStateException("Rust tile write failed", error);
        }
        if (result == -2) throw new IllegalStateException("Wrong block owner");
        return result == 1;
    }

    byte[] containerContents(int dimension, int x, int y, int z, int stateId) {
        var receiver = new ContainerBytes();
        int length;
        try (var arena = Arena.ofConfined()) {
            var visit = linker.upcallStub(receiveContainer.bindTo(receiver), CONTAINER_WORD, arena);
            length = (int) containerRead.invokeExact(dimension, x, y, z, stateId, visit);
        } catch (Throwable error) {
            throw new IllegalStateException("Rust block inventory read failed", error);
        }
        checkContainer(length);
        return Arrays.copyOf(receiver.bytes.array(), length);
    }

    boolean writeContainer(int dimension, int x, int y, int z, int stateId, int slot, int update, byte[] payload) {
        int status;
        try (var arena = Arena.ofConfined()) {
            var read = linker.upcallStub(menuWord.bindTo(payload), MENU_WORD, arena);
            status = (int) containerWrite.invokeExact(dimension, x, y, z, stateId, slot, update, payload.length, read);
        } catch (Throwable error) {
            throw new IllegalStateException("Rust block inventory write failed", error);
        }
        checkContainer(status);
        return status != 0;
    }

    private static void checkContainer(int status) {
        if (status == -2) throw new IllegalStateException("Wrong block owner");
        if (status < 0) throw new IllegalStateException("Unavailable live block inventory");
    }

    int checkMobOwner(int dimension, int id) {
        try {
            return (int) checkMobOwner.invokeExact(dimension, id);
        } catch (Throwable error) {
            throw new IllegalStateException("Rust mob owner lookup failed", error);
        }
    }

    int setMobHealth(int dimension, int id, double health) {
        try {
            return (int) setMobHealth.invokeExact(dimension, id, health);
        } catch (Throwable error) {
            throw new IllegalStateException("Rust mob health edit failed", error);
        }
    }

    int damageMob(int dimension, int id, double amount, int source) {
        try {
            return (int) damageMob.invokeExact(dimension, id, amount, source);
        } catch (Throwable error) {
            throw new IllegalStateException("Rust mob damage failed", error);
        }
    }

    record EntityView(int id, UUID uuid, String type, int flags, float health, float maxHealth, double baseHealth,
                      double x, double y, double z, float yaw, float pitch,
                      double minX, double minY, double minZ, double maxX, double maxY, double maxZ,
                      double vx, double vy, double vz, net.kyori.adventure.text.Component customName, byte[] item) {
        boolean flag(int bit) { return (flags & (1 << bit)) != 0; }
    }

    private static final byte[] NO_ITEM_PAYLOAD = new byte[0];

    private static final class EntityViews {
        final List<EntityView> views = new ArrayList<>();
        RuntimeException failure;

        void receive(MemorySegment row, int length) {
            if (failure != null) return;
            try {
                // Rust reuses the row after this callback returns.
                var buf = row.reinterpret(length).asByteBuffer();
                int id = buf.getInt();
                var uuid = new UUID(buf.getLong(), buf.getLong());
                int flags = Byte.toUnsignedInt(buf.get());
                float health = buf.getFloat(), maxHealth = buf.getFloat();
                double baseHealth = buf.getDouble();
                double x = buf.getDouble(), y = buf.getDouble(), z = buf.getDouble();
                double minX = buf.getDouble(), minY = buf.getDouble(), minZ = buf.getDouble();
                double maxX = buf.getDouble(), maxY = buf.getDouble(), maxZ = buf.getDouble();
                float yaw = buf.getFloat(), pitch = buf.getFloat();
                boolean motion = (flags & 0x80) != 0;
                flags &= 0x7f;
                double vx = motion ? buf.getDouble() : 0, vy = motion ? buf.getDouble() : 0, vz = motion ? buf.getDouble() : 0;
                String type = text(buf);
                var nameData = field(buf);
                var name = nameData == null ? null : AdventureComponents.read(nameData);
                var item = buf.hasRemaining() ? new byte[buf.remaining()] : NO_ITEM_PAYLOAD;
                buf.get(item);
                views.add(new EntityView(id, uuid, type, flags, health, maxHealth, baseHealth, x, y, z, yaw, pitch,
                    minX, minY, minZ, maxX, maxY, maxZ, vx, vy, vz, name, item));
            } catch (RuntimeException error) {
                failure = error;
            }
        }

        private static String text(ByteBuffer buf) {
            var bytes = field(buf);
            return bytes == null ? null : new String(bytes, StandardCharsets.UTF_8);
        }

        private static byte[] field(ByteBuffer buf) {
            int length = buf.getInt();
            if (length == -1) return null;
            if (length < 0 || length > buf.remaining()) throw new IllegalStateException("Invalid entity text");
            var bytes = new byte[length];
            buf.get(bytes);
            return bytes;
        }
    }

    private static MemorySegment createEntityVisitor() {
        try {
            var receive = MethodHandles.lookup().findStatic(RustApiBridge.class, "receiveEntity",
                ENTITY_ROW.toMethodType());
            return Linker.nativeLinker().upcallStub(receive, ENTITY_ROW, Arena.global());
        } catch (ReflectiveOperationException error) {
            throw new ExceptionInInitializerError(error);
        }
    }

    private static void receiveEntity(MemorySegment row, int length) {
        ENTITY_VIEW_DISPATCH.get().active.receive(row, length);
    }

    List<EntityView> entityViews(int dimension, int id) {
        return readEntityViews(visit -> (int) entityViews.invokeExact(dimension, id, MemorySegment.NULL, visit));
    }

    List<EntityView> entityViewsInChunk(int dimension, int x, int z) {
        return readEntityViews(visit -> (int) entityViewsInChunk.invokeExact(dimension, x, z, MemorySegment.NULL, visit));
    }

    List<EntityView> entityViewsInBox(int dimension, double minX, double minY, double minZ,
                                      double maxX, double maxY, double maxZ) {
        return readEntityViews(visit ->
            (int) entityViewsInBox.invokeExact(dimension, minX, minY, minZ, maxX, maxY, maxZ, MemorySegment.NULL, visit));
    }

    @FunctionalInterface
    private interface EntityLookup {
        int read(MemorySegment visit) throws Throwable;
    }

    private static final class EntityViewDispatcher {
        EntityViews active;
    }

    private static List<EntityView> readEntityViews(EntityLookup lookup) {
        var receiver = new EntityViews();
        var dispatcher = ENTITY_VIEW_DISPATCH.get();
        var previous = dispatcher.active;
        dispatcher.active = receiver;
        try {
            int count = lookup.read(RECEIVE_ENTITY_STUB);
            if (receiver.failure != null) throw receiver.failure;
            if (count == -1) return List.of();
            if (count != receiver.views.size()) throw new IllegalStateException("Invalid entity view count");
            return count == 0 ? List.of() : receiver.views;
        } catch (Throwable error) {
            throw new IllegalStateException("Rust entity lookup failed", error);
        } finally {
            dispatcher.active = previous;
        }
    }

    int[] nearbyPlayers(int dimension, double x, double y, double z, double maxDistanceSquared) {
        return readPlayerIds(dimension, x, y, z, maxDistanceSquared, false, 0, 0);
    }

    int[] playersInChunk(int dimension, int x, int z) {
        return readPlayerIds(dimension, 0, 0, 0, 0, true, x, z);
    }

    private int[] readPlayerIds(int dimension, double x, double y, double z, double maxDistanceSquared,
                                boolean inChunk, int cx, int cz) {
        var ids = PLAYER_IDS.get();
        try {
            while (true) {
                int capacity = (int) (ids.byteSize() / JAVA_INT.byteSize());
                int count = inChunk
                    ? (int) playersInChunk.invokeExact(dimension, cx, cz, ids, capacity)
                    : (int) nearbyPlayers.invokeExact(dimension, x, y, z, maxDistanceSquared, ids, capacity);
                if (count <= 0) return NO_PLAYERS;
                if (count <= capacity) return ids.asSlice(0, count * JAVA_INT.byteSize()).toArray(JAVA_INT);
                ids = Arena.ofAuto().allocate(JAVA_INT, count);
                PLAYER_IDS.set(ids);
            }
        } catch (Throwable error) {
            throw new IllegalStateException("Rust player lookup failed", error);
        }
    }

    // Target 3 denotes a login (independent of its current dimension).
    // Entity view selector 1 is living state, 2 + registry ID is an attribute.
    static final int PLAYER = 3;
    static final int INVULNERABLE = 4, GRAVITY = 5, PERSISTENT = 6, AI = 7, COLLIDABLE = 8,
        PICKUP = 9, DESPAWN = 10, IMMUNITY = 11, MAX_IMMUNITY = 12, LAST_DAMAGE = 13,
        ABSORPTION = 14, MOTION = 15, ROTATION = 16, ATTRIBUTE = 17, DAMAGE = 18, SAVE = 19, LOAD = 20, HEALTH = 21,
        FRESH_HIT = 22, STRONGER_HIT = 23, TARGET = 24, AWARE = 25, AGGRESSIVE = 26;
    static final int RIDE_MOB = 27, RIDE_PLAYER = 28, LEAVE_PLAYER = 29;
    static final int FISHING_EDIT = 30;
    static final int PLAYER_ROTATION = 31, PLAYER_HEALTH_SCALE = 32, PLAYER_START_RIPTIDE = 33;
    static final int ITEM_PICKUP_DELAY = 0x7ff9, FISHING_STATE = 0x7ffb, PLAYER_RIDERS = 0x7ffc, MOUNTS = 0x7ffd;
    static final int PROJECTILE_PROPERTIES = 0x7ffe, MOB_AI = 0x7fff;

    ByteBuffer livingView(int target, int id, int selector) {
        var receiver = new ContainerBytes();
        int length;
        try (var arena = Arena.ofConfined()) {
            var visit = linker.upcallStub(receiveContainer.bindTo(receiver), CONTAINER_WORD, arena);
            length = (int) entityViews.invokeExact((selector << 8) | target, id, visit, MemorySegment.NULL);
        } catch (Throwable error) {
            throw new IllegalStateException("Rust living state lookup failed", error);
        }
        if (length <= 0) return null;
        return receiver.bytes.limit(length);
    }

    record LivingState(int flags, int ticks, int maximum, double last, double absorption, double pendingHealth) {
        boolean flag(int bit) { return (flags & (1 << bit)) != 0; }
    }

    LivingState livingState(int target, int id) {
        var data = livingView(target, id, 1);
        if (data == null) throw new IllegalStateException("Living entity is no longer available");
        return new LivingState(data.getInt(), data.getInt(), data.getInt(), data.getFloat(), data.getFloat(), data.getFloat());
    }

    Void editLiving(int target, int id, int field, int value, String payload) {
        int status = editEntity(target, id, field, value, payload);
        if (target == PLAYER) requirePlayerAction(status, "Player edit is unavailable");
        else RustWorld.checkEntityWrite(status);
        return null;
    }

    Void editAmount(int target, int id, int field, double value) {
        if (!Float.isFinite((float) value) || (field == ABSORPTION && value < 0))
            throw new IllegalArgumentException("Invalid combat amount");
        return editLiving(target, id, field, Float.floatToRawIntBits((float) value), null);
    }

    static final int COMPONENT_NAME = 19;

    void startRiptide(int id, int duration, float damage, byte[] stack) {
        byte[] payload = ByteBuffer.allocate(8 + stack.length).putInt(duration).putFloat(damage).put(stack).array();
        int status = editEntityPayload(PLAYER, id, PLAYER_START_RIPTIDE, 0, new TextReader(payload, null));
        requirePlayerAction(status, "Player riptide edit is unavailable");
    }

    int editEntity(int dimension, int id, int field, int value, String name) {
        return editEntityPayload(dimension, id, field, value, name == null ? null : new TextReader(name, null));
    }

    private int editEntityPayload(int dimension, int id, int field, int value, TextReader reader) {
        try (var arena = Arena.ofConfined()) {
            MemorySegment read = MemorySegment.NULL;
            if (reader != null) {
                value = reader.first.length;
                read = linker.upcallStub(MethodHandles.insertArguments(readKey.bindTo(reader), 0, 0), READ_BYTE, arena);
            }
            return (int) editEntity.invokeExact(dimension, id, field, value, read);
        } catch (Throwable error) {
            throw new IllegalStateException("Rust entity edit failed", error);
        }
    }

    record SpawnPreview(int id, UUID uuid, double x, double y, double z, float yaw, float pitch,
                        double vx, double vy, double vz, float health, float maxHealth, byte[] item, List<byte[]> equipment) {
        static SpawnPreview read(ByteBuffer input) {
            int id = input.getInt();
            var uuid = new UUID(input.getLong(), input.getLong());
            double x = input.getDouble(), y = input.getDouble(), z = input.getDouble();
            float yaw = input.getFloat(), pitch = input.getFloat();
            double vx = input.getDouble(), vy = input.getDouble(), vz = input.getDouble();
            float health = input.getFloat(), maxHealth = input.getFloat();
            int slots = Byte.toUnsignedInt(input.get());
            byte[] item = stack(input);
            var equipment = new ArrayList<byte[]>(slots);
            for (int i = 0; i < slots; i++) equipment.add(stack(input));
            if (input.hasRemaining()) throw new IllegalStateException("Extra spawn preview bytes");
            return new SpawnPreview(id, uuid, x, y, z, yaw, pitch, vx, vy, vz, health, maxHealth, item, equipment);
        }

        private static byte[] stack(ByteBuffer input) {
            byte[] value = new byte[input.getInt()];
            input.get(value);
            return value;
        }
    }

    private static final class SpawnExchange {
        final ContainerBytes preview = new ContainerBytes();
        final java.util.function.Function<SpawnPreview, byte[]> initializer;
        byte[] edits;
        Throwable failure;

        SpawnExchange(java.util.function.Function<SpawnPreview, byte[]> initializer) {
            this.initializer = initializer;
        }

        void receive(int length, int offset, long word) {
            try {
                preview.receive(length, offset, word);
                if (offset + Long.BYTES >= length) preview.bytes.limit(length);
            } catch (Throwable error) {
                failure = error;
            }
        }

        int initialize() {
            if (failure != null) return -1;
            try {
                edits = initializer.apply(SpawnPreview.read(preview.bytes));
                return edits == null ? 0 : edits.length;
            } catch (Throwable error) {
                failure = error;
                return -1;
            }
        }

        long edits(int offset) {
            return menuWord(edits, offset);
        }
    }

    int spawnInitialized(int dimension, org.bukkit.Location at, int mode, byte[] request,
                         java.util.function.Function<SpawnPreview, byte[]> initializer) {
        var exchange = new SpawnExchange(initializer);
        var visitSignature = FunctionDescriptor.ofVoid(JAVA_INT, JAVA_INT, JAVA_LONG);
        var initSignature = FunctionDescriptor.of(JAVA_INT);
        int result;
        try (var arena = Arena.ofConfined()) {
            var lookup = MethodHandles.lookup();
            var input = linker.upcallStub(menuWord.bindTo(request), MENU_WORD, arena);
            var visit = linker.upcallStub(lookup.findVirtual(SpawnExchange.class, "receive",
                visitSignature.toMethodType()).bindTo(exchange), visitSignature, arena);
            var init = linker.upcallStub(lookup.findVirtual(SpawnExchange.class, "initialize",
                initSignature.toMethodType()).bindTo(exchange), initSignature, arena);
            var edits = linker.upcallStub(lookup.findVirtual(SpawnExchange.class, "edits",
                MENU_WORD.toMethodType()).bindTo(exchange), MENU_WORD, arena);
            result = (int) worldExchange.invokeExact(dimension, at.getX(), at.getY(), at.getZ(),
                at.getYaw(), at.getPitch(), mode, request.length, input, visit, init, edits);
        } catch (Throwable error) {
            throw new IllegalStateException("Rust entity spawn failed", error);
        }
        if (exchange.failure instanceof RuntimeException error) throw error;
        if (exchange.failure instanceof Error error) throw error;
        if (exchange.failure != null) throw new IllegalStateException("Entity initializer failed", exchange.failure);
        return result;
    }

    int dropItem(int dimension, String itemId, double x, double y, double z, boolean natural, int count) {
        var reader = new TextReader(itemId, null);
        try (var arena = Arena.ofConfined()) {
            var read = linker.upcallStub(MethodHandles.insertArguments(readKey.bindTo(reader), 0, 0), READ_BYTE, arena);
            int id = (int) dropItem.invokeExact(dimension, x, y, z, natural ? 1 : 0, count, reader.first.length, read);
            if (reader.failure != null) throw reader.failure;
            return id;
        } catch (Throwable error) {
            throw new IllegalStateException("Rust item drop failed", error);
        }
    }

    int dropItem(int dimension, double x, double y, double z, boolean natural, byte[] stack) {
        try (var arena = Arena.ofConfined()) {
            var read = linker.upcallStub(menuWord.bindTo(stack), MENU_WORD, arena);
            return (int) dropStack.invokeExact(dimension, x, y, z, natural ? 1 : 0, stack.length, read);
        } catch (Throwable error) {
            throw new IllegalStateException("Rust item drop failed", error);
        }
    }

    private static final class Coordinates {
        final double[] coordinates = new double[3];

        void receive(double x, double y, double z) {
            coordinates[0] = x;
            coordinates[1] = y;
            coordinates[2] = z;
        }
    }

    double[] itemPosition(int dimension, int id) {
        var position = new Coordinates();
        try (var arena = Arena.ofConfined()) {
            var receive = linker.upcallStub(receivePosition.bindTo(position), RECEIVE_POSITION, arena);
            int status = (int) itemPosition.invokeExact(dimension, id, receive);
            if (status != 0) throw new IllegalStateException("Dropped item position is unavailable");
            return position.coordinates;
        } catch (Throwable error) {
            throw new IllegalStateException("Rust dropped item position lookup failed", error);
        }
    }

    double[] playerVelocity(int id) {
        var velocity = new Coordinates();
        try (var arena = Arena.ofConfined()) {
            var receive = linker.upcallStub(receivePosition.bindTo(velocity), RECEIVE_POSITION, arena);
            int status = (int) playerVelocity.invokeExact(id, receive);
            if (status != 1) throw new IllegalStateException("Player velocity is unavailable");
            return velocity.coordinates;
        } catch (Throwable error) {
            throw new IllegalStateException("Rust player velocity lookup failed", error);
        }
    }

    int playerPing(int id) {
        int latency;
        try {
            latency = (int) playerPing.invokeExact(id);
        } catch (Throwable error) {
            throw new IllegalStateException("Rust player ping lookup failed", error);
        }
        if (latency < 0) throw new UnsupportedOperationException("Player connection is unavailable");
        return latency;
    }

    void checkPlayerOwner(int id) {
        int status;
        try {
            status = (int) checkPlayerOwner.invokeExact(id);
        } catch (Throwable error) {
            throw new IllegalStateException("Rust player owner lookup failed", error);
        }
        requirePlayerAction(status, "Player owner is unavailable");
    }

    double projectedPlayerHealth(int id) {
        double result;
        try {
            result = (double) projectedPlayerHealth.invokeExact(id);
        } catch (Throwable error) {
            throw new IllegalStateException("Rust player health lookup failed", error);
        }
        if (Double.isNaN(result)) throw new IllegalStateException("No player status for " + id);
        return result;
    }

    boolean damagePlayer(int id, double amount, int source) {
        int status;
        try {
            status = (int) damagePlayer.invokeExact(id, amount, source);
        } catch (Throwable error) {
            throw new IllegalStateException("Rust player damage failed", error);
        }
        if (status == 0) return false;
        requirePlayerAction(status, "Player damage is unavailable");
        return true;
    }

    void setPlayerVelocity(int id, double x, double y, double z) {
        int status;
        try {
            status = (int) setPlayerVelocity.invokeExact(id, x, y, z);
        } catch (Throwable error) {
            throw new IllegalStateException("Rust player velocity edit failed", error);
        }
        requirePlayerAction(status, "Player velocity edit is unavailable");
    }

    void swingPlayer(int id, boolean offhand) {
        int status;
        try {
            status = (int) swingPlayer.invokeExact(id, offhand ? 1 : 0);
        } catch (Throwable error) {
            throw new IllegalStateException("Rust player swing failed", error);
        }
        requirePlayerAction(status, "Player swing is unavailable");
    }

    private static void requirePlayerAction(int status, String unavailable) {
        if (status == -2) throw new IllegalStateException("Not on player owner");
        if (status != 1) throw new IllegalStateException(unavailable);
    }

    int strikeLightning(int dimension, double x, double y, double z, boolean effect) {
        try {
            return (int) strikeLightning.invokeExact(dimension, x, y, z, effect ? 1 : 0);
        } catch (Throwable error) {
            throw new IllegalStateException("Rust lightning strike failed", error);
        }
    }

    int createExplosion(int dimension, double x, double y, double z, float power, boolean fire, boolean blocks) {
        return createExplosion(dimension, x, y, z, power, fire, blocks, null, true);
    }

    int createExplosion(int dimension, double x, double y, double z, float power, boolean fire, boolean blocks,
                        org.bukkit.entity.Entity source, boolean exclude) {
        int id = source == null ? 0 : source.getEntityId();
        UUID uuid = source == null ? new UUID(0, 0) : source.getUniqueId();
        boolean tnt = source instanceof org.bukkit.entity.TNTPrimed
            || source instanceof org.bukkit.entity.minecart.ExplosiveMinecart;
        int flags = source == null ? 0 : (exclude ? 1 : 0) | (tnt ? 2 : 0);
        var causing = switch (source) {
            case org.bukkit.entity.LivingEntity living -> living;
            case org.bukkit.entity.TNTPrimed primed -> primed.getSource() instanceof org.bukkit.entity.LivingEntity living ? living : null;
            case org.bukkit.entity.Projectile projectile -> projectile.getShooter() instanceof org.bukkit.entity.LivingEntity living ? living : null;
            case null, default -> null;
        };
        int causeId = causing == null ? 0 : causing.getEntityId();
        UUID cause = causing == null ? new UUID(0, 0) : causing.getUniqueId();
        try {
            return (int) createExplosion.invokeExact(dimension, x, y, z, power, fire ? 1 : 0, blocks ? 1 : 0,
                id, uuid.getMostSignificantBits(), uuid.getLeastSignificantBits(), flags,
                causeId, cause.getMostSignificantBits(), cause.getLeastSignificantBits());
        } catch (Throwable error) {
            throw new IllegalStateException("Rust explosion failed", error);
        }
    }

    int highestBlockY(int dimension, int x, int z) {
        try {
            return (int) highestBlockY.invokeExact(dimension, x, z);
        } catch (Throwable error) {
            throw new IllegalStateException("Rust surface lookup failed", error);
        }
    }

    int highestBlockY(int dimension, int x, int z, org.bukkit.HeightMap heightMap) {
        // The ABI groups world-generation maps with their live equivalents.
        int map = switch (heightMap) {
            case WORLD_SURFACE, WORLD_SURFACE_WG -> 0;
            case OCEAN_FLOOR, OCEAN_FLOOR_WG -> 1;
            case MOTION_BLOCKING -> 2;
            case MOTION_BLOCKING_NO_LEAVES -> 3;
        };
        try {
            return (int) highestBlockYMap.invokeExact(dimension, x, z, map);
        } catch (Throwable error) {
            throw new IllegalStateException("Rust heightmap lookup failed", error);
        }
    }

    int setDifficulty(int dimension, int difficulty) {
        try {
            return (int) setDifficulty.invokeExact(dimension, difficulty);
        } catch (Throwable error) {
            throw new IllegalStateException("Rust difficulty update failed", error);
        }
    }

    int removeEntity(int dimension, int id) {
        try {
            return (int) removeEntity.invokeExact(dimension, id);
        } catch (Throwable error) {
            throw new IllegalStateException("Rust entity removal failed", error);
        }
    }

    int biome(int dimension, int x, int y, int z, int id) {
        int result;
        try {
            result = (int) biome.invokeExact(dimension, x, y, z, id);
        } catch (Throwable error) {
            throw new IllegalStateException("Rust biome access failed", error);
        }
        if (result == -2) throw new IllegalStateException("Not on the biome's region owner");
        if (result < 0) throw new IllegalStateException("Live biome is unavailable");
        return result;
    }

    private static final class UnaryDecision {
        final IntUnaryOperator listener;
        Throwable failure;

        UnaryDecision(IntUnaryOperator listener) {
            this.listener = listener;
        }

        int apply(int ticks) {
            try {
                return listener.applyAsInt(ticks);
            } catch (Throwable error) {
                failure = error;
                return -2;
            }
        }
    }

    int playerCooldown(int id, String group, int ticks, IntUnaryOperator listener) {
        var reader = new TextReader(group, null);
        var decision = listener == null ? null : new UnaryDecision(listener);
        int result;
        try (var arena = Arena.ofConfined()) {
            var read = linker.upcallStub(MethodHandles.insertArguments(readKey.bindTo(reader), 0, 0), READ_BYTE, arena);
            var decide = decision == null ? MemorySegment.NULL
                : linker.upcallStub(decideInt.bindTo(decision), READ_BYTE, arena);
            result = (int) playerCooldown.invokeExact(id, ticks, reader.first.length, read, decide);
            if (reader.failure != null) throw reader.failure;
            if (decision != null && decision.failure != null) throw decision.failure;
        } catch (Throwable error) {
            throw new IllegalStateException("Rust player cooldown access failed", error);
        }
        if (listener != null || result < 0) requirePlayerAction(result, "Player cooldown is unavailable");
        return result;
    }

    void updateInventory(int id) {
        int status;
        try {
            status = (int) updateInventory.invokeExact(id);
        } catch (Throwable error) {
            throw new IllegalStateException("Rust inventory refresh failed", error);
        }
        requirePlayerAction(status, "Player inventory refresh is unavailable");
    }

    int registryId(String registry, String entry) {
        var reader = new TextReader(registry, entry);
        try (var arena = Arena.ofConfined()) {
            var read = linker.upcallStub(readKey.bindTo(reader), READ_KEY, arena);
            int id = (int) this.registry.invokeExact(reader.first.length, reader.second.length, read);
            if (reader.failure != null) throw reader.failure;
            return id;
        } catch (Throwable error) {
            throw new IllegalStateException("Rust registry lookup failed", error);
        }
    }

    enum PlayerState {
        ALLOW_FLIGHT(0), FLYING(1), FIRE_TICKS(2), REMAINING_AIR(3), MAXIMUM_AIR(4),
        FLY_SPEED(5), WALK_SPEED(6), FREEZE_TICKS(7), MAX_FREEZE_TICKS(8),
        GLOWING(9), INVISIBLE(10), SHARED_FLAGS(11), CONTROL_STATE(12),
        FALL_DISTANCE(32), GRAVITY(33), SILENT(34), NO_PHYSICS(35), PORTAL_COOLDOWN(36),
        FREEZE_LOCK(37), VISUAL_FIRE(38), FLYING_FALL_DAMAGE(39),
        SATURATED_REGEN(40), UNSATURATED_REGEN(41), STARVATION(42),
        FOOD(43), SATURATION(44), EXHAUSTION(45),
        MAIN_NONE(46), MAIN_WHACK(47), MAIN_STAB(48), OFF_NONE(49), OFF_WHACK(50), OFF_STAB(51),
        USE_MAIN(52), USE_OFF(53), SHIELD_MAIN(54), SHIELD_OFF(55), USE_REMAINING(56),
        END_USE(57), USE_HAND(58), USE_ELAPSED(59), BLOCKING(60), SLEEP_IGNORED(61),
        WAKE(62), SLEEPING(63), BED_X(64), BED_Y(65), BED_Z(66), VEHICLE(67), SLEEP_TICKS(68),
        AFFECTS_SPAWNING(69), ENVIRONMENT(70),
        ATTACK_ELAPSED(71), ATTACK_PERIOD(72), RESET_ATTACK(73), ATTACK_TARGET(74),
        MOVEMENT_FLAGS(75), SNEAK(76), SPRINT(77), SWIM(78), GLIDE(79), RIPTIDE(80),
        POSE(81), HEALTH_SCALED(82);

        private final int field;
        PlayerState(int field) { this.field = field; }
    }

    int playerState(int id, PlayerState field) {
        long result;
        try {
            result = (long) playerState.invokeExact(id, field.field);
        } catch (Throwable error) {
            throw new IllegalStateException("Rust player state lookup failed", error);
        }
        if (result == Long.MIN_VALUE) throw new IllegalStateException("Player state is unavailable");
        return (int) result;
    }

    float playerSpeed(int id, PlayerState field) {
        return Float.intBitsToFloat(playerState(id, field));
    }

    Void editPlayerSpeed(int id, PlayerState field, float value) {
        if (!(value <= 1.0F && value >= -1.0F)) {
            throw new IllegalArgumentException("Speed value (" + value + ") need to be between -1 and 1");
        }
        return editPlayerState(id, field, Float.floatToRawIntBits(value));
    }

    Void editFreezeTicks(int id, int ticks) {
        if (ticks < 0) throw new IllegalArgumentException("Ticks (" + ticks + ") cannot be less than 0");
        return editPlayerState(id, PlayerState.FREEZE_TICKS, ticks);
    }

    Void editPlayerState(int id, PlayerState field, int value) {
        int status;
        try {
            status = (int) editPlayerState.invokeExact(id, field.field, value);
        } catch (Throwable error) {
            throw new IllegalStateException("Rust player state edit failed", error);
        }
        switch (status) {
            case 1: return null;
            case -2: throw new IllegalStateException("Not on player owner");
            case -3: throw new IllegalArgumentException(field == PlayerState.USE_REMAINING
                ? "Ticks must be within the active item use duration"
                : "Player is not allowed to fly (check #getAllowFlight())");
            default: throw new IllegalStateException("Player state edit is unavailable");
        }
    }

    record EffectLayer(int type, int duration, int packed) {}

    private static final class EffectSnapshot {
        final List<EffectLayer> layers = new ArrayList<>();

        void receive(int type, int duration, int packed) {
            layers.add(new EffectLayer(type, duration, packed));
        }
    }

    private static final class EffectDecision {
        final IntBinaryOperator listener;
        Throwable failure;

        EffectDecision(IntBinaryOperator listener) {
            this.listener = listener;
        }

        int decide(int type, int action) {
            if (failure != null) return -1;
            try {
                return listener.applyAsInt(type, action);
            } catch (Throwable error) {
                failure = error;
                return -1;
            }
        }
    }

    enum EffectEdit {
        ADD(0), REMOVE(1), CLEAR(2);

        private final int op;
        EffectEdit(int op) { this.op = op; }
    }

    List<EffectLayer> playerEffects(int id, int type) {
        var snapshot = new EffectSnapshot();
        int status;
        try (var arena = Arena.ofConfined()) {
            var callback = linker.upcallStub(receiveEffect.bindTo(snapshot), RECEIVE_EFFECT, arena);
            status = (int) playerEffects.invokeExact(id, type, callback);
        } catch (Throwable error) {
            throw new IllegalStateException("Rust player effect lookup failed", error);
        }
        if (status != 0) throw new IllegalStateException("Player effects are unavailable");
        return snapshot.layers;
    }

    boolean editPlayerEffect(int id, EffectEdit edit, int type, int duration, int packed, IntBinaryOperator listener) {
        var decision = new EffectDecision(listener);
        int status;
        try (var arena = Arena.ofConfined()) {
            var callback = linker.upcallStub(decideEffect.bindTo(decision), DECIDE_EFFECT, arena);
            status = (int) editPlayerEffect.invokeExact(id, edit.op, type, duration, packed, callback);
        } catch (Throwable error) {
            throw new IllegalStateException("Rust player effect edit failed", error);
        }
        if (decision.failure != null) throw new IllegalStateException("Plugin potion effect event failed", decision.failure);
        return switch (status) {
            case 0 -> false;
            case 1 -> true;
            case -2 -> throw new IllegalStateException("Not on player owner");
            default -> throw new IllegalStateException("Player effect edit is unavailable");
        };
    }

    double playerHealth(int id) {
        try {
            return (double) health.invokeExact(id);
        } catch (Throwable error) {
            throw new IllegalStateException("Rust player health lookup failed", error);
        }
    }

    private int playerText(MethodHandle operation, int id, String text) {
        var reader = new TextReader(text, null);
        try (var arena = Arena.ofConfined()) {
            var read = linker.upcallStub(MethodHandles.insertArguments(readKey.bindTo(reader), 0, 0), READ_BYTE, arena);
            int status = (int) operation.invokeExact(id, reader.first.length, read);
            if (reader.failure != null) throw reader.failure;
            return status;
        } catch (Throwable error) {
            throw new IllegalStateException("Rust player text call failed", error);
        }
    }

    int playerSendMessage(int id, String message) {
        return playerText(sendMessage, id, message);
    }

    int playerHasPermission(int id, String node) {
        return playerText(hasPermission, id, node);
    }

    void changeGameMode(int id, int mode, IntUnaryOperator listener) {
        var decision = new UnaryDecision(listener);
        int status;
        try (var arena = Arena.ofConfined()) {
            var decide = linker.upcallStub(decideInt.bindTo(decision), READ_BYTE, arena);
            status = (int) changeGameMode.invokeExact(id, mode, decide);
            if (decision.failure != null) throw decision.failure;
        } catch (Throwable error) {
            throw new IllegalStateException("Rust player game mode change failed", error);
        }
        requirePlayerAction(status, "Game mode change is unavailable");
    }

    int previousGameMode(int id) {
        try {
            return (int) previousGameMode.invokeExact(id);
        } catch (Throwable error) {
            throw new IllegalStateException("Rust player game mode lookup failed", error);
        }
    }

    void selectSlot(int id, int slot) {
        int status;
        try {
            status = (int) selectSlot.invokeExact(id, slot);
        } catch (Throwable error) {
            throw new IllegalStateException("Rust hotbar selection failed", error);
        }
        requirePlayerAction(status, "Hotbar selection is unavailable");
    }

    void setStacks(int id, long slots, boolean silent, byte[] stacks) {
        int status;
        try (var arena = Arena.ofConfined()) {
            var read = linker.upcallStub(menuWord.bindTo(stacks), MENU_WORD, arena);
            status = (int) setStacks.invokeExact(id, slots, silent ? 1 : 0, stacks.length, read);
        } catch (Throwable error) {
            throw new IllegalStateException("Rust player inventory request failed", error);
        }
        if (status == -3) throw new IllegalArgumentException("Invalid live inventory edit");
        requirePlayerAction(status, "Player inventory edit is unavailable");
    }

    int playerSetGameMode(int id, int mode) {
        try {
            return (int) setGameMode.invokeExact(id, mode);
        } catch (Throwable error) {
            throw new IllegalStateException("Rust player game mode request failed", error);
        }
    }

    int playerSetVitals(int id, int field, double value) {
        try {
            return (int) setVitals.invokeExact(id, field, value);
        } catch (Throwable error) {
            throw new IllegalStateException("Rust player vitals request failed", error);
        }
    }

    int playerSetItem(int id, int slot, String itemId, int count) {
        var reader = new TextReader(itemId, null);
        try (var arena = Arena.ofConfined()) {
            var read = linker.upcallStub(MethodHandles.insertArguments(readKey.bindTo(reader), 0, 0), READ_BYTE, arena);
            int status = (int) setItem.invokeExact(id, slot, count, reader.first.length, read);
            if (reader.failure != null) throw reader.failure;
            return status;
        } catch (Throwable error) {
            throw new IllegalStateException("Rust player inventory request failed", error);
        }
    }

    int playerSetItem(int id, int slot, byte[] stack) {
        try (var arena = Arena.ofConfined()) {
            var read = linker.upcallStub(menuWord.bindTo(stack), MENU_WORD, arena);
            return (int) setStack.invokeExact(id, slot, stack.length, read);
        } catch (Throwable error) {
            throw new IllegalStateException("Rust player inventory request failed", error);
        }
    }

    static MethodHandle configFlagsHandle(SymbolLookup symbols) {
        return Linker.nativeLinker().downcallHandle(symbols.findOrThrow("rustolia_plugin_api_config_flags"),
            FunctionDescriptor.of(JAVA_INT));
    }

    static int configFlags(MethodHandle handle) {
        try {
            return (int) handle.invokeExact();
        } catch (Throwable error) {
            throw new IllegalStateException("Rust Canvas configuration lookup failed", error);
        }
    }

    int configFlags() {
        return configFlags(configFlags);
    }
}
