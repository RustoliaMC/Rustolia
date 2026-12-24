mod mansion;
mod portal;
mod ruin;
mod shape;
use super::*;
use crate::fluids::FluidKind;
use crate::random::{XoroshiroRandomSource, position_seed};
use crate::registry::{BlockMetadata, BlockState};
use crate::terrain::SpringTick;
use crate::terrain::ore::liquids::{Source, Waterlogging};
use std::collections::HashSet;

struct World<'a> {
    placement: Option<crate::terrain::structure::PlacementScope>,
    registry: &'a RegistrySnapshot,
    city_solid: Option<&'a [bool]>,
    seed: i64,
    block_ticks: Vec<crate::terrain::GeneratedBlockTick>,
    scheduled_blocks: HashSet<(Pos, u32)>,
    read: &'a dyn Fn(Pos) -> u32,
    blocks: BTreeMap<Pos, u32>,
    entities: BTreeMap<Pos, TemplateBlockEntity>,
    spawns: Vec<(Pos, Compound)>,
    water_ticks: Vec<Pos>,
    fluid_ticks: Vec<SpringTick>,
    scheduled: HashSet<(Pos, FluidKind)>,
    nether: bool,
    water: u32,
    air: u32,
}

fn inside(chunk: ChunkPos, [x, y, z]: Pos) -> bool {
    x >> 4 == chunk.x && z >> 4 == chunk.z && (-63..320).contains(&y)
}

/// TemplateFeature uses StructureTemplate's normal edge and shape passes,
/// unlike jigsaw elements whose shapes are marked known by the caller.
pub(in crate::terrain) struct FeatureEdges {
    pub blocks: BTreeMap<Pos, u32>,
    pub ticks: Vec<crate::terrain::GeneratedBlockTick>,
    pub fluids: Vec<SpringTick>,
}

pub(in crate::terrain) fn feature_edges(
    registry: &RegistrySnapshot,
    read: &dyn Fn(Pos) -> u32,
    placed: &[Pos],
) -> io::Result<FeatureEdges> {
    let mut world = World::new(registry, read, 0)?;
    world.finish(placed, false)?;
    Ok(FeatureEdges {
        blocks: world.blocks,
        ticks: world.block_ticks,
        fluids: world.fluid_ticks,
    })
}

pub(super) fn fossil_edges(
    registry: &RegistrySnapshot,
    read: &dyn Fn(Pos) -> u32,
    blocks: &mut BTreeMap<Pos, u32>,
    fluids: &mut Vec<SpringTick>,
) -> io::Result<Vec<crate::terrain::GeneratedBlockTick>> {
    let mut world = World::new(registry, read, 0)?;
    let placed = blocks.keys().copied().collect::<Vec<_>>();
    world.nether = true;
    world.blocks = std::mem::take(blocks);
    world.finish(&placed, true)?;
    *blocks = world.blocks;
    *fluids = world.fluid_ticks;
    Ok(world.block_ticks)
}

impl<'a> World<'a> {
    fn new(
        registry: &'a RegistrySnapshot,
        read: &'a dyn Fn(Pos) -> u32,
        seed: i64,
    ) -> io::Result<Self> {
        Ok(Self {
            placement: None,
            registry,
            city_solid: None,
            seed,
            block_ticks: vec![],
            scheduled_blocks: HashSet::new(),
            read,
            blocks: BTreeMap::new(),
            entities: BTreeMap::new(),
            spawns: vec![],
            water_ticks: vec![],
            fluid_ticks: vec![],
            nether: false,
            water: registry
                .default_block_state("minecraft:water")
                .ok_or_else(|| invalid("missing water"))?,
            scheduled: HashSet::new(),
            air: registry
                .default_block_state("minecraft:air")
                .ok_or_else(|| invalid("missing air"))?,
        })
    }

    fn get(&self, p: Pos) -> io::Result<u32> {
        if !(-64..320).contains(&p[1]) {
            return Ok(self.air);
        }
        let id = self
            .blocks
            .get(&p)
            .copied()
            .unwrap_or_else(|| (self.read)(p));
        if self.registry.block_state(id).is_none() {
            return Err(invalid("unknown state in template area"));
        }
        Ok(id)
    }

