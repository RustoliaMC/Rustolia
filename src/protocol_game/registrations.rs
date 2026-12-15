// Packet locations and protocol order from GamePacketTypes and GameProtocols.

pub mod game_packet_types {
    use super::{PacketFlow, PacketType};

    packet_types! {
        Clientbound;
        CLIENTBOUND_BUNDLE = "bundle",
        CLIENTBOUND_BUNDLE_DELIMITER = "bundle_delimiter",
        CLIENTBOUND_ADD_ENTITY = "add_entity",
        CLIENTBOUND_ANIMATE = "animate",
        CLIENTBOUND_AWARD_STATS = "award_stats",
        CLIENTBOUND_BLOCK_CHANGED_ACK = "block_changed_ack",
        CLIENTBOUND_BLOCK_DESTRUCTION = "block_destruction",
        CLIENTBOUND_BLOCK_ENTITY_DATA = "block_entity_data",
        CLIENTBOUND_BLOCK_EVENT = "block_event",
        CLIENTBOUND_BLOCK_UPDATE = "block_update",
        CLIENTBOUND_BOSS_EVENT = "boss_event",
        CLIENTBOUND_CHANGE_DIFFICULTY = "change_difficulty",
        CLIENTBOUND_CHUNK_BATCH_FINISHED = "chunk_batch_finished",
        CLIENTBOUND_CHUNK_BATCH_START = "chunk_batch_start",
        CLIENTBOUND_CHUNKS_BIOMES = "chunks_biomes",
        CLIENTBOUND_CLEAR_TITLES = "clear_titles",
        CLIENTBOUND_COMMAND_SUGGESTIONS = "command_suggestions",
        CLIENTBOUND_COMMANDS = "commands",
        CLIENTBOUND_CONTAINER_CLOSE = "container_close",
        CLIENTBOUND_CONTAINER_SET_CONTENT = "container_set_content",
        CLIENTBOUND_CONTAINER_SET_DATA = "container_set_data",
        CLIENTBOUND_CONTAINER_SET_SLOT = "container_set_slot",
        CLIENTBOUND_COOLDOWN = "cooldown",
        CLIENTBOUND_CUSTOM_CHAT_COMPLETIONS = "custom_chat_completions",
        CLIENTBOUND_DAMAGE_EVENT = "damage_event",
        CLIENTBOUND_DEBUG_BLOCK_VALUE = "debug/block_value",
        CLIENTBOUND_DEBUG_CHUNK_VALUE = "debug/chunk_value",
        CLIENTBOUND_DEBUG_ENTITY_VALUE = "debug/entity_value",
        CLIENTBOUND_DEBUG_EVENT = "debug/event",
        CLIENTBOUND_DEBUG_SAMPLE = "debug_sample",
        CLIENTBOUND_DELETE_CHAT = "delete_chat",
        CLIENTBOUND_DISGUISED_CHAT = "disguised_chat",
        CLIENTBOUND_ENTITY_EVENT = "entity_event",
        CLIENTBOUND_ENTITY_POSITION_SYNC = "entity_position_sync",
        CLIENTBOUND_EXPLODE = "explode",
        CLIENTBOUND_ADD_TRANSIENT_BLOCK = "add_transient_block",
        CLIENTBOUND_FORGET_LEVEL_CHUNK = "forget_level_chunk",
        CLIENTBOUND_GAME_EVENT = "game_event",
        CLIENTBOUND_GAME_TEST_HIGHLIGHT_POS = "game_test_highlight_pos",
        CLIENTBOUND_MOUNT_SCREEN_OPEN = "mount_screen_open",
        CLIENTBOUND_HURT_ANIMATION = "hurt_animation",
        CLIENTBOUND_INITIALIZE_BORDER = "initialize_border",
        CLIENTBOUND_LEVEL_CHUNK_WITH_LIGHT = "level_chunk_with_light",
        CLIENTBOUND_LEVEL_EVENT = "level_event",
        CLIENTBOUND_LEVEL_PARTICLES = "level_particles",
        CLIENTBOUND_LIGHT_UPDATE = "light_update",
        CLIENTBOUND_LOGIN = "login",
        CLIENTBOUND_LOW_DISK_SPACE_WARNING = "low_disk_space_warning",
        CLIENTBOUND_MAP_ITEM_DATA = "map_item_data",
        CLIENTBOUND_MERCHANT_OFFERS = "merchant_offers",
        CLIENTBOUND_MOVE_ENTITY_POS = "move_entity_pos",
        CLIENTBOUND_MOVE_ENTITY_POS_ROT = "move_entity_pos_rot",
        CLIENTBOUND_MOVE_MINECART_ALONG_TRACK = "move_minecart_along_track",
        CLIENTBOUND_MOVE_ENTITY_ROT = "move_entity_rot",
        CLIENTBOUND_MOVE_VEHICLE = "move_vehicle",
        CLIENTBOUND_OPEN_BOOK = "open_book",
        CLIENTBOUND_OPEN_SCREEN = "open_screen",
        CLIENTBOUND_OPEN_SIGN_EDITOR = "open_sign_editor",
        CLIENTBOUND_PLACE_GHOST_RECIPE = "place_ghost_recipe",
        CLIENTBOUND_PLAYER_ABILITIES = "player_abilities",
        CLIENTBOUND_GAME_RULE_VALUES = "game_rule_values",
        CLIENTBOUND_PLAYER_CHAT = "player_chat",
        CLIENTBOUND_PLAYER_COMBAT_END = "player_combat_end",
        CLIENTBOUND_PLAYER_COMBAT_ENTER = "player_combat_enter",
        CLIENTBOUND_PLAYER_COMBAT_KILL = "player_combat_kill",
        CLIENTBOUND_PLAYER_INFO_REMOVE = "player_info_remove",
        CLIENTBOUND_PLAYER_INFO_UPDATE = "player_info_update",
        CLIENTBOUND_PLAYER_LOOK_AT = "player_look_at",
        CLIENTBOUND_PLAYER_POSITION = "player_position",
        CLIENTBOUND_PLAYER_ROTATION = "player_rotation",
        CLIENTBOUND_RECIPE_BOOK_ADD = "recipe_book_add",
        CLIENTBOUND_RECIPE_BOOK_REMOVE = "recipe_book_remove",
        CLIENTBOUND_RECIPE_BOOK_SETTINGS = "recipe_book_settings",
        CLIENTBOUND_REMOVE_ENTITIES = "remove_entities",
        CLIENTBOUND_REMOVE_MOB_EFFECT = "remove_mob_effect",
        CLIENTBOUND_RESPAWN = "respawn",
        CLIENTBOUND_ROTATE_HEAD = "rotate_head",
        CLIENTBOUND_SECTION_BLOCKS_UPDATE = "section_blocks_update",
        CLIENTBOUND_SELECT_ADVANCEMENTS_TAB = "select_advancements_tab",
        CLIENTBOUND_SERVER_DATA = "server_data",
        CLIENTBOUND_SET_ACTION_BAR_TEXT = "set_action_bar_text",
        CLIENTBOUND_SET_BORDER_CENTER = "set_border_center",
        CLIENTBOUND_SET_BORDER_LERP_SIZE = "set_border_lerp_size",
        CLIENTBOUND_SET_BORDER_SIZE = "set_border_size",
        CLIENTBOUND_SET_BORDER_WARNING_DELAY = "set_border_warning_delay",
        CLIENTBOUND_SET_BORDER_WARNING_DISTANCE = "set_border_warning_distance",
        CLIENTBOUND_SET_CAMERA = "set_camera",
        CLIENTBOUND_SET_CHUNK_CACHE_CENTER = "set_chunk_cache_center",
        CLIENTBOUND_SET_CHUNK_CACHE_RADIUS = "set_chunk_cache_radius",
        CLIENTBOUND_SET_DEFAULT_SPAWN_POSITION = "set_default_spawn_position",
        CLIENTBOUND_SET_DISPLAY_OBJECTIVE = "set_display_objective",
        CLIENTBOUND_SET_ENTITY_DATA = "set_entity_data",
        CLIENTBOUND_SET_ENTITY_LINK = "set_entity_link",
        CLIENTBOUND_SET_ENTITY_MOTION = "set_entity_motion",
        CLIENTBOUND_SET_EQUIPMENT = "set_equipment",
        CLIENTBOUND_SET_EXPERIENCE = "set_experience",
        CLIENTBOUND_SET_HEALTH = "set_health",
        CLIENTBOUND_SET_HELD_SLOT = "set_held_slot",
        CLIENTBOUND_SET_OBJECTIVE = "set_objective",
        CLIENTBOUND_SET_PASSENGERS = "set_passengers",
        CLIENTBOUND_SET_PLAYER_TEAM = "set_player_team",
        CLIENTBOUND_SET_SCORE = "set_score",
        CLIENTBOUND_SET_SIMULATION_DISTANCE = "set_simulation_distance",
        CLIENTBOUND_SET_SUBTITLE_TEXT = "set_subtitle_text",
        CLIENTBOUND_SET_TIME = "set_time",
        CLIENTBOUND_SET_TITLE_TEXT = "set_title_text",
        CLIENTBOUND_SET_TITLES_ANIMATION = "set_titles_animation",
        CLIENTBOUND_SOUND_ENTITY = "sound_entity",
        CLIENTBOUND_SOUND = "sound",
        CLIENTBOUND_START_CONFIGURATION = "start_configuration",
        CLIENTBOUND_STOP_SOUND = "stop_sound",
        CLIENTBOUND_SWING_ANIMATION = "swing_animation",
        CLIENTBOUND_SYSTEM_CHAT = "system_chat",
        CLIENTBOUND_TAB_LIST = "tab_list",
        CLIENTBOUND_TAG_QUERY = "tag_query",
        CLIENTBOUND_TAKE_ITEM_ENTITY = "take_item_entity",
        CLIENTBOUND_TELEPORT_ENTITY = "teleport_entity",
        CLIENTBOUND_TEST_INSTANCE_BLOCK_STATUS = "test_instance_block_status",
        CLIENTBOUND_UPDATE_ADVANCEMENTS = "update_advancements",
        CLIENTBOUND_UPDATE_ATTRIBUTES = "update_attributes",
        CLIENTBOUND_UPDATE_MOB_EFFECT = "update_mob_effect",
        CLIENTBOUND_UPDATE_RECIPES = "update_recipes",
        CLIENTBOUND_PROJECTILE_POWER = "projectile_power",
        CLIENTBOUND_WAYPOINT = "waypoint",
        CLIENTBOUND_RESET_SCORE = "reset_score",
        CLIENTBOUND_TICKING_STATE = "ticking_state",
        CLIENTBOUND_TICKING_STEP = "ticking_step",
        CLIENTBOUND_SET_CURSOR_ITEM = "set_cursor_item",
        CLIENTBOUND_SET_PLAYER_INVENTORY = "set_player_inventory",
    }

