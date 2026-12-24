//! Boat, raft and minecart owner groups. All share the VehicleEntity
//! damage fields, seat lifetime and tracker. The rail and water motion
//! models and item placement paths are independent.
use super::*;
use crate::drops::motion::Blocks;
use crate::mobs::Seat;
use crate::player_data::Item;
use crate::registry::CollisionBox;

mod boarding;
mod bubbles;
mod cart;
#[cfg(test)]
mod cart_tests;
mod charge;
mod chest;
mod collisions;
pub(super) mod command_cart;
pub(super) mod spawner_cart;
pub(in crate::play) use command_cart::{CartCommand, CommandMetadata};
mod damage;
mod dispense;
mod engine;
mod environment;
mod motion;
mod moving;
mod passengers;
mod placement;

const WIDTH: f64 = 1.375;
const HEIGHT: f64 = 0.5625;
const KINDS: [&str; 22] = [
    "minecraft:acacia_boat",
    "minecraft:bamboo_raft",
    "minecraft:birch_boat",
    "minecraft:cherry_boat",
    "minecraft:dark_oak_boat",
    "minecraft:jungle_boat",
    "minecraft:mangrove_boat",
    "minecraft:oak_boat",
    "minecraft:pale_oak_boat",
    "minecraft:poplar_boat",
    "minecraft:spruce_boat",
    "minecraft:acacia_chest_boat",
    "minecraft:bamboo_chest_raft",
    "minecraft:birch_chest_boat",
    "minecraft:cherry_chest_boat",
    "minecraft:dark_oak_chest_boat",
    "minecraft:jungle_chest_boat",
    "minecraft:mangrove_chest_boat",
    "minecraft:oak_chest_boat",
    "minecraft:pale_oak_chest_boat",
    "minecraft:poplar_chest_boat",
    "minecraft:spruce_chest_boat",
];

#[derive(Clone, Debug)]
pub(in crate::play) struct Boat {
    pub id: i32,
    pub uuid: [u8; 16],
    pub kind: &'static str,
    pub name: Option<Arc<str>>,
    pub(super) name_component: Option<(String, crate::nbt::Tag)>,
    pub name_visible: bool,
    pub fire_ticks: i16,
    pub(super) invulnerable: bool,
    pub(super) no_gravity: bool,
    pub chest: Option<Arc<Vec<Option<Item>>>>,
    pub loot: Option<crate::loot::treasure::ChestRoll<String>>,
    pub(super) loot_refill: Option<(crate::loot::treasure::ChestRoll<String>, Arc<crate::nbt::Compound>)>,
    pub pose: EntityPose,
    pub ticks: i32,
    pub(super) persistent_data: crate::auxiliary::PersistentData,
    pub(super) scoreboard_tags: crate::auxiliary::EntityTags,
    pub(super) portal_cooldown: i32,
    pub hurt_time: i32,
    pub hurt_dir: i32,
    pub damage: f32,
    pub paddles: [bool; 2],
    pub bubble_time: i32,
    pub bubble_event: (u32, u8),
    pub flipped: bool,
    pub(super) java_has_ticked: Option<bool>,
    pub display: Option<Arc<crate::chunk::BlockState>>,
    pub display_offset: i32,
    pub(super) display_tag: Option<Arc<crate::nbt::Tag>>,
    pub leash: Option<crate::mobs::Leash>,
    pub activations: u32,
    pub enabled: bool,
    pub(super) occupant: Option<Box<(i32, crate::play::HitMob)>>,
    rear_occupant: Option<Box<(i32, crate::play::HitMob)>>,
    engine: Option<Box<engine::Engine>>,
    charge: Option<Box<charge::Charge>>,
    command_cart: Option<Arc<Mutex<command_cart::CommandCart>>>,
    spawner_cart: Option<Box<spawner_cart::SpawnerCart>>,
    pub spawner_resets: u32,
    seats: Vec<std::sync::Weak<Seat>>,
    submerged: u8,
    turn: f32,
    last_y: f64,
    cart_fall_distance: f64,
    status: Option<motion::Status>,
    stroke: [f32; 2],
    pub(super) java_nbt: store::JavaNbt,
}

