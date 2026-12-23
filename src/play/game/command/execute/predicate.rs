use super::{Player, Reply, Session, Source, World, loaded_chunk, targets, team};
use crate::{
    chunk::ChunkData,
    chunk_wire::ChunkIds,
    components::{
        DataComponentGetter, DataComponentMap,
        predicates::{HolderSet, PredicateContext, RegistryContext},
    },
    loot::LootTables,
    loot_tables::LootWorld,
    nbt::{Compound, Tag},
    predicates::{
        entity::{EntityContext, EntityFlags, EntityView, EquipmentSlot, LivingEntityView},
        item::ItemView,
        values::MobEffectInstance,
        world::{BlockEntityView, BlockPos, Position, PropertyDomain, StateKind, WorldView},
    },
    random::XoroshiroRandomSource,
    registry::{BlockState, RegistrySnapshot},
};
use std::sync::Arc;

impl Source {
    pub(super) fn predicate(
        &self,
        environment: super::Environment<'_>,
        id: &str,
    ) -> Result<bool, Reply> {
        let world = self
            .world_in(environment)
            .ok_or_else(|| super::invalid_dimension(self.level.id()))?;
        let active = environment
            .worlds
            .and_then(|worlds| worlds.get(crate::level::BuiltinDimension::Overworld))
            .map_or(environment.world, |mounted| mounted.world.as_ref())
            .datapack_configuration()
            .ok();
        let registry = active
            .as_ref()
            .map_or(environment.registry, |pack| pack.registry.as_ref());
        let mut runtime = CommandWorld::new(world, registry, Some(environment.time));
        let actor = self
            .actor
            .as_ref()
            .map(|target| Actor::new(target, environment.roster, &runtime));
        runtime.actor_name = actor.as_ref().map(Actor::score_name);
        runtime.test(id, self.pos, actor.as_ref())
    }
}

#[expect(
    clippy::too_many_arguments,
    reason = "Command sources supply independent loot parameters"
)]
pub(in crate::play::game::command) fn command_loot(
    world: &World,
    roster: &super::Roster,
    time: Option<&crate::play::time::Time>,
    actor: Option<(&targets::Target, Option<&World>)>,
    table: &crate::commands::loot::Table,
    origin: Position,
    fishing: Option<([i32; 3], Option<&crate::player_data::Item>)>,
) -> Option<std::io::Result<Vec<crate::player_data::Item>>> {
    use crate::commands::loot::Table;
    let (tables, registry, overlay) = world.command_loot_data()?;
    if let Table::Named(id) = table
        && !tables
            .as_ref()
            .is_some_and(|tables| tables.contains_datapack_table(id))
    {
        return None;
    }
    let fallback = LootTables::default();
    let tables = tables.as_deref().unwrap_or(&fallback);
    let registry = registry.as_ref();
    let mut runtime = CommandWorld::new(world, registry, time);
    let actor = actor.map(|(target, level)| {
        let mut actor = Actor::new(target, roster, &runtime);
        if target.player.is_none()
            && let Some(level) = level
            && let Ok(data) = level.access_data(target.actor, |fields| Ok(fields.clone()))
        {
            actor.tags = crate::auxiliary::EntityTags::read(&data).names().to_vec();
            actor.data = Arc::new(data);
        }
        actor
    });
    runtime.actor_name = actor.as_ref().map(Actor::score_name);
    let actor = actor.as_ref().map(|entity| entity as &dyn EntityView);
    let roll = |origin, tool| match table {
        Table::Named(id) => {
            let mut seed = [0; 8];
            if let Err(error) = getrandom::fill(&mut seed) {
                return Some(Err(std::io::Error::other(error.to_string())));
            }
            let mut random = XoroshiroRandomSource::new(i64::from_ne_bytes(seed));
            tables.roll_command_datapack(id, &runtime, registry, &mut random, origin, actor, tool)
        }
        Table::Inline(inline) => Some(if world.staged_copy() {
            Err(crate::protocol::invalid("cannot roll copied world loot"))
        } else {
            tables.roll_inline_command(
                &inline.0,
                &overlay,
                &runtime,
                registry,
                origin,
                actor,
                tool,
                world.command_loot_random(),
            )
        }),
    };

    if let Some((pos, tool)) = fishing {
        if let Err(reply) = loaded_chunk(world, pos) {
            return Some(reply.console().map(|_| Vec::new()));
        }
        let origin = pos.map(|axis| f64::from(axis) + 0.5);
        let prototype = tool
            .map(|item| runtime.item_components(&item.id))
            .unwrap_or_default();
        let components =
            tool.map(|item| crate::components::SavedComponents::new(item.components(), &prototype));
        let tool = match tool.zip(components.as_ref()) {
            Some((item, components)) => ItemView {
                id: &item.id,
                count: i32::from(item.count),
                components,
            },
            None => ItemView::empty(),
        };
        roll(origin, Some(tool))
    } else {
        roll(origin, None)
    }
}

