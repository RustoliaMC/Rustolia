use super::super::*;
use crate::auxiliary::{EntityPose, EntityRecord};
use crate::nbt::{Compound, Tag};
use crate::registry::CollisionBox;
use std::collections::{BTreeMap, HashSet};

mod residents;
pub(in crate::play::world::mobs) use residents::Resident;

type Uuid = [u8; 16];

enum Entity {
    Mob(Box<Mob>),
    Boat(Boat),
    Stand(ArmorStand),
    Display(Display),
    Frame(Frame),
    Painting(Painting),
    Resident(Box<Adoption>),
}

// Short-lived residents do not carry an NBT field in the runtime indexes.
// After publication retain just the UUID, assigned ID and NBT overlay on
// the owning dimension. An absent live ID means the entity has retired.
struct Adoption {
    pending: Option<Box<Resident>>,
    inactive: bool,
    id: i32,
    uuid: Uuid,
    pose: EntityPose,
    nbt: store::JavaNbt,
}

pub(in crate::play::world) struct JavaTree {
    entity: Entity,
    passengers: Vec<Self>,
}

impl Entity {
    fn pose(&self) -> EntityPose {
        match self {
            Self::Mob(mob) => mob.pose,
            Self::Boat(boat) => boat.pose,
            Self::Stand(stand) => stand.pose,
            Self::Display(display) => display.pose,
            Self::Frame(frame) => frame.pose(),
            Self::Painting(painting) => painting.pose,
            Self::Resident(actor) => actor.pose,
        }
    }

    fn save(&self) -> io::Result<Compound> {
        match self {
            Self::Mob(mob) => save_mob(mob),
            Self::Boat(boat) => boat.saved_vehicle(),
            Self::Stand(stand) => stand.save(),
            Self::Display(display) => Ok(display.save()),
            Self::Frame(frame) => frame.saved_frame(),
            Self::Painting(painting) => painting.record(),
            Self::Resident(actor) => {
                let mut fields = actor
                    .pending
                    .as_ref()
                    .ok_or_else(|| invalid("already published Java resident"))?
                    .save()?;
                actor.nbt.apply_resident(&mut fields);
                Ok(fields)
            }
        }
    }
}

fn save_mob(mob: &Mob) -> io::Result<Compound> {
    mob.pose.validate()?;
    if !(0..=i32::from(i16::MAX)).contains(&mob.hurt_ticks) {
        return Err(invalid("mob hurt time cannot be stored as an NBT short"));
    }
    Ok(mob.save_resident())
}

fn preserves(original: &Compound, saved: &Compound) -> bool {
    fn preserved_tag(original: &Tag, saved: &Tag) -> bool {
        match (original, saved) {
            (Tag::Compound(original), Tag::Compound(saved)) => preserves(original, saved),
            (Tag::List(original), Tag::List(saved)) => {
                original.len() == saved.len()
                    && original.iter().zip(saved).all(|(a, b)| preserved_tag(a, b))
            }
            _ => original == saved,
        }
    }

    original.iter().all(|(key, value)| {
        saved
            .get_utf16(key.as_utf16())
            .is_some_and(|saved| preserved_tag(value, saved))
    })
}

fn validate_cart_tree(tag: &Tag, seen: &mut HashSet<Uuid>, depth: usize) -> io::Result<()> {
    let Tag::List(seats) = tag else {
        return Err(invalid("invalid spawner cart riders"));
    };
    if depth >= 30 {
        return Err(invalid("spawner cart passenger depth exceeded"));
    }
    for seat in seats {
        let Tag::Compound(fields) = seat else {
            return Err(invalid("invalid cart passenger"));
        };
        let rider = EntityRecord::read(fields)?;
        if !seen.insert(rider.uuid) || seen.len() > 16_384 {
            return Err(invalid("invalid cart passenger identities"));
        }
        if let Some(children) = fields.get("Passengers") {
            validate_cart_tree(children, seen, depth + 1)?;
        }
    }
    Ok(())
}

impl JavaTree {
    pub(in crate::play::world) fn supports(name: &str) -> bool {
        Resident::supports(name)
            || Kind::from_id(name).is_some()
            || Boat::saved_kind(name).is_some()
            || displays::DisplayKind::from_id(name).is_some()
            || matches!(
                name,
                armor_stands::ID
                    | "minecraft:item_frame"
                    | "minecraft:glow_item_frame"
                    | "minecraft:painting"
            )
    }

