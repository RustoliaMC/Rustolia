//! Live world operations resolve the destination in the active Rust session.

use rustolia::{
    auxiliary::EntityPose,
    chunk::ChunkData,
    chunk_wire::ChunkIds,
    play::PluginBlockError,
    properties::Difficulty,
    worldgen_core::heightmap::{HeightmapType, Opacity},
};

use PluginBlockError::{Unavailable, WrongOwner};

fn default_biome(dimension: rustolia::level::BuiltinDimension) -> &'static str {
    use rustolia::level::BuiltinDimension::*;
    match dimension {
        Overworld => "minecraft:plains",
        Nether => "minecraft:nether_wastes",
        End => "minecraft:the_end",
    }
}

pub(crate) fn biome(dimension: i32, pos: [i32; 3], id: i32) -> Option<i32> {
    let biome = match id {
        -1 => None,
        0.. => Some(id as u32),
        _ => return None,
    };
    let live = crate::plugins::live_access()?;
    let world = live.dimension(dimension)?;
    let [x, y, z] = pos;
    let key = ticket_position(x >> 4, z >> 4)?;
    if !world.scheduler().owns(key) {
        return Some(-2);
    }
    if !world.dimension().build_range().contains(&y) || !world.is_chunk_loaded(key.x, key.z) {
        if biome.is_some() {
            return None;
        }
        let name = default_biome(world.dimension());
        return i32::try_from(live.registry.id("minecraft:worldgen/biome", name)?).ok();
    }
    match world.plugin_biome(pos, biome) {
        Ok(id) => i32::try_from(id).ok(),
        Err(WrongOwner) => Some(-2),
        Err(Unavailable) => None,
    }
}

pub(crate) fn create_explosion(
    dimension: i32,
    pos: [f64; 3],
    power: f32,
    set_fire: i32,
    break_blocks: i32,
    source: Option<rustolia::play::PluginExplosionSource>,
) -> Option<i32> {
    if !matches!(set_fire, 0 | 1) || !matches!(break_blocks, 0 | 1) {
        return None;
    }
    let live = crate::plugins::live_access()?;
    let world = live.dimension(dimension)?;
    if crate::live::in_event_frame() {
        let pose = EntityPose {
            pos,
            ..EntityPose::default()
        };
        if world.scheduler().owns(pose.chunk()) {
            return None;
        }
    }
    match world.plugin_create_explosion(pos, power, set_fire == 1, break_blocks == 1, source) {
        Ok(exploded) => Some(i32::from(exploded)),
        Err(WrongOwner) => Some(-2),
        Err(Unavailable) => None,
    }
}

pub(crate) fn strike_lightning(dimension: i32, pos: [f64; 3], effect_only: i32) -> Option<i32> {
    let effect_only = match effect_only {
        0 => false,
        1 => true,
        _ => return None,
    };
    let live = crate::plugins::live_access()?;
    let world = live.dimension(dimension)?;
    if crate::live::in_event_frame() {
        let pose = EntityPose {
            pos,
            ..EntityPose::default()
        };
        if world.scheduler().owns(pose.chunk()) {
            return None;
        }
    }
    match world.plugin_strike_lightning(pos, effect_only) {
        Ok(id) => Some(id),
        Err(WrongOwner) => Some(-2),
        Err(Unavailable) => None,
    }
}

pub(crate) fn drop_item(
    dimension: i32,
    pos: [f64; 3],
    natural: bool,
    item_id: &str,
    count: i32,
) -> Result<i32, PluginBlockError> {
    let live = crate::plugins::live_access().ok_or(Unavailable)?;
    let world = live.dimension(dimension).ok_or(Unavailable)?;
    let item = super::entities::plain_item(&live.registry, item_id, count).ok_or(Unavailable)?;
    if crate::live::in_event_frame() {
        let pose = EntityPose {
            pos,
            ..EntityPose::default()
        };
        if world.scheduler().owns(pose.chunk()) {
            return Err(Unavailable);
        }
    }
    world.plugin_drop_item(pos, item, natural)
}

pub(crate) fn item_position(dimension: i32, id: i32) -> Option<[f64; 3]> {
    crate::plugins::live_access()?
        .dimension(dimension)?
        .plugin_item_position(id)
}

