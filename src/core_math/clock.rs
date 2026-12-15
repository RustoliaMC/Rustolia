//! World clock definitions, saved state, wire state, and server scheduling.
use std::collections::BTreeMap;
use std::io::{self, Read};

use crate::nbt::{Compound, Tag};

use super::core::{normalize_identifier, read_bytes, read_var, write_var};
use super::registries::{
    BootstrapContext, Holder, HolderGetter, MappedRegistry, RegistrationInfo, Registries,
    WritableRegistry,
    codec::{RegistryCodecs, RegistryFixedCodec},
};

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct WorldClock {}

impl WorldClock {
    pub fn codec() -> RegistryFixedCodec {
        RegistryCodecs::holder(Registries::WORLD_CLOCK)
    }

    pub fn read_stream(
        input: &mut impl Read,
        registry: &MappedRegistry<Self>,
    ) -> io::Result<Holder<Self>> {
        let id = crate::protocol::varint(input, 5)? as i32;
        registry
            .holder_by_id(id)
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "unknown world clock ID"))
    }

    pub fn write_stream(
        holder: &Holder<Self>,
        registry: &MappedRegistry<Self>,
        output: &mut Vec<u8>,
    ) -> io::Result<()> {
        let id = registry.id_of_holder(holder).ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "world clock is absent from registry",
            )
        })?;
        crate::protocol::put_varint(output, id as usize);
        Ok(())
    }
}