    fn state(&self, p: Pos) -> io::Result<&'a BlockState> {
        Ok(self.registry.block_state(self.get(p)?).unwrap())
    }

    fn meta(&self, p: Pos) -> io::Result<&'a BlockMetadata> {
        Ok(self.registry.block_metadata(self.get(p)?).unwrap())
    }

    fn fluid(&self, p: Pos) -> io::Result<Option<&str>> {
        let meta = self.meta(p)?;
        Ok(self
            .registry
            .fluid_state(meta.fluid_state)
            .filter(|_| meta.has_fluid)
            .map(|s| s.name.as_str()))
    }

    fn height(&self, x: i32, z: i32, floor: bool) -> io::Result<i32> {
        for y in (-64..320).rev() {
            let meta = self.meta([x, y, z])?;
            if if floor {
                meta.blocks_motion
            } else {
                !meta.is_air
            } {
                return Ok(y + 1);
            }
        }
        Ok(-64)
    }

    fn set(&mut self, p: Pos, id: u32) {
        self.set_with_data(p, id, None);
    }

    fn set_with_data(&mut self, p: Pos, id: u32, mut data: Option<Compound>) {
        if !(-64..320).contains(&p[1]) {
            return;
        }
        let id = if let Some(mut scope) = self.placement.take() {
            let transformed =
                scope.block_with_data(|pos| self.get(pos).unwrap_or(self.air), p, id, &mut data);
            for edit in scope.take_block_edits() {
                self.write(edit.pos, edit.state, edit.data);
            }
            self.placement = Some(scope);
            self.registry
                .block_state(transformed)
                .map_or(id, |_| transformed)
        } else {
            id
        };
        self.write(p, id, data);
    }

    fn write(&mut self, p: Pos, id: u32, data: Option<Compound>) {
        let Some(state) = self.registry.block_state(id) else { return };
        self.blocks.insert(p, id);
        if let Some(mut data) = data.filter(|_| {
            self.registry.block_metadata(id).is_some_and(|meta| meta.has_block_entity)
        }) {
            for (key, value) in ["x", "y", "z"].into_iter().zip(p) {
                data.insert(key, Tag::Int(value));
            }
            let block = state.name.clone();
            self.entities.insert(p, TemplateBlockEntity { pos: p, block, data });
        } else if self
            .entities
            .get(&p)
            .is_some_and(|entity| state.name != entity.block)
        {
            self.entities.remove(&p);
        }
    }

    fn spawn(&mut self, pos: Pos, mut entity: Compound) {
        if let Some(mut scope) = self.placement.take() {
            let allowed = scope.entity(|p| self.get(p).unwrap_or(self.air), &mut entity);
            for edit in scope.take_block_edits() {
                self.write(edit.pos, edit.state, edit.data);
            }
            self.placement = Some(scope);
            if !allowed {
                return;
            }
        }
        self.spawns.push((pos, entity));
    }

    fn restore(
        &mut self,
        liquids: &mut Waterlogging,
        pos: Pos,
        id: u32,
        wet: u32,
    ) -> io::Result<u32> {
        let source = Source::at(self.registry, id);
        let old = if source == Source::Empty && id != wet {
            Source::at(self.registry, self.get(pos)?)
        } else {
            Source::Empty
        };
        let next = liquids.place(pos, id, wet, source, || old);
        if next != id {
            self.water_tick(pos);
        }
        Ok(next)
    }

    fn fill_liquids(&mut self, liquids: Waterlogging) -> io::Result<()> {
        liquids.fill(
            self,
            |world, p| {
                let id = world.get(p)?;
                Ok((id, Source::at(world.registry, id)))
            },
            |world, p, id| {
                world.set(p, id);
                world.water_tick(p);
            },
        )
    }

    fn water_tick(&mut self, p: Pos) {
        if self.scheduled.insert((p, FluidKind::Water)) {
            self.water_ticks.push(p);
            self.fluid_ticks.push(SpringTick::water(p, self.water));
        }
    }

    fn liquid_tick(&mut self, p: Pos, id: u32, kind: FluidKind) {
        if kind == FluidKind::Water {
            self.water_tick(p);
        } else if self.scheduled.insert((p, kind)) {
            let delay = if kind.water() {
                5
            } else if self.nether {
                10
            } else {
                30
            };
            self.fluid_ticks.push(SpringTick {
                pos: p,
                state: id,
                delay,
            });
        }
    }
}