    packet_types! {
        Serverbound;
        SERVERBOUND_ACCEPT_TELEPORTATION = "accept_teleportation",
        SERVERBOUND_ATTACK = "attack",
        SERVERBOUND_BLOCK_ENTITY_TAG_QUERY = "block_entity_tag_query",
        SERVERBOUND_BUNDLE_ITEM_SELECTED = "bundle_item_selected",
        SERVERBOUND_CHANGE_DIFFICULTY = "change_difficulty",
        SERVERBOUND_CHANGE_GAME_MODE = "change_game_mode",
        SERVERBOUND_CHAT_ACK = "chat_ack",
        SERVERBOUND_CHAT_COMMAND = "chat_command",
        SERVERBOUND_CHAT_COMMAND_SIGNED = "chat_command_signed",
        SERVERBOUND_CHAT = "chat",
        SERVERBOUND_CHAT_SESSION_UPDATE = "chat_session_update",
        SERVERBOUND_CHUNK_BATCH_RECEIVED = "chunk_batch_received",
        SERVERBOUND_CLIENT_COMMAND = "client_command",
        SERVERBOUND_CLIENT_TICK_END = "client_tick_end",
        SERVERBOUND_COMMAND_SUGGESTION = "command_suggestion",
        SERVERBOUND_CONFIGURATION_ACKNOWLEDGED = "configuration_acknowledged",
        SERVERBOUND_CONTAINER_BUTTON_CLICK = "container_button_click",
        SERVERBOUND_CONTAINER_CLICK = "container_click",
        SERVERBOUND_CONTAINER_CLOSE = "container_close",
        SERVERBOUND_CONTAINER_SLOT_STATE_CHANGED = "container_slot_state_changed",
        SERVERBOUND_DEBUG_SUBSCRIPTION_REQUEST = "debug_subscription_request",
        SERVERBOUND_EDIT_BOOK = "edit_book",
        SERVERBOUND_ENTITY_TAG_QUERY = "entity_tag_query",
        SERVERBOUND_INTERACT = "interact",
        SERVERBOUND_JIGSAW_GENERATE = "jigsaw_generate",
        SERVERBOUND_LOCK_DIFFICULTY = "lock_difficulty",
        SERVERBOUND_MOVE_PLAYER_POS = "move_player_pos",
        SERVERBOUND_MOVE_PLAYER_POS_ROT = "move_player_pos_rot",
        SERVERBOUND_MOVE_PLAYER_ROT = "move_player_rot",
        SERVERBOUND_MOVE_PLAYER_STATUS_ONLY = "move_player_status_only",
        SERVERBOUND_MOVE_VEHICLE = "move_vehicle",
        SERVERBOUND_PADDLE_BOAT = "paddle_boat",
        SERVERBOUND_PICK_ITEM_FROM_BLOCK = "pick_item_from_block",
        SERVERBOUND_PICK_ITEM_FROM_ENTITY = "pick_item_from_entity",
        SERVERBOUND_PLACE_RECIPE = "place_recipe",
        SERVERBOUND_PLAYER_ABILITIES = "player_abilities",
        SERVERBOUND_PLAYER_ACTION = "player_action",
        SERVERBOUND_PLAYER_COMMAND = "player_command",
        SERVERBOUND_PLAYER_INPUT = "player_input",
        SERVERBOUND_PLAYER_LOADED = "player_loaded",
        SERVERBOUND_PUNCH = "punch",
        SERVERBOUND_RECIPE_BOOK_CHANGE_SETTINGS = "recipe_book_change_settings",
        SERVERBOUND_RECIPE_BOOK_SEEN_RECIPE = "recipe_book_seen_recipe",
        SERVERBOUND_RENAME_ITEM = "rename_item",
        SERVERBOUND_SEEN_ADVANCEMENTS = "seen_advancements",
        SERVERBOUND_SELECT_TRADE = "select_trade",
        SERVERBOUND_SET_BEACON = "set_beacon",
        SERVERBOUND_SET_CARRIED_ITEM = "set_carried_item",
        SERVERBOUND_SET_COMMAND_BLOCK = "set_command_block",
        SERVERBOUND_SET_COMMAND_MINECART = "set_command_minecart",
        SERVERBOUND_SET_CREATIVE_MODE_SLOT = "set_creative_mode_slot",
        SERVERBOUND_SET_GAME_RULE = "set_game_rule",
        SERVERBOUND_SET_JIGSAW_BLOCK = "set_jigsaw_block",
        SERVERBOUND_SET_STRUCTURE_BLOCK = "set_structure_block",
        SERVERBOUND_SET_TEST_BLOCK = "set_test_block",
        SERVERBOUND_TEST_INSTANCE_BLOCK_ACTION = "test_instance_block_action",
        SERVERBOUND_SIGN_UPDATE = "sign_update",
        SERVERBOUND_SPECTATOR_ACTION = "spectator_action",
        SERVERBOUND_TELEPORT_TO_ENTITY = "teleport_to_entity",
        SERVERBOUND_USE_ITEM_ON = "use_item_on",
        SERVERBOUND_USE_ITEM = "use_item",
    }
}