impl Boat {
    pub(in crate::play::world::mobs) fn reload_command_data(
        &mut self,
        fields: &crate::nbt::Compound,
        registry: &RegistrySnapshot,
    ) -> io::Result<()> {
        let mut loaded = Self::from_record(self.id, fields, true)?;
        for item in loaded.chest.iter().flat_map(|slots| slots.iter().flatten()) {
            crate::menu::metadata(registry, item)?;
        }
        loaded.resolve_display(registry)?;
        self.pose = loaded.pose;
        self.name = loaded.name;
        self.name_component = loaded.name_component;
        self.name_visible = loaded.name_visible;
        self.fire_ticks = loaded.fire_ticks;
        self.invulnerable = loaded.invulnerable;
        self.chest = loaded.chest;
        self.loot = loaded.loot;
        self.loot_refill = loaded.loot_refill;
        self.ticks = loaded.ticks;
        self.persistent_data = loaded.persistent_data;
        self.scoreboard_tags = loaded.scoreboard_tags;
        self.portal_cooldown = loaded.portal_cooldown;
        self.flipped = loaded.flipped;
        self.java_has_ticked = loaded.java_has_ticked;
        self.display = loaded.display;
        self.display_offset = loaded.display_offset;
        self.display_tag = loaded.display_tag;
        self.leash = loaded.leash;
        self.enabled = loaded.enabled;
        self.engine = loaded.engine;
        self.charge = loaded.charge;
        self.command_cart = loaded.command_cart;
        self.spawner_cart = loaded.spawner_cart;
        let rider = self.java_nbt.rider;
        self.java_nbt = Default::default();
        self.java_nbt = store::JavaNbt::retain(fields, self.saved_vehicle()?, false);
        self.java_nbt.rider = rider;
        Ok(())
    }

    pub(in crate::play) fn name_tag(&self) -> Option<crate::nbt::Tag> {
        super::plugin_entities::name_tag(self.name.as_deref(), &self.name_component)
    }

    pub(super) fn set_name_tag(&mut self, tag: &crate::nbt::Tag) -> io::Result<()> {
        let (plain, tag) = super::plugin_entities::decode_custom_name(tag)?;
        self.name = Some(Arc::from(plain.as_str()));
        self.name_component = Some((plain, tag));
        Ok(())
    }

    pub(in crate::play) fn default_offset(kind: &str) -> i32 {
        match kind {
            Self::CHEST_CART => 8,
            Self::HOPPER_CART => 1,
            _ => 6,
        }
    }

    pub(super) fn read_name(tag: Option<&crate::nbt::Tag>) -> io::Result<Option<Arc<str>>> {
        match tag {
            None => Ok(None),
            Some(crate::nbt::Tag::String(name)) if crate::anvil::valid_name(name) => {
                Ok(Some(name.to_string_lossy().into()))
            }
            _ => Err(invalid("unsupported vehicle name")),
        }
    }

    /// Only transfer components we can restore on VehicleEntity.destroy.
    pub(in crate::play::world) fn item_name(item: &Item) -> io::Result<Option<Arc<str>>> {
        let name = item.components().get(crate::anvil::CUSTOM_NAME);
        if item.components().iter().any(|(key, _)| {
            *key != crate::anvil::CUSTOM_NAME
                && !crate::consumption::custom::use_only(&key.to_string_lossy())
        }) {
            return Err(invalid("unsupported vehicle components"));
        }
        Self::read_name(name)
    }

