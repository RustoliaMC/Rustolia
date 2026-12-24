//! Execute redirects change the source used to resolve coordinates. They
//! never transfer the source player's permissions to a named player.
mod predicate;

pub(super) use predicate::command_loot;
pub(in crate::play::game) use predicate::with_criterion_context;

use super::{Player, PlayerLocation, Roster, Session, World, allowed, mailbox, targets, team};
use crate::commands::execute::{
    Anchor, Condition, Facing, ItemsTarget, ItemsTest, Relation, Score, ScoreCheck, Teleport,
    TeleportDestination,
};
use crate::commands::execute::{
    Context, Destination, Execute, Run, Store, StoreNumber, StoreTarget,
};
use crate::commands::data::{Accessor, Candidate, Request, Selector};
use crate::commands::Command;
use crate::level::BuiltinDimension;
use crate::nbt::{Compound, Tag};
use mailbox::Action;
use std::sync::Arc;
use team::{Reply, argument_error, string};

#[derive(Clone)]
struct Entity {
    name: String,
    level: BuiltinDimension,
    key: Arc<str>,
    pose: PlayerLocation,
}

pub(in crate::play) enum Resolved {
    Teleport(String, Action),
    Spawn(BuiltinDimension, super::spawnpoint::Change),
    Clone(BuiltinDimension, Box<crate::commands::CloneBlocks>),
    Fill(BuiltinDimension, crate::commands::Fill),
    FillBiome(BuiltinDimension, crate::commands::FillBiome),
    Place(BuiltinDimension, crate::commands::Place),
    ForceLoad(BuiltinDimension, [f64; 3], crate::commands::ForceLoad),
}

pub(super) fn resolve(
    world: &World,
    roster: &Roster,
    sender: Option<(&str, PlayerLocation)>,
    command: Execute,
) -> Result<Resolved, Reply> {
    let rotation = sender.map_or([0.; 2], |(_, pose)| pose.rotation);
    resolve_source(world, roster, sender, rotation, command)
}

fn resolve_source(
    world: &World,
    roster: &Roster,
    sender: Option<(&str, PlayerLocation)>,
    mut rotation: [f32; 2],
    command: Execute,
) -> Result<Resolved, Reply> {
    let mut level = world.dimension();
    let mut key = Arc::from(world.dimension_key());
    let mut origin = command.origin;
    let mut actor = sender.map(|(name, pose)| Entity {
        name: name.to_owned(),
        level,
        key: Arc::from(world.dimension_key()),
        pose,
    });
    let lookup = |name: &str, actor: Option<&Entity>| {
        if name == "@s" {
            return actor.cloned().ok_or_else(mailbox::missing_entity);
        }
        if let Some((sender, pose)) = sender
            && name.eq_ignore_ascii_case(sender)
        {
            return Ok(Entity {
                name: sender.to_owned(),
                level: world.dimension(),
                key: Arc::from(world.dimension_key()),
                pose,
            });
        }
        // The entity snapshot and its dimension are read on the same owner.
        let Some(Action::Teleport(Some(name), key, pose)) = roster.teleport_destination(name)
        else {
            return Err(mailbox::missing_entity());
        };
        let level = [BuiltinDimension::Overworld, BuiltinDimension::Nether, BuiltinDimension::End]
            .into_iter().find(|level| level.id() == &*key).unwrap_or(BuiltinDimension::Overworld);
        Ok(Entity { name, level, key, pose })
    };
    let eye_offset = |actor: Option<&Entity>, anchor| {
        if anchor == Anchor::Feet {
            return 0.;
        }
        let Some(actor) = actor else { return 0. };
        roster
            .snapshots()
            .into_iter()
            .find(|p| p.name == actor.name)
            .and_then(|p| roster.entities_for(p.dimension).state(p.id))
            .map_or(1.62, |state| state.eye_height)
    };
    let mut anchor = Anchor::Feet;
    for step in command.contexts {
        match step {
            Context::As(name) => actor = Some(lookup(&name, actor.as_ref())?),
            Context::At(name) => {
                let entity = lookup(&name, actor.as_ref())?;
                origin = entity.pose.pos;
                rotation = entity.pose.rotation;
                level = entity.level;
                key = entity.key;
            }
            Context::In(id) => {
                let Some(next) = world
                    .login_dimensions()
                    .iter()
                    .copied()
                    .find(|dim| dim.id() == id)
                else {
                    return Err(argument_error(
                        "argument.dimension.invalid",
                        vec![string(&id)],
                        format!("Unknown dimension '{id}'"),
                    ));
                };
                let scale = level.coordinate_scale() / next.coordinate_scale();
                origin[0] *= scale;
                origin[2] *= scale;
                level = next;
                key = Arc::from(next.id());
            }
            Context::Anchored(value) => anchor = value,
            Context::Positioned(pos) => {
                origin = pos.resolve(origin, rotation, eye_offset(actor.as_ref(), anchor));
                anchor = Anchor::Feet;
            }
            Context::Rotated(angles) => rotation = angles.resolve(rotation),
            Context::Align(axes) => {
                for (i, align) in axes.into_iter().enumerate() {
                    if align {
                        origin[i] = origin[i].floor();
                    }
                }
            }
            Context::Facing(Facing::Position(pos)) => {
                let eyes = eye_offset(actor.as_ref(), anchor);
                let mut from = origin;
                from[1] += eyes;
                rotation = look_at(from, pos.resolve(origin, rotation, eyes));
            }
            Context::Check {
                unless,
                condition: Condition::Predicate(id),
            } => {
                if level != world.dimension() {
                    return Err(invalid_dimension(level.id()));
                }
                if predicate::legacy(world, roster, actor.as_ref(), &id, origin)? == unless {
                    return Err(argument_error(
                        "commands.execute.conditional.fail",
                        vec![],
                        "Test failed".into(),
                    ));
                }
            }
            _ => {
                return Err(team::failure(
                    "Execute modifier is unavailable for this source",
                ));
            }
        }
    }

    let coordinates = crate::command_args::coordinates::CoordinateSource::command(
        origin,
        rotation,
        eye_offset(actor.as_ref(), anchor),
    );
    let (target, destination) = match command.run {
        Run::Teleport {
            target,
            destination,
        } => (target, destination),
        Run::Clone(request) => {
            let resolved = request
                .resolve(coordinates)
                .map_err(|error| team::failure(error.to_string()))?;
            return Ok(Resolved::Clone(level, Box::new(resolved)));
        }
        Run::Fill(request) => {
            let request = request
                .resolve(coordinates)
                .map_err(|error| team::failure(error.to_string()))?;
            return Ok(Resolved::Fill(level, request));
        }
        Run::Place(request) => {
            let request = request
                .resolve(coordinates)
                .map_err(|error| team::failure(error.to_string()))?;
            return Ok(Resolved::Place(level, request));
        }
        Run::FillBiome(request) => {
            let request = request
                .resolve(coordinates)
                .map_err(|error| team::failure(error.to_string()))?;
            return Ok(Resolved::FillBiome(level, request));
        }
        Run::ForceLoad(request) => return Ok(Resolved::ForceLoad(level, origin, request)),
        Run::SpawnPoint(target, location) => {
            let target = match target.as_deref() {
                Some("@s") => actor
                    .as_ref()
                    .ok_or_else(mailbox::missing_player)?
                    .name
                    .clone(),
                Some(name) => name.to_owned(),
                None => actor
                    .as_ref()
                    .ok_or_else(|| {
                        argument_error(
                            "permissions.requires.player",
                            vec![],
                            "A player is required to run this command here".into(),
                        )
                    })?
                    .name
                    .clone(),
            };
            let (pos, angles) = location
                .resolve(coordinates)
                .map_err(|error| team::failure(error.to_string()))?;
            return Ok(Resolved::Spawn(
                level,
                super::spawnpoint::Change::Personal(
                    Some({
                        let mut tail = target.as_str();
                        let selector = Selector::read_entities(&mut tail, true)
                            .map_err(|_| mailbox::missing_player())?;
                        targets::select_in(None, world, roster, None, origin, &selector, true)
                    }),
                    pos,
                    angles.resolve(rotation),
                ),
            ));
        }
        Run::Test => {
            return Err(team::translated(
                "commands.execute.conditional.pass",
                "Test passed",
                [],
            ));
        }
        Run::Command { .. } => unreachable!("native redirects use the execution queue"),
        Run::SetWorldSpawn(location) => {
            let (pos, angles) = location
                .resolve(coordinates)
                .map_err(|error| team::failure(error.to_string()))?;
            return Ok(Resolved::Spawn(
                level,
                super::spawnpoint::Change::World(pos, angles.resolve(rotation)),
            ));
        }
    };

    let target = match target {
        Some(name) if name != "@s" => name,
        Some(_) => actor
            .as_ref()
            .ok_or_else(mailbox::missing_entity)?
            .name
            .clone(),
        None => actor
            .as_ref()
            .ok_or_else(|| {
                argument_error(
                    "permissions.requires.entity",
                    vec![],
                    "An entity is required to run this command here".into(),
                )
            })?
            .name
            .clone(),
    };
    let action = match destination {
        Destination::Entity(name) => {
            let entity = lookup(&name, actor.as_ref())?;
            Action::Teleport(Some(entity.name), entity.key, entity.pose)
        }
        Destination::Position {
            mut values,
            relative,
        } => {
            for axis in 0..3 {
                if relative[axis] {
                    values[axis] += origin[axis];
                }
            }
            if !allowed(values) {
                return Err(argument_error(
                    "commands.teleport.invalidPosition",
                    vec![],
                    "Invalid position for teleport".into(),
                ));
            }
            // TeleportCommand passes the victim's angles with both relative
            // rotation flags when rotation is omitted. Folia's async path
            // supplies the resulting zero deltas as absolute angles.
            Action::Teleport(
                None,
                key,
                PlayerLocation {
                    pos: values,
                    rotation: [0.; 2],
                },
            )
        }
    };
    Ok(Resolved::Teleport(target, action))
}