pub(crate) fn highest_block_y(
    dimension: i32,
    x: i32,
    z: i32,
    heightmap: i32,
) -> Result<i32, PluginBlockError> {
    let kind = match heightmap {
        0 => HeightmapType::WorldSurface,
        1 => HeightmapType::OceanFloor,
        2 => HeightmapType::MotionBlocking,
        3 => HeightmapType::MotionBlockingNoLeaves,
        _ => return Err(Unavailable),
    };
    let live = crate::plugins::live_access().ok_or(Unavailable)?;
    let world = live.dimension(dimension).ok_or(Unavailable)?;
    let key = ticket_position(x >> 4, z >> 4).ok_or(Unavailable)?;
    let range = world.dimension().build_range();
    world
        .guard_chunk(key, "Cannot read plugin height async")
        .map_err(|_| WrongOwner)?;
    let scheduler = world.scheduler();
    if !scheduler.owns(key) || scheduler.in_shutdown_region() {
        return Err(WrongOwner);
    }
    let result = world
        .owned_chunk(key)
        .ok_or(Unavailable)
        .map(|chunk| highest_in_column(&chunk, x, z, range.clone(), kind, live.registry.as_ref()));
    column_height(result, range.start, || world.is_chunk_loaded(key.x, key.z))
}

fn highest_in_column(
    chunk: &ChunkData,
    x: i32,
    z: i32,
    range: std::ops::Range<i32>,
    kind: HeightmapType,
    ids: &impl ChunkIds,
) -> i32 {
    let min_y = range.start;
    range
        .rev()
        .find(|&y| {
            chunk.block(x, y, z).is_some_and(|state| {
                Opacity {
                    non_air: !ids.is_air(state),
                    fluid: ids.has_fluid(state),
                    blocks_motion: ids.blocks_motion(state),
                    blocks_motion_no_leaves: ids.blocks_motion_no_leaves(state),
                }
                .matches(kind)
            })
        })
        .unwrap_or(min_y - 1)
}

fn column_height(
    result: Result<i32, PluginBlockError>,
    min_y: i32,
    loaded: impl FnOnce() -> bool,
) -> Result<i32, PluginBlockError> {
    match result {
        Err(Unavailable) if !loaded() => Ok(min_y - 1),
        result => result,
    }
}

fn difficulty(value: i32) -> Option<Difficulty> {
    Some(match value {
        0 => Difficulty::Peaceful,
        1 => Difficulty::Easy,
        2 => Difficulty::Normal,
        3 => Difficulty::Hard,
        _ => return None,
    })
}

pub(crate) fn set_difficulty(dimension: i32, value: i32) -> Result<(), PluginBlockError> {
    CraftWorld::capture(dimension)
        .ok_or(Unavailable)?
        .set_difficulty(difficulty(value).ok_or(Unavailable)?)
}

pub(crate) fn world_chunk_loaded(dimension: i32, cx: i32, cz: i32) -> Option<i32> {
    let live = crate::plugins::live_access()?;
    let world = live.dimension(dimension)?;
    Some(i32::from(
        ticket_position(cx, cz).is_some() && world.is_chunk_loaded(cx, cz),
    ))
}

pub(crate) fn loaded_chunks(dimension: i32, visit: super::containers::VisitWord) -> Option<i32> {
    let live = crate::plugins::live_access()?;
    let world = live.dimension(dimension)?;
    let scheduler = world.scheduler();
    let mut positions = std::collections::BTreeSet::new();
    for region in scheduler.region_ids() {
        positions.extend(scheduler.region_chunks(region));
    }
    let mut bytes = Vec::new();
    for pos in positions {
        if world.is_chunk_loaded(pos.x, pos.z) {
            bytes.extend(pos.x.to_be_bytes());
            bytes.extend(pos.z.to_be_bytes());
        }
    }
    super::visit_bytes(&bytes, visit)
}

fn world_id(dimension: i32) -> Option<rustolia::level::BuiltinDimension> {
    use rustolia::level::BuiltinDimension::*;
    match dimension {
        0 => Some(Overworld),
        1 => Some(Nether),
        2 => Some(End),
        _ => None,
    }
}

pub(crate) fn world_unload_check(dimension: i32) -> Option<i32> {
    let id = world_id(dimension)?;
    Some(crate::plugins::live_access()?.unload.preflight(id)? as i32)
}