    pub fn for_item(id: &str) -> Option<&'static str> {
        KINDS.into_iter().find(|&kind| kind == id)
    }

    pub fn new(id: i32, uuid: [u8; 16], kind: &'static str, pose: EntityPose) -> Self {
        Self {
            id,
            uuid,
            kind,
            name: None,
            name_component: None,
            name_visible: false,
            fire_ticks: 0,
            invulnerable: false,
            no_gravity: false,
            chest: Self::container_size(kind).map(|n| Arc::new(vec![None; n])),
            loot: None,
            loot_refill: None,
            pose,
            ticks: 0,
            persistent_data: Default::default(),
            scoreboard_tags: Default::default(),
            portal_cooldown: 0,
            hurt_time: 0,
            hurt_dir: 1,
            damage: 0.,
            paddles: [false; 2],
            bubble_time: 0,
            bubble_event: (0, 0),
            flipped: false,
            java_has_ticked: None,
            display: None,
            display_tag: None,
            display_offset: Self::default_offset(kind),
            leash: None,
            activations: 0,
            enabled: true,
            engine: (kind == Self::FURNACE_CART).then(Default::default),
            charge: (kind == Self::TNT_CART).then(Default::default),
            command_cart: (kind == Self::COMMAND_CART).then(Default::default),
            spawner_cart: (kind == Self::SPAWNER_CART).then(Default::default),
            spawner_resets: 0,
            occupant: None,
            rear_occupant: None,
            seats: Vec::new(),
            submerged: 0,
            turn: 0.,
            last_y: 0.,
            cart_fall_distance: 0.,
            status: None,
            stroke: [0.; 2],
            java_nbt: Default::default(),
        }
    }

    pub(super) fn in_level(&self, id: i32, pose: EntityPose) -> Self {
        // Restore only persisted vehicle state. Cached water height,
        // paddles, passenger leases and the previous rail belong to origin.
        let mut boat = Self::new(id, self.uuid, self.kind, pose);
        boat.java_nbt = self.java_nbt.clone();
        boat.name = self.name.clone();
        boat.name_component = self.name_component.clone();
        boat.name_visible = self.name_visible;
        boat.fire_ticks = self.fire_ticks;
        boat.invulnerable = self.invulnerable;
        boat.scoreboard_tags = self.scoreboard_tags.clone();
        boat.persistent_data = self.persistent_data.clone();
        boat.portal_cooldown = self.portal_cooldown;
        boat.ticks = self.ticks;
        boat.engine = self.engine.clone();
        boat.charge = self.charge.clone();
        boat.command_cart = self.command_cart.clone();
        boat.spawner_cart = self.spawner_cart.clone();
        boat.flipped = self.flipped;
        boat.java_has_ticked = self.java_has_ticked;
        boat.display = self.display.clone();
        boat.display_tag = self.display_tag.clone();
        boat.display_offset = self.display_offset;
        // Parking can outlive the player's connection or the transient
        // fence knot. Re-resolve by stable identity on the next live tick.
        boat.leash = self.leash.map(|link| crate::mobs::Leash {
            post: link.post,
            ..crate::mobs::Leash::new(link.uuid, None)
        });
        boat.enabled = self.enabled;
        boat.chest = self.chest.clone();
        boat.loot = self.loot.clone();
        boat.loot_refill = self.loot_refill.clone();
        boat
    }

    fn occupied(&self) -> bool {
        self.mob_seats().next().is_some() || !self.seats.is_empty()
    }

    pub(super) fn mob_capacity(&self) -> usize {
        if self.kind == Self::CART || self.chest.is_some() && !self.is_cart() {
            1
        } else if self.is_cart() {
            0
        } else {
            2
        }
    }

    pub(super) fn remove_mob_seat(&mut self, rider: i32) {
        if self.occupant.as_deref().is_some_and(|(id, _)| *id == rider) {
            self.occupant = self.rear_occupant.take();
        } else if self
            .rear_occupant
            .as_deref()
            .is_some_and(|(id, _)| *id == rider)
        {
            self.rear_occupant = None;
        }
    }

    pub(super) fn copy_mob_seats(&mut self, other: Self) {
        self.occupant = other.occupant;
        self.rear_occupant = other.rear_occupant;
    }

    pub(super) fn mob_seats(&self) -> impl Iterator<Item = &(i32, crate::play::HitMob)> {
        self.occupant
            .as_deref()
            .into_iter()
            .chain(self.rear_occupant.as_deref())
    }

    fn occupant_snapshot(&self) -> Option<crate::play::HitMob> {
        self.occupant.as_deref().map(|(_, m)| m.clone())
    }

    pub fn passengers(&self) -> Vec<i32> {
        self.driver_seats()
            .map(|rider| rider.player)
            .chain(self.mob_seats().map(|(id, _)| *id))
            .collect()
    }

    pub fn bounds([x, y, z]: [f64; 3]) -> CollisionBox {
        CollisionBox {
            min: [x - WIDTH * 0.5, y, z - WIDTH * 0.5],
            max: [x + WIDTH * 0.5, y + HEIGHT, z + WIDTH * 0.5],
        }
    }

    pub fn body(&self) -> CollisionBox {
        if self.is_cart() {
            let [x, y, z] = self.pose.pos;
            let half = f64::from(0.98f32) * 0.5;
            return CollisionBox {
                min: [x - half, y, z - half],
                max: [x + half, y + f64::from(0.7f32), z + half],
            };
        }
        Self::bounds(self.pose.pos)
    }
}

pub(super) type Terrain = HashMap<ChunkPos, Arc<ChunkData>>;