use std::io;

#[derive(Clone, Copy)]
pub(in crate::play) struct Environment<'a> {
    pub world: &'a World,
    pub worlds: Option<&'a crate::play::dimensions::Worlds>,
    pub roster: &'a Roster,
    pub registry: &'a crate::registry::RegistrySnapshot,
    pub time: &'a crate::play::time::Time,
    pub view: Option<&'a crate::play::world::View>,
}

impl<'a> From<&'a Session<'_>> for Environment<'a> {
    fn from(session: &'a Session<'_>) -> Self {
        Self {
            world: session.world,
            worlds: session.worlds,
            roster: &session.slot.roster,
            registry: session.registry,
            time: session.time,
            view: Some(&session.view),
        }
    }
}

impl<'a> Environment<'a> {
    fn resolve_world(self, name: &str) -> Option<&'a World> {
        if self.world.matches_dimension_key(name) {
            return Some(self.world);
        }
        Some(&self.worlds?.get_by_key(name)?.world)
    }

    fn eye_height(self, target: &targets::Target) -> f64 {
        target_eye_height(
            self.roster,
            self.resolve_world(target.dimension.id()),
            target,
        )
    }
}

#[derive(Clone)]
pub(in crate::play) struct BoundStore {
    result: bool,
    target: StoreDestination,
}

#[derive(Clone)]
enum StoreDestination {
    Score(Vec<String>, String),
    BossBar(String, bool),
    Data {
        destination: DataDestination,
        accessor: Accessor,
        path: String,
        number: StoreNumber,
        scale: f64,
    },
}

#[derive(Clone)]
enum DataDestination {
    Storage,
    Block(BuiltinDimension, [i32; 3]),
    Entity(Candidate),
}

impl BoundStore {
    pub(in crate::play) fn write(self, environment: Environment<'_>, outcome: Option<i32>) {
        use crate::play::time::{boss, edit::BoardAction};
        let value = if self.result {
            outcome.unwrap_or_default()
        } else {
            i32::from(outcome.is_some())
        };
        match self.target {
            StoreDestination::Score(holders, objective) => {
                for holder in holders {
                    loop {
                        let board = environment.time.objectives();
                        let action = BoardAction::Set(holder.clone(), objective.clone(), value);
                        if !matches!(environment.time.change_scoreboard(&board, action), Ok(false)) {
                            break;
                        }
                    }
                }
            }
            StoreDestination::BossBar(id, max) => {
                let change = if max {
                    boss::Change::Max(value)
                } else {
                    boss::Change::Value(value)
                };
                let _ = environment.time.bosses().store(&id, change);
            }
            StoreDestination::Data {
                destination,
                accessor,
                path,
                number,
                scale,
            } => {
                // Data-access failures are local to the callback.
                let request = Request::store(accessor, path, number.tag(value, scale));
                match destination {
                    DataDestination::Storage => {
                        if let Some(worlds) = environment.worlds {
                            let _ = worlds.data_command(request);
                        }
                    }
                    DataDestination::Block(level, pos) => {
                        if let Some(world) = environment.resolve_world(level.id()) {
                            let _ = world.block_data(pos, move |fields| request.apply(fields, Compound::new()));
                        }
                    }
                    DataDestination::Entity(actor) => {
                        let target = targets::select_in(
                            environment.worlds,
                            environment.world,
                            environment.roster,
                            None,
                            actor.pos,
                            &Selector::Uuid(actor.uuid),
                            false,
                        )
                        .into_iter()
                        .find(|target| target.player.is_none());
                        if let Some(target) = target
                            && let Some(world) = environment.resolve_world(target.dimension.id())
                        {
                            let _ = world.access_data(target.actor, move |fields| request.apply(fields, Compound::new()));
                        }
                    }
                }
            }
        }
    }
}

#[derive(Clone)]
pub(in crate::play) struct Source {
    pub level: BuiltinDimension,
    level_key: Arc<str>,
    pub pos: [f64; 3],
    pub rotation: [f32; 2],
    pub actor: Option<targets::Target>,
    pub(super) sign: bool,
    anchor: Anchor,
    stores: Vec<BoundStore>,
}