mod common_packet_types {
    use super::{PacketFlow, PacketType};

    packet_types! {
        Clientbound;
        CLIENTBOUND_CLEAR_DIALOG = "clear_dialog",
        CLIENTBOUND_CUSTOM_PAYLOAD = "custom_payload",
        CLIENTBOUND_CUSTOM_REPORT_DETAILS = "custom_report_details",
        CLIENTBOUND_DISCONNECT = "disconnect",
        CLIENTBOUND_KEEP_ALIVE = "keep_alive",
        CLIENTBOUND_PING = "ping",
        CLIENTBOUND_RESOURCE_PACK_POP = "resource_pack_pop",
        CLIENTBOUND_RESOURCE_PACK_PUSH = "resource_pack_push",
        CLIENTBOUND_POST_EFFECTS = "post_effects",
        CLIENTBOUND_SERVER_LINKS = "server_links",
        CLIENTBOUND_SHOW_DIALOG = "show_dialog",
        CLIENTBOUND_STORE_COOKIE = "store_cookie",
        CLIENTBOUND_TRANSFER = "transfer",
        CLIENTBOUND_UPDATE_TAGS = "update_tags",
    }

    packet_types! {
        Serverbound;
        SERVERBOUND_CLIENT_INFORMATION = "client_information",
        SERVERBOUND_CUSTOM_PAYLOAD = "custom_payload",
        SERVERBOUND_KEEP_ALIVE = "keep_alive",
        SERVERBOUND_PONG = "pong",
        SERVERBOUND_RESOURCE_PACK = "resource_pack",
        SERVERBOUND_CUSTOM_CLICK_ACTION = "custom_click_action",
    }
}

mod ping_packet_types {
    use super::{PacketFlow, PacketType};

    packet_types! {
        Clientbound;
        CLIENTBOUND_PONG_RESPONSE = "pong_response",
    }

    packet_types! {
        Serverbound;
        SERVERBOUND_PING_REQUEST = "ping_request",
    }
}

mod cookie_packet_types {
    use super::{PacketFlow, PacketType};

    packet_types! {
        Clientbound;
        CLIENTBOUND_COOKIE_REQUEST = "cookie_request",
    }

    packet_types! {
        Serverbound;
        SERVERBOUND_COOKIE_RESPONSE = "cookie_response",
    }
}