pub(crate) fn world_unload(
    dimension: i32,
    save: i32,
    token: i64,
    complete: extern "C" fn(i64, i32),
) -> Option<i32> {
    let id = world_id(dimension)?;
    if !matches!(save, 0 | 1) || token <= 0 {
        return None;
    }
    Some(
        crate::plugins::live_access()?
            .unload
            .start(id, save == 1, move |result| {
                complete(token, result as i32);
            })? as i32,
    )
}

fn ticket_position(x: i32, z: i32) -> Option<rustolia::region::ChunkPos> {
    [x, z]
        .into_iter()
        .all(|coordinate| (-1_875_000..1_875_000).contains(&coordinate))
        .then(|| rustolia::region::ChunkPos::new(x, z))
}

pub(crate) fn world_chunk_ticket(
    dimension: i32,
    x: i32,
    z: i32,
    operation: i32,
    plugin: i32,
) -> Option<i32> {
    let pos = ticket_position(x, z)?;
    let plugin = u32::try_from(plugin).ok().filter(|&id| id != 0)?;
    let live = crate::plugins::live_access()?;
    let world = live.dimension(dimension)?;
    match operation {
        0 | 1 => Some(i32::from(world.plugin_chunk_ticket(
            pos,
            plugin,
            operation == 0,
        )?)),
        2 if x == 0 && z == 0 => world.remove_plugin_chunk_tickets(plugin).map(|()| 0),
        _ => None,
    }
}

pub(crate) fn world_chunk_force(dimension: i32, x: i32, z: i32, operation: i32) -> Option<i32> {
    let pos = ticket_position(x, z)?;
    let live = crate::plugins::live_access()?;
    let world = live.dimension(dimension)?;
    if !live.world.scheduler().owns_global() {
        return None;
    }
    match operation {
        0 => Some(i32::from(world.is_chunk_force_loaded(pos)?)),
        1 | 2 => world
            .set_chunk_force_loaded(pos, operation == 2)
            .map(|()| 0),
        _ => None,
    }
}

pub(crate) fn world_chunk_ticket_rows(
    dimension: i32,
    x: i32,
    z: i32,
    kind: i32,
    visit: extern "C" fn(i32, i32, i32),
) -> Option<i32> {
    let live = crate::plugins::live_access()?;
    let world = live.dimension(dimension)?;
    match kind {
        0 | 1 => {
            let pos = if kind == 0 {
                Some(ticket_position(x, z)?)
            } else {
                None
            };
            for (pos, plugin) in world.plugin_chunk_tickets(pos)? {
                visit(pos.x, pos.z, plugin as i32);
            }
        }
        2 if live.world.scheduler().owns_global() => {
            for pos in world.force_loaded_chunks()? {
                visit(pos.x, pos.z, 0);
            }
        }
        _ => return None,
    }
    Some(0)
}

pub(crate) fn world_chunk_generated(dimension: i32, x: i32, z: i32) -> Option<i32> {
    let live = crate::plugins::live_access()?;
    let world = live.dimension(dimension)?;
    Some(i32::from(
        ticket_position(x, z).is_some_and(|pos| world.is_chunk_generated(pos)),
    ))
}

pub(crate) fn world_chunk_async(
    dimension: i32,
    x: i32,
    z: i32,
    flags: i32,
    token: i64,
    complete: Option<extern "C" fn(i64, i32)>,
) -> Option<i32> {
    if (4..=10).contains(&flags) && token == 0 {
        let pos = ticket_position(x, z)?;
        let live = crate::plugins::live_access()?;
        let world = live.dimension(dimension)?;
        return match world.plugin_chunk_sync(pos, flags - 4) {
            Ok(true) if flags == 7 => {
                let dimension = world.dimension();
                let ids = live.players.nearby_player_ids(dimension, [0.; 3], f64::INFINITY);
                let mut queued = true;
                for id in ids {
                    queued &= live.players.plugin_refresh_chunk(id, dimension, pos);
                }
                Some(i32::from(queued))
            }
            Ok(success) => Some(i32::from(success)),
            Err(WrongOwner) => Some(-2),
            Err(Unavailable) => None,
        };
    }
    if !(0..=3).contains(&flags) || token <= 0 {
        return None;
    }
    let pos = ticket_position(x, z)?;
    let live = crate::plugins::live_access()?;
    let world = live.dimension(dimension)?;
    let complete = complete?;
    world
        .load_chunk_async(pos, flags & 1 != 0, flags & 2 != 0, move |loaded| {
            complete(token, i32::from(loaded));
        })
        .ok()?;
    Some(1)
}