fn terrain(sim: &Simulation, chunks: &Chunks, live: &TickWorld) -> Terrain {
    chunks
        .iter()
        .filter(|(key, loaded)| live.owns(**key) && sim.gameplay_editable(loaded))
        .map(|(&key, entry)| (key, entry.chunk.read().unwrap().clone()))
        .collect()
}

pub(super) fn loaded(terrain: &Terrain, area: CollisionBox) -> bool {
    let [x0, _, z0] = area.min.map(|v| v.floor() as i32 >> 4);
    let [x1, _, z1] = area.max.map(|v| (v.ceil() as i32 - 1) >> 4);
    (x0..=x1).all(|x| (z0..=z1).all(|z| terrain.contains_key(&ChunkPos::new(x, z))))
}

pub(super) fn blocks<'a>(
    registry: &'a RegistrySnapshot,
    terrain: &'a Terrain,
) -> Blocks<'a, impl Fn(i32, i32, i32) -> Option<u32> + 'a> {
    Blocks {
        registry,
        block: move |x: i32, y: i32, z: i32| {
            let chunk = terrain.get(&ChunkPos::new(x >> 4, z >> 4))?;
            registry.block_id(chunk.block(x, y, z)?)
        },
    }
}

impl Simulation {
    fn nearby_boats<'a>(&self, area: impl Into<TrackingView<'a>>) -> Vec<Boat> {
        let view = area.into();
        let boats = self.boats.lock().unwrap();
        if boats.is_empty() {
            return Vec::new();
        }
        view.grid()
            .filter_map(|pos| boats.get(&pos))
            .flatten()
            .cloned()
            .collect()
    }

    fn can_launch(
        &self,
        pose: EntityPose,
        player: i32,
        eye: [f64; 3],
        before: impl FnOnce() -> bool,
        terrain: &Terrain,
    ) -> io::Result<bool> {
        let pos = pose.chunk();
        let area = Boat::bounds(pose.pos);
        if !loaded(terrain, area) {
            return Ok(false);
        }
        let contains =
            |body: CollisionBox| (0..3).all(|i| body.min[i] <= eye[i] && eye[i] < body.max[i]);
        let players = self.players.mob_targets();
        let mobs = self.mob_snapshot(pos);
        let boats = self.nearby_boats(pos);
        let nearby = || {
            mobs.iter()
                .flat_map(|group| group.iter())
                .filter(|mob| mob.health > 0.)
                .map(|mob| mob.body(mob.pose.pos))
                .chain(boats.iter().map(Boat::body))
        };
        if players
            .iter()
            .any(|other| other.id != player && contains(other.body))
            || nearby().any(contains)
            || !before()
        {
            return Ok(false);
        }
        // BoatItem fires PlayerInteract before collision testing, then
        // EntityPlace only when a hull fits.
        Ok(blocks(&self.registry, terrain).obstacles(area)?.is_empty()
            && !players
                .iter()
                .any(|other| area.intersects_entity(&other.body))
            && !nearby().any(|other| area.intersects_entity(&other)))
    }

    /// Group publication is simultaneous across a chunk boundary. No
    /// terrain load or cross-owner dispatch occurs from a tick thread.
    pub(super) fn tick_boats(
        &self,
        chunks: &mut Chunks,
        live: &TickWorld,
        ground: &ground::Ground,
        flow: Option<&liquid::Simulation>,
        knots: &mut leads::Knots,
    ) -> io::Result<()> {
        if ground.in_place_java {
            self.position_java_decoration_riders(chunks, live);
        }
        let groups = {
            let boats = self.boats.lock().unwrap();
            chunks
                .entity_groups(live, &boats)
                .into_iter()
                .collect::<HashMap<_, _>>()
        };
        if groups.is_empty() {
            return Ok(());
        }
        // The resident map has the same write policy on native and
        // mounted levels. Donor copies additionally restrict vehicle motion.
        let shared = ground.in_place_java || !groups.keys().any(|key| chunks[key].copied);
        let kind = if shared {
            TerrainKind::Residents
        } else {
            TerrainKind::Gameplay
        };
        let terrain = chunks.take_terrain(kind, |key, loaded| {
            if shared {
                loaded.editable && ground.writable_entities(key)
            } else {
                self.gameplay_editable(loaded)
            }
        });
        let mut next: HashMap<ChunkPos, Vec<Boat>> = HashMap::new();
        let mut active = Vec::new();
        let mut departures = Vec::new();
        for (&key, group) in &groups {
            if !terrain.contains_key(&key) {
                next.entry(key).or_default().extend_from_slice(group);
                continue;
            }
            active.extend_from_slice(group);
        }
        active.sort_unstable_by_key(|boat| boat.id);
        let mut riders = passengers::Riders::nearby(self, &terrain, &active, live);
        let mut exposure = environment::Exposure::new(self, chunks, &terrain, ground);
        let (mut shapes, pushes) = chunks.moving_lids();
        self.vehicle_obstacles(&groups, &terrain, &mut shapes);
        let obstacles = moving::Hulls {
            groups: &groups,
            shapes: &shapes,
        };
        let mut leads = Vec::new();
        for boat in &mut active {
            if boat.leash.is_some() {
                let wet = matches!(
                    boat.status,
                    Some(
                        motion::Status::Flowing
                            | motion::Status::Surface(_)
                            | motion::Status::Under
                    )
                );
                self.boat_lead(chunks, ground, boat, &mut leads, knots, wet)?;
            }
            for &(strip, delta) in &pushes {
                if boat.body().intersects_entity(&strip) {
                    boat.push_shape(&self.registry, &terrain, &obstacles, delta)?;
                }
            }
        }
        let starts = self.tick_vehicles(
            live,
            &terrain,
            &obstacles,
            &mut active,
            &mut riders,
            &mut exposure,
        )?;
        let mut explosions = Vec::new();
        let mut spawners = spawner_cart::Tick::new(self, live, &terrain);
        for (mut vehicle, start) in active.into_iter().zip(starts) {
            let Some(start) = start else {
                self.boat_lead_drop(chunks, ground, &vehicle, &mut leads)?;
                continue;
            };
            if blocks(&self.registry, &terrain).slide_on_honey(vehicle.body(), &mut vehicle.pose)? {
                vehicle.cart_fall_distance = 0.;
                if let Some(charge) = &mut vehicle.charge {
                    charge.reset_fall();
                }
            }
            vehicle.publish_cart_landing(&self.registry, &terrain, &mut riders);
            if vehicle.charge.is_some()
                && !vehicle.tick_charge(self, chunks, live, &mut explosions)?
            {
                continue;
            }
            if let Some(state) = &mut vehicle.spawner_cart
                && spawners.step(state, vehicle.pose.pos)?
            {
                vehicle.spawner_resets = vehicle.spawner_resets.wrapping_add(1);
            }
            if let Some(request) = self.object_portal(&mut vehicle, start, chunks) {
                departures.push(request);
            }
            next.entry(vehicle.pose.chunk()).or_default().push(vehicle);
        }
        // The checkpoint observes both halves of each seat change together.
        let _rewards = self.rewards.read().unwrap();
        riders.publish(self);
        let mut boats = self.boats.lock().unwrap();
        for request in departures {
            if let Some(group) = next.get_mut(&request.origin()) {
                self.detach_vehicle(request, group, chunks, ground, &mut leads);
            }
        }
        for pos in groups.keys() {
            boats.remove(pos);
        }
        for (pos, group) in next {
            if !group.is_empty() {
                boats.entry(pos).or_default().extend(group);
            }
        }
        drop(boats);
        if !leads.is_empty() {
            ground.publish(leads);
        }
        let (cauldrons, feedback, contacts) = exposure.publish();
        drop(_rewards);
        // New carts belong in the rebuilt vehicle index and must tick next cycle.
        spawners.publish(ground);
        chunks.return_terrain(kind, terrain);
        for event in feedback {
            event.send(self, chunks);
        }
        cauldrons.publish(self, chunks)?;
        contacts.apply(self, chunks, ground, flow)?;
        for (center, blast) in explosions {
            farming::blast::explode(self, chunks, ground, flow, center, blast)?;
        }
        Ok(())
    }
}