    pub(in crate::play::world) fn load(
        fields: &Compound,
        registry: &RegistrySnapshot,
        painting_dimensions: &[[u8; 2]],
        dimension: crate::level::BuiltinDimension,
    ) -> io::Result<Self> {
        let record = EntityRecord::read(fields)?;
        if !Self::supports(&record.id) || registry.id("minecraft:entity_type", &record.id).is_none()
        {
            return Err(invalid("unsupported Java entity"));
        }
        let mut base = fields.clone();
        // Forced spawner-cart passenger trees may include entity types
        // without a seat model. Preserve those records as one unit.
        let seats = if record.id == Boat::SPAWNER_CART {
            if let Some(seats) = base.get("Passengers") {
                validate_cart_tree(seats, &mut HashSet::from([record.uuid]), 0)?;
            }
            None
        } else {
            base.remove("Passengers")
        };
        let id = 1; // Startup assigns runtime IDs before linking the seats.
        let entity = match record.id.as_str() {
            name if Resident::supports(name) => {
                let resident = Resident::load(&record, &base, registry, dimension)?;
                let projection = resident.save()?;
                Entity::Resident(Box::new(Adoption {
                    id,
                    uuid: record.uuid,
                    pose: record.pose,
                    nbt: store::JavaNbt::retain(&base, projection, false),
                    pending: Some(Box::new(resident)),
                    inactive: false,
                }))
            }
            armor_stands::ID => Entity::Stand(ArmorStand::load_java(id, &base, registry)?),
            name if displays::DisplayKind::from_id(name).is_some() => {
                Entity::Display(Display::load(id, base.clone(), registry)?)
            }
            "minecraft:item_frame" | "minecraft:glow_item_frame" => {
                Entity::Frame(Frame::load_java(id, &base, registry, dimension)?)
            }
            "minecraft:painting" => Entity::Painting(Painting::load_java(
                id,
                &base,
                registry,
                painting_dimensions,
                dimension,
            )?),
            name if Boat::saved_kind(name).is_some() => {
                let mut boat = Boat::from_record(id, &base, true)?;
                for item in boat.chest.iter().flat_map(|slots| slots.iter().flatten()) {
                    crate::menu::metadata(registry, item)?;
                }
                boat.resolve_display(registry)?;
                boat.java_nbt = store::JavaNbt::retain(&base, boat.saved_vehicle()?, false);
                Entity::Boat(boat)
            }
            _ => {
                let mut mob = Mob::load_resident(id, &base)?;
                prepare_saved_mob(&mut mob, registry, dimension)?;
                Entity::Mob(Box::new(mob))
            }
        };
        if entity.pose().chunk() != record.pose.chunk() || !preserves(&base, &entity.save()?) {
            return Err(invalid("Java entity fields cannot round-trip"));
        }
        let capacity = match &entity {
            Entity::Mob(mob) if mob.kind.camel() => 2,
            Entity::Mob(_) => 1,
            Entity::Boat(boat) => boat.mob_capacity(),
            Entity::Display(_) => 16_384,
            Entity::Resident(_) => 0,
            // Java can restore forced riders on an equipment stand or
            // hanging decoration even though there is no boarding action.
            _ => 1,
        };
        let mut passengers = Vec::new();
        if let Some(seats) = seats {
            let Tag::List(seats) = seats else {
                return Err(invalid("invalid Java passengers"));
            };
            if seats.len() > capacity {
                return Err(invalid("unsupported Java passenger count"));
            }
            for tag in seats {
                let Tag::Compound(rider) = tag else {
                    return Err(invalid("invalid Java passenger"));
                };
                let tree = Self::load(&rider, registry, painting_dimensions, dimension)?;
                let supported = match (&entity, &tree.entity) {
                    (Entity::Display(_), Entity::Display(_)) => true,
                    (Entity::Display(_), _) => false,
                    (_, Entity::Mob(mob)) => !matches!(mob.kind, Kind::Shulker | Kind::Wither),
                    _ => false,
                };
                if !supported || tree.entity.pose().chunk() != record.pose.chunk() {
                    return Err(invalid("unsupported Java passenger"));
                }
                passengers.push(tree);
            }
        }
        Ok(Self { entity, passengers })
    }

    pub(in crate::play::world) fn canonical(&self) -> io::Result<Compound> {
        self.saved_at(None)
    }

    fn saved_at(&self, parent: Option<[f64; 3]>) -> io::Result<Compound> {
        let mut fields = self.entity.save()?;
        let pos = align(&mut fields, self.entity.pose(), parent);
        if !self.passengers.is_empty() {
            let tags = self
                .passengers
                .iter()
                .map(|p| p.saved_at(Some(pos)).map(Tag::Compound))
                .collect::<io::Result<Vec<_>>>()?;
            fields.insert("Passengers", Tag::List(tags));
        }
        Ok(fields)
    }

    pub(in crate::play::world) fn frame_slot(&self) -> Option<([i32; 3], u8)> {
        match &self.entity {
            Entity::Frame(frame) => Some((frame.pos, frame.face)),
            _ => None,
        }
    }

    pub(in crate::play::world::mobs) fn prepare_summon(
        &mut self,
        sim: &Simulation,
        chunk: impl Fn() -> Arc<ChunkData>,
    ) -> io::Result<(i32, bool)> {
        if let Entity::Resident(actor) = &self.entity {
            let Some(resident) = actor.pending.as_deref() else {
                return Err(invalid("already published Java resident"));
            };
            match resident {
                Resident::Tnt(_)
                | Resident::Fall(_)
                | Resident::Dragon(_)
                | Resident::Crystal(_)
                | Resident::Cloud(_)
                | Resident::Cushion(_)
                | Resident::Spawner(_) => {}
                Resident::Flight(shot, owner)
                    if *owner == [0; 16]
                        && crate::thrown::Kind::command(shot.kind.id()).is_some() => {}
                _ => return Err(invalid("unsupported summoned resident")),
            }
            resident.validate(sim)?;
        }
        self.assign_ids(sim)?;
        let id = match &self.entity {
            Entity::Mob(mob) => mob.id,
            Entity::Boat(boat) => boat.id,
            Entity::Stand(stand) => stand.id,
            Entity::Display(display) => display.id,
            Entity::Frame(frame) => frame.id,
            Entity::Painting(painting) => painting.id,
            Entity::Resident(actor) => actor.id,
        };
        Ok((id, self.approve(sim, &chunk)))
    }

    pub(in crate::play::world::mobs) fn root_mob_mut(&mut self) -> Option<&mut Mob> {
        match &mut self.entity {
            Entity::Mob(mob) => Some(mob),
            _ => None,
        }
    }