impl Source {
    pub(in crate::play) fn console(
        level: BuiltinDimension,
        pos: [f64; 3],
        rotation: [f32; 2],
    ) -> Self {
        Self {
            level,
            level_key: Arc::from(level.id()),
            pos,
            rotation,
            actor: None,
            sign: false,
            anchor: Anchor::Feet,
            stores: Vec::new(),
        }
    }

    pub(super) fn player(player: &Player, session: &Session<'_>) -> Self {
        let mut source = Self {
            level: session.world.dimension(),
            level_key: Arc::from(session.world.dimension_key()),
            pos: player.pose.pos,
            rotation: player.pose.rotation,
            actor: None,
            sign: false,
            anchor: Anchor::Feet,
            stores: Vec::new(),
        };
        let mut actor = None;
        Selector::SelfPlayer.consider(
            &mut actor,
            source.pos,
            source.pos,
            session.slot.id,
            session.slot.profile_id,
            "minecraft:player",
            Some(&session.slot.name),
        );
        source.actor = actor.map(|actor| targets::Target {
            actor,
            player: Some(session.slot.name.clone()),
            dimension: source.level,
        });
        source
    }

    pub(super) fn sign(player: &Player, session: &Session<'_>, pos: [i32; 3]) -> Self {
        let mut source = Self::player(player, session);
        source.pos = pos.map(|v| f64::from(v) + 0.5);
        source.rotation = [0.; 2];
        source.sign = true;
        source
    }

    pub(in crate::play) fn take_stores(&mut self) -> Vec<BoundStore> {
        std::mem::take(&mut self.stores)
    }

    fn summon(&self, environment: Environment<'_>, id: &str) -> Result<targets::Target, Reply> {
        let world = self
            .world_in(environment)
            .ok_or_else(|| invalid_dimension(&self.level_key))?;
        if !allowed(self.pos)
            || !world
                .dimension()
                .build_range()
                .contains(&(self.pos[1].floor() as i32))
        {
            return Err(team::failure("Summon position outside world bounds"));
        }
        let entity = crate::commands::execute::summon_entity(id, environment.registry)
            .map_err(|error| team::failure(error.to_string()))?;
        let [x, _, z] = self.pos.map(|coord| coord.floor() as i32);
        let key = crate::region::ChunkPos::new(x >> 4, z >> 4);
        let temporary;
        let view = if let Some(view) = environment
            .view
            .filter(|view| std::ptr::eq(world, environment.world) && view.center == key)
        {
            view
        } else {
            if environment.view.is_some() && !world.access().is_chunk_loaded(key.x, key.z) {
                return Err(team::failure("Summon position is not loaded"));
            }
            temporary = world
                .watch(key)
                .map_err(|error| team::failure(error.to_string()))?
                .0;
            &temporary
        };
        let id = world
            .summon_command(view, &entity, self.pos)
            .map_err(|error| team::failure(error.to_string()))?;
        let selector = Selector::all_entities();
        let mut candidates = Vec::new();
        world.data_candidates(&selector, self.pos, &mut candidates);
        world.other_candidates(&selector, self.pos, &mut candidates);
        let actor = candidates
            .into_iter()
            .find(|actor| actor.id == id)
            .ok_or_else(|| team::failure("Summoned entity is unavailable"))?;
        Ok(targets::Target {
            actor,
            player: None,
            dimension: self.level,
        })
    }

    fn store(&mut self, environment: Environment<'_>, store: &Store) -> Result<(), Reply> {
        let target = match &store.target {
            StoreTarget::Score(score) => {
                let board = environment.time.objectives();
                if board.get(&score.objective).is_none() {
                    return Err(team::failure(format!("Unknown objective '{}'", score.objective)));
                }
                let holders = if score.holder == "*" {
                    board.owners()
                } else if score.holder.starts_with('@') {
                    self.select_in(environment, &score.holder, false)
                        .into_iter()
                        .map(|target| target.player.unwrap_or_else(|| {
                            crate::play::operators::format_uuid(target.actor.uuid)
                        }))
                        .collect()
                } else {
                    vec![score.holder.clone()]
                };
                if holders.is_empty() {
                    return Err(team::failure("No score holders were found"));
                }
                StoreDestination::Score(holders, score.objective.clone())
            }
            StoreTarget::BossBar { id, max } => {
                if environment.time.bosses().get(id).is_none() {
                    return Err(team::failure(format!("Unknown boss bar '{id}'")));
                }
                StoreDestination::BossBar(id.clone(), *max)
            }
            StoreTarget::Data {
                accessor,
                path,
                number,
                scale,
            } => {
                let destination = match accessor {
                    Accessor::Storage(_) => DataDestination::Storage,
                    Accessor::Block(position) => {
                        let (world, pos) = self.located(environment, position)?;
                        loaded_chunk(world, pos)?;
                        DataDestination::Block(world.dimension(), pos)
                    }
                    Accessor::Entity(selector) => {
                        let mut targets = self.select_arg_in(environment, selector, false);
                        let target = targets.pop().ok_or_else(|| team::failure("No entity was found"))?;
                        if !targets.is_empty() {
                            return Err(team::failure("Only one entity is allowed"));
                        }
                        if target.player.is_some() {
                            return Err(team::failure("Unable to modify player data"));
                        }
                        DataDestination::Entity(target.actor)
                    }
                };
                StoreDestination::Data {
                    destination,
                    accessor: accessor.clone(),
                    path: path.clone(),
                    number: *number,
                    scale: *scale,
                }
            }
        };
        self.stores.push(BoundStore { result: store.result, target });
        Ok(())
    }

    pub(super) fn id(&self) -> Option<i32> {
        self.actor.as_ref().map(|e| e.actor.id)
    }

    pub(in crate::play) fn label(&self) -> Option<String> {
        self.actor.as_ref().map(|actor| actor.label().1)
    }

    pub(super) fn name(&self) -> Option<&str> {
        self.actor.as_ref()?.player.as_deref()
    }