pub const CLIENTBOUND_TEMPLATE: GameProtocol = protocol_entries! {
    Clientbound;
    game_packet_types::CLIENTBOUND_BUNDLE_DELIMITER => None, // 0
    game_packet_types::CLIENTBOUND_ADD_ENTITY => None, // 1
    game_packet_types::CLIENTBOUND_ANIMATE => None, // 2
    game_packet_types::CLIENTBOUND_AWARD_STATS => None, // 3
    game_packet_types::CLIENTBOUND_BLOCK_CHANGED_ACK => None, // 4
    game_packet_types::CLIENTBOUND_BLOCK_DESTRUCTION => None, // 5
    game_packet_types::CLIENTBOUND_BLOCK_ENTITY_DATA => None, // 6
    game_packet_types::CLIENTBOUND_BLOCK_EVENT => None, // 7
    game_packet_types::CLIENTBOUND_BLOCK_UPDATE => None, // 8
    game_packet_types::CLIENTBOUND_BOSS_EVENT => None, // 9
    game_packet_types::CLIENTBOUND_CHANGE_DIFFICULTY => None, // 10
    game_packet_types::CLIENTBOUND_CHUNK_BATCH_FINISHED => None, // 11
    game_packet_types::CLIENTBOUND_CHUNK_BATCH_START => None, // 12
    game_packet_types::CLIENTBOUND_CHUNKS_BIOMES => None, // 13
    game_packet_types::CLIENTBOUND_CLEAR_TITLES => None, // 14
    game_packet_types::CLIENTBOUND_COMMAND_SUGGESTIONS => None, // 15
    game_packet_types::CLIENTBOUND_COMMANDS => None, // 16
    game_packet_types::CLIENTBOUND_CONTAINER_CLOSE => None, // 17
    game_packet_types::CLIENTBOUND_CONTAINER_SET_CONTENT => None, // 18
    game_packet_types::CLIENTBOUND_CONTAINER_SET_DATA => None, // 19
    game_packet_types::CLIENTBOUND_CONTAINER_SET_SLOT => None, // 20
    cookie_packet_types::CLIENTBOUND_COOKIE_REQUEST => None, // 21
    game_packet_types::CLIENTBOUND_COOLDOWN => None, // 22
    game_packet_types::CLIENTBOUND_CUSTOM_CHAT_COMPLETIONS => None, // 23
    common_packet_types::CLIENTBOUND_CUSTOM_PAYLOAD => None, // 24
    game_packet_types::CLIENTBOUND_DAMAGE_EVENT => None, // 25
    game_packet_types::CLIENTBOUND_DEBUG_BLOCK_VALUE => None, // 26
    game_packet_types::CLIENTBOUND_DEBUG_CHUNK_VALUE => None, // 27
    game_packet_types::CLIENTBOUND_DEBUG_ENTITY_VALUE => None, // 28
    game_packet_types::CLIENTBOUND_DEBUG_EVENT => None, // 29
    game_packet_types::CLIENTBOUND_DEBUG_SAMPLE => None, // 30
    game_packet_types::CLIENTBOUND_DELETE_CHAT => None, // 31
    common_packet_types::CLIENTBOUND_DISCONNECT => None, // 32
    game_packet_types::CLIENTBOUND_DISGUISED_CHAT => None, // 33
    game_packet_types::CLIENTBOUND_ENTITY_EVENT => None, // 34
    game_packet_types::CLIENTBOUND_ENTITY_POSITION_SYNC => None, // 35
    game_packet_types::CLIENTBOUND_EXPLODE => None, // 36
    game_packet_types::CLIENTBOUND_ADD_TRANSIENT_BLOCK => None, // 37
    game_packet_types::CLIENTBOUND_FORGET_LEVEL_CHUNK => None, // 38
    game_packet_types::CLIENTBOUND_GAME_EVENT => None, // 39
    game_packet_types::CLIENTBOUND_GAME_RULE_VALUES => None, // 40
    game_packet_types::CLIENTBOUND_GAME_TEST_HIGHLIGHT_POS => None, // 41
    game_packet_types::CLIENTBOUND_MOUNT_SCREEN_OPEN => None, // 42
    game_packet_types::CLIENTBOUND_HURT_ANIMATION => None, // 43
    game_packet_types::CLIENTBOUND_INITIALIZE_BORDER => None, // 44
    common_packet_types::CLIENTBOUND_KEEP_ALIVE => None, // 45
    game_packet_types::CLIENTBOUND_LEVEL_CHUNK_WITH_LIGHT => None, // 46
    game_packet_types::CLIENTBOUND_LEVEL_EVENT => None, // 47
    game_packet_types::CLIENTBOUND_LEVEL_PARTICLES => None, // 48
    game_packet_types::CLIENTBOUND_LIGHT_UPDATE => None, // 49
    game_packet_types::CLIENTBOUND_LOGIN => None, // 50
    game_packet_types::CLIENTBOUND_LOW_DISK_SPACE_WARNING => None, // 51
    game_packet_types::CLIENTBOUND_MAP_ITEM_DATA => None, // 52
    game_packet_types::CLIENTBOUND_MERCHANT_OFFERS => None, // 53
    game_packet_types::CLIENTBOUND_MOVE_ENTITY_POS => None, // 54
    game_packet_types::CLIENTBOUND_MOVE_ENTITY_POS_ROT => None, // 55
    game_packet_types::CLIENTBOUND_MOVE_MINECART_ALONG_TRACK => None, // 56
    game_packet_types::CLIENTBOUND_MOVE_ENTITY_ROT => None, // 57
    game_packet_types::CLIENTBOUND_MOVE_VEHICLE => None, // 58
    game_packet_types::CLIENTBOUND_OPEN_BOOK => None, // 59
    game_packet_types::CLIENTBOUND_OPEN_SCREEN => None, // 60
    game_packet_types::CLIENTBOUND_OPEN_SIGN_EDITOR => None, // 61
    common_packet_types::CLIENTBOUND_PING => None, // 62
    ping_packet_types::CLIENTBOUND_PONG_RESPONSE => None, // 63
    game_packet_types::CLIENTBOUND_PLACE_GHOST_RECIPE => None, // 64
    game_packet_types::CLIENTBOUND_PLAYER_ABILITIES => None, // 65
    game_packet_types::CLIENTBOUND_PLAYER_CHAT => None, // 66
    game_packet_types::CLIENTBOUND_PLAYER_COMBAT_END => None, // 67
    game_packet_types::CLIENTBOUND_PLAYER_COMBAT_ENTER => None, // 68
    game_packet_types::CLIENTBOUND_PLAYER_COMBAT_KILL => None, // 69
    game_packet_types::CLIENTBOUND_PLAYER_INFO_REMOVE => None, // 70
    game_packet_types::CLIENTBOUND_PLAYER_INFO_UPDATE => None, // 71
    game_packet_types::CLIENTBOUND_PLAYER_LOOK_AT => None, // 72
    game_packet_types::CLIENTBOUND_PLAYER_POSITION => None, // 73
    game_packet_types::CLIENTBOUND_PLAYER_ROTATION => None, // 74
    game_packet_types::CLIENTBOUND_RECIPE_BOOK_ADD => None, // 75
    game_packet_types::CLIENTBOUND_RECIPE_BOOK_REMOVE => None, // 76
    game_packet_types::CLIENTBOUND_RECIPE_BOOK_SETTINGS => None, // 77
    game_packet_types::CLIENTBOUND_REMOVE_ENTITIES => None, // 78
    game_packet_types::CLIENTBOUND_REMOVE_MOB_EFFECT => None, // 79
    game_packet_types::CLIENTBOUND_RESET_SCORE => None, // 80
    common_packet_types::CLIENTBOUND_RESOURCE_PACK_POP => None, // 81
    common_packet_types::CLIENTBOUND_RESOURCE_PACK_PUSH => None, // 82
    common_packet_types::CLIENTBOUND_POST_EFFECTS => None, // 83
    game_packet_types::CLIENTBOUND_RESPAWN => None, // 84
    game_packet_types::CLIENTBOUND_ROTATE_HEAD => None, // 85
    game_packet_types::CLIENTBOUND_SECTION_BLOCKS_UPDATE => None, // 86
    game_packet_types::CLIENTBOUND_SELECT_ADVANCEMENTS_TAB => None, // 87
    game_packet_types::CLIENTBOUND_SERVER_DATA => None, // 88
    game_packet_types::CLIENTBOUND_SET_ACTION_BAR_TEXT => None, // 89
    game_packet_types::CLIENTBOUND_SET_BORDER_CENTER => None, // 90
    game_packet_types::CLIENTBOUND_SET_BORDER_LERP_SIZE => None, // 91
    game_packet_types::CLIENTBOUND_SET_BORDER_SIZE => None, // 92
    game_packet_types::CLIENTBOUND_SET_BORDER_WARNING_DELAY => None, // 93
    game_packet_types::CLIENTBOUND_SET_BORDER_WARNING_DISTANCE => None, // 94
    game_packet_types::CLIENTBOUND_SET_CAMERA => None, // 95
    game_packet_types::CLIENTBOUND_SET_CHUNK_CACHE_CENTER => None, // 96
    game_packet_types::CLIENTBOUND_SET_CHUNK_CACHE_RADIUS => None, // 97
    game_packet_types::CLIENTBOUND_SET_CURSOR_ITEM => None, // 98
    game_packet_types::CLIENTBOUND_SET_DEFAULT_SPAWN_POSITION => None, // 99
    game_packet_types::CLIENTBOUND_SET_DISPLAY_OBJECTIVE => None, // 100
    game_packet_types::CLIENTBOUND_SET_ENTITY_DATA => None, // 101
    game_packet_types::CLIENTBOUND_SET_ENTITY_LINK => None, // 102
    game_packet_types::CLIENTBOUND_SET_ENTITY_MOTION => None, // 103
    game_packet_types::CLIENTBOUND_SET_EQUIPMENT => None, // 104
    game_packet_types::CLIENTBOUND_SET_EXPERIENCE => None, // 105
    game_packet_types::CLIENTBOUND_SET_HEALTH => None, // 106
    game_packet_types::CLIENTBOUND_SET_HELD_SLOT => None, // 107
    game_packet_types::CLIENTBOUND_SET_OBJECTIVE => None, // 108
    game_packet_types::CLIENTBOUND_SET_PASSENGERS => None, // 109
    game_packet_types::CLIENTBOUND_SET_PLAYER_INVENTORY => None, // 110
    game_packet_types::CLIENTBOUND_SET_PLAYER_TEAM => None, // 111
    game_packet_types::CLIENTBOUND_SET_SCORE => None, // 112
    game_packet_types::CLIENTBOUND_SET_SIMULATION_DISTANCE => None, // 113
    game_packet_types::CLIENTBOUND_SET_SUBTITLE_TEXT => None, // 114
    game_packet_types::CLIENTBOUND_SET_TIME => None, // 115
    game_packet_types::CLIENTBOUND_SET_TITLE_TEXT => None, // 116
    game_packet_types::CLIENTBOUND_SET_TITLES_ANIMATION => None, // 117
    game_packet_types::CLIENTBOUND_SOUND_ENTITY => None, // 118
    game_packet_types::CLIENTBOUND_SOUND => None, // 119
    game_packet_types::CLIENTBOUND_START_CONFIGURATION => None, // 120
    game_packet_types::CLIENTBOUND_STOP_SOUND => None, // 121
    common_packet_types::CLIENTBOUND_STORE_COOKIE => None, // 122
    game_packet_types::CLIENTBOUND_SWING_ANIMATION => None, // 123
    game_packet_types::CLIENTBOUND_SYSTEM_CHAT => None, // 124
    game_packet_types::CLIENTBOUND_TAB_LIST => None, // 125
    game_packet_types::CLIENTBOUND_TAG_QUERY => None, // 126
    game_packet_types::CLIENTBOUND_TAKE_ITEM_ENTITY => None, // 127
    game_packet_types::CLIENTBOUND_TELEPORT_ENTITY => None, // 128
    game_packet_types::CLIENTBOUND_TEST_INSTANCE_BLOCK_STATUS => None, // 129
    game_packet_types::CLIENTBOUND_TICKING_STATE => None, // 130
    game_packet_types::CLIENTBOUND_TICKING_STEP => None, // 131
    common_packet_types::CLIENTBOUND_TRANSFER => None, // 132
    game_packet_types::CLIENTBOUND_UPDATE_ADVANCEMENTS => None, // 133
    game_packet_types::CLIENTBOUND_UPDATE_ATTRIBUTES => None, // 134
    game_packet_types::CLIENTBOUND_UPDATE_MOB_EFFECT => None, // 135
    game_packet_types::CLIENTBOUND_UPDATE_RECIPES => None, // 136
    common_packet_types::CLIENTBOUND_UPDATE_TAGS => None, // 137
    game_packet_types::CLIENTBOUND_PROJECTILE_POWER => None, // 138
    common_packet_types::CLIENTBOUND_CUSTOM_REPORT_DETAILS => None, // 139
    common_packet_types::CLIENTBOUND_SERVER_LINKS => None, // 140
    game_packet_types::CLIENTBOUND_WAYPOINT => None, // 141
    common_packet_types::CLIENTBOUND_CLEAR_DIALOG => None, // 142
    common_packet_types::CLIENTBOUND_SHOW_DIALOG => None, // 143
};