    pub(in crate::play::world::mobs) fn spawner_body(&self) -> CollisionBox {
        let pose = self.entity.pose();
        let size = match &self.entity {
            Entity::Mob(mob) => return mob.body(pose.pos),
            Entity::Boat(boat) => return boat.body(),
            Entity::Stand(stand) => return stand.body(),
            Entity::Display(_) => [0.; 2],
            Entity::Frame(_) => [0.5; 2],
            Entity::Painting(_) => [1.; 2],
            Entity::Resident(actor) => match actor.pending.as_deref().unwrap() {
                Resident::Tnt(_) | Resident::Fall(_) => [0.98; 2],
                Resident::Crystal(_) => [2.; 2],
                Resident::Cushion(_) => [0.75, 0.25],
                Resident::Bullet(..) => [0.3125; 2],
                Resident::Fang(_) => [0.5, 0.8],
                Resident::Dragon(_) => [16., 8.],
                Resident::Cloud(cloud) => return cloud.body(),
                _ => [0.25; 2],
            },
        };
        let [x, y, z] = pose.pos;
        let half = size[0] / 2.;
        CollisionBox {
            min: [x - half, y, z - half],
            max: [x + half, y + size[1], z + half],
        }
    }

    pub(in crate::play::world::mobs) fn prepare_spawner(
        &mut self,
        sim: &Simulation,
        chunk: impl Fn() -> Arc<ChunkData>,
    ) -> io::Result<bool> {
        if let Entity::Resident(actor) = &self.entity {
            actor
                .pending
                .as_deref()
                .ok_or_else(|| invalid("already published Java resident"))?
                .validate(sim)?;
        }
        if let Entity::Boat(boat) = &mut self.entity
            && !sim.in_place_java
        {
            // Native checkpoints derive HasTicked from the vehicle age.
            boat.java_has_ticked = None;
        }
        self.assign_ids(sim)?;
        Ok(self.approve_spawner(sim, &chunk))
    }

    fn approve_spawner(&self, sim: &Simulation, chunk: &impl Fn() -> Arc<ChunkData>) -> bool {
        if let Entity::Mob(mob) = &self.entity
            && !(sim.approve_slime(mob, SlimeSpawnReason::Spawner, chunk)
                && sim.approve_creature(mob, events::CreatureSpawnReason::Spawner, chunk))
        {
            return false;
        }
        self.passengers
            .iter()
            .all(|rider| rider.approve_spawner(sim, chunk))
    }

    fn approve(&self, sim: &Simulation, chunk: &impl Fn() -> Arc<ChunkData>) -> bool {
        if let Entity::Mob(mob) = &self.entity
            && !sim.approve_slime(mob, SlimeSpawnReason::Command, chunk)
        {
            return false;
        }
        self.passengers.iter().all(|p| p.approve(sim, chunk))
    }

    fn login_attachment(
        &mut self,
        uuid: Uuid,
        player: i32,
        profile: Uuid,
        sim: &Simulation,
        chunks: &Chunks,
    ) -> Option<(Arc<crate::mobs::Seat>, Parked)> {
        if let Entity::Mob(mob) = &mut self.entity
            && mob.uuid == uuid
        {
            let seat = Arc::new(crate::mobs::Seat::new(mob.id, player, profile));
            if mob.health <= 0.
                || !husbandry::ride::Hook::from_sim(sim, &seat)
                    .is_none_or(|hook| hook.fire(chunks, mob, true, true))
            {
                return None;
            }
            if mob.mob_passenger().is_none() {
                mob.brain.rider = Arc::downgrade(&seat);
            } else if mob.kind.camel() && mob.camel.rear_mob.is_none() {
                mob.camel.rear = Arc::downgrade(&seat);
            } else {
                return None;
            }
            return Some((seat, Parked::Animal(Arc::new((**mob).clone()))));
        }
        if let Entity::Boat(boat) = &mut self.entity
            && boat.uuid == uuid
        {
            let seat = Arc::new(crate::mobs::Seat::new(boat.id, player, profile));
            if self.passengers.len() >= boat.mob_capacity()
                || !husbandry::ride::Hook::from_sim(sim, &seat)
                    .is_none_or(|hook| hook.boat(chunks, boat, true, true))
            {
                return None;
            }
            boat.attach_saved(&seat);
            return Some((seat, Parked::Boat(Arc::new(boat.clone()), None)));
        }
        self.passengers
            .iter_mut()
            .find_map(|rider| rider.login_attachment(uuid, player, profile, sim, chunks))
    }

    fn approve_login(
        &self,
        sim: &Simulation,
        chunk: &Arc<ChunkData>,
        player: i32,
        profile: Uuid,
    ) -> bool {
        let allowed = match &self.entity {
            Entity::Mob(mob) => {
                sim.approve_creature(mob, CreatureSpawnReason::Mount, || chunk.clone())
            }
            Entity::Boat(boat) => {
                let seat = crate::mobs::Seat::new(boat.id, player, profile);
                husbandry::ride::Hook::from_sim(sim, &seat)
                    .is_none_or(|hook| hook.create_boat(boat, chunk.clone()))
            }
            _ => true,
        };
        allowed && self.passengers.iter().all(|p| p.approve_login(sim, chunk, player, profile))
    }

