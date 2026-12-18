//! Painting.create first chooses among all largest fitting placeable
//! variants. A held variant then replaces that choice and must itself fit.
use super::*;
use crate::player_data::Item;
use crate::random::{LegacyRandomSource, RandomSource};
use crate::registry::CollisionBox;
use std::collections::BTreeMap;

mod saved;

type Pos = [i32; 3];
pub(super) type Paintings = BTreeMap<i32, Painting>;

pub(super) struct Variants {
    sizes: Vec<[u8; 2]>,
    placeable: Vec<u32>,
}

impl Variants {
    pub(super) fn dimensions(&self) -> &[[u8; 2]] {
        &self.sizes
    }

    pub(super) fn load(registry: &RegistrySnapshot) -> io::Result<Self> {
        let sizes = registry.painting_dimensions()?;
        let placeable = registry
            .tag_ids(Item::PAINTING_TABLE, "minecraft:placeable")?
            .unwrap_or_default();
        if placeable.iter().any(|&id| id as usize >= sizes.len()) {
            return Err(invalid("missing placeable painting sizes"));
        }
        Ok(Self { sizes, placeable })
    }
}

#[derive(Clone)]
pub(in crate::play) struct Painting {
    pub id: i32,
    pub uuid: [u8; 16],
    pub pos: Pos,
    pub face: u8,
    pub pose: EntityPose,
    pub variant: String,
    pub name: Option<String>,
    size: [u8; 2],
    checks: Option<u32>,
    pub(super) java_nbt: store::JavaNbt,
}

impl Painting {
    fn geometry(&self) -> (EntityPose, CollisionBox) {
        let [dx, dz, yaw] = match self.face {
            2 => [0., -1., 180.],
            3 => [0., 1., 0.],
            4 => [-1., 0., 90.],
            5 => [1., 0., 270.],
            _ => unreachable!("non-horizontal painting"),
        };
        let [w, h] = self.size;
        let offset = |n: u8| if n.is_multiple_of(2) { 0.5 } else { 0. };
        let [x, y, z] = self.pos.map(|v| f64::from(v) + 0.5);
        let center = [
            x - dx * 0.46875 + dz * offset(w),
            y + offset(h),
            z - dz * 0.46875 - dx * offset(w),
        ];
        let half = |axis: f64| {
            if axis != 0. {
                0.03125
            } else {
                f64::from(w) / 2.
            }
        };
        let size = [half(dx), f64::from(h) / 2., half(dz)];
        (
            EntityPose {
                pos: center,
                rotation: [yaw as f32, 0.],
                ..Default::default()
            },
            CollisionBox {
                min: std::array::from_fn(|i| center[i] - size[i]),
                max: std::array::from_fn(|i| center[i] + size[i]),
            },
        )
    }

    pub(super) fn bounds(&self) -> CollisionBox {
        self.geometry().1
    }

    pub(super) fn stack(&self) -> io::Result<Item> {
        let mut item = Item::new(Item::PAINTING, 1)?;
        item.set_custom_name(self.name.as_deref())?;
        Ok(item)
    }

    pub(super) fn drop_pos(&self) -> [f64; 3] {
        let d = crate::redstone::offset([0; 3], usize::from(self.face));
        std::array::from_fn(|i| self.pose.pos[i] + f64::from(d[i]) * f64::from(0.15_f32))
    }