    pub(super) fn world<'a>(&self, session: &Session<'a>) -> Option<&'a World> {
        session.resolve_world(&self.level_key)
    }

    pub(super) fn coordinates(
        &self,
        session: &Session<'_>,
    ) -> crate::command_args::coordinates::CoordinateSource {
        self.coordinates_in(session.into())
    }

    pub(super) fn anchored(&self, session: &Session<'_>) -> [f64; 3] {
        self.anchored_in(session.into())
    }

    pub(super) fn select(
        &self,
        session: &Session<'_>,
        raw: &str,
        players: bool,
    ) -> Vec<targets::Target> {
        self.select_in(session.into(), raw, players)
    }

    pub(super) fn select_arg(
        &self,
        session: &Session<'_>,
        selector: &Selector,
        players: bool,
    ) -> Vec<targets::Target> {
        self.select_arg_in(session.into(), selector, players)
    }

    fn world_in<'a>(&self, environment: Environment<'a>) -> Option<&'a World> {
        environment.resolve_world(&self.level_key)
    }

    pub(in crate::play) fn coordinates_in(
        &self,
        environment: Environment<'_>,
    ) -> crate::command_args::coordinates::CoordinateSource {
        crate::command_args::coordinates::CoordinateSource::command(
            self.pos,
            self.rotation,
            self.eye_offset(environment),
        )
    }

    fn eye_offset(&self, environment: Environment<'_>) -> f64 {
        if self.anchor == Anchor::Feet {
            return 0.;
        }
        self.actor
            .as_ref()
            .map_or(0., |actor| environment.eye_height(actor))
    }

    fn anchored_in(&self, environment: Environment<'_>) -> [f64; 3] {
        let mut pos = self.pos;
        pos[1] += self.eye_offset(environment);
        pos
    }

    pub(in crate::play) fn select_in(
        &self,
        environment: Environment<'_>,
        raw: &str,
        players: bool,
    ) -> Vec<targets::Target> {
        let mut tail = raw;
        let Ok(selector) = Selector::read_entities(&mut tail, true) else {
            return Vec::new();
        };
        if !tail.is_empty() {
            return Vec::new();
        }
        self.select_arg_in(environment, &selector, players)
    }

    pub(in crate::play) fn select_arg_in(
        &self,
        environment: Environment<'_>,
        selector: &Selector,
        players: bool,
    ) -> Vec<targets::Target> {
        let Some(world) = self.world_in(environment) else {
            return Vec::new();
        };
        if matches!(selector, Selector::SelfPlayer) {
            return self
                .actor
                .iter()
                .filter(|actor| !players || actor.player.is_some())
                .cloned()
                .collect();
        }
        // @s applies its predicates to the executor even after a level change.
        let world = if selector.current_only() {
            let Some(actor) = &self.actor else {
                return Vec::new();
            };
            let Some(world) = environment.resolve_world(actor.dimension.id()) else {
                return Vec::new();
            };
            world
        } else {
            world
        };
        targets::select_in(
            environment.worlds,
            world,
            environment.roster,
            self.id(),
            self.pos,
            selector,
            players,
        )
    }

    fn one(&self, environment: Environment<'_>, raw: &str) -> Option<targets::Target> {
        self.select_in(environment, raw, false).into_iter().next()
    }

    fn rotation_of(&self, environment: Environment<'_>, actor: &targets::Target) -> [f32; 2] {
        actor
            .world(environment.worlds, environment.world)
            .and_then(|world| actor.rotation(world, environment.roster))
            .unwrap_or_default()
    }

    fn point(&self, environment: Environment<'_>, facing: &Facing) -> Option<[f64; 3]> {
        match facing {
            Facing::Position(position) => {
                Some(position.resolve(self.pos, self.rotation, self.eye_offset(environment)))
            }
            Facing::Entity(raw, anchor) => self
                .one(environment, raw)
                .map(|target| anchor_pos(environment, &target, *anchor)),
        }
    }

    fn condition_result(
        &self,
        environment: Environment<'_>,
        condition: &Condition,
        unless: bool,
    ) -> Result<Option<i32>, Reply> {
        let count = match condition {
            Condition::Entity(raw) => self.select_in(environment, raw, false).len() as i32,
            Condition::Items(test) => self.items(environment, test)?,
            _ => i32::from(self.check(environment, condition)?),
        };
        Ok(if unless {
            (count == 0).then_some(1)
        } else {
            (count != 0).then_some(count)
        })
    }

    fn check(&self, environment: Environment<'_>, condition: &Condition) -> Result<bool, Reply> {
        Ok(match condition {
            Condition::Entity(raw) => self.one(environment, raw).is_some(),
            Condition::Stopwatch(id, min, max) => environment.time
                .stopwatch_matches(id, *min, *max)
                .ok_or_else(|| team::failure(format!("Stopwatch '{id}' does not exist")))?,
            Condition::Dimension(id) => {
                if environment.resolve_world(id).is_none() {
                    return Err(invalid_dimension(id));
                }
                &*self.level_key == id
            }
            Condition::Score(left, right) => {
                let Some(left) = self.score(environment, left) else {
                    return Ok(false);
                };
                match right {
                    ScoreCheck::Matches(lo, hi) => (*lo..=*hi).contains(&left),
                    ScoreCheck::Compare(op, right) => {
                        self.score(environment, right)
                            .is_some_and(|right| match op.as_str() {
                                "<" => left < right,
                                "<=" => left <= right,
                                "=" => left == right,
                                ">=" => left >= right,
                                ">" => left > right,
                                _ => false,
                            })
                    }
                }
            }
            Condition::Loaded(position) => {
                let (world, pos) = self.located(environment, position)?;
                world.access().is_chunk_loaded(pos[0] >> 4, pos[2] >> 4)
            }
            Condition::Biome(position, test) => {
                let (world, pos) = self.located(environment, position)?;
                let chunk = loaded_chunk(world, pos)?;
                let Some(biome) = chunk.biome(pos[0], pos[1], pos[2]) else {
                    return Ok(false);
                };
                let name = biome.to_string_lossy();
                test.name.as_ref().map_or_else(
                    || {
                        environment
                            .registry
                            .id(crate::commands::locate::BIOME, &name)
                            .is_some_and(|id| test.ids.contains(&id))
                    },
                    |expected| expected == &name,
                )
            }
            Condition::Predicate(id) => self.predicate(environment, id)?,
            Condition::Items(test) => self.items(environment, test)? != 0,
            Condition::Block(position, test) => {
                let world = self
                    .world_in(environment)
                    .ok_or_else(|| invalid_dimension(&self.level_key))?;
                let pos = position
                    .clone()
                    .resolve(self.coordinates_in(environment))
                    .map_err(|error| team::failure(error.to_string()))?;
                let state = loaded_block(environment, world, pos).ok_or_else(|| {
                    argument_error(
                        "argument.pos.unloaded",
                        vec![],
                        "That position is not loaded".into(),
                    )
                })?;
                let name = state.name().to_string_lossy();
                test.name.as_ref().map_or_else(
                    || {
                        environment
                            .registry
                            .id("minecraft:block", &name)
                            .is_some_and(|id| test.ids.contains(&id))
                    },
                    |expected| expected == &name,
                ) && test
                    .properties
                    .iter()
                    .all(|(key, value)| state.property(key).is_some_and(|p| *p == value.as_str()))
                    && test.data.as_ref().is_none_or(|data| {
                        let data = data.clone();
                        world
                            .block_data(pos, move |actual| {
                                Ok(Selector::matches_compound(data, actual.clone()))
                            })
                            .unwrap_or(false)
                    })
            }
        })
    }

    /// The world of this source and the block position it addresses.
    fn located<'a>(
        &self,
        environment: Environment<'a>,
        position: &crate::commands::execute::BlockPosition,
    ) -> Result<(&'a World, [i32; 3]), Reply> {
        let world = self
            .world_in(environment)
            .ok_or_else(|| invalid_dimension(&self.level_key))?;
        let pos = position
            .clone()
            .resolve(self.coordinates_in(environment))
            .map_err(|error| team::failure(error.to_string()))?;
        Ok((world, pos))
    }

    fn items(&self, environment: Environment<'_>, test: &ItemsTest) -> Result<i32, Reply> {
        let ItemsTarget::Block(position) = &test.target else {
            return Err(team::failure(
                "Item slot checks on entities are unavailable for this source",
            ));
        };
        let (world, pos) = self.located(environment, position)?;
        let stacks = world
            .block_data(pos, |data| Ok(data.get("Items").cloned()))
            .map_err(|error| team::failure(error.to_string()))?;
        let Some(Tag::List(stacks)) = stacks else {
            return Ok(0);
        };
        let allowed = match test.item.as_deref() {
            Some(tag) if tag.starts_with('#') => Some(
                environment
                    .registry
                    .tag_ids(ITEM_REGISTRY, &tag[1..])
                    .ok()
                    .flatten()
                    .unwrap_or_default(),
            ),
            _ => None,
        };
        Ok(stacks.iter().map(|stack| {
            let Tag::Compound(stack) = stack else {
                return 0;
            };
            let slot = match stack.get("Slot") {
                None => 0,
                Some(Tag::Byte(slot)) => u16::from(*slot as u8),
                Some(_) => return 0,
            };
            let Some(Tag::String(id)) = stack.get("id") else {
                return 0;
            };
            let id = id.to_string_lossy();
            let matches = test.slots.ids.contains(&slot)
                && match (&test.item, &allowed) {
                    (None, _) => true,
                    (Some(_), Some(ids)) => environment
                        .registry
                        .id(ITEM_REGISTRY, &id)
                        .is_some_and(|id| ids.contains(&id)),
                    (Some(name), None) => *name == id,
                };
            if matches {
                match stack.get("count") {
                    Some(Tag::Int(count)) => *count,
                    _ => 1,
                }
            } else {
                0
            }
        }).fold(0, i32::saturating_add))
    }

    fn score(&self, environment: Environment<'_>, score: &Score) -> Option<i32> {
        let board = environment.time.objectives();
        if score.holder.starts_with('@') {
            let actor = self.one(environment, &score.holder)?;
            let holder = actor
                .player
                .unwrap_or_else(|| crate::play::operators::format_uuid(actor.actor.uuid));
            board.score(&holder, &score.objective)
        } else {
            board.score(&score.holder, &score.objective)
        }
    }
}