impl TemplateStart<'_> {
    /// Inclusive northwest and southeast corners of the reference area.
    pub fn chunk_bounds(&self) -> [ChunkPos; 2] {
        let [mut x0, _, mut z0, mut x1, _, mut z1] = self.pieces[0].bounds();
        for p in &self.pieces[1..] {
            let [a, _, b, c, _, d] = p.bounds();
            x0 = x0.min(a);
            z0 = z0.min(b);
            x1 = x1.max(c);
            z1 = z1.max(d);
        }
        if self.kind == TemplateKind::NetherFossil {
            x0 -= 12;
            z0 -= 12;
            x1 += 12;
            z1 += 12;
        }
        let mut nw = ChunkPos::new(x0 >> 4, z0 >> 4);
        let mut se = ChunkPos::new(x1 >> 4, z1 >> 4);
        if matches!(self.kind, TemplateKind::EndCity | TemplateKind::Mansion) {
            // createReferences only searches eight source chunks in each direction.
            nw.x = nw.x.max(self.source.x - 8);
            nw.z = nw.z.max(self.source.z - 8);
            se.x = se.x.min(self.source.x + 8);
            se.z = se.z.min(self.source.z + 8);
        }
        [nw, se]
    }

    /// Resolve the whole start in Z-major chunk order against an immutable
    /// terrain view. The reader receives absolute positions in the source
    /// neighborhood, up to three chunks away for ruin clusters, one for
    /// igloos and shipwrecks. End cities use the eight-chunk reference
    /// radius and one adjacent block for shape checks. All changes are returned in
    /// destination slices, so an error never leaves a partial placement.
    pub fn place(
        &self,
        registry: &RegistrySnapshot,
        read: impl Fn(Pos) -> u32,
    ) -> io::Result<Vec<TemplateSlice>> {
        self.place_window(registry, read, None)
    }

    /// Resolve an entire start or just a target's source grid and the
    /// neighboring chunks needed by the End city shape update pass.
    pub(in crate::terrain) fn place_window(
        &self,
        registry: &RegistrySnapshot,
        read: impl Fn(Pos) -> u32,
        target: Option<ChunkPos>,
    ) -> io::Result<Vec<TemplateSlice>> {
        self.place_window_transformed(registry, read, target, |_| None)
    }

    pub(in crate::terrain) fn place_window_transformed(
        &self,
        registry: &RegistrySnapshot,
        read: impl Fn(Pos) -> u32,
        target: Option<ChunkPos>,
        scope: impl Fn(ChunkPos) -> Option<crate::terrain::structure::PlacementScope>,
    ) -> io::Result<Vec<TemplateSlice>> {
        if self.kind == TemplateKind::NetherFossil {
            return self.place_fossil(registry, read);
        }
        let mut world = World::new(registry, &read, self.seed)?;
        world.city_solid = self.pieces[0].city.map(|c| c.solid);
        let mut pieces = self.pieces.clone();
        let [mut nw, mut se] = self.chunk_bounds();
        if let Some(target) = target {
            nw.x = nw.x.max(target.x - 2);
            nw.z = nw.z.max(target.z - 2);
            se.x = se.x.min(target.x + 2);
            se.z = se.z.min(target.z + 2);
        }
        let mut counts = Vec::new();
        for z in nw.z..=se.z {
            for x in nw.x..=se.x {
                let chunk = ChunkPos::new(x, z);
                let mut rng = WorldgenRandom::new(XoroshiroRandomSource::new(0));
                let decoration = rng.set_decoration_seed(self.seed, x << 4, z << 4);
                let (step, index) = self.order();
                rng.set_feature_seed(decoration, index, step);
                let mut began = false;
                for p in &mut pieces {
                    let [a, b, c, d, e, f] = p.bounds();
                    if (a >> 4..=d >> 4).contains(&x)
                        && (c >> 4..=f >> 4).contains(&z)
                        && b <= 319
                        && e >= -63
                    {
                        if !began {
                            world.placement = scope(chunk);
                            began = true;
                        }
                        p.place(self.kind, chunk, &mut rng, &mut world)?;
                    }
                }
                if let Some(mut scope) = world.placement.take() {
                    for edit in scope.replay_final_blocks() {
                        world.write(edit.pos, edit.state, edit.data);
                    }
                }
                counts.push((chunk, rng.count()));
            }
        }
        let start = self.nbt(&pieces);
        let mut slices = Vec::new();
        for (chunk, random_draws) in counts {
            if target.is_some_and(|t| (chunk.x - t.x).abs() > 1 || (chunk.z - t.z).abs() > 1) {
                continue;
            }
            let here = |p| inside(chunk, p);
            let mut block_entities: Vec<_> = world
                .entities
                .values()
                .filter(|e| here(e.pos))
                .cloned()
                .collect();
            block_entities.sort_by_key(|e| {
                let [x, y, z] = e.pos;
                [y, z, x]
            });
            slices.push(TemplateSlice {
                source: self.source,
                chunk,
                kind: self.kind,
                random_draws,
                start: start.clone(),
                blocks: world
                    .blocks
                    .iter()
                    .filter(|&(&pos, _)| here(pos))
                    .map(|(&pos, &id)| (pos, id))
                    .collect(),
                block_entities,
                pending_spawns: world
                    .spawns
                    .iter()
                    .filter(|(p, _)| here(*p))
                    .map(|(_, tag)| tag.clone())
                    .collect(),
                block_ticks: world
                    .block_ticks
                    .iter()
                    .filter(|t| here(t.pos))
                    .cloned()
                    .collect(),
                fluid_ticks: world
                    .fluid_ticks
                    .iter()
                    .filter(|t| here(t.pos))
                    .copied()
                    .collect(),
                water_ticks: world
                    .water_ticks
                    .iter()
                    .copied()
                    .filter(|&p| here(p))
                    .collect(),
            });
        }
        Ok(slices)
    }
}