use crate::live::LiveAccess;
use rustolia::{
    gamerules::{Rule, Value},
    level::{BorderState, WeatherData, WorldBorder},
    play::{BorderEdit, GameRuleAccess},
    weather::Weather,
};
use std::sync::{Arc, Weak};

/// Resolve every request against the same live session and mounted dimension.
pub struct CraftWorld {
    session: Weak<LiveAccess>,
    dimension: i32,
}

fn next_time(before: i64, requested: i64) -> Option<i64> {
    let delta = (requested.rem_euclid(24000) - before.rem_euclid(24000)).rem_euclid(24000);
    before.checked_add(delta)
}

fn weather_duration(ticks: i32) -> Option<i32> {
    (ticks >= 0).then_some(ticks)
}

fn valid_border(edit: BorderEdit) -> bool {
    let size = |n: f64| (1.0..=WorldBorder::MAX_SIZE).contains(&n);
    match edit {
        BorderEdit::Center(coords) => coords
            .into_iter()
            .all(|n| n.abs() <= WorldBorder::MAX_CENTER_COORDINATE),
        BorderEdit::Bounds {
            from,
            target,
            ticks,
            timed,
        } => size(from) && size(target) && ticks >= 0 && (timed || ticks == 0),
        BorderEdit::Damage(n) | BorderEdit::Buffer(n) => n.is_finite() && n >= 0.,
        BorderEdit::WarningTime(n) | BorderEdit::WarningDistance(n) => n >= 0,
    }
}

fn speed_rule(name: &str) -> bool {
    matches!(
        name.strip_prefix("minecraft:").unwrap_or(name),
        "max_minecart_speed" | "minecart_max_speed" | "minecartMaxSpeed"
    )
}

impl CraftWorld {
    pub fn capture(dimension: i32) -> Option<Self> {
        let live = crate::plugins::live_access()?;
        live.dimension(dimension)?;
        Some(Self {
            session: Arc::downgrade(&live),
            dimension,
        })
    }

    fn live(&self) -> Option<Arc<LiveAccess>> {
        let live = crate::plugins::live_access()?;
        if !std::ptr::eq(self.session.as_ptr(), Arc::as_ptr(&live)) {
            return None;
        }
        live.dimension(self.dimension)?;
        Some(live)
    }

    fn rules(&self) -> Option<GameRuleAccess> {
        self.live()?.rules.get(self.dimension as usize)?.clone()
    }

    fn clock(&self) -> Option<(GameRuleAccess, &'static str)> {
        let live = self.live()?;
        let world = live.dimension(self.dimension)?;
        let index = if world.shares_clock_manager() {
            0
        } else {
            self.dimension as usize
        };
        Some((
            live.rules.get(index)?.clone()?,
            world
                .dimension()
                .default_clock()
                .unwrap_or(rustolia::clocks::OVERWORLD),
        ))
    }

    pub fn full_time(&self) -> Option<i64> {
        let (clock, name) = self.clock()?;
        Some(clock.clock(name)?.total_ticks)
    }

    pub fn time(&self) -> Option<i64> {
        Some(self.full_time()?.rem_euclid(24000))
    }

    pub fn set_time(&self, time: i64) -> Option<()> {
        let before = self.full_time()?;
        self.set_full_time(next_time(before, time)?)
    }

    pub fn set_full_time(&self, time: i64) -> Option<()> {
        if time < 0 {
            return None;
        }
        let (clock, name) = self.clock()?;
        let before = clock.clock(name)?.total_ticks;
        clock
            .skip_clock(name, before, time.checked_sub(before)?)
            .ok()
    }

    pub fn weather(&self) -> Option<WeatherData> {
        let mut data = self.rules()?.weather()?;
        data.clear_weather_time = data.clear_weather_time.max(0);
        data.thunder_time = data.thunder_time.max(0);
        data.rain_time = data.rain_time.max(0);
        Some(data)
    }

    pub fn set_weather_duration(&self, kind: Weather, ticks: i32) -> Option<()> {
        self.rules()?
            .set_weather_duration(kind, weather_duration(ticks)?)
            .then_some(())
    }

    pub fn set_weather_flag(&self, thunder: bool, enabled: Option<bool>) -> Option<()> {
        self.rules()?
            .set_weather_flag(thunder, enabled)
            .then_some(())
    }

    pub fn difficulty(&self) -> Option<Difficulty> {
        self.rules()?.difficulty()
    }