pub(super) fn legacy(
    world: &World,
    roster: &super::Roster,
    actor: Option<&super::Entity>,
    id: &str,
    origin: Position,
) -> Result<bool, Reply> {
    let config = world.datapack_configuration().ok();
    let registry = config
        .as_ref()
        .map(|pack| pack.registry.as_ref())
        .or(world.registry.as_deref())
        .ok_or_else(|| team::failure("Missing registry"))?;
    let time = world
        .time
        .as_ref()
        .ok_or_else(|| team::failure("Missing world clock"))?;
    let mut runtime = CommandWorld::new(world, registry, Some(time));
    let target = actor.and_then(|actor| {
        let player = roster
            .snapshots()
            .into_iter()
            .find(|player| player.name == actor.name)?;
        let mut selected = None;
        super::Selector::SelfPlayer.consider(
            &mut selected,
            origin,
            player.pos,
            player.id,
            player.uuid,
            "minecraft:player",
            Some(&player.name),
        );
        Some(targets::Target {
            actor: selected?,
            player: Some(player.name),
            dimension: player.dimension,
        })
    });
    let actor = target
        .as_ref()
        .map(|target| Actor::new(target, roster, &runtime));
    runtime.actor_name = actor.as_ref().map(Actor::score_name);
    runtime.test(id, origin, actor.as_ref())
}

pub(in crate::play::game) fn with_criterion_context<T>(
    player: &Player,
    session: &Session<'_>,
    run: impl FnOnce(&crate::triggers::TriggerContext<'_>) -> T,
) -> std::io::Result<T> {
    let active = session.world.datapack_configuration().ok();
    let registry = active
        .as_ref()
        .map_or(session.registry, |pack| pack.registry.as_ref());
    let mut world = CommandWorld::new(session.world, registry, Some(session.time));
    let name = session.slot.name.clone();
    let flags = player.metadata(&session.world.visual_settings()).flags;
    let details = player.details();
    let actor = Actor {
        kind: "minecraft:player",
        position: player.pose.pos,
        movement: player.velocity,
        fall_flying: player.gliding(),
        name: name.clone(),
        player: true,
        inventory: Some(crate::play::roster::PlayerDetails {
            inventory: Arc::new(details.inventory.clone()),
            selected: details.selected,
            vitals: details.vitals,
            max_health: details.max_health,
            experience: details.experience,
            xp_delay: details.xp_delay,
            sleep_ticks: details.sleep_ticks,
        }),
        effects: player.life.effects.clone(),
        stand_equipment: None,
        data: Arc::default(),
        game_tick: world
            .time
            .as_ref()
            .and_then(|t| t.game_time())
            .unwrap_or_default(),
        flags: EntityFlags {
            on_ground: player.pose.grounded,
            on_fire: flags & 1 != 0,
            crouching: flags & 2 != 0,
            sprinting: flags & 8 != 0,
            swimming: flags & 16 != 0,
            in_water: matches!(
                player.motion.liquid,
                Some(super::super::super::motion::Liquid::Water)
            ),
        },
        team: session
            .time
            .teams()
            .by_member(&name)
            .map(|team| team.name.clone()),
        tags: session
            .slot
            .roster
            .entities_for(session.world.dimension())
            .scoreboard_tags(session.slot.id)
            .unwrap_or_default(),
        components: DataComponentMap::default(),
    };
    world.actor_name = Some(name);
    let mut seed = [0; 8];
    getrandom::fill(&mut seed).map_err(std::io::Error::other)?;
    let mut random = XoroshiroRandomSource::new(i64::from_ne_bytes(seed));
    let fallback = LootTables::default();
    let tables = session.world.loot.as_deref().unwrap_or(&fallback);
    let overlay = session.world.access().datapacks();
    let components = CriterionTags {
        registry: &world.tags,
        overlay: &overlay,
    };
    tables.with_criterion_runtime(&world, &actor, &mut random, |loot| {
        run(&crate::triggers::TriggerContext {
            player: &actor,
            world: &world,
            components: &components,
            loot,
            disabled: session.triggers_disabled(),
        })
    })
}

struct CriterionTags<'a> {
    registry: &'a RegistryContext<'a>,
    overlay: &'a crate::datapack::DataPackOverlay,
}