impl World {
    pub(in crate::play) fn hull_obstacles(
        &self,
        center: ChunkPos,
        query: CollisionBox,
        obstacles: &mut Vec<CollisionBox>,
    ) {
        self.hull_obstacles_except(center, query, None, obstacles);
    }

    pub(in crate::play) fn hull_obstacles_except(
        &self,
        center: ChunkPos,
        query: CollisionBox,
        vehicle: Option<i32>,
        obstacles: &mut Vec<CollisionBox>,
    ) {
        let Some(sim) = self.mobs.get() else { return };
        let groups = sim.boats.lock().unwrap();
        if !groups.is_empty() {
            obstacles.extend(
                grid(center)
                    .filter_map(|key| groups.get(&key))
                    .flatten()
                    // Minecarts are pushable, not solid player obstacles.
                    .filter(|hull| !hull.is_cart() && Some(hull.id) != vehicle)
                    .map(Boat::body)
                    .filter(|body| body.intersects(&query)),
            );
        }
    }

    pub(in crate::play) fn boat_knots(
        &self,
        view: TrackingView<'_>,
    ) -> Vec<crate::play::LeashKnot> {
        let Some(sim) = self.mobs.get() else {
            return Vec::new();
        };
        let groups = sim.boats.lock().unwrap();
        if groups.is_empty() {
            return Vec::new();
        }
        view.grid()
            .filter_map(|key| groups.get(&key))
            .flatten()
            .filter_map(|b| b.leash.and_then(crate::mobs::Leash::knot))
            .collect()
    }