pub struct WorldClocks;
impl WorldClocks {
    pub const OVERWORLD: &'static str = "minecraft:overworld";
    pub const THE_END: &'static str = "minecraft:the_end";
    pub const ALL: [&'static str; 2] = [Self::OVERWORLD, Self::THE_END];

    pub fn bootstrap(registry: &mut impl WritableRegistry<WorldClock>) -> Result<(), String> {
        for key in Self::ALL {
            registry.register(key, WorldClock::default(), RegistrationInfo::BUILT_IN)?;
        }
        Ok(())
    }
    pub fn bootstrap_context(context: BootstrapContext<'_, WorldClock>) -> Result<(), String> {
        for key in Self::ALL {
            context.register(key, WorldClock::default())?;
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ClockState {
    pub total_ticks: i64,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub partial_tick: f32,
    #[serde(
        default = "unit_rate",
        deserialize_with = "positive_rate",
        serialize_with = "serialize_rate",
        skip_serializing_if = "is_unit"
    )]
    pub rate: f32,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub paused: bool,
}

fn is_zero(value: &f32) -> bool {
    value.to_bits() == 0
}
fn unit_rate() -> f32 {
    1.0
}
fn is_unit(value: &f32) -> bool {
    *value == unit_rate()
}
fn positive_rate<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<f32, D::Error> {
    let rate = <f32 as serde::Deserialize>::deserialize(deserializer)?;
    if rate.is_finite() && rate > 0.0 {
        Ok(rate)
    } else {
        Err(serde::de::Error::custom(
            "clock rate must be positive and finite",
        ))
    }
}
fn serialize_rate<S: serde::Serializer>(rate: &f32, serializer: S) -> Result<S::Ok, S::Error> {
    if rate.is_finite() && *rate > 0.0 {
        serializer.serialize_f32(*rate)
    } else {
        Err(serde::ser::Error::custom(
            "clock rate must be positive and finite",
        ))
    }
}

impl ClockState {
    fn number(tag: &Tag) -> Option<f64> {
        match tag {
            Tag::Byte(value) => Some(f64::from(*value)),
            Tag::Short(value) => Some(f64::from(*value)),
            Tag::Int(value) => Some(f64::from(*value)),
            Tag::Long(value) => Some(*value as f64),
            Tag::Float(value) => Some(f64::from(f32::from_bits(*value))),
            Tag::Double(value) => Some(f64::from_bits(*value)),
            _ => None,
        }
    }

    pub fn from_nbt(compound: &Compound) -> Result<Self, String> {
        let total_ticks = match compound.get("total_ticks") {
            Some(Tag::Long(ticks)) => *ticks,
            Some(number) => Self::number(number).ok_or("invalid total_ticks")? as i64,
            None => return Err("missing total_ticks".into()),
        };
        let mut state = Self {
            total_ticks,
            ..Self::default()
        };
        if let Some(value) = compound.get("partial_tick") {
            state.partial_tick = Self::number(value).ok_or("invalid partial_tick")? as f32;
        }
        if let Some(value) = compound.get("rate") {
            state.rate = Self::number(value).ok_or("invalid rate")? as f32;
            if !state.rate.is_finite() || state.rate <= 0.0 {
                return Err("clock rate must be positive and finite".into());
            }
        }
        if let Some(value) = compound.get("paused") {
            state.paused = Self::number(value).ok_or("invalid paused field")? as i64 as i8 != 0;
        }
        Ok(state)
    }

    pub fn to_nbt(self) -> Result<Compound, String> {
        if !self.rate.is_finite() || self.rate <= 0.0 {
            return Err("clock rate must be positive and finite".into());
        }
        let mut compound = Compound::new();
        compound.insert("total_ticks", Tag::Long(self.total_ticks));
        if !is_zero(&self.partial_tick) {
            compound.insert("partial_tick", Tag::Float(self.partial_tick.to_bits()));
        }
        if !is_unit(&self.rate) {
            compound.insert("rate", Tag::Float(self.rate.to_bits()));
        }
        if self.paused {
            compound.insert("paused", Tag::Byte(1));
        }
        Ok(compound)
    }
}

impl Default for ClockState {
    fn default() -> Self {
        Self {
            total_ticks: 0,
            partial_tick: 0.,
            rate: unit_rate(),
            paused: false,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ClockNetworkState {
    pub total_ticks: i64,
    pub partial_tick: f32,
    pub rate: f32,
}

impl ClockNetworkState {
    pub fn read_stream(input: &mut impl Read) -> io::Result<Self> {
        Ok(Self {
            total_ticks: read_var(input, 10)? as i64,
            partial_tick: f32::from_be_bytes(read_bytes(input)?),
            rate: f32::from_be_bytes(read_bytes(input)?),
        })
    }
    pub fn write_stream(self, output: &mut Vec<u8>) {
        write_var(self.total_ticks as u64, output);
        output.extend(self.partial_tick.to_be_bytes());
        output.extend(self.rate.to_be_bytes());
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ClockTimeMarker {
    pub clock: String,
    pub ticks: i32,
    pub period_ticks: Option<i32>,
    pub show_in_commands: bool,
}

impl ClockTimeMarker {
    pub fn repetition_count(&self, total_ticks: i64) -> i64 {
        let ticks = i64::from(self.ticks);
        match self.period_ticks {
            Some(period) if period > 0 => {
                let period = i64::from(period);
                total_ticks
                    .wrapping_div(period)
                    .wrapping_add(i64::from(total_ticks.wrapping_rem(period) >= ticks))
            }
            _ => i64::from(total_ticks >= ticks),
        }
    }
    pub fn resolve_time_to_move_to(&self, total_ticks: i64) -> i64 {
        let ticks = i64::from(self.ticks);
        let Some(period) = self.period_ticks.filter(|&p| p > 0).map(i64::from) else {
            return ticks;
        };
        let duration = ticks - total_ticks.wrapping_rem(period);
        total_ticks.wrapping_add(if duration > 0 {
            duration
        } else {
            period + duration
        })
    }
    pub fn occurs_at(&self, total_ticks: i64) -> bool {
        i64::from(self.ticks)
            == self
                .period_ticks
                .filter(|&p| p > 0)
                .map_or(total_ticks, |period| {
                    total_ticks.wrapping_rem(i64::from(period))
                })
    }
}

pub struct ClockTimeMarkers;
impl ClockTimeMarkers {
    pub const ROOT_ID: &'static str = "minecraft:clock_time_marker";
    pub const DAY: &'static str = "minecraft:day";
    pub const NOON: &'static str = "minecraft:noon";
    pub const NIGHT: &'static str = "minecraft:night";
    pub const MIDNIGHT: &'static str = "minecraft:midnight";
    pub const WAKE_UP_FROM_SLEEP: &'static str = "minecraft:wake_up_from_sleep";
    pub const ROLL_VILLAGE_SIEGE: &'static str = "minecraft:roll_village_siege";

    pub fn create_key(name: &str) -> Option<String> {
        normalize_identifier(name)
    }

    pub fn overworld_day() -> impl Iterator<Item = (&'static str, ClockTimeMarker)> {
        [
            (Self::DAY, 1000, true),
            (Self::NOON, 6000, true),
            (Self::NIGHT, 13000, true),
            (Self::MIDNIGHT, 18000, true),
            (Self::WAKE_UP_FROM_SLEEP, 0, false),
            (Self::ROLL_VILLAGE_SIEGE, 18000, false),
        ]
        .into_iter()
        .map(|(key, ticks, show_in_commands)| {
            (
                key,
                ClockTimeMarker {
                    clock: WorldClocks::OVERWORLD.into(),
                    ticks,
                    period_ticks: Some(24000),
                    show_in_commands,
                },
            )
        })
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct PackedClockStates {
    pub clocks: BTreeMap<String, ClockState>,
}

impl PackedClockStates {
    pub const EMPTY: Self = Self {
        clocks: BTreeMap::new(),
    };

    pub fn decode(
        value: serde_json::Value,
        registry: &impl HolderGetter<WorldClock>,
    ) -> Result<Self, String> {
        let object = value.as_object().ok_or("expected clock-state map")?;
        let mut clocks = BTreeMap::new();
        for (raw_key, value) in object {
            let key = normalize_identifier(raw_key)
                .ok_or_else(|| format!("invalid clock identifier {raw_key}"))?;
            if registry.get(&key).is_none() {
                return Err(format!("unknown clock {key}"));
            }
            let state = serde_json::from_value(value.clone()).map_err(|error| error.to_string())?;
            if clocks.insert(key.clone(), state).is_some() {
                return Err(format!("duplicate clock {key}"));
            }
        }
        Ok(Self { clocks })
    }

    pub fn decode_nbt(
        data: &Compound,
        registry: &impl HolderGetter<WorldClock>,
    ) -> Result<Self, String> {
        let mut clocks = BTreeMap::new();
        for (raw_key, value) in data.iter() {
            let raw_key = raw_key.to_string_lossy();
            let key = normalize_identifier(&raw_key)
                .ok_or_else(|| format!("invalid clock identifier {raw_key}"))?;
            if registry.get(&key).is_none() {
                return Err(format!("unknown clock {key}"));
            }
            let Tag::Compound(fields) = value else {
                return Err(format!("invalid state for clock {key}"));
            };
            let state = ClockState::from_nbt(fields)?;
            if clocks.insert(key.clone(), state).is_some() {
                return Err(format!("duplicate clock {key}"));
            }
        }
        Ok(Self { clocks })
    }

    pub fn encode_nbt(&self, registry: &impl HolderGetter<WorldClock>) -> Result<Compound, String> {
        self.clocks
            .iter()
            .map(|(key, state)| {
                if registry.get(key).is_none() {
                    return Err(format!("unknown clock {key}"));
                }
                Ok((key.as_str(), Tag::Compound(state.to_nbt()?)))
            })
            .collect()
    }

    pub fn encode(
        &self,
        registry: &impl HolderGetter<WorldClock>,
    ) -> Result<serde_json::Value, String> {
        for key in self.clocks.keys() {
            if registry.get(key).is_none() {
                return Err(format!("unknown clock {key}"));
            }
        }
        serde_json::to_value(&self.clocks).map_err(|error| error.to_string())
    }
}

pub trait ClockInstance {
    fn total_ticks(&self) -> i64;
    fn partial_tick(&self) -> f32;
    fn rate(&self) -> f32;
    fn is_paused(&self) -> bool;
}

#[derive(Clone, Debug, Default)]
pub struct ServerClockInstance {
    markers: BTreeMap<String, ClockTimeMarker>,
    state: ClockState,
}

impl ClockInstance for ServerClockInstance {
    fn total_ticks(&self) -> i64 {
        self.state.total_ticks
    }
    fn partial_tick(&self) -> f32 {
        self.state.partial_tick
    }
    fn rate(&self) -> f32 {
        self.state.rate
    }
    fn is_paused(&self) -> bool {
        self.state.paused
    }
}

impl ServerClockInstance {
    pub fn load_from(&mut self, state: ClockState) {
        self.state = state;
    }

    pub fn tick(&mut self) {
        if !self.state.paused {
            self.state.partial_tick += self.state.rate;
            // Mth.floor uses a saturating float-to-int cast and wraps the correction.
            let integer = self.state.partial_tick as i32;
            let whole = if self.state.partial_tick < integer as f32 {
                integer.wrapping_sub(1)
            } else {
                integer
            };
            self.state.partial_tick -= whole as f32;
            self.state.total_ticks = self.state.total_ticks.wrapping_add(i64::from(whole));
        }
    }

    pub fn pack_state(&self) -> ClockState {
        self.state
    }
    pub fn pack_network_state(&self, advance_time: bool) -> ClockNetworkState {
        ClockNetworkState {
            total_ticks: self.state.total_ticks,
            partial_tick: self.state.partial_tick,
            rate: if advance_time && !self.state.paused {
                self.state.rate
            } else {
                0.0
            },
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MoveResult {
    NoTimeMarkerFound,
    NotMoved,
    Moved,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TimerMove {
    pub current_time: i64,
    pub target_time: i64,
}

#[derive(Clone, Copy, Debug)]
pub struct PlayerClock<'a> {
    pub default_clock: &'a str,
    pub player_time: i64,
    pub relative_time: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ClockSync {
    pub game_time: i64,
    pub updates: BTreeMap<String, ClockNetworkState>,
}

impl ClockSync {
    pub fn read_stream(
        input: &mut impl Read,
        registry: &MappedRegistry<WorldClock>,
    ) -> io::Result<Self> {
        let game_time = i64::from_be_bytes(read_bytes(input)?);
        let count = crate::protocol::varint(input, 5)? as i32;
        if count < 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "negative clock update count",
            ));
        }
        let mut updates = BTreeMap::new();
        for _ in 0..count {
            let clock = WorldClock::read_stream(input, registry)?;
            let key = clock.key().expect("world clock registry reference");
            updates.insert(key.into(), ClockNetworkState::read_stream(input)?);
        }
        Ok(Self { game_time, updates })
    }

    pub fn write_stream(
        &self,
        output: &mut Vec<u8>,
        registry: &MappedRegistry<WorldClock>,
    ) -> io::Result<()> {
        let mut entries = Vec::with_capacity(self.updates.len());
        for (key, state) in &self.updates {
            let holder = registry.get(key).ok_or_else(|| {
                io::Error::new(io::ErrorKind::InvalidInput, format!("unknown clock {key}"))
            })?;
            let id = registry.id_of_holder(&holder).expect("registered clock ID");
            entries.push((id, *state));
        }
        entries.sort_unstable_by_key(|(id, _)| *id);
        output.extend(self.game_time.to_be_bytes());
        crate::protocol::put_varint(output, entries.len());
        for (id, state) in entries {
            crate::protocol::put_varint(output, id as usize);
            state.write_stream(output);
        }
        Ok(())
    }
}

/// The host supplies global or per-world gamerules and routes packets to the applicable players.
pub trait ClockHost {
    fn advance_time(&self) -> bool;
    fn game_time(&self) -> i64;
    fn broadcast_clock_update(
        &mut self,
        game_time: i64,
        clock: &str,
        state_for_player: &dyn Fn(Option<PlayerClock<'_>>) -> ClockNetworkState,
    );
    fn invalidate_environment_tick_cache(&mut self);
}

#[derive(Clone, Debug)]
pub struct ServerClockManager {
    clocks: BTreeMap<String, ServerClockInstance>,
    dirty: bool,
}

impl ServerClockManager {
    pub const SAVED_DATA_ID: &'static str = "minecraft:world_clocks";

    pub fn new<K, M>(
        definitions: impl IntoIterator<Item = K>,
        markers: impl IntoIterator<Item = (M, ClockTimeMarker)>,
        packed: PackedClockStates,
    ) -> Result<Self, String>
    where
        K: Into<String>,
        M: Into<String>,
    {
        let mut clocks: BTreeMap<_, _> = definitions
            .into_iter()
            .map(|key| (key.into(), ServerClockInstance::default()))
            .collect();
        for (key, marker) in markers {
            let instance = clocks
                .get_mut(&marker.clock)
                .ok_or_else(|| format!("no initialized clock {}", marker.clock))?;
            instance.markers.insert(key.into(), marker);
        }
        for (key, state) in packed.clocks {
            clocks
                .get_mut(&key)
                .ok_or_else(|| format!("no initialized clock {key}"))?
                .load_from(state);
        }
        Ok(Self {
            clocks,
            dirty: false,
        })
    }

    pub fn vanilla(packed: PackedClockStates) -> Result<Self, String> {
        Self::new(WorldClocks::ALL, ClockTimeMarkers::overworld_day(), packed)
    }

    pub fn instance(&self, clock: &str) -> Result<&ServerClockInstance, String> {
        self.clocks
            .get(clock)
            .ok_or_else(|| format!("no initialized clock {clock}"))
    }

    pub fn pack_state(&self) -> PackedClockStates {
        PackedClockStates {
            clocks: self
                .clocks
                .iter()
                .map(|(clock, instance)| (clock.clone(), instance.pack_state()))
                .collect(),
        }
    }

    pub fn is_dirty(&self) -> bool {
        self.dirty
    }
    pub fn clear_dirty(&mut self) {
        self.dirty = false;
    }

    pub fn tick(&mut self, advance_time: bool) {
        if advance_time {
            self.clocks.values_mut().for_each(ServerClockInstance::tick);
            self.dirty = true;
        }
    }

    fn player_network_state(
        clock: &str,
        instance: &ServerClockInstance,
        advance_time: bool,
        player: Option<PlayerClock<'_>>,
    ) -> ClockNetworkState {
        let mut state = instance.pack_network_state(advance_time);
        if let Some(player) = player.filter(|player| player.default_clock == clock) {
            state.total_ticks = player.player_time;
            if !player.relative_time {
                state.rate = 0.;
            }
        }
        state
    }

    pub fn create_full_sync(
        &self,
        game_time: i64,
        advance_time: bool,
        player: Option<PlayerClock<'_>>,
    ) -> ClockSync {
        ClockSync {
            game_time,
            updates: self
                .clocks
                .iter()
                .map(|(clock, instance)| {
                    (
                        clock.clone(),
                        Self::player_network_state(clock, instance, advance_time, player),
                    )
                })
                .collect(),
        }
    }

    fn modify<R>(
        &mut self,
        clock: &str,
        host: &mut impl ClockHost,
        action: impl FnOnce(&mut ServerClockInstance) -> R,
    ) -> Result<R, String> {
        let instance = self
            .clocks
            .get_mut(clock)
            .ok_or_else(|| format!("no initialized clock {clock}"))?;
        let result = action(instance);
        let advance = host.advance_time();
        host.broadcast_clock_update(host.game_time(), clock, &|player| {
            Self::player_network_state(clock, instance, advance, player)
        });
        self.dirty = true;
        host.invalidate_environment_tick_cache();
        Ok(result)
    }

    pub fn set_total_ticks(
        &mut self,
        clock: &str,
        ticks: i64,
        host: &mut impl ClockHost,
    ) -> Result<(), String> {
        self.modify(clock, host, |instance| {
            instance.state.total_ticks = ticks;
            instance.state.partial_tick = 0.;
        })
    }
    pub fn add_ticks(
        &mut self,
        clock: &str,
        ticks: i64,
        host: &mut impl ClockHost,
    ) -> Result<(), String> {
        self.modify(clock, host, |instance| {
            instance.state.total_ticks = instance.state.total_ticks.wrapping_add(ticks).max(0);
        })
    }
    pub fn set_paused(
        &mut self,
        clock: &str,
        paused: bool,
        host: &mut impl ClockHost,
    ) -> Result<(), String> {
        self.modify(clock, host, |instance| {
            instance.state.paused = paused;
        })
    }
    pub fn set_rate(
        &mut self,
        clock: &str,
        rate: f32,
        host: &mut impl ClockHost,
    ) -> Result<(), String> {
        self.modify(clock, host, |instance| {
            instance.state.rate = rate;
        })
    }

    pub fn move_to_time_marker(
        &mut self,
        clock: &str,
        key: &str,
        host: &mut impl ClockHost,
    ) -> Result<MoveResult, String> {
        self.modify(clock, host, |instance| {
            let Some(marker) = instance.markers.get(key) else {
                return MoveResult::NoTimeMarkerFound;
            };
            if marker.occurs_at(instance.state.total_ticks) {
                return MoveResult::NotMoved;
            }
            instance.state.total_ticks = marker.resolve_time_to_move_to(instance.state.total_ticks);
            instance.state.partial_tick = 0.;
            MoveResult::Moved
        })
    }
    pub fn resolve_timer_move(&self, clock: &str, key: &str) -> Result<Option<TimerMove>, String> {
        let instance = self.instance(clock)?;
        let current_time = instance.state.total_ticks;
        Ok(instance.markers.get(key).map(|marker| TimerMove {
            current_time,
            target_time: marker.resolve_time_to_move_to(current_time),
        }))
    }
    pub fn is_at_time_marker(&self, clock: &str, key: &str) -> Result<bool, String> {
        let instance = self.instance(clock)?;
        Ok(instance
            .markers
            .get(key)
            .is_some_and(|marker| marker.occurs_at(instance.state.total_ticks)))
    }
    pub fn command_time_markers(&self, clock: &str) -> Result<impl Iterator<Item = &str>, String> {
        Ok(self
            .instance(clock)?
            .markers
            .iter()
            .filter(|(_, marker)| marker.show_in_commands)
            .map(|(key, _)| key.as_str()))
    }
}