game_packets! {
    ClientboundGamePacket, ClientGamePacketListener, CLIENTBOUND_TEMPLATE;
    ClientboundMoveEntityPacket, MoveEntity, handle_move_entity {
        Pos(ClientboundMoveEntityPos) = CLIENTBOUND_MOVE_ENTITY_POS @ 54,
        PosRot(ClientboundMoveEntityPosRot) = CLIENTBOUND_MOVE_ENTITY_POS_ROT @ 55,
        Rot(ClientboundMoveEntityRot) = CLIENTBOUND_MOVE_ENTITY_ROT @ 57
    };
    Animate(ClientboundAnimatePacket) = CLIENTBOUND_ANIMATE @ 2 => handle_animate,
    AwardStats(ClientboundAwardStatsPacket) = CLIENTBOUND_AWARD_STATS @ 3 => handle_award_stats,
    BlockChangedAck(ClientboundBlockChangedAckPacket) = CLIENTBOUND_BLOCK_CHANGED_ACK @ 4 => handle_block_changed_ack,
    BlockDestruction(ClientboundBlockDestructionPacket) = CLIENTBOUND_BLOCK_DESTRUCTION @ 5 => handle_block_destruction,
    BlockEntityData(ClientboundBlockEntityDataPacket) = CLIENTBOUND_BLOCK_ENTITY_DATA @ 6 => handle_block_entity_data,
    BlockEvent(ClientboundBlockEventPacket) = CLIENTBOUND_BLOCK_EVENT @ 7 => handle_block_event,
    BlockUpdate(ClientboundBlockUpdatePacket) = CLIENTBOUND_BLOCK_UPDATE @ 8 => handle_block_update,
    CommandSuggestions(ClientboundCommandSuggestionsPacket) = CLIENTBOUND_COMMAND_SUGGESTIONS @ 15 => handle_command_suggestions,
    CustomChatCompletions(ClientboundCustomChatCompletionsPacket) = CLIENTBOUND_CUSTOM_CHAT_COMPLETIONS @ 23 => handle_custom_chat_completions,
    DebugBlockValue(ClientboundDebugBlockValuePacket) = CLIENTBOUND_DEBUG_BLOCK_VALUE @ 26 => handle_debug_block_value,
    DebugChunkValue(ClientboundDebugChunkValuePacket) = CLIENTBOUND_DEBUG_CHUNK_VALUE @ 27 => handle_debug_chunk_value,
    DebugEntityValue(ClientboundDebugEntityValuePacket) = CLIENTBOUND_DEBUG_ENTITY_VALUE @ 28 => handle_debug_entity_value,
    DebugEvent(ClientboundDebugEventPacket) = CLIENTBOUND_DEBUG_EVENT @ 29 => handle_debug_event,
    DebugSample(ClientboundDebugSamplePacket) = CLIENTBOUND_DEBUG_SAMPLE @ 30 => handle_debug_sample,
    DeleteChat(ClientboundDeleteChatPacket) = CLIENTBOUND_DELETE_CHAT @ 31 => handle_delete_chat,
    EntityEvent(ClientboundEntityEventPacket) = CLIENTBOUND_ENTITY_EVENT @ 34 => handle_entity_event,
    AddTransientBlock(ClientboundAddTransientBlockPacket) = CLIENTBOUND_ADD_TRANSIENT_BLOCK @ 37 => handle_add_transient_block_packet,
    GameRuleValues(ClientboundGameRuleValuesPacket) = CLIENTBOUND_GAME_RULE_VALUES @ 40 => handle_game_rule_values,
    GameTestHighlightPos(ClientboundGameTestHighlightPosPacket) = CLIENTBOUND_GAME_TEST_HIGHLIGHT_POS @ 41 => handle_game_test_highlight_pos,
    HurtAnimation(ClientboundHurtAnimationPacket) = CLIENTBOUND_HURT_ANIMATION @ 43 => handle_hurt_animation,
    LowDiskSpaceWarning(ClientboundLowDiskSpaceWarningPacket) = CLIENTBOUND_LOW_DISK_SPACE_WARNING @ 51 => handle_low_disk_space_warning,
    MapItemData(ClientboundMapItemDataPacket) = CLIENTBOUND_MAP_ITEM_DATA @ 52 => handle_map_item_data,
    MoveMinecartAlongTrack(ClientboundMoveMinecartPacket) = CLIENTBOUND_MOVE_MINECART_ALONG_TRACK @ 56 => handle_minecart_along_track,
    OpenBook(ClientboundOpenBookPacket) = CLIENTBOUND_OPEN_BOOK @ 59 => handle_open_book,
    OpenSignEditor(ClientboundOpenSignEditorPacket) = CLIENTBOUND_OPEN_SIGN_EDITOR @ 61 => handle_open_sign_editor,
    PlayerLookAt(ClientboundPlayerLookAtPacket) = CLIENTBOUND_PLAYER_LOOK_AT @ 72 => handle_look_at,
    RotateHead(ClientboundRotateHeadPacket) = CLIENTBOUND_ROTATE_HEAD @ 85 => handle_rotate_mob,
    SectionBlocksUpdate(ClientboundSectionBlocksUpdatePacket) = CLIENTBOUND_SECTION_BLOCKS_UPDATE @ 86 => handle_chunk_blocks_update,
    SelectAdvancementsTab(ClientboundSelectAdvancementsTabPacket) = CLIENTBOUND_SELECT_ADVANCEMENTS_TAB @ 87 => handle_select_advancements_tab,
    ServerData(ClientboundServerDataPacket) = CLIENTBOUND_SERVER_DATA @ 88 => handle_server_data,
    SetHeldSlot(ClientboundSetHeldSlotPacket) = CLIENTBOUND_SET_HELD_SLOT @ 107 => handle_set_held_slot,
    SetPlayerInventory(ClientboundSetPlayerInventoryPacket) = CLIENTBOUND_SET_PLAYER_INVENTORY @ 110 => handle_set_player_inventory,
    SetSimulationDistance(ClientboundSetSimulationDistancePacket) = CLIENTBOUND_SET_SIMULATION_DISTANCE @ 113 => handle_set_simulation_distance,
    StartConfiguration(ClientboundStartConfigurationPacket) = CLIENTBOUND_START_CONFIGURATION @ 120 => handle_configuration_start,
    SwingAnimation(ClientboundSwingAnimationPacket) = CLIENTBOUND_SWING_ANIMATION @ 123 => handle_swing_animation,
    TestInstanceBlockStatus(ClientboundTestInstanceBlockStatus) = CLIENTBOUND_TEST_INSTANCE_BLOCK_STATUS @ 129 => handle_test_instance_block_status,
    TickingState(ClientboundTickingStatePacket) = CLIENTBOUND_TICKING_STATE @ 130 => handle_ticking_state,
    TickingStep(ClientboundTickingStepPacket) = CLIENTBOUND_TICKING_STEP @ 131 => handle_ticking_step,
    UpdateAdvancements(ClientboundUpdateAdvancementsPacket) = CLIENTBOUND_UPDATE_ADVANCEMENTS @ 133 => handle_update_advancements_packet,
    ProjectilePower(ClientboundProjectilePowerPacket) = CLIENTBOUND_PROJECTILE_POWER @ 138 => handle_projectile_power_packet,
    Waypoint(ClientboundTrackedWaypointPacket) = CLIENTBOUND_WAYPOINT @ 141 => handle_waypoint,
    ;
    0 => handle_bundle_delimiter;
    1 => handle_add_entity;
    9 => handle_boss_update;
    10 => handle_change_difficulty;
    11 => handle_chunk_batch_finished;
    12 => handle_chunk_batch_start;
    13 => handle_chunks_biomes;
    14 => handle_titles_clear;
    16 => handle_commands;
    17 => handle_container_close;
    18 => handle_container_content;
    19 => handle_container_set_data;
    20 => handle_container_set_slot;
    21 => handle_request_cookie;
    22 => handle_item_cooldown;
    24 => handle_custom_payload;
    25 => handle_damage_event;
    32 => handle_disconnect;
    33 => handle_disguised_chat;
    35 => handle_entity_position_sync;
    36 => handle_explosion;
    38 => handle_forget_level_chunk;
    39 => handle_game_event;
    42 => handle_mount_screen_open;
    44 => handle_initialize_border;
    45 => handle_keep_alive;
    46 => handle_level_chunk_with_light;
    47 => handle_level_event;
    48 => handle_particle_event;
    49 => handle_light_update_packet;
    50 => handle_login;
    53 => handle_merchant_offers;
    58 => handle_move_vehicle;
    60 => handle_open_screen;
    62 => handle_ping;
    63 => handle_pong_response;
    64 => handle_place_recipe;
    65 => handle_player_abilities;
    66 => handle_player_chat;
    67 => handle_player_combat_end;
    68 => handle_player_combat_enter;
    69 => handle_player_combat_kill;
    70 => handle_player_info_remove;
    71 => handle_player_info_update;
    73 => handle_move_player;
    74 => handle_rotate_player;
    75 => handle_recipe_book_add;
    76 => handle_recipe_book_remove;
    77 => handle_recipe_book_settings;
    78 => handle_remove_entities;
    79 => handle_remove_mob_effect;
    80 => handle_reset_score;
    81 => handle_resource_pack_pop;
    82 => handle_resource_pack_push;
    83 => handle_post_effects;
    84 => handle_respawn;
    89 => set_action_bar_text;
    90 => handle_set_border_center;
    91 => handle_set_border_lerp_size;
    92 => handle_set_border_size;
    93 => handle_set_border_warning_delay;
    94 => handle_set_border_warning_distance;
    95 => handle_set_camera;
    96 => handle_set_chunk_cache_center;
    97 => handle_set_chunk_cache_radius;
    98 => handle_set_cursor_item;
    99 => handle_set_spawn;
    100 => handle_set_display_objective;
    101 => handle_set_entity_data;
    102 => handle_entity_link_packet;
    103 => handle_set_entity_motion;
    104 => handle_set_equipment;
    105 => handle_set_experience;
    106 => handle_set_health;
    108 => handle_add_objective;
    109 => handle_set_entity_passengers_packet;
    111 => handle_set_player_team_packet;
    112 => handle_set_score;
    114 => set_subtitle_text;
    115 => handle_set_time;
    116 => set_title_text;
    117 => set_titles_animation;
    118 => handle_sound_entity_event;
    119 => handle_sound_event;
    121 => handle_stop_sound_event;
    122 => handle_store_cookie;
    124 => handle_system_chat;
    125 => handle_tab_list_customisation;
    126 => handle_tag_query_packet;
    127 => handle_take_item_entity;
    128 => handle_teleport_entity;
    132 => handle_transfer;
    134 => handle_update_attributes;
    135 => handle_update_mob_effect;
    136 => handle_update_recipes;
    137 => handle_update_tags;
    139 => handle_custom_report_details;
    140 => handle_server_links;
    142 => handle_clear_dialog;
    143 => handle_show_dialog;
}