const ITEM_REGISTRY: &str = "minecraft:item";

fn unloaded() -> Reply {
    argument_error(
        "argument.pos.unloaded",
        vec![],
        "That position is not loaded".into(),
    )
}

fn loaded_chunk(world: &World, [x, _, z]: [i32; 3]) -> Result<Arc<crate::chunk::ChunkData>, Reply> {
    let key = crate::region::ChunkPos::new(x >> 4, z >> 4);
    if !world.access().is_chunk_loaded(key.x, key.z) {
        return Err(unloaded());
    }
    world.spread_chunk(key).ok().flatten().ok_or_else(unloaded)
}

fn invalid_dimension(id: &str) -> Reply {
    argument_error(
        "argument.dimension.invalid",
        vec![string(id)],
        format!("Unknown dimension '{id}'"),
    )
}

fn loaded_block(
    environment: Environment<'_>,
    world: &World,
    [x, y, z]: [i32; 3],
) -> Option<crate::chunk::BlockState> {
    let key = crate::region::ChunkPos::new(x >> 4, z >> 4);
    if std::ptr::eq(world, environment.world)
        && let Some(state) = environment.view.and_then(|view| view.block([x, y, z]))
    {
        return Some(state);
    }
    if world.access().is_chunk_loaded(key.x, key.z) {
        return world
            .spread_chunk(key)
            .ok()
            .flatten()?
            .block(x, y, z)
            .cloned();
    }
    None
}

fn eye_height(session: &Session<'_>, target: &targets::Target) -> f64 {
    target_eye_height(
        &session.slot.roster,
        session.resolve_world(target.dimension.id()),
        target,
    )
}

fn target_eye_height(roster: &Roster, world: Option<&World>, target: &targets::Target) -> f64 {
    if target.player.is_some() {
        return roster
            .entities_for(target.dimension)
            .state(target.actor.id)
            .map_or(1.62, |state| state.eye_height);
    }
    world
        .and_then(|world| {
            let [x, _, z] = target.actor.pos.map(|value| value.floor() as i32);
            let groups = world.mob_snapshot(crate::region::ChunkPos::new(x >> 4, z >> 4));
            if let Some(mob) = groups
                .iter()
                .flat_map(|group| group.iter())
                .find(|mob| mob.id == target.actor.id && mob.uuid == target.actor.uuid)
            {
                return Some(mob.eyes()[1] - mob.pose.pos[1]);
            }
            world
                .selector_properties(target.actor)
                .map(|(_, size, _)| size[1] * 0.85)
        })
        .unwrap_or(0.)
}

fn anchor_pos(environment: Environment<'_>, target: &targets::Target, anchor: Anchor) -> [f64; 3] {
    let mut pos = target.actor.pos;
    if anchor == Anchor::Eyes {
        pos[1] += environment.eye_height(target);
    }
    pos
}

fn look_at(from: [f64; 3], to: [f64; 3]) -> [f32; 2] {
    let [x, y, z] = std::array::from_fn(|i| to[i] - from[i]);
    normalize([
        (z.atan2(x).to_degrees() - 90.) as f32,
        -y.atan2(x.hypot(z)).to_degrees() as f32,
    ])
}

fn normalize([yaw, pitch]: [f32; 2]) -> [f32; 2] {
    let yaw = yaw % 360.;
    let yaw = if yaw >= 180. {
        yaw - 360.
    } else if yaw < -180. {
        yaw + 360.
    } else {
        yaw
    };
    [yaw, pitch.clamp(-90., 90.)]
}

fn related(
    environment: Environment<'_>,
    actor: &targets::Target,
    relation: Relation,
) -> Vec<targets::Target> {
    let Some(world) = environment.resolve_world(actor.dimension.id()) else {
        return Vec::new();
    };
    let [x, _, z] = actor.actor.pos.map(|p| p.floor() as i32);
    let center = crate::region::ChunkPos::new(x >> 4, z >> 4);
    let id = actor.actor.id;
    let groups = world.mob_snapshot(center);
    let mobs = || groups.iter().flat_map(|mobs| mobs.iter());
    let mob = mobs().find(|mob| mob.id == id && mob.uuid == actor.actor.uuid);
    let boats = world.boat_snapshot(center);
    let boat = boats
        .iter()
        .find(|boat| boat.id == id && boat.uuid == actor.actor.uuid);
    let passengers = || {
        if let Some(boat) = boat {
            boat.passengers()
        } else {
            mob.into_iter()
                .flat_map(|mob| mob.rider_ids().into_iter().flatten())
                .collect()
        }
    };
    let mut uuid = None;
    let ids = match relation {
        Relation::Passengers => passengers(),
        Relation::Controller => passengers().into_iter().take(1).collect(),
        Relation::Leasher => mob
            .and_then(|mob| mob.leash_holder())
            .or_else(|| boat.and_then(|boat| boat.leash.and_then(|leash| leash.holder)))
            .into_iter()
            .collect(),
        Relation::Attacker => {
            if actor.player.is_some() {
                uuid = environment
                    .roster
                    .entities_for(actor.dimension)
                    .owner_threat(id, world.time.as_ref().map_or(0, |time| time.game_time()))
                    .map(|(_, uuid)| uuid);
            }
            mob.and_then(|mob| mob.attacker).into_iter().collect()
        }
        Relation::Target => mob
            .and_then(|mob| mob.brain.swell_target.or(mob.brain.johnny_prey))
            .into_iter()
            .collect(),
        Relation::Owner | Relation::Origin => {
            if relation == Relation::Owner {
                uuid = mob.and_then(|mob| mob.wolf.owner.or(mob.brain.vex.owner));
            }
            world
                .shot_snapshot(center)
                .into_iter()
                .find(|shot| shot.id == id && shot.uuid == actor.actor.uuid)
                .map(|shot| shot.owner)
                .into_iter()
                .collect()
        }
        Relation::Vehicle => mob
            .and_then(|mob| mob.brain.cart.or(mob.brain.mob_mount))
            .or_else(|| {
                boats
                    .iter()
                    .find(|boat| boat.passengers().contains(&id))
                    .map(|boat| boat.id)
            })
            .or_else(|| {
                mobs()
                    .find(|mount| mount.rider_ids().contains(&Some(id)))
                    .map(|mount| mount.id)
            })
            .into_iter()
            .collect(),
    };
    if ids.is_empty() && uuid.is_none() {
        return Vec::new();
    }
    let mut candidates = targets::select_in(
        environment.worlds,
        world,
        environment.roster,
        None,
        actor.actor.pos,
        &Selector::all_entities(),
        false,
    );
    candidates.retain(|candidate| candidate.dimension == actor.dimension);
    let mut selected = Vec::new();
    for id in ids {
        if let Some(candidate) = candidates.iter().find(|candidate| candidate.actor.id == id) {
            selected.push(candidate.clone());
        }
    }
    if let Some(uuid) = uuid
        && let Some(candidate) = candidates
            .into_iter()
            .find(|candidate| candidate.actor.uuid == uuid)
    {
        selected.push(candidate);
    }
    selected
}