impl PredicateContext for CriterionTags<'_> {
    fn in_tag(&self, registry: &str, tag: &str, value: &str) -> bool {
        if let Ok(Some(members)) = self.registry.registry.tag_ids(registry, tag) {
            return self
                .registry
                .registry
                .id(registry, value)
                .is_some_and(|id| members.contains(&id));
        }
        self.overlay
            .resolve_tag(registry, tag)
            .ok()
            .flatten()
            .is_some_and(|members| {
                crate::data_core::Identifier::parse(value).is_ok_and(|id| members.contains(&id))
            })
    }

    fn item_prototype(&self, item: &str) -> Option<&dyn DataComponentGetter> {
        self.registry.item_prototype(item)
    }

    fn potion_effects(&self, potion: &str) -> Option<&[crate::brewing::Effect]> {
        self.registry.potion_effects(potion)
    }
}

struct CommandWorld<'a> {
    world: &'a World,
    registry: &'a RegistrySnapshot,
    tags: RegistryContext<'a>,
    time: Option<crate::play::time::GameRuleAccess>,
    clocks: Option<crate::play::time::GameRuleAccess>,
    scores: Option<&'a crate::play::time::Time>,
    actor_name: Option<String>,
    location: Option<Location>,
}

impl<'a> CommandWorld<'a> {
    fn new(
        world: &'a World,
        registry: &'a RegistrySnapshot,
        scores: Option<&'a crate::play::time::Time>,
    ) -> Self {
        let scores = scores.or(world.time.as_ref());
        let local = world.time.as_ref().or(scores);
        Self {
            world,
            registry,
            tags: RegistryContext {
                registry,
                brewing: world.brewing().map(Arc::as_ref),
                prototypes: &|_| None,
            },
            time: local.map(|time| time.access(world)),
            clocks: (if world.shared_time { scores } else { local }).map(|time| time.access(world)),
            scores,
            actor_name: None,
            location: None,
        }
    }

    fn test(&self, id: &str, origin: Position, actor: Option<&Actor>) -> Result<bool, Reply> {
        let mut seed = [0; 8];
        getrandom::fill(&mut seed).map_err(|error| team::failure(error.to_string()))?;
        let mut random = XoroshiroRandomSource::new(i64::from_ne_bytes(seed));
        let fallback;
        let tables = match &self.world.loot {
            Some(tables) => tables.as_ref(),
            None => {
                fallback = LootTables::default()
                    .with_datapacks(&self.world.access().datapacks(), self.registry);
                &fallback
            }
        };
        tables
            .test_predicate(
                id,
                self,
                origin,
                actor.map(|actor| actor as &dyn EntityView),
                &mut random,
                crate::loot_tables::LootContextParamSets::COMMAND,
            )
            .map_err(|error| team::failure(error.to_string()))?
            .ok_or_else(|| team::failure(format!("Unknown predicate {id}")))
    }
}

impl targets::Target {
    pub(in crate::play::game::command) fn matches_predicates(
        &self,
        world: &World,
        roster: &super::Roster,
        time: Option<&crate::play::time::Time>,
        registry: &RegistrySnapshot,
        tables: &LootTables,
        tests: &[(bool, String)],
    ) -> bool {
        let mut runtime = CommandWorld::new(world, registry, time);
        let mut actor = Actor::new(self, roster, &runtime);
        let mob = self.player.is_none().then(|| world.selector_mob(self.actor)).flatten();
        if self.player.is_some() {
            actor.movement = roster
                .entities_for(self.dimension)
                .plugin_player_velocity(self.actor.id)
                .unwrap_or_default();
        } else if mob.is_none() {
            let Ok(data) = world.selector_data(self.actor) else {
                return false;
            };
            actor.tags = crate::auxiliary::EntityTags::read(&data).names().to_vec();
            actor.flags.on_ground = matches!(data.get("OnGround"), Some(Tag::Byte(1)));
            actor.flags.on_fire = matches!(data.get("Fire"), Some(Tag::Short(n)) if *n > 0);
            if let Some(Tag::List(motion)) = data.get("Motion")
                && let [Tag::Double(x), Tag::Double(y), Tag::Double(z)] = motion.as_slice()
            {
                actor.movement = [*x, *y, *z].map(f64::from_bits);
            }
            if actor.kind == "minecraft:armor_stand"
                && let Some(Tag::Compound(equipment)) = data.get("equipment")
            {
                actor.stand_equipment = Some(Box::new(
                    ["mainhand", "offhand", "feet", "legs", "chest", "head"].map(|key| {
                        match equipment.get(key) {
                            Some(Tag::Compound(item)) => crate::player_data::Item::parse(item).ok(),
                            _ => None,
                        }
                    }),
                ));
            }
            actor.data = Arc::new(data);
        }
        runtime.actor_name = Some(actor.score_name());
        let teams = time.map(|time| time.teams());
        let team = teams.as_ref().and_then(|teams| teams.by_member(&actor.name));
        if !actor.player {
            actor.team = team.map(|team| team.name.clone());
        }
        let mob_actor = mob.as_ref().map(|mob| {
            LootTables::selector_mob(mob, team.map(|t| t.name.as_str()))
        });
        let entity = mob_actor.as_ref().map_or(&actor as &dyn EntityView, |mob| mob);
        let mut seed = [0; 8];
        if getrandom::fill(&mut seed).is_err() {
            return false;
        }
        let mut random = XoroshiroRandomSource::new(i64::from_ne_bytes(seed));
        tests.iter().all(|(inverted, id)| {
            tables
                .test_predicate(
                    id,
                    &runtime,
                    entity.position(),
                    Some(entity),
                    &mut random,
                    crate::loot_tables::LootContextParamSets::SELECTOR,
                )
                .is_ok_and(|value| value.is_some_and(|passed| passed != *inverted))
        })
    }
}