impl Piece<'_> {
    fn adjust(
        &mut self,
        kind: TemplateKind,
        rng: &mut impl RandomSource,
        world: &World<'_>,
    ) -> io::Result<()> {
        let [x, y, z] = self.origin;
        if self.ruin.is_some() {
            self.base = Some(self.ruin_height(world)?);
        } else if kind == TemplateKind::Igloo {
            let [dx, _, dz] = self.template.offset;
            let [u, _, v] = self.transform([3 - dx, 0, -dz]);
            self.base = Some(y + world.height(u, v, false)? - 91);
        } else if self.base.is_none() {
            // The Java piece samples the unrotated footprint exactly once.
            let [width, height, depth] = self.template.size;
            let mut min = 320;
            let mut total = 0;
            for v in z..z + depth {
                for u in x..x + width {
                    let h = world.height(u, v, kind == TemplateKind::Shipwreck)?;
                    min = min.min(h);
                    total += h;
                }
            }
            self.base = Some(if kind == TemplateKind::Beached {
                min - height / 2 - rng.next_bounded(3)
            } else {
                total / (width * depth)
            });
        }
        Ok(())
    }

    fn place(
        &mut self,
        kind: TemplateKind,
        chunk: ChunkPos,
        rng: &mut impl RandomSource,
        world: &mut World<'_>,
    ) -> io::Result<()> {
        self.adjust(kind, rng, world)?;
        let [x, _, z] = self.origin;
        let mut selector = LegacyRandomSource::new(position_seed(x, self.base.unwrap(), z));
        let palette = &self.template.palettes[if kind == TemplateKind::Mansion {
            self.mirror as usize
        } else {
            selector.next_bounded(self.template.palettes.len() as i32) as usize
        }];
        let waterlogging = kind != TemplateKind::Igloo;
        let resolved = self.process_ruin(kind, world)?;
        let mut placed = Vec::new();
        let mut markers = Vec::new();
        let mut liquids = Waterlogging::default();
        for (i, b) in self.template.blocks.iter().enumerate() {
            let pos = self.transform(b.pos);
            if !inside(chunk, pos) || (self.city.is_some() && !(1..256).contains(&pos[1])) {
                continue;
            }
            if let Some(marker) = b.marker {
                markers.push((pos, marker));
                continue;
            }
            let states = palette[b.state];
            let mut id = states[self.rotation];
            let mut archaeology = false;
            if self.ruin.is_some() {
                let Some(replacement) = resolved[i] else {
                    continue;
                };
                archaeology = replacement != id;
                id = replacement;
            }
            let meta = world
                .registry
                .block_metadata(id)
                .ok_or_else(|| invalid("invalid template runtime id"))?;
            if waterlogging
                && kind != TemplateKind::Mansion
                && meta.is_air
                && !self.city.is_some_and(|c| c.overwrite)
            {
                continue;
            }
            if waterlogging {
                let wet = if archaeology {
                    id
                } else {
                    states[self.rotation + 4]
                };
                id = world.restore(&mut liquids, pos, id, wet)?;
            }
            let data = if !archaeology && let Some(tag) = &b.normalized {
                // The initial load and the later data marker use separate
                // random draws, even when the marker replaces this seed.
                if b.randomizable {
                    rng.next_long();
                }
                Some(tag.clone())
            } else {
                None
            };
            world.set_with_data(pos, id, data);
            placed.push(pos);
            if archaeology {
                ruin::archaeology(kind, pos, world)?;
            }
        }
        world.fill_liquids(liquids)?;
        world.finish(&placed, false)?;
        for entity in &self.template.entities {
            let pos = self.transform(entity.block);
            if inside(chunk, pos) {
                world.spawn(
                    pos,
                    entity.spawn(
                        pos,
                        self.rotation,
                        self.template.pivot,
                        [self.origin[0], self.base.unwrap(), self.origin[2]],
                    ),
                );
            }
        }
        for (pos, marker) in markers {
            if kind == TemplateKind::Mansion {
                self.mansion_marker(world, pos, marker, rng)?;
                continue;
            }
            if matches!(marker, Marker::Sentry | Marker::Elytra) {
                let mut request = Compound::new();
                if matches!(marker, Marker::Elytra) {
                    request.insert(
                        "facing",
                        Tag::String(["south", "west", "north", "east"][self.rotation].into()),
                    );
                }
                request.insert("block", Tag::IntArray(pos.to_vec()));
                if matches!(marker, Marker::Elytra) {
                    request.insert("id", Tag::String("minecraft:item_frame".into()));
                    request.insert("item", Tag::String("minecraft:elytra".into()));
                } else {
                    request.insert("id", Tag::String("minecraft:shulker".into()));
                }
                world.spawn(pos, request);
                continue;
            }
            let Marker::LootBelow(loot_table) = marker else {
                self.ruin_marker(marker, pos, rng, world)?;
                continue;
            };
            if !waterlogging {
                world.set(pos, world.air);
            }
            let [x, y, z] = pos;
            let pos = [x, y - 1, z];
            if let Some(chest) = world.entities.get_mut(&pos)
                && chest.block == "minecraft:chest"
            {
                chest.data = GeneratedChest {
                    pos,
                    loot_table,
                    loot_seed: rng.next_long(),
                }
                .to_nbt();
            }
        }
        if self.template.name == TOP {
            let [x, y, z] = self.transform([3, 0, 5]);
            let below = [x, y - 1, z];
            if !world.meta(below)?.is_air && world.state(below)?.name != "minecraft:ladder" {
                let snow = world
                    .registry
                    .default_block_state("minecraft:snow_block")
                    .ok_or_else(|| invalid("missing snow"))?;
                world.set([x, y, z], snow);
            }
        }
        Ok(())
    }
}

impl Entity {
    pub(super) fn spawn(&self, block: Pos, rotation: usize, pivot: Pos, origin: Pos) -> Compound {
        let [x, y, z] = self.local;
        let [a, _, b] = pivot.map(f64::from);
        let (u, v) = match rotation {
            1 => (a + b + 1. - z, b - a + x),
            2 => (a + a + 1. - x, b + b + 1. - z),
            3 => (a - b + z, a + b + 1. - x),
            _ => (x, z),
        };
        let [ox, oy, oz] = origin;
        let coordinates = [u + f64::from(ox), y + f64::from(oy), v + f64::from(oz)];
        let mut data = self.tag.clone();
        data.remove("UUID");
        data.insert(
            "Pos",
            Tag::List(coordinates.map(|n| Tag::Double(n.to_bits())).to_vec()),
        );
        let mut request = Compound::new();
        request.insert("id", data.get("id").unwrap().clone());
        request.insert("block", Tag::IntArray(block.to_vec()));
        request.insert("rotation", Tag::String(ROTATIONS[rotation].into()));
        request.insert("entity", Tag::Compound(data));
        request
    }
}