pub(in crate::play) fn redirect<S: Clone>(
    environment: Environment<'_>,
    source: &Source,
    contexts: &[Context],
    input: Option<String>,
    run: &mut super::functions::Run,
    queue: &mut super::functions::Queue<S>,
    bind: impl FnMut(Source) -> S,
) -> Result<Option<Reply>, Reply> {
    let (sources, count) = sources(environment, source.clone(), contexts, run, input.is_none())?;
    if let Some(input) = input {
        queue.branches(
            input,
            sources.into_iter().map(bind).collect(),
            contexts.iter().any(is_fork),
        );
        return Ok(None);
    }
    if sources.is_empty() {
        return Err(team::argument_error(
            "commands.execute.conditional.fail",
            vec![],
            "Test failed".into(),
        ));
    }
    let counted = matches!(
        contexts.last(),
        Some(Context::Check {
            unless: false,
            condition: Condition::Entity(_) | Condition::Items(_),
        })
    );
    let reply = if counted {
        let mut reply = team::translated(
            "commands.execute.conditional.pass_count",
            "Test passed, count: %s",
            [team::count(count as usize)],
        );
        reply.value = count;
        reply
    } else {
        team::translated("commands.execute.conditional.pass", "Test passed", [])
    };
    run.result = Some(reply.value);
    Ok(Some(reply))
}

pub(in crate::play) fn legacy_teleport(
    target: Option<String>,
    destination: Destination,
) -> Teleport {
    let destination = match destination {
        Destination::Entity(name) => TeleportDestination::Entity(name),
        Destination::Position { values, relative } => TeleportDestination::Position(
            crate::commands::execute::Position::World { values, relative },
            None,
            None,
        ),
    };
    Teleport {
        target,
        destination,
    }
}

fn sources(
    environment: Environment<'_>,
    source: Source,
    contexts: &[Context],
    run: &mut super::functions::Run,
    terminal_test: bool,
) -> Result<(Vec<Source>, i32), Reply> {
    let mut count: i32 = 0;
    let limit = || team::failure("Execute fork limit exceeded");
    let mut current = vec![source];
    for (index, context) in contexts.iter().enumerate() {
        let predicate = terminal_test && index + 1 == contexts.len();
        if !predicate {
            run.cost()
                .map_err(|error| team::failure(error.to_string()))?;
        }
        let mut next = Vec::new();
        for mut source in current {
            if predicate {
                run.cost()
                    .map_err(|error| team::failure(error.to_string()))?;
            }
            let forks = match context {
                Context::As(raw)
                | Context::At(raw)
                | Context::PositionedAs(raw)
                | Context::RotatedAs(raw)
                | Context::Facing(Facing::Entity(raw, _)) => {
                    Some(source.select_in(environment, raw, false))
                }
                Context::On(relation) => Some(
                    source
                        .actor
                        .as_ref()
                        .map_or_else(Vec::new, |actor| related(environment, actor, *relation)),
                ),
                _ => None,
            };
            if let Some(forks) = forks {
                if next.len() + forks.len() >= run.fork_limit() {
                    return Err(limit());
                }
                for target in forks {
                    let mut branch = source.clone();
                    match context {
                        Context::As(_) | Context::On(_) => branch.actor = Some(target),
                        Context::At(_) => {
                            branch.pos = target.actor.pos;
                            branch.rotation = source.rotation_of(environment, &target);
                            branch.level = target.dimension;
                            branch.level_key = environment.roster.entities().dimension_key(target.actor.id)
                                .unwrap_or_else(|| Arc::from(target.dimension.id()));
                        }
                        Context::PositionedAs(_) => branch.pos = target.actor.pos,
                        Context::RotatedAs(_) => {
                            branch.rotation = source.rotation_of(environment, &target)
                        }
                        Context::Facing(Facing::Entity(_, anchor)) => {
                            branch.rotation = look_at(
                                source.anchored_in(environment),
                                anchor_pos(environment, &target, *anchor),
                            );
                        }
                        _ => unreachable!(),
                    }
                    next.push(branch);
                }
                continue;
            }
            match context {
                Context::Store(store) => source.store(environment, store)?,
                Context::In(id) => {
                    let Some(world) = environment.resolve_world(id) else {
                        return Err(invalid_dimension(id));
                    };
                    let scale = source.world_in(environment).ok_or_else(|| invalid_dimension(&source.level_key))?
                        .coordinate_scale() / world.coordinate_scale();
                    source.pos[0] *= scale;
                    source.pos[2] *= scale;
                    source.level = world.dimension();
                    source.level_key = Arc::from(world.dimension_key());
                }
                Context::Positioned(position) => {
                    source.pos = position.resolve(
                        source.pos,
                        source.rotation,
                        source.eye_offset(environment),
                    );
                    source.anchor = Anchor::Feet;
                }
                Context::Rotated(rotation) => source.rotation = rotation.resolve(source.rotation),
                Context::Align(axes) => {
                    for (i, align) in axes.iter().enumerate() {
                        if *align {
                            source.pos[i] = source.pos[i].floor();
                        }
                    }
                }
                Context::Anchored(anchor) => source.anchor = *anchor,
                Context::PositionedOver(map) => {
                    let world = source
                        .world_in(environment)
                        .ok_or_else(|| invalid_dimension(&source.level_key))?;
                    let [x, z] = [source.pos[0], source.pos[2]].map(|value| value.floor() as i32);
                    let chunk = loaded_chunk(world, [x, 0, z])?;
                    let height = world.dimension().build_range().len() as u32;
                    let top = chunk
                        .heightmap(map.name(), x, z, height)
                        .ok()
                        .flatten()
                        .ok_or_else(|| team::failure("That heightmap is unavailable"))?;
                    source.pos[1] = f64::from(top);
                    source.anchor = Anchor::Feet;
                }
                Context::Summon(id) => source.actor = Some(source.summon(environment, id)?),
                Context::Facing(Facing::Position(position)) => {
                    let point = position.resolve(
                        source.pos,
                        source.rotation,
                        source.eye_offset(environment),
                    );
                    source.rotation = look_at(source.anchored_in(environment), point);
                }
                Context::Check { unless, condition } => {
                    let outcome = if predicate {
                        source.condition_result(environment, condition, *unless)
                    } else {
                        source.check(environment, condition).map(|passed| (passed != *unless).then_some(1))
                    };
                    if predicate {
                        let value = outcome.as_ref().ok().copied().flatten();
                        count = count.saturating_add(value.unwrap_or_default());
                        for store in source.take_stores() {
                            store.write(environment, value);
                        }
                    }
                    if outcome?.is_none() {
                        if !predicate && next.len() >= run.fork_limit() {
                            return Err(limit());
                        }
                        continue;
                    }
                }
                _ => unreachable!(),
            }
            if !predicate && next.len() + 1 >= run.fork_limit() {
                return Err(limit());
            }
            next.push(source);
        }
        current = next;
    }
    Ok((current, count))
}