    fn assign_ids(&mut self, sim: &Simulation) -> io::Result<()> {
        let id = if matches!(&self.entity, Entity::Resident(a) if matches!(a.pending.as_deref(), Some(Resident::Dragon(_))))
        {
            sim.dragon_id()?
        } else {
            sim.allocate()?
        };
        match &mut self.entity {
            Entity::Mob(mob) => {
                mob.id = id;
                mob.baby_speed = sim.baby_zombie_movement_modifier;
            }
            Entity::Boat(boat) => boat.id = id,
            Entity::Stand(stand) => stand.id = id,
            Entity::Display(display) => display.id = id,
            Entity::Frame(frame) => frame.id = id,
            Entity::Painting(painting) => painting.id = id,
            Entity::Resident(actor) => {
                let resident = actor
                    .pending
                    .as_mut()
                    .ok_or_else(|| invalid("already published Java resident"))?;
                resident.assign(id);
                actor.id = id;
            }
        }
        for passenger in &mut self.passengers {
            passenger.assign_ids(sim)?;
        }
        for (seat, passenger) in self.passengers.iter_mut().enumerate() {
            if let (Entity::Display(parent), Entity::Display(rider)) =
                (&mut self.entity, &mut passenger.entity)
            {
                parent.passengers.push(rider.id);
                rider.vehicle = Some(parent.id);
                continue;
            }
            let Entity::Mob(rider) = &mut passenger.entity else {
                unreachable!("validated passenger type")
            };
            match &mut self.entity {
                Entity::Mob(mount) => mount.link_java_rider(rider, seat),
                Entity::Boat(boat) => boat.link_java_rider(rider, seat),
                Entity::Display(_) | Entity::Resident(_) => {
                    unreachable!("validated passenger count")
                }
                Entity::Stand(stand) => link_decoration(stand.id, &mut stand.java_nbt, rider),
                Entity::Frame(frame) => link_decoration(frame.id, &mut frame.java_nbt, rider),
                Entity::Painting(art) => link_decoration(art.id, &mut art.java_nbt, rider),
            }
        }
        Ok(())
    }

    pub(in crate::play::world::mobs) fn publish_assigned(self, sim: &Simulation) {
        if let Entity::Boat(boat) = self.entity {
            let mut state = sim.state.lock().unwrap();
            let mut boats = sim.boats.lock().unwrap();
            let mut mobs = Vec::new();
            for rider in self.passengers {
                rider.publish_nodes(sim, &mut mobs);
            }
            for mob in mobs {
                state.insert(mob);
            }
            boats.entry(boat.pose.chunk()).or_default().push(boat);
            return;
        }
        let mut mobs = Vec::new();
        self.publish_nodes(sim, &mut mobs);
        if !mobs.is_empty() {
            let mut state = sim.state.lock().unwrap();
            for mob in mobs {
                state.insert(mob);
            }
        }
    }

    fn publish_nodes(self, sim: &Simulation, mobs: &mut Vec<Mob>) {
        let key = self.entity.pose().chunk();
        match self.entity {
            Entity::Resident(mut actor) => {
                sim.load_object_tags(actor.uuid, &actor.nbt);
                actor.pending.take().unwrap().publish(sim, &HashMap::new());
            }
            Entity::Mob(mob) => mobs.push(*mob),
            Entity::Boat(_) => unreachable!("boats publish their rider tree together"),
            Entity::Display(display) => sim.insert_display(display),
            Entity::Stand(stand) => sim
                .stands
                .lock()
                .unwrap()
                .entry(key)
                .or_default()
                .push(stand),
            Entity::Frame(frame) => {
                sim.load_object_tags(frame.uuid, &frame.java_nbt);
                sim.frames
                    .lock()
                    .unwrap()
                    .insert((frame.pos, frame.face), Some(frame));
            }
            Entity::Painting(painting) => {
                sim.load_object_tags(painting.uuid, &painting.java_nbt);
                sim.paintings
                    .lock()
                    .unwrap()
                    .insert(painting.id, painting.pose.chunk(), painting);
            }
        }
        for rider in self.passengers {
            rider.publish_nodes(sim, mobs);
        }
    }
}

// Player files own Java RootVehicle entities until the owner publishes the
// entire tree. Use the same UUID barrier as explicit-identity summons.
impl World {
    pub(in crate::play) fn resume_java_mount(
        &self,
        view: &View,
        slot: &roster::Slot,
        feet: [f64; 3],
        attach: Uuid,
        fields: &Compound,
    ) -> io::Result<Option<(Arc<crate::mobs::Seat>, Parked)>> {
        let (Some(sim), Some(ground)) = (self.mobs.get(), self.ground.get()) else {
            return Ok(None);
        };
        let (player, profile) = (slot.id, slot.profile_id);
        let mut fields = fields.clone();
        let mut seen = HashSet::new();
        let Ok(cell) = login_positions(
            &mut fields,
            feet,
            None,
            self.save.uid(),
            profile,
            &mut seen,
            0,
        ) else {
            return Ok(None);
        };
        if !seen.contains(&attach) || !ground.writable_entities(cell) {
            return Ok(None);
        }
        let mut tree = match JavaTree::load(
            &fields,
            &sim.registry,
            sim.painting_variants.dimensions(),
            self.dimension(),
        ) {
            Ok(tree) => tree,
            Err(_) => return Ok(None),
        };
        let simulation = self.mobs.clone();
        let live = self.live.clone();
        self.ground_call(view, Some(slot), move |ground, chunks, claim| {
            let sim = simulation.get().unwrap();
            let Some(loaded) = chunks.get(&cell).filter(|c| c.editable && !c.copied) else {
                return claim.respond(None);
            };
            let valid_player = || sim.players.shot_player(player, &live) == Some(profile);
            let identities_available = || {
                !seen.iter().any(|&uuid| sim.reserved(uuid) || ground.has_identity(uuid))
            };
            if !live.owns(cell) || !valid_player() {
                return claim.respond(None);
            }
            {
                let _guard = sim.rewards.read().unwrap();
                if !identities_available() {
                    return claim.respond(None);
                }
            }
            tree.assign_ids(sim)?;
            let chunk = loaded.chunk.read().unwrap().clone();
            if !tree.approve_login(sim, &chunk, player, profile) {
                return claim.respond(None);
            }
            let Some(ride) = tree.login_attachment(attach, player, profile, sim, chunks) else {
                return claim.respond(None);
            };
            let _publication = sim.rewards.write().unwrap();
            if !valid_player() || !identities_available() {
                return claim.respond(None);
            }
            claim.commit(|| {
                tree.publish_assigned(sim);
                Ok(Some(ride))
            })
        })
    }
}