struct Location {
    chunk: Arc<ChunkData>,
    pos: BlockPos,
    block: Option<u32>,
    biome: String,
    block_entity: Option<CommandBlockEntity>,
}

struct CommandBlockEntity {
    fields: Compound,
    components: DataComponentMap,
}

impl BlockEntityView for CommandBlockEntity {
    fn save_with_full_metadata(&self) -> Compound {
        self.fields.clone()
    }

    fn components(&self) -> &dyn DataComponentGetter {
        &self.components
    }
}

impl LootWorld for CommandWorld<'_> {
    fn entity_context(&self, origin: Option<Position>) -> EntityContext<'_> {
        EntityContext {
            world: self,
            components: &self.tags,
            origin,
        }
    }

    fn item_enabled(&self, id: &str) -> bool {
        id != "minecraft:air"
            && self
                .registry
                .id("minecraft:item", id)
                .and_then(|id| self.registry.item_metadata(id))
                .is_some_and(|item| item.enabled)
    }

    fn item_components(&self, id: &str) -> DataComponentMap {
        LootTables::item_components(self.registry, id)
    }

    fn smelt(&self, item: &crate::loot_tables::LootStack) -> Option<crate::loot_tables::LootStack> {
        let base = crate::player_data::Item::new(&item.id, 1).ok()?;
        let output = self
            .world
            .furnaces()?
            .recipe(crate::furnace::FurnaceKind::Furnace, &base)?
            .output;
        Some(crate::loot_tables::LootStack::new(
            output.id,
            i32::from(output.count),
        ))
    }

    fn weather(&self) -> (bool, bool) {
        self.time.as_ref().and_then(|t| t.weather()).map_or((false, false), |weather| {
            (weather.raining, weather.raining && weather.thundering)
        })
    }

    fn clock_ticks(&self, clock: &str) -> Option<i64> {
        Some(self.clocks.as_ref()?.clock(clock)?.total_ticks)
    }

    fn score_holder<'a>(&'a self, _: &'a dyn EntityView) -> Option<&'a str> {
        self.actor_name.as_deref()
    }

    fn score(&self, holder: &str, objective: &str) -> Option<i32> {
        self.scores?.objectives().score(holder, objective)
    }
}