pub(in crate::play) fn console_teleport(
    environment: Environment<'_>,
    source: &Source,
    request: Teleport,
) -> io::Result<String> {
    let world = source
        .world_in(environment)
        .ok_or_else(|| io::Error::other("Command dimension is not mounted"))?;
    let roster = environment.roster;
    let recipients = match request.target {
        Some(raw) => source.select_in(environment, &raw, false),
        None if source.actor.is_some() => source.actor.iter().cloned().collect(),
        None => {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "An entity is required to run this command here",
            ));
        }
    };
    if recipients.is_empty() {
        return mailbox::missing_entity().console();
    }
    let (label, level, key, pos, angles, focus) = match request.destination {
        TeleportDestination::Entity(raw) => {
            let Some(target) = source.one(environment, &raw) else {
                return mailbox::missing_entity().console();
            };
            let angles = source.rotation_of(environment, &target);
            (
                target.player,
                target.dimension,
                roster.entities().dimension_key(target.actor.id).unwrap_or_else(|| Arc::from(target.dimension.id())),
                target.actor.pos,
                Some(angles),
                None,
            )
        }
        TeleportDestination::Position(pos, angles, facing) => {
            let focus = if let Some(facing) = facing {
                let Some(point) = source.point(environment, &facing) else {
                    return mailbox::missing_entity().console();
                };
                Some(point)
            } else {
                None
            };
            (
                None,
                source.level,
                source.level_key.clone(),
                pos.resolve(source.pos, source.rotation, source.eye_offset(environment)),
                angles.map(|a| a.resolve(source.rotation)),
                focus,
            )
        }
    };
    if !allowed(pos) {
        return Err(io::Error::other("Invalid position for teleport"));
    }
    if world.live.on_tick_owner() {
        return Err(io::Error::other(
            "cannot wait for a teleport on a tick owner",
        ));
    }
    let mut replies = Vec::new();
    let mut pending = Vec::new();
    let mut failure = None;
    for target in recipients {
        let Some(owner) = target.world(environment.worlds, world) else {
            continue;
        };
        let Some(current) = target.rotation(owner, roster) else {
            continue;
        };
        let rotation = normalize(focus.map_or_else(
            || angles.unwrap_or(current),
            |point| {
                let mut from = pos;
                if source.anchor == Anchor::Eyes {
                    from[1] += environment.eye_height(&target);
                }
                look_at(from, point)
            },
        ));
        if let Some(name) = target.player {
            pending.push(mailbox::target(
                roster,
                &name,
                Action::Teleport(label.clone(), key.clone(), PlayerLocation { pos, rotation }),
            ));
        } else if owner.access().plugin_entity_teleport_async(
            target.actor.id,
            target.actor.uuid,
            level,
            crate::auxiliary::EntityPose {
                pos,
                rotation,
                ..Default::default()
            },
            |_| {},
        ) {
            replies.push(format!(
                "Teleported {} to {}, {}, {}",
                target.label().1,
                pos[0],
                pos[1],
                pos[2]
            ));
        }
    }
    // Submit every target before waiting for any connection to acknowledge.
    for request in pending {
        match request
            .map_or_else(|reply| reply, mailbox::Pending::wait)
            .console()
        {
            Ok(text) => replies.push(text),
            Err(error) => failure = Some(error),
        }
    }
    if replies.is_empty() {
        return Err(failure.unwrap_or_else(|| io::Error::other("Could not teleport any targets")));
    }
    Ok(replies.join("\n"))
}

pub(super) fn teleport(
    player: &mut Player,
    session: &mut Session<'_>,
    source: &Source,
    request: Teleport,
) -> io::Result<()> {
    let recipients = request.target.as_deref().map_or_else(
        || source.actor.iter().cloned().collect(),
        |target| source.select(session, target, false),
    );
    if recipients.is_empty() {
        return session.command_reply(mailbox::missing_entity());
    }
    let destination = match &request.destination {
        TeleportDestination::Entity(raw) => {
            let Some(target) = source.one((&*session).into(), raw) else {
                return session.command_reply(mailbox::missing_entity());
            };
            (
                target.player.clone(),
                target.dimension,
                session.slot.roster.entities().dimension_key(target.actor.id)
                    .unwrap_or_else(|| Arc::from(target.dimension.id())),
                target.actor.pos,
                Some(source.rotation_of((&*session).into(), &target)),
                None,
            )
        }
        TeleportDestination::Position(pos, rotation, facing) => {
            let point = pos.resolve(
                source.pos,
                source.rotation,
                source.eye_offset((&*session).into()),
            );
            let focus = if let Some(facing) = facing {
                let Some(focus) = source.point((&*session).into(), facing) else {
                    return session.command_reply(mailbox::missing_entity());
                };
                Some(focus)
            } else {
                None
            };
            (
                None,
                source.level,
                source.level_key.clone(),
                point,
                rotation.as_ref().map(|r| r.resolve(source.rotation)),
                focus,
            )
        }
    };
    let (label, level, key, pos, rotation, focus) = destination;
    if !allowed(pos) {
        return session.command_reply(argument_error(
            "commands.teleport.invalidPosition",
            vec![],
            "Invalid position for teleport".into(),
        ));
    }
    let mut accepted = 0;
    for target in recipients {
        let to = PlayerLocation {
            pos,
            rotation: normalize(if let Some(focus) = focus {
                let mut from = pos;
                if source.anchor == Anchor::Eyes {
                    from[1] += eye_height(session, &target);
                }
                look_at(from, focus)
            } else {
                rotation.unwrap_or_else(|| source.rotation_of((&*session).into(), &target))
            }),
        };
        if let Some(name) = target.player {
            if session
                .slot
                .roster
                .selector_state(target.actor.id, target.actor.uuid)
                .is_none()
            {
                continue;
            }
            player.target_command(session, &name, Action::Teleport(label.clone(), key.clone(), to))?;
            accepted += 1;
        } else if let Some(world) = session.resolve_world(target.dimension.id())
            && world.access().plugin_entity_teleport_async(
                target.actor.id,
                target.actor.uuid,
                level,
                crate::auxiliary::EntityPose {
                    pos,
                    rotation: to.rotation,
                    ..Default::default()
                },
                |_| {},
            )
        {
            accepted += 1;
        }
    }
    if accepted == 0 {
        return session.command_reply(team::failure("Could not teleport any targets"));
    }
    session.command_result = Some(accepted);
    Ok(())
}