pub const SERVERBOUND_TEMPLATE: GameProtocol = protocol_entries! {
    Serverbound;
    game_packet_types::SERVERBOUND_ACCEPT_TELEPORTATION => None, // 0
    game_packet_types::SERVERBOUND_ATTACK => None, // 1
    game_packet_types::SERVERBOUND_BLOCK_ENTITY_TAG_QUERY => None, // 2
    game_packet_types::SERVERBOUND_BUNDLE_ITEM_SELECTED => None, // 3
    game_packet_types::SERVERBOUND_CHANGE_DIFFICULTY => None, // 4
    game_packet_types::SERVERBOUND_CHANGE_GAME_MODE => None, // 5
    game_packet_types::SERVERBOUND_CHAT_ACK => None, // 6
    game_packet_types::SERVERBOUND_CHAT_COMMAND => None, // 7
    game_packet_types::SERVERBOUND_CHAT_COMMAND_SIGNED => None, // 8
    game_packet_types::SERVERBOUND_CHAT => None, // 9
    game_packet_types::SERVERBOUND_CHAT_SESSION_UPDATE => None, // 10
    game_packet_types::SERVERBOUND_CHUNK_BATCH_RECEIVED => None, // 11
    game_packet_types::SERVERBOUND_CLIENT_COMMAND => None, // 12
    game_packet_types::SERVERBOUND_CLIENT_TICK_END => None, // 13
    common_packet_types::SERVERBOUND_CLIENT_INFORMATION => None, // 14
    game_packet_types::SERVERBOUND_COMMAND_SUGGESTION => CommandSuggestions, // 15
    game_packet_types::SERVERBOUND_CONFIGURATION_ACKNOWLEDGED => None, // 16
    game_packet_types::SERVERBOUND_CONTAINER_BUTTON_CLICK => None, // 17
    game_packet_types::SERVERBOUND_CONTAINER_CLICK => None, // 18
    game_packet_types::SERVERBOUND_CONTAINER_CLOSE => None, // 19
    game_packet_types::SERVERBOUND_CONTAINER_SLOT_STATE_CHANGED => None, // 20
    cookie_packet_types::SERVERBOUND_COOKIE_RESPONSE => None, // 21
    common_packet_types::SERVERBOUND_CUSTOM_PAYLOAD => None, // 22
    game_packet_types::SERVERBOUND_DEBUG_SUBSCRIPTION_REQUEST => None, // 23
    game_packet_types::SERVERBOUND_EDIT_BOOK => None, // 24
    game_packet_types::SERVERBOUND_ENTITY_TAG_QUERY => None, // 25
    game_packet_types::SERVERBOUND_INTERACT => None, // 26
    game_packet_types::SERVERBOUND_JIGSAW_GENERATE => None, // 27
    common_packet_types::SERVERBOUND_KEEP_ALIVE => None, // 28
    game_packet_types::SERVERBOUND_LOCK_DIFFICULTY => None, // 29
    game_packet_types::SERVERBOUND_MOVE_PLAYER_POS => None, // 30
    game_packet_types::SERVERBOUND_MOVE_PLAYER_POS_ROT => None, // 31
    game_packet_types::SERVERBOUND_MOVE_PLAYER_ROT => None, // 32
    game_packet_types::SERVERBOUND_MOVE_PLAYER_STATUS_ONLY => None, // 33
    game_packet_types::SERVERBOUND_MOVE_VEHICLE => None, // 34
    game_packet_types::SERVERBOUND_PADDLE_BOAT => None, // 35
    game_packet_types::SERVERBOUND_PICK_ITEM_FROM_BLOCK => None, // 36
    game_packet_types::SERVERBOUND_PICK_ITEM_FROM_ENTITY => None, // 37
    ping_packet_types::SERVERBOUND_PING_REQUEST => None, // 38
    game_packet_types::SERVERBOUND_PLACE_RECIPE => None, // 39
    game_packet_types::SERVERBOUND_PLAYER_ABILITIES => None, // 40
    game_packet_types::SERVERBOUND_PLAYER_ACTION => None, // 41
    game_packet_types::SERVERBOUND_PLAYER_COMMAND => None, // 42
    game_packet_types::SERVERBOUND_PLAYER_INPUT => None, // 43
    game_packet_types::SERVERBOUND_PLAYER_LOADED => None, // 44
    common_packet_types::SERVERBOUND_PONG => None, // 45
    game_packet_types::SERVERBOUND_PUNCH => None, // 46
    game_packet_types::SERVERBOUND_RECIPE_BOOK_CHANGE_SETTINGS => None, // 47
    game_packet_types::SERVERBOUND_RECIPE_BOOK_SEEN_RECIPE => None, // 48
    game_packet_types::SERVERBOUND_RENAME_ITEM => None, // 49
    common_packet_types::SERVERBOUND_RESOURCE_PACK => None, // 50
    game_packet_types::SERVERBOUND_SEEN_ADVANCEMENTS => None, // 51
    game_packet_types::SERVERBOUND_SELECT_TRADE => None, // 52
    game_packet_types::SERVERBOUND_SET_BEACON => None, // 53
    game_packet_types::SERVERBOUND_SET_CARRIED_ITEM => None, // 54
    game_packet_types::SERVERBOUND_SET_COMMAND_BLOCK => None, // 55
    game_packet_types::SERVERBOUND_SET_COMMAND_MINECART => None, // 56
    game_packet_types::SERVERBOUND_SET_CREATIVE_MODE_SLOT => HasInfiniteMaterials, // 57
    game_packet_types::SERVERBOUND_SET_GAME_RULE => None, // 58
    game_packet_types::SERVERBOUND_SET_JIGSAW_BLOCK => None, // 59
    game_packet_types::SERVERBOUND_SET_STRUCTURE_BLOCK => None, // 60
    game_packet_types::SERVERBOUND_SET_TEST_BLOCK => None, // 61
    game_packet_types::SERVERBOUND_SIGN_UPDATE => None, // 62
    game_packet_types::SERVERBOUND_SPECTATOR_ACTION => None, // 63
    game_packet_types::SERVERBOUND_TELEPORT_TO_ENTITY => None, // 64
    game_packet_types::SERVERBOUND_TEST_INSTANCE_BLOCK_ACTION => IsGameMaster, // 65
    game_packet_types::SERVERBOUND_USE_ITEM_ON => None, // 66
    game_packet_types::SERVERBOUND_USE_ITEM => None, // 67
    common_packet_types::SERVERBOUND_CUSTOM_CLICK_ACTION => None, // 68
};