impl WorldView for CommandWorld<'_> {
    fn snapshot_at(&self, pos @ [x, y, z]: BlockPos) -> Option<Box<dyn WorldView + '_>> {
        let chunk = loaded_chunk(self.world, pos).ok()?;
        let block = chunk
            .block(x, y, z)
            .and_then(|state| self.registry.block_id(state));
        let biome = chunk
            .biome(x, y, z)
            .map_or_else(String::new, |biome| biome.to_string_lossy());
        let block_entity =
            chunk
                .command_fields(pos, self.registry)
                .ok()
                .map(|fields| CommandBlockEntity {
                    fields,
                    components: DataComponentMap::default(),
                });
        Some(Box::new(Self {
            world: self.world,
            registry: self.registry,
            tags: RegistryContext { ..self.tags },
            time: self.time.clone(),
            clocks: self.clocks.clone(),
            scores: self.scores,
            actor_name: self.actor_name.clone(),
            location: Some(Location {
                chunk,
                pos,
                block,
                biome,
                block_entity,
            }),
        }))
    }

    fn advancement_dimension(&self) -> &str {
        self.world.dimension().id()
    }

    fn is_loaded(&self, pos: BlockPos) -> bool {
        self.location
            .as_ref()
            .is_some_and(|location| location.pos == pos)
    }

    fn block_state(&self, _: BlockPos) -> &BlockState {
        self.registry
            .block_state(
                self.location
                    .as_ref()
                    .and_then(|location| location.block)
                    .unwrap_or(0),
            )
            .expect("registry contains air")
    }

    fn fluid_state(&self, _: BlockPos) -> &BlockState {
        let fluid = self
            .location
            .as_ref()
            .and_then(|location| location.block)
            .and_then(|block| self.registry.block_metadata(block))
            .map_or(0, |meta| meta.fluid_state);
        self.registry
            .fluid_state(fluid)
            .expect("registry contains empty fluid")
    }

    fn block_entity(&self, _: BlockPos) -> Option<&dyn BlockEntityView> {
        Some(self.location.as_ref()?.block_entity.as_ref()?)
    }

    fn biome(&self, _: BlockPos) -> &str {
        self.location
            .as_ref()
            .map_or("", |location| &location.biome)
    }

    fn has_structure_piece(&self, point: BlockPos, structures: &HolderSet) -> bool {
        let Some(location) = &self.location else {
            return false;
        };
        let registry = "minecraft:worldgen/structure";
        let ids = match structures {
            HolderSet::Direct(ids) => ids.iter().map(String::as_str).collect::<Vec<_>>(),
            HolderSet::Tag(tag) => self
                .registry
                .tag_ids(registry, tag)
                .ok()
                .flatten()
                .into_iter()
                .flatten()
                .filter_map(|id| self.registry.name(registry, id))
                .collect(),
        };
        ids.into_iter().any(|id| {
            id == "minecraft:trial_chambers" && location.chunk.trial_piece_contains(point)
                || location.chunk.structure_references(id).iter().any(|key| {
                    self.world
                        .resident_column(crate::region::ChunkPos::from_packed(*key))
                        .and_then(|chunk| chunk.structure_start_boxes(id))
                        .is_some_and(|pieces| {
                            pieces.iter().any(|bounds| {
                                (0..3).all(|i| (bounds[i]..=bounds[i + 3]).contains(&point[i]))
                            })
                        })
                })
        })
    }

    fn is_smokey(&self, [x, y, z]: BlockPos) -> bool {
        let Some(location) = &self.location else {
            return false;
        };
        let post = crate::registry::CollisionBox {
            min: [0.375, 0., 0.375],
            max: [0.625, 1., 0.625],
        };
        let lit = |state: &crate::chunk::BlockState| {
            matches!(
                state.name().to_string_lossy().as_str(),
                "minecraft:campfire" | "minecraft:soul_campfire"
            ) && state.property("lit").is_none_or(|value| *value == "true")
        };
        for depth in 1..=5 {
            let Some(state) = location.chunk.block(x, y.saturating_sub(depth), z) else {
                return false;
            };
            if lit(state) {
                return true;
            }
            if self.registry.chunk_metadata(state).is_some_and(|metadata| {
                metadata
                    .collision
                    .iter()
                    .any(|shape| post.intersects(shape))
            }) {
                return location
                    .chunk
                    .block(x, y.saturating_sub(depth + 1), z)
                    .is_some_and(lit);
            }
        }
        false
    }

    fn raw_brightness(&self, [x, y, z]: BlockPos) -> i32 {
        self.location.as_ref().map_or(0, |location| {
            i32::from(
                location
                    .chunk
                    .block_light(x, y, z)
                    .unwrap_or(0)
                    .max(location.chunk.sky_light(x, y, z).unwrap_or(0)),
            )
        })
    }

    fn can_see_sky(&self, [x, y, z]: BlockPos) -> bool {
        self.location
            .as_ref()
            .is_some_and(|location| location.chunk.sky_light(x, y, z) == Some(15))
    }

    fn property_domain(
        &self,
        _: StateKind,
        state: &BlockState,
        name: &str,
    ) -> Option<PropertyDomain<'_>> {
        let (_, value) = state.properties.iter().find(|(key, _)| key == name)?;
        match value.as_str() {
            "true" | "false" => Some(PropertyDomain::Boolean),
            value if value.parse::<i32>().is_ok() => Some(PropertyDomain::Integer {
                min: i32::MIN,
                max: i32::MAX,
            }),
            _ => None,
        }
    }
}