    /// The front and support slices cover the same rectangle one block
    /// apart. Missing owner cells cannot authorize placement or removal.
    fn fits(&self, sim: &Simulation, chunks: &Chunks, live: &TickWorld) -> Option<bool> {
        let body = self.bounds();
        let min = body.min.map(|v| (v + 1e-7).floor() as i32);
        let max = body.max.map(|v| (v - 1e-7).floor() as i32);
        if !sim.dimension.build_range().contains(&min[1])
            || !sim.dimension.build_range().contains(&max[1])
        {
            return Some(false);
        }
        let read = |[x, y, z]: Pos| {
            let key = ChunkPos::new(x >> 4, z >> 4);
            let loaded = chunks.get(&key)?;
            if !live.owns(key)
                || !sim.gameplay_editable(loaded)
                || loaded.writing.strong_count() != 0
            {
                return None;
            }
            let chunk = loaded.chunk.read().unwrap();
            sim.registry.block_id(chunk.block(x, y, z)?)
        };
        for x in min[0]..=max[0] {
            for z in min[2]..=max[2] {
                for y in min[1]..=max[1] {
                    let at = [x, y, z];
                    let support = read(crate::redstone::offset(at, usize::from(self.face ^ 1)))?;
                    if !sim.registry.block_metadata(support)?.legacy_solid
                        && !matches!(
                            sim.registry.block_state(support)?.name.as_str(),
                            "minecraft:comparator" | "minecraft:repeater"
                        )
                    {
                        return Some(false);
                    }
                    if sim
                        .registry
                        .block_metadata(read(at)?)?
                        .collision
                        .iter()
                        .any(|b| b.translated(at.map(f64::from)).intersects(&body))
                    {
                        return Some(false);
                    }
                }
            }
        }
        if sim
            .paintings
            .lock()
            .unwrap()
            .values()
            .any(|p| p.id != self.id && body.intersects(&p.bounds()))
        {
            return Some(false);
        }
        let frames = sim.frames.lock().unwrap();
        Some(
            !frames
                .values()
                .flatten()
                .any(|f| f.face == self.face && body.intersects(&f.bounds())),
        )
    }

    pub(super) fn target(&self) -> io::Result<crate::play::DecorationTarget> {
        Ok(crate::play::DecorationTarget {
            entity: self.id,
            uuid: self.uuid,
            kind: Item::PAINTING,
            pos: self.pos,
            face: self.face,
            pose: self.pose,
            stack: self.stack()?,
            displayed: None,
            rotation: 0,
            variant: Some(self.variant.clone()),
        })
    }
}

impl World {
    pub(in crate::play) fn paintings(&self, view: TrackingView<'_>) -> Vec<Painting> {
        let Some(sim) = self.mobs.get() else {
            return Vec::new();
        };
        sim.paintings
            .lock()
            .unwrap()
            .values()
            .filter(|p| view.visible(p.pose.chunk()))
            .cloned()
            .collect()
    }