    pub fn set_difficulty(&self, value: Difficulty) -> Result<(), PluginBlockError> {
        let live = self.live().ok_or(Unavailable)?;
        let primary = live.rules[0].as_ref().ok_or(Unavailable)?;
        live.rules
            .get(self.dimension as usize)
            .and_then(Option::as_ref)
            .ok_or(Unavailable)?
            .plugin_set_difficulty_from_global(value, primary)
    }

    pub fn game_rule(&self, name: &str) -> Option<Value> {
        if speed_rule(name) {
            let (enabled, speed) = self.live()?.dimension(self.dimension)?.minecart_rules();
            return enabled.then_some(Value::Int(speed));
        }
        let rule = Rule::by_id(name)?;
        let value = self.rules()?.read()?.get(rule);
        rule.accepts(value).then_some(value)
    }

    pub fn set_game_rule(&self, name: &str, value: Value) -> Option<bool> {
        if speed_rule(name) {
            let Value::Int(speed @ 1..=1000) = value else {
                return None;
            };
            return self
                .live()?
                .dimension(self.dimension)?
                .set_minecart_max_speed(speed)
                .then_some(true);
        }
        let rule = Rule::by_id(name)?;
        rule.accepts(value).then_some(())?;
        self.rules()?.set(rule, value).ok()
    }

    pub fn border(&self) -> Option<BorderState> {
        let (state, _) = self.live()?.dimension(self.dimension)?.world_border()?;
        let fields = [
            BorderEdit::Center([state.center_x, state.center_z]),
            BorderEdit::Bounds {
                from: state.size,
                target: state.lerp_target,
                ticks: state.lerp_time,
                timed: true,
            },
            BorderEdit::Damage(state.damage_per_block),
            BorderEdit::Buffer(state.safe_zone),
            BorderEdit::WarningTime(state.warning_time),
            BorderEdit::WarningDistance(state.warning_blocks),
        ];
        fields.into_iter().all(valid_border).then_some(state)
    }

