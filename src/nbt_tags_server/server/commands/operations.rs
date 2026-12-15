use super::super::super::resources::Identifier;
use super::{BlockPos, CommandError, Feedback, Message, Vec3};
use std::fmt::Write;

pub type EntityId = [u8; 16];

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Player {
    pub id: EntityId,
    pub display_name: String,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Anchor {
    Feet,
    Eyes,
}

pub trait LookAtWorld {
    fn is_server_player(&self, target: EntityId) -> bool;
    fn anchor_position(&self, entity: EntityId, anchor: Anchor) -> Option<Vec3>;
    fn look_at_entity(
        &mut self,
        target: EntityId,
        source: Anchor,
        entity: EntityId,
        anchor: Anchor,
    );
    fn look_at_position(&mut self, target: EntityId, source: Anchor, position: Vec3);
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum LookAt {
    Entity { entity: EntityId, anchor: Anchor },
    Position(Vec3),
}

impl LookAt {
    pub fn perform(self, world: &mut impl LookAtWorld, source: Anchor, target: EntityId) -> bool {
        match self {
            Self::Entity { entity, anchor } if world.is_server_player(target) => {
                world.look_at_entity(target, source, entity, anchor);
            }
            Self::Entity { entity, anchor } => {
                let Some(position) = world.anchor_position(entity, anchor) else {
                    return false;
                };
                world.look_at_position(target, source, position);
            }
            Self::Position(position) => world.look_at_position(target, source, position),
        }
        true
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum LootContextSource {
    Default,
    Block(BlockPos),
    Entity(EntityId),
}

#[derive(Clone, Debug, PartialEq)]
pub struct LootContext<B, E> {
    pub dimension: Identifier,
    pub origin: Vec3,
    pub this_entity: Option<EntityId>,
    pub parameters: LootParameters<B, E>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum LootParameters<B, E> {
    Default,
    Block { state: B, block_entity: Option<E> },
    Entity(EntityId),
}

impl LootContextSource {
    pub fn create<B, E>(
        &self,
        dimension: Identifier,
        origin: Vec3,
        this_entity: Option<EntityId>,
        block_at: impl FnOnce(BlockPos) -> Option<(B, Option<E>)>,
    ) -> Result<LootContext<B, E>, CommandError> {
        let parameters = match *self {
            Self::Default => LootParameters::Default,
            Self::Block(pos) => {
                let (state, block_entity) =
                    block_at(pos).ok_or_else(|| CommandError::key("argument.pos.unloaded"))?;
                LootParameters::Block {
                    state,
                    block_entity,
                }
            }
            Self::Entity(entity) => LootParameters::Entity(entity),
        };
        Ok(LootContext {
            dimension,
            origin,
            this_entity,
            parameters,
        })
    }
}

fn compute_message(provider: Option<&Identifier>, form: &str, mut values: Vec<String>) -> Message {
    let kind = if let Some(provider) = provider {
        values.insert(0, provider.to_string());
        "named"
    } else {
        "unnamed"
    };
    Message::translated(format!("command.compute.result.{kind}.{form}"), values)
}

pub fn compute_integer(
    provider: Option<&Identifier>,
    value: Result<i32, String>,
) -> Result<(i32, Message), CommandError> {
    let number =
        value.map_err(|error| CommandError(compute_message(provider, "invalid", vec![error])))?;
    Ok((
        number,
        compute_message(provider, "exact", vec![number.to_string()]),
    ))
}

pub fn compute_float(
    provider: Option<&Identifier>,
    value: Result<f32, String>,
    scale: f32,
) -> Result<(i32, Message), CommandError> {
    let original = value
        .and_then(|value| {
            if value.is_finite() {
                Ok(value)
            } else {
                Err(if value.is_nan() {
                    "NaN"
                } else if value.is_sign_negative() {
                    "-Infinity"
                } else {
                    "Infinity"
                }
                .into())
            }
        })
        .map_err(|error| CommandError(compute_message(provider, "invalid", vec![error])))?;
    let result = (original * scale).floor() as i32;
    let exact = result as f32 == original;
    let message = if exact {
        compute_message(provider, "exact", vec![result.to_string()])
    } else {
        compute_message(
            provider,
            "rounded",
            vec![original.to_string(), result.to_string()],
        )
    };
    Ok((result, message))
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct WardenSpawnTracker {
    pub ticks_since_last_warning: i32,
    pub warning_level: i32,
    pub cooldown_ticks: i32,
}

impl WardenSpawnTracker {
    pub fn reset(&mut self) {
        *self = Self::default();
    }
    pub fn set_warning_level(&mut self, level: i32) {
        self.warning_level = level.clamp(0, 4);
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WardenAction {
    Clear,
    Set(i32),
}

impl WardenAction {
    pub fn apply(self, tracker: &mut WardenSpawnTracker) {
        match self {
            Self::Clear => tracker.reset(),
            Self::Set(level) => tracker.set_warning_level(level),
        }
    }
}

pub fn tracked_feedback(key: &str, targets: &[Player]) -> Option<Feedback> {
    let message = match targets {
        [] => return None,
        [player] => Message::translated(format!("{key}.single"), vec![player.display_name.clone()]),
        many => Message::translated(format!("{key}.multiple"), vec![many.len().to_string()]),
    };
    Some(Feedback::success(message, true))
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum PackPacket {
    Push {
        uuid: EntityId,
        url: String,
        hash: String,
        required: bool,
    },
    Pop(EntityId),
}

pub fn push_pack(url: String, uuid: Option<EntityId>, hash: Option<String>) -> PackPacket {
    let uuid = uuid.unwrap_or_else(|| {
        let mut bytes = md5::compute(url.as_bytes()).0;
        bytes[6] = (bytes[6] & 0x0f) | 0x30;
        bytes[8] = (bytes[8] & 0x3f) | 0x80;
        bytes
    });
    PackPacket::Push {
        uuid,
        url,
        hash: hash.unwrap_or_default(),
        required: false,
    }
}

#[derive(Default)]
pub struct DebugTracer {
    output: String,
    last_indent: usize,
    waiting_for_result: bool,
}

impl DebugTracer {
    fn newline(&mut self) {
        if self.waiting_for_result {
            self.output.push('\n');
            self.waiting_for_result = false;
        }
    }

    fn indent(&mut self, depth: usize) {
        for _ in 0..=depth.min(512) {
            self.output.push_str("    ");
        }
    }

    pub fn command(&mut self, depth: usize, command: &str) {
        self.newline();
        self.indent(depth);
        self.last_indent = depth;
        let _ = write!(self.output, "[C] {command}");
        self.waiting_for_result = true;
    }

    pub fn returned(&mut self, depth: usize, command: &str, result: i32) {
        if self.waiting_for_result {
            let _ = writeln!(self.output, " -> {result}");
            self.waiting_for_result = false;
        } else {
            self.indent(depth);
            self.last_indent = depth;
            let _ = writeln!(self.output, "[R = {result}] {command}");
        }
    }

    pub fn call(&mut self, depth: usize, function: &Identifier, size: usize) {
        self.newline();
        self.indent(depth);
        self.last_indent = depth;
        let _ = writeln!(self.output, "[F] {function} size={size}");
    }

    pub fn error(&mut self, message: &str) {
        self.newline();
        self.last_indent = self.last_indent.saturating_add(1);
        self.indent(self.last_indent);
        let _ = write!(self.output, "[E] {message}");
    }

    pub fn system_message(&mut self, message: &str) {
        self.newline();
        self.indent(self.last_indent.saturating_add(1));
        let _ = writeln!(self.output, "[M] {message}");
    }

    pub fn output(&self) -> &str {
        &self.output
    }
}

pub type ScheduledAction<T> = Box<dyn FnOnce(T) -> Result<i32, CommandError> + Send>;
pub type ArgScheduler<C, T> = fn(&C, ScheduledAction<T>) -> Result<(), CommandError>;

pub struct ArgProvider<C, T> {
    pub literal: &'static str,
    pub child: super::Segment,
    pub access: fn(&C) -> Result<T, CommandError>,
    pub schedule: Option<ArgScheduler<C, T>>,
}

impl<C, T> ArgProvider<C, T> {
    pub fn wrap(
        &self,
        parent: &mut Vec<super::Segment>,
        transform: impl FnOnce(super::Segment) -> super::Segment,
    ) {
        parent.push(super::Segment::Literal(self.literal));
        parent.push(transform(self.child));
    }

    pub fn schedule_and_access(
        &self,
        context: &C,
        action: impl FnOnce(T) -> Result<i32, CommandError> + Send + 'static,
    ) -> Result<i32, CommandError> {
        self.schedule
            .ok_or_else(|| CommandError::literal("Not implemented"))?(
            context, Box::new(action)
        )?;
        Ok(1)
    }

    pub fn build_list(
        arg: &'static str,
        factories: impl IntoIterator<Item = impl FnOnce(&'static str) -> Self>,
    ) -> Vec<Self> {
        factories.into_iter().map(|factory| factory(arg)).collect()
    }
}

pub const TRIM_PATTERNS: &[&str] = &[
    "sentry",
    "dune",
    "coast",
    "wild",
    "ward",
    "eye",
    "vex",
    "tide",
    "snout",
    "rib",
    "spire",
    "wayfinder",
    "shaper",
    "silence",
    "raiser",
    "host",
    "flow",
    "bolt",
];
pub const TRIM_MATERIALS: &[&str] = &[
    "quartz",
    "iron",
    "netherite",
    "redstone",
    "copper",
    "gold",
    "emerald",
    "diamond",
    "lapis",
    "amethyst",
    "resin",
];

pub fn sort_trims(ids: &mut [Identifier], order: &[&str]) {
    ids.sort_by_key(|id| {
        id.as_str()
            .strip_prefix("minecraft:")
            .and_then(|path| order.iter().position(|expected| *expected == path))
            .map_or(-1, |i| i as i32)
    });
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TrimStand {
    pub position: Vec3,
    pub rotation: f32,
    pub no_gravity: bool,
    pub show_name: bool,
    pub invisible: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TrimGrid {
    pub origin: BlockPos,
}

impl TrimGrid {
    pub fn in_front_of(player: BlockPos, direction: [i32; 2]) -> Self {
        Self {
            origin: [
                player[0].wrapping_add(direction[0].wrapping_mul(5)),
                player[1],
                player[2].wrapping_add(direction[1].wrapping_mul(5)),
            ],
        }
    }

    pub fn stand(&self, material: usize, pattern: usize, item: usize) -> TrimStand {
        let [x, y, z] = self.origin.map(|axis| f64::from(axis) + 0.5);
        TrimStand {
            position: [
                x - item as f64 * 3.0,
                y + material as f64 * 3.0,
                z + pattern as f64 * 10.0,
            ],
            rotation: 180.0,
            no_gravity: true,
            show_name: item == 0,
            invisible: item != 0,
        }
    }

    pub fn chunk_bounds(&self, patterns: usize, items: usize) -> [i32; 4] {
        let [x_min, _, _] = self.stand(0, 0, items.saturating_sub(1)).position;
        let [_, _, z_max] = self.stand(0, patterns.saturating_sub(1), 0).position;
        [
            x_min.floor() as i32 >> 4,
            self.origin[0] >> 4,
            self.origin[2] >> 4,
            z_max.floor() as i32 >> 4,
        ]
    }
}

/// Operations on one target, invoked by the runtime on that target's owning region.
pub trait PlayerActionTarget {
    fn show_dialog(&mut self, dialog: &str);
    fn clear_dialog(&mut self);
    fn warden_spawn_tracker(&mut self) -> &mut WardenSpawnTracker;
}

impl super::PlayerAction<'_> {
    pub fn apply(self, target: &mut impl PlayerActionTarget) {
        match self {
            Self::ShowDialog(dialog) => target.show_dialog(dialog),
            Self::ClearDialog => target.clear_dialog(),
            Self::Warden(action) => action.apply(target.warden_spawn_tracker()),
        }
    }
}

pub trait ConfigurationConnections {
    fn switch_to_config(&mut self, player: &Player);
    fn config_owner_ids(&self) -> impl IntoIterator<Item = EntityId>;
    fn return_to_world(&mut self, id: EntityId);
    fn show_config_dialog(&mut self, id: EntityId, dialog: &str);
}

pub fn config_target_suggestions(
    connections: &impl ConfigurationConnections,
) -> std::collections::BTreeSet<String> {
    connections
        .config_owner_ids()
        .into_iter()
        .map(uuid_text)
        .collect()
}

fn uuid_text(bytes: EntityId) -> String {
    let mut uuid = String::with_capacity(36);
    for (i, byte) in bytes.into_iter().enumerate() {
        if matches!(i, 4 | 6 | 8 | 10) {
            uuid.push('-');
        }
        let _ = write!(uuid, "{byte:02x}");
    }
    uuid
}

impl super::ConfigAction<'_> {
    /// Run a switch on the player's region, and look up configuration listeners on the global region.
    pub fn perform(self, connections: &mut impl ConfigurationConnections) -> Option<Feedback> {
        match self {
            Self::Switch(player) => {
                connections.switch_to_config(player);
                Some(Feedback::success(
                    Message::literal(format!(
                        "Switched player {}({}) to config mode",
                        player.display_name,
                        uuid_text(player.id)
                    )),
                    false,
                ))
            }
            Self::Return(target) => {
                if connections
                    .config_owner_ids()
                    .into_iter()
                    .any(|id| id == target)
                {
                    connections.return_to_world(target);
                    None
                } else {
                    Some(Feedback::failure(Message::literal(
                        "Can't find player to unconfig",
                    )))
                }
            }
            Self::ShowDialog { target, dialog } => {
                if connections
                    .config_owner_ids()
                    .into_iter()
                    .any(|id| id == target)
                {
                    connections.show_config_dialog(target, dialog);
                    None
                } else {
                    Some(Feedback::failure(Message::literal(
                        "Can't find player to talk to",
                    )))
                }
            }
        }
    }
}

pub trait ProfileLookup {
    type Profile;
    fn fetch_by_name(&mut self, name: &str) -> Option<Self::Profile>;
    fn fetch_by_id(&mut self, id: EntityId) -> Option<Self::Profile>;
    fn avatar_profile(&mut self, entity: EntityId) -> (String, Option<Self::Profile>);
    fn encode_profile(&self, profile: &Self::Profile) -> Result<String, String>;
    fn encode_player_sprite(&self, profile: &Self::Profile) -> Result<String, String>;
}

impl super::ProfileQuery {
    /// Use an I/O worker for name and ID lookup, then forward the feedback to the global executor.
    pub fn resolve(&self, lookup: &mut impl ProfileLookup) -> Result<Feedback, CommandError> {
        use super::ProfileResult;
        let (argument, profile) = match self {
            Self::Name(name) => (name.clone(), lookup.fetch_by_name(name)),
            Self::Id(id) => (uuid_text(*id), lookup.fetch_by_id(*id)),
            Self::Entity(entity) => lookup.avatar_profile(*entity),
        };
        if matches!(self, Self::Entity(_)) && profile.is_none() {
            return Err(CommandError(Message::translated(
                "commands.fetchprofile.no_profile",
                vec![argument],
            )));
        }
        let result = if let Some(profile) = profile {
            let encoded = lookup.encode_profile(&profile).and_then(|profile_snbt| {
                let component_snbt = lookup.encode_player_sprite(&profile)?;
                Ok((profile_snbt, component_snbt))
            });
            match encoded {
                Ok((profile_snbt, component_snbt)) => ProfileResult::Found {
                    argument,
                    profile_snbt,
                    component_snbt,
                },
                Err(error) => ProfileResult::SerializationFailed(error),
            }
        } else {
            ProfileResult::Missing(argument)
        };
        Ok(super::profile_feedback(self, result))
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum EquipmentSlot {
    Head,
    Chest,
    Legs,
    Feet,
    Other,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TrimItem {
    pub item: Identifier,
    pub slot: EquipmentSlot,
    pub asset: Option<Identifier>,
}

pub struct ArmorTrimDisplay {
    grid: TrimGrid,
    patterns: Vec<Identifier>,
    materials: Vec<Identifier>,
    items: Vec<TrimItem>,
}

pub struct TrimDisplayEntry<'a> {
    pub stand: TrimStand,
    pub pattern: &'a Identifier,
    pub material: &'a Identifier,
    pub item: &'a TrimItem,
}

impl ArmorTrimDisplay {
    pub fn new(
        grid: TrimGrid,
        mut patterns: Vec<Identifier>,
        mut materials: Vec<Identifier>,
        items: impl IntoIterator<Item = TrimItem>,
    ) -> Self {
        sort_trims(&mut patterns, TRIM_PATTERNS);
        sort_trims(&mut materials, TRIM_MATERIALS);
        let items = items
            .into_iter()
            .filter(|item| item.slot != EquipmentSlot::Other && item.asset.is_some())
            .collect();
        Self {
            grid,
            patterns,
            materials,
            items,
        }
    }

    pub fn chunk_bounds(&self) -> [i32; 4] {
        self.grid
            .chunk_bounds(self.patterns.len(), self.items.len())
    }

    /// Consume the iterator after the bounding chunk rectangle is available.
    pub fn stands(&self) -> impl Iterator<Item = TrimDisplayEntry<'_>> {
        self.materials
            .iter()
            .enumerate()
            .flat_map(move |(mi, material)| {
                self.patterns
                    .iter()
                    .enumerate()
                    .flat_map(move |(pi, pattern)| {
                        self.items
                            .iter()
                            .enumerate()
                            .map(move |(ii, item)| TrimDisplayEntry {
                                stand: self.grid.stand(mi, pi, ii),
                                pattern,
                                material,
                                item,
                            })
                    })
            })
    }

    pub fn completion_feedback() -> Feedback {
        Feedback::success(
            Message::literal("Armorstands with trimmed armor spawned around you"),
            true,
        )
    }
}