fn login_positions(
    fields: &mut Compound,
    feet: [f64; 3],
    parent: Option<EntityPose>,
    world: Option<Uuid>,
    player: Uuid,
    seen: &mut HashSet<Uuid>,
    depth: usize,
) -> io::Result<ChunkPos> {
    let record = EntityRecord::read(fields)?;
    if depth >= 30
        || seen.len() >= 16_384
        || record.uuid == player
        || !seen.insert(record.uuid)
        || !record.persist
        || matches!(record.id.as_str(), "minecraft:item_frame" | "minecraft:glow_item_frame")
        || record.world_uuid.is_some_and(|uuid| world != Some(uuid))
    {
        return Err(invalid("invalid login vehicle identity or world"));
    }
    let mut pose = record.pose;
    let distance = pose
        .pos
        .into_iter()
        .zip(feet)
        .map(|(a, b)| (a - b).powi(2))
        .sum::<f64>();
    if distance > 25. {
        pose.pos = feet;
    }
    // Keep a recursively published tree on a single owner even when the
    // saved passenger offsets cross a chunk boundary.
    if let Some(parent) = parent && pose.chunk() != parent.chunk() {
        pose.pos = parent.pos;
    }
    if !game::allowed(pose.pos) {
        return Err(invalid("invalid login vehicle position"));
    }
    fields.insert(
        "Pos",
        Tag::List(pose.pos.map(|v| Tag::Double(v.to_bits())).into()),
    );
    if let Some(passengers) = fields.get_mut("Passengers") {
        let Tag::List(passengers) = passengers else {
            return Err(invalid("invalid login vehicle passengers"));
        };
        for entry in passengers {
            let Tag::Compound(passenger) = entry else {
                return Err(invalid("invalid login vehicle passenger"));
            };
            login_positions(passenger, feet, Some(pose), world, player, seen, depth + 1)?;
        }
    }
    Ok(pose.chunk())
}

struct Saved {
    uuid: Uuid,
    pose: EntityPose,
    fields: Compound,
    seats: Vec<i32>,
}

impl Simulation {
    pub(in crate::play::world) fn publish_java_trees(
        &self,
        pending: &Mutex<Vec<JavaTree>>,
    ) -> io::Result<()> {
        let published = |trees: &[JavaTree]| {
            trees.first().is_none_or(
                |tree| matches!(&tree.entity, Entity::Resident(actor) if actor.pending.is_none()),
            )
        };
        if published(&pending.lock().unwrap()) {
            return Ok(());
        }
        let _publication = self.rewards.write().unwrap();
        let mut trees = pending.lock().unwrap();
        if published(&trees) {
            return Ok(());
        }
        for tree in trees.iter_mut() {
            tree.assign_ids(self)?;
        }
        // Publish mob trees first, including riders, before resolving any
        // projectile's stable shooter UUID to a session-local ID.
        for tree in std::mem::take(&mut *trees) {
            if matches!(tree.entity, Entity::Resident(_)) {
                trees.push(tree);
            } else {
                tree.publish_assigned(self);
            }
        }
        if !trees.is_empty() {
            let owners = self
                .state
                .lock()
                .unwrap()
                .by_chunk
                .values()
                .flat_map(|g| g.iter())
                .map(|m| (m.uuid, (m.id, m.kind)))
                .collect();
            for tree in trees.iter_mut() {
                if let Entity::Resident(actor) = &mut tree.entity {
                    // Potion tables are supplied by the running world. An
                    // unsupported dose must not prevent unrelated residents
                    // from starting, or disappear from the next checkpoint.
                    let resident = actor.pending.take().unwrap();
                    if resident.validate(self).is_ok() {
                        self.load_object_tags(actor.uuid, &actor.nbt);
                        resident.publish(self, &owners);
                    } else {
                        actor.inactive = true;
                    }
                }
            }
        }
        Ok(())
    }

    pub(in crate::play::world) fn capture_java_entities<T>(
        &self,
        ground: impl FnOnce() -> T,
    ) -> (T, Vec<Arc<Vec<Mob>>>, JavaObjects) {
        let ((ground, objects), mobs) = self.capture_java_mobs(|| {
            let ground = ground();
            let boats = self
                .boats
                .lock()
                .unwrap()
                .values()
                .flatten()
                .cloned()
                .collect();
            let stands = self
                .stands
                .lock()
                .unwrap()
                .values()
                .flatten()
                .cloned()
                .collect();
            let frames = self.frames.lock().unwrap().clone();
            let paintings = self.paintings.lock().unwrap().snapshot();
            let mut objects = store::ResidentGroups {
                object_tags: self.snapshot_object_tags(),
                boats,
                stands,
                frames,
                paintings,
                displays: self.display_records(),
                ..Default::default()
            };
            let residents = residents::Snapshot::capture(self, &mut objects);
            objects = self.portals.checkpoint_objects(objects);
            for mount in self.state.lock().unwrap().parked.values() {
                if let Parked::Boat(boat, _) = mount {
                    objects.boats.push((**boat).clone());
                }
            }
            (ground, JavaObjects(objects, residents))
        });
        (ground, mobs, objects)
    }
}