struct Actor {
    kind: &'static str,
    position: Position,
    movement: Position,
    fall_flying: bool,
    name: String,
    player: bool,
    inventory: Option<crate::play::roster::PlayerDetails>,
    effects: crate::effects::ActiveEffects,
    stand_equipment: Option<Box<[Option<crate::player_data::Item>; 6]>>,
    game_tick: i64,
    flags: EntityFlags,
    team: Option<String>,
    tags: Vec<String>,
    data: Arc<Compound>,
    components: DataComponentMap,
}

impl Actor {
    fn new(target: &targets::Target, roster: &super::Roster, runtime: &CommandWorld<'_>) -> Self {
        let entities = roster.entities_for(target.dimension);
        let id = target.actor.id;
        let player = target.player.as_ref().and_then(|_| entities.state(id));
        let teams = runtime.scores.map(|scores| scores.teams());
        let team = target
            .player
            .as_deref()
            .and_then(|name| teams.as_ref()?.by_member(name))
            .map(|team| team.name.clone());
        Self {
            kind: target.actor.kind,
            position: target.actor.pos,
            movement: [0.; 3],
            fall_flying: false,
            name: target
                .player
                .clone()
                .unwrap_or_else(|| crate::play::operators::format_uuid(target.actor.uuid)),
            player: player.is_some(),
            inventory: entities.details(id),
            effects: entities.plugin_effects(id).unwrap_or_default(),
            stand_equipment: None,
            game_tick: runtime.time.as_ref().and_then(|t| t.game_time()).unwrap_or_default(),
            flags: player.map_or_else(EntityFlags::default, |player| EntityFlags {
                on_ground: player.grounded,
                on_fire: player.flags & 1 != 0,
                crouching: player.flags & 2 != 0,
                sprinting: player.flags & 8 != 0,
                swimming: player.flags & 16 != 0,
                in_water: false,
            }),
            team,
            tags: entities.scoreboard_tags(id).unwrap_or_default(),
            data: target
                .player
                .as_ref()
                .and_then(|_| entities.serialized_data(id))
                .unwrap_or_default(),
            components: DataComponentMap::default(),
        }
    }

    fn score_name(&self) -> String {
        self.name.clone()
    }

    fn item(&self, slot: usize) -> Option<&crate::player_data::Item> {
        self.inventory.as_ref()?.inventory.get(slot)?.as_ref()
    }
}

impl EntityView for Actor {
    fn entity_type(&self) -> &str {
        self.kind
    }
    fn position(&self) -> Position {
        self.position
    }
    fn components(&self) -> &dyn DataComponentGetter {
        &self.components
    }
    fn flags(&self) -> EntityFlags {
        self.flags
    }
    fn known_movement(&self) -> Position {
        self.movement
    }
    fn fall_distance(&self) -> f64 {
        match self.data.get("fall_distance") {
            Some(Tag::Double(bits)) => f64::from_bits(*bits),
            _ => self.inventory.as_ref().map_or(0., |details| details.vitals.fall_distance),
        }
    }
    fn tick_count(&self) -> i32 {
        match self.data.get("Spigot.ticksLived") {
            Some(Tag::Int(ticks)) => *ticks,
            _ => self.game_tick as i32,
        }
    }
    fn stepping_on(&self) -> BlockPos {
        let [x, y, z] = self.position();
        [x.floor() as i32, (y - 0.2).floor() as i32, z.floor() as i32]
    }
    fn movement_affected_by(&self) -> BlockPos {
        let [x, y, z] = self.position();
        [x.floor() as i32, (y - 0.5).floor() as i32, z.floor() as i32]
    }
    fn save_without_id(&self) -> Compound {
        (*self.data).clone()
    }
    fn selected_item_nbt(&self) -> Option<Tag> {
        Some(self.item(self.inventory.as_ref()?.selected)?.compound(None))
    }
    fn living(&self) -> Option<&dyn LivingEntityView> {
        (self.player || self.kind == "minecraft:armor_stand").then_some(self)
    }
    fn team(&self) -> Option<&str> {
        self.team.as_deref()
    }
    fn has_tag(&self, tag: &str) -> bool {
        self.tags.iter().any(|value| value == tag)
    }
}

impl LivingEntityView for Actor {
    fn effect(&self, id: &str) -> Option<MobEffectInstance> {
        let effect = self
            .effects
            .get(crate::effects::Kind::lookup(id)?)?
            .current();
        Some(MobEffectInstance {
            amplifier: i32::from(effect.amplifier),
            duration: effect.duration,
            ambient: effect.ambient,
            visible: effect.visible,
        })
    }