game_packets! {
    ServerboundGamePacket, ServerGamePacketListener: ServerPacketListener, SERVERBOUND_TEMPLATE;
    ServerboundMovePlayerPacket, MovePlayer, handle_move_player {
        Pos(ServerboundMovePlayerPos) = SERVERBOUND_MOVE_PLAYER_POS @ 30,
        PosRot(ServerboundMovePlayerPosRot) = SERVERBOUND_MOVE_PLAYER_POS_ROT @ 31,
        Rot(ServerboundMovePlayerRot) = SERVERBOUND_MOVE_PLAYER_ROT @ 32,
        StatusOnly(ServerboundMovePlayerStatusOnly) = SERVERBOUND_MOVE_PLAYER_STATUS_ONLY @ 33
    };
    AcceptTeleportation(ServerboundAcceptTeleportationPacket) = SERVERBOUND_ACCEPT_TELEPORTATION @ 0 => handle_accept_teleport_packet,
    Attack(ServerboundAttackPacket) = SERVERBOUND_ATTACK @ 1 => handle_attack,
    BundleItemSelected(ServerboundSelectBundleItemPacket) = SERVERBOUND_BUNDLE_ITEM_SELECTED @ 3 => handle_bundle_item_selected_packet,
    ChangeGameMode(ServerboundChangeGameModePacket) = SERVERBOUND_CHANGE_GAME_MODE @ 5 => handle_change_game_mode,
    ChunkBatchReceived(ServerboundChunkBatchReceivedPacket) = SERVERBOUND_CHUNK_BATCH_RECEIVED @ 11 => handle_chunk_batch_received,
    ClientTickEnd(ServerboundClientTickEndPacket) = SERVERBOUND_CLIENT_TICK_END @ 13 => handle_client_tick_end,
    CommandSuggestion(ServerboundCommandSuggestionPacket) = SERVERBOUND_COMMAND_SUGGESTION @ 15 => handle_custom_command_suggestions,
    ConfigurationAcknowledged(ServerboundConfigurationAcknowledgedPacket) = SERVERBOUND_CONFIGURATION_ACKNOWLEDGED @ 16 => handle_configuration_acknowledged,
    DebugSubscriptionRequest(ServerboundDebugSubscriptionRequestPacket) = SERVERBOUND_DEBUG_SUBSCRIPTION_REQUEST @ 23 => handle_debug_subscription_request,
    JigsawGenerate(ServerboundJigsawGeneratePacket) = SERVERBOUND_JIGSAW_GENERATE @ 27 => handle_jigsaw_generate,
    PlayerAbilities(ServerboundPlayerAbilitiesPacket) = SERVERBOUND_PLAYER_ABILITIES @ 40 => handle_player_abilities,
    PlayerAction(ServerboundPlayerActionPacket) = SERVERBOUND_PLAYER_ACTION @ 41 => handle_player_action,
    PlayerLoaded(ServerboundPlayerLoadedPacket) = SERVERBOUND_PLAYER_LOADED @ 44 => handle_accept_player_load,
    Punch(ServerboundPunchPacket) = SERVERBOUND_PUNCH @ 46 => handle_punch,
    RenameItem(ServerboundRenameItemPacket) = SERVERBOUND_RENAME_ITEM @ 49 => handle_rename_item,
    SeenAdvancements(ServerboundSeenAdvancementsPacket) = SERVERBOUND_SEEN_ADVANCEMENTS @ 51 => handle_seen_advancements,
    SetCommandBlock(ServerboundSetCommandBlockPacket) = SERVERBOUND_SET_COMMAND_BLOCK @ 55 => handle_set_command_block,
    SetCommandMinecart(ServerboundSetCommandMinecartPacket) = SERVERBOUND_SET_COMMAND_MINECART @ 56 => handle_set_command_minecart,
    SetCreativeModeSlot(ServerboundSetCreativeModeSlotPacket) = SERVERBOUND_SET_CREATIVE_MODE_SLOT @ 57 => handle_set_creative_mode_slot,
    SetGameRule(ServerboundSetGameRulePacket) = SERVERBOUND_SET_GAME_RULE @ 58 => handle_set_game_rule,
    SetJigsawBlock(ServerboundSetJigsawBlockPacket) = SERVERBOUND_SET_JIGSAW_BLOCK @ 59 => handle_set_jigsaw_block,
    SetStructureBlock(ServerboundSetStructureBlockPacket) = SERVERBOUND_SET_STRUCTURE_BLOCK @ 60 => handle_set_structure_block,
    SetTestBlock(ServerboundSetTestBlockPacket) = SERVERBOUND_SET_TEST_BLOCK @ 61 => handle_set_test_block,
    TestInstanceBlockAction(ServerboundTestInstanceBlockActionPacket) = SERVERBOUND_TEST_INSTANCE_BLOCK_ACTION @ 65 => handle_test_instance_block_action,
    UseItemOn(ServerboundUseItemOnPacket) = SERVERBOUND_USE_ITEM_ON @ 66 => handle_use_item_on,
    UseItem(ServerboundUseItemPacket) = SERVERBOUND_USE_ITEM @ 67 => handle_use_item,
    ;
    2 => handle_block_entity_tag_query;
    4 => handle_change_difficulty;
    6 => handle_chat_ack;
    7 => handle_chat_command;
    8 => handle_signed_chat_command;
    9 => handle_chat;
    10 => handle_chat_session_update;
    12 => handle_client_command;
    14 => handle_client_information;
    17 => handle_container_button_click;
    18 => handle_container_click;
    19 => handle_container_close;
    20 => handle_container_slot_state_changed;
    21 => handle_cookie_response;
    22 => handle_custom_payload;
    24 => handle_edit_book;
    25 => handle_entity_tag_query;
    26 => handle_interact;
    28 => handle_keep_alive;
    29 => handle_lock_difficulty;
    34 => handle_move_vehicle;
    35 => handle_paddle_boat;
    36 => handle_pick_item_from_block;
    37 => handle_pick_item_from_entity;
    38 => handle_ping_request;
    39 => handle_place_recipe;
    42 => handle_player_command;
    43 => handle_player_input;
    45 => handle_pong;
    47 => handle_recipe_book_change_settings_packet;
    48 => handle_recipe_book_seen_recipe_packet;
    50 => handle_resource_pack_response;
    52 => handle_select_trade;
    53 => handle_set_beacon_packet;
    54 => handle_set_carried_item;
    62 => handle_sign_update;
    63 => handle_spectator_action;
    64 => handle_teleport_to_entity_packet;
    68 => handle_custom_click_action;
}