pub(in crate::play::world) struct JavaObjects(store::ResidentGroups, residents::Snapshot);

impl JavaObjects {
    pub(in crate::play::world) fn encode(
        self,
        groups: &[Arc<Vec<Mob>>],
        trees: &Mutex<Vec<JavaTree>>,
        limit: usize,
        mut emit: impl FnMut(ChunkPos, Uuid, Compound) -> io::Result<()>,
    ) -> io::Result<()> {
        let mut mobs = std::collections::HashMap::new();
        for mob in groups
            .iter()
            .flat_map(|group| group.iter())
            .filter(|m| m.health > 0.)
        {
            if mobs.insert(mob.id, mob).is_some() {
                return Err(invalid("duplicate Java mob runtime ID"));
            }
        }
        let mut objects = self.0;
        if mobs.len()
            + objects.boats.len()
            + objects.stands.len()
            + objects.displays.len()
            + objects.frames.len()
            + objects.paintings.len()
            > limit
        {
            return Err(invalid("active Java entity limit exceeded"));
        }
        let mut saved = BTreeMap::new();
        let mut nested = HashSet::new();
        let tags = std::mem::take(&mut objects.object_tags);
        let mut add = |id, pose, uuid: Uuid, mut fields: Compound, seats: Vec<i32>| -> io::Result<()> {
            // The original Java overlay may still contain a removed tag.
            if let Some(tags) = tags.get(&uuid) {
                tags.write(&mut fields);
            }
            for &rider in &seats {
                if !nested.insert(rider) {
                    return Err(invalid("Java passenger has multiple vehicles"));
                }
            }
            if saved.len() >= limit {
                return Err(invalid("active Java entity limit exceeded"));
            }
            if saved
                .insert(
                    id,
                    Saved {
                        uuid,
                        pose,
                        fields,
                        seats,
                    },
                )
                .is_some()
            {
                return Err(invalid("duplicate Java runtime entity ID"));
            }
            Ok(())
        };
        let mut overlays = HashMap::new();
        for tree in trees.lock().unwrap().iter() {
            if let Entity::Resident(actor) = &tree.entity {
                if actor.inactive {
                    let fields = actor
                        .nbt
                        .original()
                        .ok_or_else(|| invalid("missing Java resident source"))?;
                    add(actor.id, actor.pose, actor.uuid, fields.clone(), Vec::new())?;
                } else {
                    overlays.insert((actor.id, actor.uuid), actor.nbt.clone());
                }
            }
        }
        for resident in self.1.residents(&mut objects) {
            let (id, uuid, pose) = resident.identity();
            let mut fields = resident.save()?;
            if let Some(nbt) = overlays.get(&(id, uuid)) {
                nbt.apply_resident(&mut fields);
            }
            add(id, pose, uuid, fields, Vec::new())?;
        }
        for mob in mobs.values() {
            let seats = [mob.mob_passenger(), mob.camel.rear_mob]
                .into_iter()
                .flatten()
                .filter(|id| {
                    mobs.get(id).is_some_and(|r| {
                        r.brain.mob_mount == Some(mob.id) && r.brain.cart.is_none()
                    })
                })
                .collect();
            add(mob.id, mob.pose, mob.uuid, save_mob(mob)?, seats)?;
        }
        for boat in objects.boats {
            let seats = boat
                .mob_seats()
                .filter_map(|(id, actor)| {
                    mobs.get(id)
                        .filter(|m| m.brain.cart == Some(boat.id) && m.uuid == actor.uuid)
                        .map(|m| m.id)
                })
                .collect();
            add(boat.id, boat.pose, boat.uuid, boat.saved_vehicle()?, seats)?;
        }
        let decorative_seat = |vehicle, rider: Option<(i32, Uuid)>| -> Vec<i32> {
            rider
                .into_iter()
                .filter(|(id, uuid)| {
                    mobs.get(id)
                        .is_some_and(|mob| mob.uuid == *uuid && mob.brain.cart == Some(vehicle))
                })
                .map(|(id, _)| id)
                .collect()
        };
        for (id, fields) in objects.displays {
            let record = EntityRecord::read(&fields)?;
            add(id, record.pose, record.uuid, fields, Vec::new())?;
        }
        for stand in objects.stands {
            add(
                stand.id,
                stand.pose,
                stand.uuid,
                stand.save()?,
                decorative_seat(stand.id, stand.java_nbt.rider),
            )?;
        }
        for frame in objects.frames.into_values().flatten() {
            add(
                frame.id,
                frame.pose(),
                frame.uuid,
                frame.saved_frame()?,
                decorative_seat(frame.id, frame.java_nbt.rider),
            )?;
        }
        for painting in objects.paintings.into_values() {
            add(
                painting.id,
                painting.pose,
                painting.uuid,
                painting.record()?,
                decorative_seat(painting.id, painting.java_nbt.rider),
            )?;
        }

        let mut roots = saved
            .iter()
            .filter(|(id, _)| !nested.contains(id))
            .map(|(&id, record)| (record.uuid, id))
            .collect::<Vec<_>>();
        roots.sort_unstable();
        for (uuid, id) in roots {
            let pos = saved[&id].pose.chunk();
            let fields = pack(id, &mut saved, 0, None)?;
            emit(pos, uuid, fields)?;
        }
        if !saved.is_empty() {
            return Err(invalid("cyclic Java passenger tree"));
        }
        Ok(())
    }
}