    fn equipment(&self, slot: EquipmentSlot) -> ItemView<'_> {
        if let Some(equipment) = &self.stand_equipment {
            let index = match slot {
                EquipmentSlot::Mainhand => 0,
                EquipmentSlot::Offhand => 1,
                EquipmentSlot::Feet => 2,
                EquipmentSlot::Legs => 3,
                EquipmentSlot::Chest => 4,
                EquipmentSlot::Head => 5,
                EquipmentSlot::Body => return ItemView::empty(),
            };
            return equipment[index].as_ref().map_or_else(|| ItemView::empty(), |item| ItemView {
                id: &item.id,
                count: i32::from(item.count),
                components: item.components(),
            });
        }
        let index = match slot {
            EquipmentSlot::Mainhand => self
                .inventory
                .as_ref()
                .map_or(0, |details| details.selected),
            EquipmentSlot::Offhand => 40,
            EquipmentSlot::Feet => 36,
            EquipmentSlot::Legs => 37,
            EquipmentSlot::Chest => 38,
            EquipmentSlot::Head => 39,
            EquipmentSlot::Body => return ItemView::empty(),
        };
        let Some(item) = self.item(index) else {
            return ItemView::empty();
        };
        ItemView {
            id: &item.id,
            count: i32::from(item.count),
            components: item.components(),
        }
    }

    fn is_fall_flying(&self) -> bool {
        self.fall_flying
    }
    fn is_baby(&self) -> bool {
        false
    }
}

#[test]
fn execute_predicates_follow_live_datapack_reload() -> std::io::Result<()> {
    use super::{super::functions, sources};
    use crate::{
        commands::{Command, CommandSet},
        datapack::tests::write_pack,
        play::{LocalServer, PlaySettings, transport::Transport},
        protocol::{Connection, Profile, online::AuthenticatedProfile},
        registry::VANILLA_SNAPSHOT,
    };
    use std::io::Cursor;

    let root = tempfile::tempdir()?;
    let tests = [
        (
            "example/predicate/check.json",
            r#"[
            {"type":"minecraft:entity_properties","entity":"this","predicate":{"minecraft:entity_type":"minecraft:player"}},
            {"type":"minecraft:location_check","predicate":{"dimension":"minecraft:overworld"}},
            {"type":"minecraft:time_check","clock":"minecraft:overworld","value":{"min":0}},
            {"type":"minecraft:weather_check","raining":false},
            {"type":"minecraft:all_of","terms":[
                {"type":"minecraft:int_value_check","value":2,"test":2},
                {"type":"minecraft:any_of","terms":[
                    {"type":"minecraft:random_chance","chance":0},
                    {"type":"minecraft:inverted","term":{"type":"minecraft:random_chance","chance":0}}
                ]}
            ]}
        ]"#,
        ),
        (
            "example/predicate/a.json",
            r#"{"condition":"minecraft:reference","name":"example:b"}"#,
        ),
        ("example/predicate/b.json", r#""example:a""#),
        (
            "example/loot_table/check.json",
            r#"{"pools":[{"rolls":1,"condition":{"condition":"minecraft:reference","name":"example:check"},"entries":[{"type":"minecraft:item","name":"minecraft:stone"}]}]}"#,
        ),
        (
            "example/loot_table/cycle.json",
            r#"{"pools":[{"rolls":1,"condition":{"condition":"minecraft:reference","name":"example:a"},"entries":[{"type":"minecraft:item","name":"minecraft:stone"}]}]}"#,
        ),
    ];
    write_pack(root.path(), "predicates", None, &tests)?;
    let base = Arc::new(RegistrySnapshot::load(VANILLA_SNAPSHOT)?);
    let settings = PlaySettings::default();
    let server = LocalServer::with_settings(root.path(), 0, base, settings.clone())?;
    {
        let world = &server.world;
        let registry = world.registry.as_deref().unwrap();
        let profile = AuthenticatedProfile {
            name: "PredicateTest".into(),
            id: Profile::offline("PredicateTest")?.id,
            properties: Vec::new(),
        };
        let slot = server.roster.reserve(world, &profile)?.unwrap();
        let (mut player, _) = super::Player::load(world, &profile, &settings, registry)?;
        player.pose.pos = [0.5, 64., 0.5];
        let (view, _) = world.watch(world.spawn().chunk())?;
        let mut conn = Connection::new(Transport::Memory(Cursor::default()));
        let session = Session::new(
            &mut conn,
            registry,
            world,
            &slot,
            &server.time,
            &settings,
            view,
        );
        let source = Source::player(&player, &session);
        let test = |input| {
            let Command::Execute(command) = CommandSet::all()
                .parse(input, source.pos, registry)
                .unwrap()
            else {
                panic!("expected an execute command");
            };
            let mut run = functions::Run::default();
            run.initialize(session.level_time.rules());
            let (sources, _) = sources(
                (&session).into(),
                source.clone(),
                &command.contexts,
                &mut run,
                true,
            )
            .unwrap_or_else(|reply| panic!("{:?}", reply.console()));
            !sources.is_empty()
        };
        assert!(test("execute if predicate example:check"));
        assert!(!test("execute unless predicate example:check"));
        assert!(!test("execute if predicate example:a"));
        assert!(test("execute unless predicate example:a"));
        assert_eq!(
            server.world_command("execute unless predicate example:check")?,
            "Test passed"
        );
        assert!(
            world
                .roll_datapack_loot("example:cycle")
                .unwrap()?
                .is_empty()
        );

        // Loot tables have no command actor. Referencing a separate true
        // condition also checks the same predicate lookup in that context.
        assert!(
            world
                .roll_datapack_loot("example:check")
                .unwrap()?
                .is_empty()
        );
        write_pack(
            root.path(),
            "predicates",
            None,
            &[(
                "example/predicate/check.json",
                r#"{"type":"minecraft:random_chance","chance":1}"#,
            )],
        )?;
        world.reload_datapacks(|_| Ok(None))?;
        assert!(test("execute if predicate example:check"));
        assert_eq!(
            server.world_command("execute if predicate example:check")?,
            "Test passed"
        );
        assert!(server
            .world_command("execute unless predicate example:check")
            .is_err());
        assert_eq!(
            world.roll_datapack_loot("example:check").unwrap()?[0].id,
            "minecraft:stone"
        );

        write_pack(
            root.path(),
            "predicates",
            None,
            &[(
                "example/predicate/check.json",
                r#"{"type":"minecraft:random_chance","chance":0}"#,
            )],
        )?;
        world.reload_datapacks(|_| Ok(None))?;
        assert!(!test("execute if predicate example:check"));
        assert!(test("execute unless predicate example:check"));
        assert!(
            world
                .roll_datapack_loot("example:check")
                .unwrap()?
                .is_empty()
        );
    }
    server.shutdown()
}