pub(super) fn is_fork(context: &Context) -> bool {
    matches!(
        context,
        Context::As(_)
            | Context::At(_)
            | Context::PositionedAs(_)
            | Context::RotatedAs(_)
            | Context::Facing(Facing::Entity(..))
            | Context::On(_)
            | Context::Check { .. }
    )
}

/// Resolve self references in the commands that take a legacy player name.
pub(in crate::play) fn bind_actor(
    mut command: Command,
    source: &Source,
    environment: Environment<'_>,
    connection: Option<i32>,
) -> Result<Command, Reply> {
    use crate::commands::{ScoreboardCommand, TeamCommand, item};
    if source.id() == connection {
        return Ok(command);
    }
    let entity = |selector: &mut Selector| -> Result<(), Reply> {
        if matches!(selector, Selector::SelfPlayer) || selector.current_only() {
            let selected = source.select_arg_in(environment, selector, false);
            let target = selected.first().ok_or_else(mailbox::missing_entity)?;
            *selector = Selector::Uuid(target.actor.uuid);
        }
        Ok(())
    };
    let block_or_entity = |target: &mut item::Target| -> Result<(), Reply> {
        if let item::Target::Entity(selector) = target {
            entity(selector)?;
        }
        Ok(())
    };
    let bind = |name: &mut String| -> Result<(), Reply> {
        if name == "@s" {
            *name = source
                .name()
                .ok_or_else(mailbox::missing_player)?
                .to_owned();
        }
        Ok(())
    };
    let optional = |name: &mut Option<String>| -> Result<(), Reply> {
        if let Some(name) = name {
            bind(name)?;
        } else {
            *name = Some(
                source
                    .name()
                    .ok_or_else(mailbox::missing_player)?
                    .to_owned(),
            );
        }
        Ok(())
    };
    match &mut command {
        Command::EntityTag(request) => entity(&mut request.targets)?,
        Command::Attribute(request) => entity(&mut request.target)?,
        Command::Item(request) => {
            block_or_entity(&mut request.target)?;
            if let item::Source::From(target, ..) = &mut request.source {
                block_or_entity(target)?;
            }
        }
        Command::GameModeTargets(_, target) => entity(&mut target.0)?,
        Command::RegionBar { target, .. } | Command::Team(TeamCommand::Join(_, target)) => {
            optional(target)?
        }
        Command::Team(TeamCommand::Leave(target)) => bind(target)?,
        Command::Scoreboard(action) => {
            let holder = |name: &mut String| -> Result<(), Reply> {
                if name == "@s" {
                    let actor = source.actor.as_ref().ok_or_else(mailbox::missing_entity)?;
                    *name = actor
                        .player
                        .clone()
                        .unwrap_or_else(|| crate::play::operators::format_uuid(actor.actor.uuid));
                }
                Ok(())
            };
            match action {
                ScoreboardCommand::ListPlayers(Some(name))
                | ScoreboardCommand::Get(name, _)
                | ScoreboardCommand::Set(name, ..)
                | ScoreboardCommand::AddScore(name, ..)
                | ScoreboardCommand::RemoveScore(name, ..)
                | ScoreboardCommand::Reset(name, _)
                | ScoreboardCommand::Enable(name, _) => holder(name)?,
                ScoreboardCommand::Operation(left, _, _, right, _) => {
                    holder(left)?;
                    holder(right)?;
                }
                _ => {}
            }
        }
        Command::GameMode(mode) => {
            let name = source
                .name()
                .ok_or_else(mailbox::missing_player)?
                .to_owned();
            return Ok(Command::GameModeTargets(
                *mode,
                Box::new(crate::commands::PlayerSelector(Selector::Player(name))),
            ));
        }
        _ => {}
    }
    Ok(command)
}

#[test]
fn facing_uses_minecraft_yaw_and_pitch() {
    assert_eq!(look_at([0.; 3], [0., 0., 10.]), [0., 0.]);
    assert_eq!(look_at([0.; 3], [10., 0., 0.]), [-90., 0.]);
    assert_eq!(look_at([0.; 3], [0., -10., 0.])[1], 90.);
    assert_eq!(look_at([0.; 3], [0., 10., 0.])[1], -90.);
    assert_eq!(normalize([450., 135.]), [90., 90.]);
}

#[test]
fn fork_detection_includes_filters_and_entity_facing() {
    assert!(is_fork(&Context::As("@a".into())));
    assert!(is_fork(&Context::At("@e[type=pig]".into())));
    assert!(is_fork(&Context::Facing(Facing::Entity(
        "@a".into(),
        Anchor::Eyes
    ))));
    assert!(is_fork(&Context::Check {
        unless: true,
        condition: Condition::Dimension("minecraft:the_nether".into()),
    }));
    assert!(!is_fork(&Context::Anchored(Anchor::Eyes)));
    assert!(!is_fork(&Context::Align([true, false, true])));
}

#[test]
fn execute_summon_redirects_to_each_new_entity_at_the_command_position() -> io::Result<()> {
    super::with_command_players(
        |_| Ok(()),
        |server, player, session, _, _| {
            let world = session.world;
            let roster = &session.slot.roster;
            let pos = player.pose.pos;
            let worlds = session.worlds.unwrap();
            let select = |selector| targets::console(worlds, world, roster, pos, selector, false);
            server.world_command(r#"summon pig ~ ~ ~ {Tags:["original"]}"#)?;
            let existing = select("@e[type=pig,tag=original]");
            assert_eq!(existing.len(), 1);

            super::dispatch_test_command(
                player,
                session,
                "execute as @a positioned ~1 ~ ~ summon minecraft:pig run tag @s[type=pig] add created",
            )?;
            let created = select("@e[type=pig,tag=created]");
            assert_eq!(created.len(), 2);
            assert!(created.iter().all(|target| {
                target.actor.id != existing[0].actor.id
                    && target.actor.uuid != existing[0].actor.uuid
                    && (target.actor.pos[0] - (pos[0] + 1.)).abs() < 0.5
            }));
            assert_ne!(created[0].actor.uuid, created[1].actor.uuid);

            server.world_command(
                "execute summon minecraft:armor_stand run tag @s add console_created",
            )?;
            assert_eq!(select("@e[type=armor_stand,tag=console_created]").len(), 1);
            server.world_command("execute summon marker if entity @s[type=marker]")?;
            Ok(())
        },
    )
}