fn pack(
    id: i32,
    saved: &mut BTreeMap<i32, Saved>,
    depth: usize,
    parent: Option<[f64; 3]>,
) -> io::Result<Compound> {
    if depth >= 30 {
        return Err(invalid("Java passenger tree exceeds checkpoint depth"));
    }
    let Saved {
        pose,
        mut fields,
        seats,
        ..
    } = saved
        .remove(&id)
        .ok_or_else(|| invalid("missing Java passenger"))?;
    let pos = align(&mut fields, pose, parent);
    if !seats.is_empty() {
        let passengers = seats
            .into_iter()
            .map(|rider| pack(rider, saved, depth + 1, Some(pos)).map(Tag::Compound))
            .collect::<io::Result<_>>()?;
        fields.insert("Passengers", Tag::List(passengers));
    }
    Ok(fields)
}

fn align(fields: &mut Compound, pose: EntityPose, parent: Option<[f64; 3]>) -> [f64; 3] {
    let mut pos = pose.pos;
    if let Some(parent) = parent {
        for i in [0, 2] {
            pos[i] = parent[i];
        }
        fields.insert(
            "Pos",
            Tag::List(pos.map(|p| Tag::Double(p.to_bits())).into()),
        );
    }
    pos
}

fn link_decoration(id: i32, data: &mut store::JavaNbt, rider: &mut Mob) {
    data.rider = Some((rider.id, rider.uuid));
    rider.brain.cart = Some(id);
}

impl Simulation {
    pub(in crate::play::world::mobs) fn java_decoration_seat(
        &self,
        key: ChunkPos,
        id: i32,
        rider: &Mob,
    ) -> bool {
        let seat = Some((rider.id, rider.uuid));
        let stand_seat = {
            let stands = self.stands.lock().unwrap();
            neighboring_cells(key)
                .filter_map(|cell| stands.get(&cell))
                .flatten()
                .any(|s| s.id == id && s.java_nbt.rider == seat && s.health > 0.)
        };
        stand_seat
            || self
                .paintings
                .lock()
                .unwrap()
                .get(&id)
                .is_some_and(|p| p.java_nbt.rider == seat)
            || self
                .frames
                .lock()
                .unwrap()
                .range(
                    ([(key.x << 4), i32::MIN, i32::MIN], 0)
                        ..([(key.x + 1) << 4, i32::MIN, i32::MIN], 0),
                )
                .filter_map(|(_, frame)| frame.as_ref())
                .any(|f| f.id == id && f.java_nbt.rider == seat)
    }

    pub(in crate::play::world::mobs) fn position_java_decoration_riders(
        &self,
        chunks: &Chunks,
        live: &TickWorld,
    ) {
        let mut seats = Vec::new();
        let mut collect = |id, pose: EntityPose, data: &store::JavaNbt, height| {
            let key = pose.chunk();
            if let Some((rider, uuid)) = data.rider
                && chunks.contains_key(&key)
                && live.owns(key)
                && live
                    .tick_readiness(key)
                    .is_some_and(|s| s.status == FullChunkStatus::EntityTicking)
            {
                let mut pos = pose.pos;
                pos[1] += height;
                seats.push((key, id, rider, uuid, pos));
            }
        };
        let keys = chunks.entity_ticking_keys();
        {
            let stands = self.stands.lock().unwrap();
            for stand in keys
                .iter()
                .filter_map(|key| stands.get(key))
                .flatten()
                .filter(|s| s.health > 0.)
            {
                collect(
                    stand.id,
                    stand.pose,
                    &stand.java_nbt,
                    stand.body().max[1] - stand.pose.pos[1],
                );
            }
        }
        {
            let frames = self.frames.lock().unwrap();
            for key in keys.iter() {
                let start = ([key.x << 4, i32::MIN, i32::MIN], 0);
                let end = ([(key.x + 1) << 4, i32::MIN, i32::MIN], 0);
                for frame in frames
                    .range(start..end)
                    .filter_map(|(_, frame)| frame.as_ref())
                {
                    if frame.pos[2] >> 4 == key.z {
                        collect(frame.id, frame.pose(), &frame.java_nbt, 0.);
                    }
                }
            }
        }
        self.paintings
            .lock()
            .unwrap()
            .retain_active(chunks, live, |_, painting| {
                collect(painting.id, painting.pose, &painting.java_nbt, 0.);
                true
            });
        if seats.is_empty() {
            return;
        }
        let _publication = self.rewards.read().unwrap();
        let mut state = self.state.lock().unwrap();
        for (key, mount, id, uuid, pos) in seats {
            let Some((from, index)) = neighboring_cells(key)
                .filter(|&cell| live.owns(cell))
                .find_map(|cell| {
                    state
                        .by_chunk
                        .get(&cell)?
                        .iter()
                        .position(|m| m.id == id && m.uuid == uuid && m.brain.cart == Some(mount))
                        .map(|index| (cell, index))
                })
            else {
                continue;
            };
            let group = state.by_chunk.get_mut(&from).unwrap();
            let riders = Arc::make_mut(group);
            let rider = &mut riders[index];
            rider.pose.pos = pos;
            rider.pose.motion = [0.; 3];
            rider.pose.grounded = false;
            rider.fall_distance = 0.;
            if from != key {
                let rider = riders.remove(index);
                if riders.is_empty() {
                    state.by_chunk.remove(&from);
                }
                state.insert(rider);
            }
        }
    }
}