#[test]
fn native_selectors_evaluate_candidate_origin_inversion_and_live_predicates() -> std::io::Result<()> {
    use crate::datapack::tests::write_pack;
    use crate::play::{LocalServer, PlaySettings};

    let root = tempfile::tempdir()?;
    let predicate = "example/predicate/eligible.json";
    write_pack(
        root.path(),
        "selectors",
        None,
        &[(predicate, r#"[
            {"type":"minecraft:entity_properties","entity":"this","predicate":{"minecraft:entity_type":"minecraft:armor_stand"}},
            {"type":"minecraft:location_check","predicate":{"position":{"x":{"min":4,"max":5}}}}
        ]"#)],
    )?;
    let registry = Arc::new(RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?);
    let server = LocalServer::with_settings(root.path(), 0, registry, PlaySettings::default())?;
    let world = &server.world;
    let (_view, _) = world.watch(crate::region::ChunkPos::new(0, 0))?;
    server.world_command("summon armor_stand 4.5 100 4.5 {NoGravity:1b}")?;
    server.world_command("summon armor_stand 8.5 100 4.5 {NoGravity:1b}")?;
    let select = |raw| {
        targets::console(&server.worlds, world, &server.roster, [8.5, 100., 4.5], raw, false)
            .into_iter()
            .map(|t| t.actor.pos[0])
            .collect::<Vec<_>>()
    };
    assert_eq!(
        select("@n[type=armor_stand,predicate=example:eligible]"),
        [4.5],
    );
    assert_eq!(
        select("@e[type=armor_stand,predicate=!example:eligible]"),
        [8.5],
    );
    assert!(
        select("@e[type=armor_stand,predicate=example:eligible,predicate=!example:missing]")
            .is_empty(),
    );
    assert!(select("@e[type=armor_stand,predicate=example:missing]").is_empty());

    write_pack(
        root.path(),
        "selectors",
        None,
        &[(predicate, r#"{"type":"minecraft:random_chance","chance":0}"#)],
    )?;
    world.reload_datapacks(|_| Ok(None))?;
    assert!(select("@e[type=armor_stand,predicate=example:eligible]").is_empty());
    assert_eq!(select("@n[type=armor_stand,predicate=!example:eligible]"), [8.5]);
    Ok(())
}