    /// Apply the field accepted by the host's border event.
    pub fn apply_border(&self, edit: BorderEdit) -> Option<()> {
        (valid_border(edit) && self.live()?.dimension(self.dimension)?.apply_border(edit))
            .then_some(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_columns_keep_owner_errors_and_dimension_defaults() {
        use rustolia::level::BuiltinDimension::*;
        assert_eq!(column_height(Err(Unavailable), -64, || false), Ok(-65));
        assert_eq!(
            column_height(Err(Unavailable), 0, || true),
            Err(Unavailable)
        );
        assert_eq!(
            column_height(Err(WrongOwner), 0, || panic!()),
            Err(WrongOwner)
        );
        assert_eq!(column_height(Ok(63), 0, || panic!()), Ok(63));
        assert_eq!(default_biome(Overworld), "minecraft:plains");
        assert_eq!(default_biome(Nether), "minecraft:nether_wastes");
        assert_eq!(default_biome(End), "minecraft:the_end");
    }

    #[test]
    #[ignore = "requires a vanilla registry snapshot"]
    fn highest_block_y_uses_vanilla_heightmap_predicates() {
        use HeightmapType::*;
        use rustolia::{chunk::BlockState, region::ChunkPos, registry::RegistrySnapshot};

        let registry = RegistrySnapshot::load(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../..")
                .join(rustolia::registry::VANILLA_SNAPSHOT),
        )
        .unwrap();
        let pos = ChunkPos::new(-1, 0);
        let mut chunk = ChunkData::new_flat(pos, -4, 24, &[], "minecraft:plains").unwrap();
        for (y, block) in [
            (10, "stone"),
            (20, "water"),
            (30, "oak_leaves"),
            (40, "torch"),
        ] {
            chunk
                .set_block(-1, y, 7, BlockState::new(format!("minecraft:{block}")))
                .unwrap();
        }
        for (kind, expected) in [
            (WorldSurface, 40),
            (OceanFloor, 30),
            (MotionBlocking, 30),
            (MotionBlockingNoLeaves, 20),
        ] {
            assert_eq!(
                highest_in_column(&chunk, -1, 7, -64..320, kind, &registry),
                expected
            );
            assert_eq!(
                highest_in_column(&chunk, -2, 7, -64..320, kind, &registry),
                -65
            );
        }
        chunk
            .set_block(-1, 30, 7, BlockState::new("minecraft:cave_air"))
            .unwrap();
        assert_eq!(
            highest_in_column(&chunk, -1, 7, -64..320, OceanFloor, &registry),
            10
        );
        assert_eq!(
            highest_in_column(&chunk, -1, 7, -64..320, MotionBlocking, &registry),
            20
        );
    }

    #[test]
    fn weather_timers() {
        assert_eq!(weather_duration(-1), None);
        assert_eq!(weather_duration(0), Some(0));
        assert_eq!(weather_duration(i32::MAX), Some(i32::MAX));
    }

    #[test]
    fn clock_wrap_and_overflow() {
        assert_eq!(next_time(23999, 1), Some(24001));
        assert_eq!(next_time(24000, -1), Some(47999));
        assert_eq!(next_time(48003, 3), Some(48003));
        assert_eq!(next_time(i64::MAX, 0), None);
    }

    #[test]
    fn dimension_difficulty_and_rule_ranges() {
        assert!(world_id(-1).is_none() && world_id(3).is_none());
        assert!(ticket_position(-1875000, 1874999).is_some());
        assert!(ticket_position(1875000, 0).is_none());
        assert!(difficulty(-1).is_none() && difficulty(4).is_none());
        assert!(matches!(difficulty(3), Some(Difficulty::Hard)));
        assert!(speed_rule("minecraft:max_minecart_speed"));
        assert!(speed_rule("minecartMaxSpeed"));
        assert!(!speed_rule("custom:minecart_max_speed"));
        assert!(!Rule::RandomTickSpeed.accepts(Value::Int(-1)));
        assert!(!Rule::AdvanceWeather.accepts(Value::Int(1)));
    }

    #[test]
    fn validate_border_fields_before_owner_commit() {
        assert!(valid_border(BorderEdit::Center([
            WorldBorder::MAX_CENTER_COORDINATE,
            0.
        ])));
        for edit in [
            BorderEdit::Center([f64::NAN, 0.]),
            BorderEdit::Bounds {
                from: 10.,
                target: 0.,
                ticks: 0,
                timed: false,
            },
            BorderEdit::Bounds {
                from: 10.,
                target: 100.,
                ticks: 1,
                timed: false,
            },
            BorderEdit::Bounds {
                from: 10.,
                target: 100.,
                ticks: -1,
                timed: true,
            },
            BorderEdit::Damage(f64::INFINITY),
            BorderEdit::Buffer(-1.),
            BorderEdit::WarningTime(-1),
            BorderEdit::WarningDistance(-1),
        ] {
            assert!(!valid_border(edit));
        }
    }
}

/// The initializer consumes one detached preview and returns a network NBT
/// compound. Both callback stubs are scoped to the enclosing downcall.
pub(crate) fn spawn_initialized(
    dimension: i32,
    pose: EntityPose,
    mode: i32,
    length: i32,
    read: super::menus::ReadWord,
    visit: super::containers::VisitWord,
    initialize: extern "C" fn() -> i32,
    edits: super::menus::ReadWord,
) -> Option<i32> {
    use rustolia::{menu, nbt, player_data::Item};

    let length = usize::try_from(length).ok()?;
    if !(1..=super::menus::LIMIT).contains(&length) || (mode < 3 && crate::live::in_event_frame()) {
        return None;
    }
    let live = crate::plugins::live_access()?;
    let world = live.dimension(dimension)?;
    let payload = super::menus::read_payload(length, read);
    let initialize = |id: i32,
                      uuid: [u8; 16],
                      pose: EntityPose,
                      health: Option<f32>,
                      max: Option<(f32, f64)>,
                      item: Option<&Item>,
                      equipment: &[Option<Item>]| {
        let mut bytes = id.to_be_bytes().to_vec();
        bytes.extend(uuid);
        for value in pose.pos {
            bytes.extend(value.to_be_bytes());
        }
        for value in pose.rotation {
            bytes.extend(value.to_be_bytes());
        }
        for value in pose.motion {
            bytes.extend(value.to_be_bytes());
        }
        bytes.extend(health.unwrap_or(f32::NAN).to_be_bytes());
        bytes.extend(max.map_or(f32::NAN, |(value, _)| value).to_be_bytes());
        bytes.push(equipment.len() as u8);
        for stack in std::iter::once(item).chain(equipment.iter().map(Option::as_ref)) {
            let mut data = Vec::new();
            menu::write_stack(&mut data, &live.registry, stack)?;
            bytes.extend((data.len() as i32).to_be_bytes());
            bytes.extend(data);
        }
        super::visit_bytes(&bytes, visit)
            .ok_or_else(|| std::io::Error::other("spawn preview too large"))?;
        let length = initialize();
        if length == 0 {
            return Ok(None);
        }
        let length = usize::try_from(length)
            .ok()
            .filter(|length| *length <= super::menus::LIMIT)
            .ok_or_else(|| std::io::Error::other("invalid spawn initializer result"))?;
        let data = super::menus::read_payload(length, edits);
        match nbt::read_network(&data, nbt::Limits::default()) {
            Ok(nbt::Tag::Compound(fields)) => Ok(Some(fields)),
            _ => Err(std::io::Error::other("invalid spawn initializer data")),
        }
    };
    let result = match mode {
        0 | 1 => world.plugin_spawn_initialized(
            std::str::from_utf8(&payload).ok()?,
            pose,
            mode == 1,
            |view, equipment| {
                initialize(
                    view.id,
                    view.uuid,
                    view.pose,
                    view.health,
                    view.max_health,
                    view.item.as_ref(),
                    equipment,
                )
            },
        ),
        2 => world.plugin_drop_initialized(
            pose,
            menu::read_plugin_stacks(&payload, 1, &live.registry)
                .ok()?
                .pop()??,
            |view, equipment| {
                initialize(
                    view.id,
                    view.uuid,
                    view.pose,
                    view.health,
                    view.max_health,
                    view.item.as_ref(),
                    equipment,
                )
            },
        ),
        3..=5 => {
            let (player, payload) = payload.split_at_checked(4)?;
            let player = i32::from_be_bytes(player.try_into().ok()?);
            if live.players.dimension(player)? != world.dimension() {
                return None;
            }
            if let Err(error) = live.players.check_plugin_owner(player) {
                return matches!(error, WrongOwner).then_some(-2);
            }
            let owner = live.players.plugin_player_uuid(player)?;
            let (flags, payload) = payload.split_first()?;
            let preview = |view: &rustolia::play::PluginEntityView, equipment: &[Option<Item>]| {
                initialize(view.id, view.uuid, view.pose, view.health, view.max_health,
                           view.item.as_ref(), equipment)
            };
            if mode == 3 && *flags <= 1 {
                world.plugin_drop_initialized_by(
                    pose,
                    menu::read_plugin_stacks(payload, 1, &live.registry).ok()?.pop()??,
                    Some((owner, *flags != 0)),
                    preview,
                )
            } else if mode == 4 && *flags == 0 {
                world.plugin_spawn_player_projectile(
                    std::str::from_utf8(payload).ok()?, pose, player, owner, None, preview,
                )
            } else if mode == 5 && *flags <= 1 {
                world.plugin_spawn_player_projectile(
                    "minecraft:firework_rocket", pose, player, owner,
                    Some((menu::read_plugin_stacks(payload, 1, &live.registry).ok()?.pop()??, *flags != 0)),
                    preview,
                )
            } else {
                return None;
            }
        }
        _ => return None,
    };
    match result {
        Ok(id) => Some(id),
        Err(WrongOwner) => Some(-2),
        Err(Unavailable) => None,
    }
}

pub(crate) fn world_operation(
    dimension: i32,
    operation: i32,
    pos: [i32; 3],
    length: i32,
    read: super::menus::ReadWord,
    visit: super::containers::VisitWord,
) -> Option<i32> {
    use rustolia::play::StructuresLocateEvent;

    let length = usize::try_from(length).ok()?;
    if !(4..=super::menus::LIMIT).contains(&length) {
        return None;
    }
    let request = super::menus::read_payload(length, read);
    let (parameter, payload) = request.split_at_checked(4)?;
    let parameter = i32::from_be_bytes(parameter.try_into().ok()?);
    let live = crate::plugins::live_access()?;
    let world = live.dimension(dimension)?;
    let action = match operation {
        0 => world.plugin_emit_game_event(
            pos,
            std::str::from_utf8(payload).ok()?,
            (parameter > 0 && live.players.dimension(parameter) == Some(world.dimension())).then_some(parameter),
            (parameter > 0 && live.players.dimension(parameter).is_none()).then_some(parameter),
        ),
        1 => world.plugin_award_block_experience(pos, parameter).map(|()| true),
        2 => {
            let (rows, remainder) = payload.as_chunks::<20>();
            if !remainder.is_empty() {
                return None;
            }
            let edits: Vec<_> = rows.iter().map(|row| {
                let (words, _) = row.as_chunks::<4>();
                let values = std::array::from_fn::<_, 5, _>(|i| u32::from_be_bytes(words[i]));
                ([values[0] as i32, values[1] as i32, values[2] as i32], values[3], values[4])
            }).collect();
            world.plugin_place_tree(pos, &edits)
        }
        3 => {
            let horizontal = payload.get(..4)?;
            let vertical = payload.get(4..8)?;
            let keys = payload.get(8..)?;
            let search = [
                parameter,
                i32::from_be_bytes(horizontal.try_into().ok()?),
                i32::from_be_bytes(vertical.try_into().ok()?),
            ];
            let registry = "minecraft:worldgen/biome";
            let mut targets = vec![false; live.registry.entries(registry)?.len()];
            for name in std::str::from_utf8(keys).ok()?.split_ascii_whitespace() {
                let id = live.registry.id(registry, name)?;
                *targets.get_mut(id as usize)? = true;
            }
            let Some((id, at)) = world.plugin_locate_biome(pos, search, &targets) else {
                return Some(0);
            };
            return visit_locations([(at, live.registry.name(registry, id)?)], visit);
        }
        4 | 5 => {
            let targets = std::str::from_utf8(payload).ok()?.split_ascii_whitespace()
                .map(StructuresLocateEvent::structure).collect::<Option<Vec<_>>>()?;
            let Some((name, at)) = world.plugin_locate_structure(pos, &targets, parameter, operation == 5).ok()? else {
                return Some(0);
            };
            return visit_locations([(at, name)], visit);
        }
        6..=8 => {
            let hits = world.plugin_pois(pos, parameter, operation - 6).ok()?;
            return visit_locations(hits, visit);
        }
        9 => {
            let value = if payload.is_empty() {
                None
            } else {
                Some(i64::from_be_bytes(payload.try_into().ok()?))
            };
            return match world.plugin_world_setting(&live.world, parameter, value) {
                Ok(value) => super::visit_bytes(&value.to_be_bytes(), visit),
                Err(WrongOwner) => Some(-2),
                Err(Unavailable) => None,
            };
        }
        10 => {
            let filter = if payload.is_empty() { None } else { Some(std::str::from_utf8(payload).ok()?) };
            let records = match world.plugin_structure_starts(ticket_position(pos[0], pos[2])?, filter) {
                Ok(records) => records,
                Err(WrongOwner) => return Some(-2),
                Err(Unavailable) => return None,
            };
            return visit_world_tag(rustolia::nbt::Tag::List(records.into_iter().map(rustolia::nbt::Tag::Compound).collect()), visit);
        }
        11 => {
            let (structures, bonus_chest, flags) = world.plugin_generation_properties().ok()?;
            let mut bytes = vec![u8::from(structures), u8::from(bonus_chest)];
            bytes.extend(flags.join("\n").as_bytes());
            return super::visit_bytes(&bytes, visit);
        }
        12 => {
            let names = world.plugin_source_biomes((parameter != 0).then_some(pos))?;
            return super::visit_bytes(names.join("\n").as_bytes(), visit);
        }
        13 => {
            return match world.plugin_dragon_battle() {
                Some(snapshot) => visit_world_tag(rustolia::nbt::Tag::Compound(snapshot), visit),
                None => Some(0),
            };
        }
        _ => return None,
    };
    match action {
        Ok(value) => Some(i32::from(value)),
        Err(WrongOwner) => Some(-2),
        Err(Unavailable) => None,
    }
}

fn visit_world_tag(tag: rustolia::nbt::Tag, visit: super::containers::VisitWord) -> Option<i32> {
    let bytes = rustolia::nbt::write_network(&tag).ok()?;
    super::visit_bytes(&bytes, visit)
}

fn visit_locations<'a>(
    locations: impl IntoIterator<Item = ([i32; 3], &'a str)>,
    visit: super::containers::VisitWord,
) -> Option<i32> {
    let mut bytes = Vec::new();
    for (pos, key) in locations {
        for coordinate in pos {
            bytes.extend(coordinate.to_be_bytes());
        }
        bytes.extend(u16::try_from(key.len()).ok()?.to_be_bytes());
        bytes.extend(key.bytes());
    }
    super::visit_bytes(&bytes, visit)
}