    pub(in crate::play) fn boat_snapshot<'a>(
        &self,
        area: impl Into<TrackingView<'a>>,
    ) -> Vec<Boat> {
        let view = area.into();
        self.mobs
            .get()
            .map_or_else(Vec::new, |sim| sim.nearby_boats(view))
    }

    #[allow(clippy::too_many_arguments)]
    fn place_boat(
        &self,
        view: &View,
        item: &Item,
        pose: EntityPose,
        slot: &roster::Slot,
        eye: [f64; 3],
        before: impl FnOnce(&Chunks) -> bool + Send + 'static,
        place: impl FnOnce(&Boat, &Chunks) -> bool + Send + 'static,
    ) -> io::Result<Option<i32>> {
        let Some(kind) = Boat::for_item(&item.id) else {
            return Ok(None);
        };
        let Ok(name) = Boat::item_name(item) else {
            return Ok(None);
        };
        let pos = pose.chunk();
        if self.copied() && !self.in_place_java()
            || self.ground.get().is_none()
            || !item
                .stack_size(1)
                .is_some_and(|max| (1..=max).contains(&item.count))
            || !game::allowed(pose.pos)
            || !visible(view.center, pos)
            || !self
                .dimension()
                .build_range()
                .contains(&(pose.pos[1].floor() as i32))
        {
            return Ok(None);
        }
        pose.validate()?;
        let player = slot.id;
        let profile = slot.profile_id;
        let simulation = self.mobs.clone();
        self.ground_call(view, Some(slot), move |ground, chunks, claim| {
            let Some(sim) = simulation.get() else {
                return claim.respond(None);
            };
            let Some(live) = sim.owner.upgrade().filter(|live| live.owns(pos)) else {
                return claim.respond(None);
            };
            let Some(loaded) = chunks
                .get(&pos)
                .filter(|l| sim.gameplay_editable(l) && ground.writable_entities(pos))
            else {
                return claim.respond(None);
            };
            if ground.in_place_java {
                ground.activate_java_entities(sim)?;
            }
            let snapshot = loaded.chunk.read().unwrap().clone();
            if !sim.can_launch(
                pose,
                player,
                eye,
                || before(chunks),
                &terrain(sim, chunks, &live),
            )? {
                return claim.respond(None);
            }
            let mut uuid = [0; 16];
            getrandom::fill(&mut uuid).map_err(io::Error::other)?;
            uuid[6] = (uuid[6] & 15) | 64;
            uuid[8] = (uuid[8] & 63) | 128;
            let id = sim.allocate()?;
            let mut boat = Boat::new(id, uuid, kind, pose);
            boat.name = name;
            if !place(&boat, chunks)
                || !Arc::ptr_eq(&snapshot, &loaded.chunk.read().unwrap())
                || sim.players.shot_player(player, &live) != Some(profile)
            {
                return claim.respond(None);
            }
            claim.commit(|| {
                sim.boats.lock().unwrap().entry(pos).or_default().push(boat);
                Ok(Some(id))
            })?;
            sim.vehicle_event(chunks, pose.pos, "minecraft:entity_place", player);
            Ok(())
        })
    }
}

impl Simulation {
    pub(super) fn vehicle_event(
        &self,
        chunks: &mut Chunks,
        at: [f64; 3],
        name: &'static str,
        player: i32,
    ) {
        if let Some(circuit) = self.circuit.upgrade()
            && let Some(power) = circuit.get()
        {
            power.game_event(chunks, at, name, (player > 0).then_some(player));
        }
    }
}