    pub(in crate::play) fn place_painting(
        &self,
        view: &View,
        actor: &roster::Slot,
        pos: Pos,
        face: u8,
        item: Item,
        hand: u32,
    ) -> io::Result<FrameResult> {
        let simulation = self.mobs.clone();
        let Some(sim) = simulation.get() else {
            return Ok(FrameResult::Denied);
        };
        if self.copied() && !self.in_place_java()
            || !(2..=5).contains(&face)
            || item.id != Item::PAINTING
            || !self.dimension().build_range().contains(&pos[1])
            || self
                .spawn_protection
                .as_ref()
                .is_some_and(|g| g.applies(pos, actor.profile_id))
            || !visible(view.center, ChunkPos::new(pos[0] >> 4, pos[2] >> 4))
            || crate::menu::metadata(&sim.registry, &item).is_err()
        {
            return Ok(FrameResult::Denied);
        }
        let border = self.border_at(sim.clock.game_time());
        let mut uuid = [0; 16];
        getrandom::fill(&mut uuid).map_err(io::Error::other)?;
        uuid[6] = (uuid[6] & 15) | 64;
        uuid[8] = (uuid[8] & 63) | 128;
        let mut random =
            LegacyRandomSource::new(getrandom::u64().map_err(io::Error::other)? as i64);
        let owner = self.live.clone();
        let player = actor.id;
        self.ground_call(view, Some(actor), move |_, chunks, claim| {
            let Some(sim) = simulation.get() else {
                return claim.respond(FrameResult::Denied);
            };
            let id = sim.allocate()?;
            let mut painting = Painting {
                id,
                uuid,
                pos,
                face,
                name: item.custom_name(),
                pose: EntityPose::default(),
                size: [1, 1],
                variant: String::new(),
                checks: None,
                java_nbt: Default::default(),
            };
            let mut allowed = HashMap::new();
            let mut best = 0;
            let mut choices = Vec::new();
            let fits = |painting: &mut Painting, size: [u8; 2]| {
                painting.size = size;
                let (pose, body) = painting.geometry();
                painting.pose = pose;
                body.min[0] >= border.center_x - border.size * 0.5
                    && body.max[0] <= border.center_x + border.size * 0.5
                    && body.min[2] >= border.center_z - border.size * 0.5
                    && body.max[2] <= border.center_z + border.size * 0.5
                    && painting.fits(sim, chunks, &owner) == Some(true)
            };
            for &variant in &sim.painting_variants.placeable {
                let size = sim.painting_variants.sizes[variant as usize];
                let area = u16::from(size[0]) * u16::from(size[1]);
                if area < best
                    || !*allowed
                        .entry(size)
                        .or_insert_with(|| fits(&mut painting, size))
                {
                    continue;
                }
                if area > best {
                    best = area;
                    choices.clear();
                }
                choices.push(variant);
            }
            if choices.is_empty() {
                return claim.respond(FrameResult::Denied);
            }
            let random_id = choices[random.next_bounded(choices.len() as i32) as usize];
            let selected = if let Some(key) = item.painting_variant() {
                let Some(id) = sim.registry.id(Item::PAINTING_TABLE, &key) else {
                    return claim.respond(FrameResult::Denied);
                };
                id
            } else {
                random_id
            };
            let Some(&size) = sim.painting_variants.sizes.get(selected as usize) else {
                return claim.respond(FrameResult::Denied);
            };
            if !fits(&mut painting, size) {
                return claim.respond(FrameResult::Denied);
            }
            painting.variant = sim
                .registry
                .name(Item::PAINTING_TABLE, selected)
                .ok_or_else(|| invalid("invalid painting ID"))?
                .to_owned();
            if sim.decoration_events.is_some() {
                let mut target = painting.target()?;
                target.stack = item;
                if sim
                    .decoration_event(chunks, target, 0, player, hand as u8, 0., None)
                    .is_none()
                {
                    return claim.respond(FrameResult::Cancelled);
                }
            }
            claim.commit(|| {
                let _guard = sim.rewards.read().unwrap();
                sim.paintings.lock().unwrap().insert(id, painting.clone());
                Ok(FrameResult::Placed)
            })?;
            sim.play_sound(
                "minecraft:entity.painting.place",
                6,
                painting.pose.pos,
                1.,
                1.,
            );
            sim.decoration_game_event(
                chunks,
                painting.pose.pos,
                "minecraft:entity_place",
                Some(player),
            );
            Ok(())
        })
    }
}

impl Simulation {
    pub(in crate::play::world) fn tick_paintings(
        &self,
        chunks: &mut Chunks,
        live: &TickWorld,
        ground: &ground::Ground,
    ) -> io::Result<()> {
        if self.paintings.lock().unwrap().is_empty() {
            return Ok(());
        }
        let active = decorations::active_chunks(self, chunks, live);
        let candidates = {
            let mut paintings = self.paintings.lock().unwrap();
            paintings
                .values_mut()
                .filter_map(|p| {
                    if !active.contains(&p.pose.chunk()) || !self.hanging_check(p.id, &mut p.checks)
                    {
                        return None;
                    }
                    Some(p.clone())
                })
                .collect::<Vec<_>>()
        };
        for painting in candidates {
            if painting.fits(self, chunks, live) == Some(false) {
                self.decoration_support_loss(
                    chunks,
                    ground,
                    decorations::Attached::Painting(painting),
                )?;
            }
        }
        Ok(())
    }
}