fn neighboring_cells(key: ChunkPos) -> impl Iterator<Item = ChunkPos> {
    (-1..=1).flat_map(move |dz| (-1..=1).map(move |dx| ChunkPos::new(key.x + dx, key.z + dz)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tree(snbt: &str, registry: &RegistrySnapshot) -> io::Result<JavaTree> {
        let fields = crate::nbt::snbt::compound(snbt).map_err(io::Error::other)?;
        JavaTree::load(
            &fields,
            registry,
            &[],
            crate::level::BuiltinDimension::Overworld,
        )
    }

    #[test]
    #[ignore = "requires the Canvas registry snapshot"]
    fn display_entities_retain_display_passengers() -> io::Result<()> {
        let registry = RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?;
        for mount in ["block_display", "item_display", "text_display"] {
            let snbt = format!(
                "{{id:\"minecraft:{mount}\",UUID:[I;0,0,0,1],Pos:[0.5d,64.0d,0.5d],\
                 Motion:[0.0d,0.0d,0.0d],Rotation:[0.0f,0.0f],\
                 Passengers:[{{id:\"minecraft:text_display\",UUID:[I;0,0,0,2],\
                 Pos:[0.5d,64.0d,0.5d],Motion:[0.0d,0.0d,0.0d],Rotation:[0.0f,0.0f],text:\"rider\"}}]}}"
            );
            let loaded = tree(&snbt, &registry)?;
            assert_eq!(loaded.passengers.len(), 1);
            let saved = loaded.canonical()?;
            let Some(Tag::List(riders)) = saved.get("Passengers") else {
                panic!("passengers were dropped");
            };
            assert_eq!(riders.len(), 1);
        }
        // A display cannot carry a mob rider.
        let mob = "{id:\"minecraft:text_display\",UUID:[I;0,0,0,1],Pos:[0.5d,64.0d,0.5d],\
                   Motion:[0.0d,0.0d,0.0d],Rotation:[0.0f,0.0f],\
                   Passengers:[{id:\"minecraft:zombie\",UUID:[I;0,0,0,3],Pos:[0.5d,64.0d,0.5d],\
                   Motion:[0.0d,0.0d,0.0d],Rotation:[0.0f,0.0f]}]}";
        assert!(tree(mob, &registry).is_err());
        Ok(())
    }
}

#[cfg(all(test, target_os = "linux"))]
mod adoption_tests;

#[test]
fn java_login_attaches_to_nested_passenger_and_refuses_duplicate_publication() -> io::Result<()> {
    use crate::play::{Profile, Roster};
    use crate::properties::GameMode;
    use std::sync::mpsc;
    use std::time::Duration;

    let dir = tempfile::tempdir()?;
    let settings = PlaySettings::default();
    let registry = Arc::new(RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?);
    let (mut world, executor) = World::open(dir.path(), settings.rate)?;
    world.registry = Some(registry.clone());
    world.install_ground(dir.path(), registry.clone(), Default::default(), Default::default())?;
    world.time = Some(time::Time::start(dir.path(), &registry, &world, None)?);
    let roster = Roster::default();
    world.install_mobs(dir.path(), registry, roster.entities(), &settings, false)?;
    let profile = Profile {
        name: "Rider".into(),
        id: [9; 16],
        properties: vec![],
    };
    let slot = roster.reserve(&world, &profile)?.unwrap();
    let feet = world.spawn().pos;
    let pose = EntityPose {
        pos: feet,
        ..Default::default()
    };
    let (view, _) = world.watch(pose.chunk())?;
    slot.stage(
        roster::Pose { pos: feet, ..Default::default() },
        Default::default(),
        GameMode::Survival,
        Default::default(),
    );
    slot.set_mob_active(true);
    let (tx, rx) = mpsc::channel();
    assert!(slot.entity_handle().execute(2, move |_| {
        let _ = tx.send(());
    }, None));
    rx.recv_timeout(Duration::from_secs(5)).unwrap();

    let horse_uuid = [4; 16];
    let mut horse = Mob::new(2, Kind::Horse, pose, true)?;
    horse.uuid = horse_uuid;
    let mut cart_uuid = [3; 16];
    cart_uuid[6] = 0x43;
    cart_uuid[8] = 0x83;
    let cart = Boat::new(1, cart_uuid, Boat::CART, pose);
    let mut saved = cart.saved_vehicle()?;
    saved.insert("Passengers", Tag::List(vec![Tag::Compound(horse.save())]));
    let sync = |attach, fields: &Compound| world.resume_java_mount(&view, &slot, feet, attach, fields);
    let mut wrong_world = saved.clone();
    wrong_world.insert("WorldUUIDMost", Tag::Long(1));
    wrong_world.insert("WorldUUIDLeast", Tag::Long(2));
    assert!(sync(horse_uuid, &wrong_world)?.is_none());
    assert!(sync([7; 16], &saved)?.is_none());

    let (seat, mount) = sync(horse_uuid, &saved)?.expect("nested attach was not restored");
    assert_eq!(mount.uuid(), horse_uuid);
    assert_eq!(mount.id(), seat.entity);
    let Parked::Animal(horse) = mount else {
        panic!("attached to cart instead of its passenger");
    };
    assert!(horse.brain.cart.is_some());
    assert!(horse.carries_player(&seat));
    drop(seat);
    drop(slot);
    let reconnect = roster.reserve(&world, &profile)?.unwrap();
    let (tx, rx) = mpsc::channel();
    assert!(reconnect.entity_handle().execute(2, move |_| {
        let _ = tx.send(());
    }, None));
    rx.recv_timeout(Duration::from_secs(5)).unwrap();
    assert!(world.resume_java_mount(&view, &reconnect, feet, horse_uuid, &saved)?.is_none());
    assert_eq!(
        world.mob_snapshot(pose.chunk()).iter().flat_map(|g| g.iter())
            .filter(|mob| mob.uuid == horse_uuid).count(),
        1,
    );
    drop(reconnect);
    drop(view);
    executor.shutdown().unwrap();
    Ok(())
}
