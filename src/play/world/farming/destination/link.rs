//! TheEndGatewayBlockEntity's two-pass outer island search. The search
//! holds a subscription at the original gateway. Only a destination owner
//! edits the island, then the original owner records the return address.
use super::*;
use crate::nbt::Tag;
use crate::random::LegacyRandomSource;
use crate::terrain::{GeneratedGateway, island_cells};
use crate::ticket::{BLOCK_TICKING_LEVEL, FULL_CHUNK_LEVEL};

impl World {
    pub(in crate::play) fn queue_gateway(
        self: &Arc<Self>,
        from: Pos,
        view: &View,
    ) -> io::Result<()> {
        if (self.copied() && !self.in_place_java())
            || self.dimension() != BuiltinDimension::End
            || !Arc::ptr_eq(&self.live, &view.window.live)
            || !view.window.visible.contains_key(&cell(from))
        {
            return Ok(());
        }
        let window = view.window.clone();
        self.gateway_job(from, move |world| {
            let _subscription = window;
            world.link_gateway(from)
        })
    }

    pub(in crate::play) fn link_gateway(&self, from: Pos) -> io::Result<()> {
        if TickWorld::is_worker()
            || (self.copied() && !self.in_place_java())
            || self.dimension() != BuiltinDimension::End
        {
            return Ok(());
        }
        let center = cell(from);
        let ticket = self.next.fetch_add(1, Ordering::Relaxed);
        self.live
            .add_ticket(center, ticket, BLOCK_TICKING_LEVEL, 0)
            .map_err(io::Error::other)?;
        let result = self.pair_gateway(from);
        let released = self
            .live
            .remove_ticket(center, ticket, BLOCK_TICKING_LEVEL)
            .map_err(io::Error::other);
        result.and(released.map(|_| ()))
    }

    fn pair_gateway(&self, from: Pos) -> io::Result<()> {
        let center = cell(from);
        let origin = self.portal_columns(center, vec![(center, FULL_CHUNK_LEVEL)])?;
        let Some(source) = origin.chunk(center) else {
            return Ok(());
        };
        if !source.has_end_exit(from, true)? || source.gateway_exit(from)?.is_some() {
            return Ok(());
        }
        let Some((around, island, ready)) = self.search_gateway(from)? else {
            return Ok(());
        };
        let Some(exit) = self.place_return_gateway(from, around, island, &ready)? else {
            return Ok(());
        };
        let owner = self.live.clone();
        self.apply_player_patch(center, vec![center], (), move |patch, _| {
            let Some(data) = patch.terrain.get_mut(&center) else {
                return Ok(Decision::Return(()));
            };
            if !owner.owns(center)
                || patch.writing.contains(&center)
                || !data.has_end_exit(from, true)?
                || data.gateway_exit(from)?.is_some()
            {
                return Ok(Decision::Return(()));
            }
            let exact = data.gateway_exact(from)?;
            Arc::make_mut(data).set_gateway_exit(from, exit, exact)?;
            // Only the block entity changed. Include its column explicitly
            // without running any block replacement or neighbor callbacks.
            patch.batch.updated.insert(center, data.clone());
            Ok(Decision::Publish(()))
        })
    }

    fn search_gateway(&self, [x, _, z]: Pos) -> io::Result<Option<(Pos, bool, PortalSnapshot)>> {
        let Some(registry) = self.registry.as_deref() else {
            return Ok(None);
        };
        let (x, z) = (f64::from(x), f64::from(z));
        let length = (x * x + z * z).sqrt();
        let (dx, dz) = if length < 1e-4 {
            (0., 0.)
        } else {
            (x / length, z / length)
        };
        let (mut x, mut z) = (dx * 1024., dz * 1024.);
        let mut outward = false;
        let mut steps = 16;
        loop {
            let key = ChunkPos::new((x / 16.).floor() as i32, (z / 16.).floor() as i32);
            let snapshot = self.portal_columns(key, vec![(key, FULL_CHUNK_LEVEL)])?;
            let Some(chunk) = snapshot.chunk(key) else {
                return Ok(None);
            };
            let top = highest_section(chunk);
            // Match Folia's callback loop, including the outward step on
            // the iteration where the inward search first encounters air.
            if outward != top.is_none() {
                steps = 0;
            }
            if steps == 0 {
                if outward {
                    let landing = top.and_then(|max| nearest_stone(chunk, registry, max));
                    let around =
                        landing.unwrap_or([(x + 0.5).floor() as i32, 75, (z + 0.5).floor() as i32]);
                    return Ok(Some((around, landing.is_none(), snapshot)));
                }
                outward = true;
                steps = 16;
            } else {
                steps -= 1;
            }
            let step = if outward { 16. } else { -16. };
            x += dx * step;
            z += dz * step;
        }
    }

    fn place_return_gateway(
        &self,
        from: Pos,
        around: Pos,
        island: bool,
        ready: &PortalSnapshot,
    ) -> io::Result<Option<Pos>> {
        let center = cell(around);
        let _window = self.open_window(center, None, Some(ready))?;
        let columns: Vec<_> = grid(center).collect();
        let owner = self.live.clone();
        self.apply_player_patch(center, columns.clone(), None, move |patch, _| {
            let defer = || Ok(Decision::Return(None));
            if columns.iter().any(|key| {
                !owner.owns(*key) || !patch.terrain.contains_key(key) || patch.writing.contains(key)
            }) {
                return defer();
            }
            // A source publication can be retried after a durable return
            // portal. Never stack another gateway on its bedrock roof.
            for key in &columns {
                if let Some(exit) = existing_return(&patch.terrain[key], from)? {
                    return Ok(Decision::Return(Some(exit)));
                }
            }
            if island {
                let mut random = LegacyRandomSource::new(crate::protocol::pack_position(around));
                let mut cells = Vec::new();
                island_cells(&mut random, around, |p| cells.push(p));
                for pos in cells {
                    if !defeat::place(patch, pos, BlockState::new("minecraft:end_stone"), false)? {
                        return defer();
                    }
                }
            }
            let [x, y, z] = tallest(patch, around)?;
            let pos = [x, y + 10, z];
            if !BuiltinDimension::End.build_range().contains(&(pos[1] + 2)) {
                return defer();
            }
            let gate = GeneratedGateway { pos };
            for (p, block) in gate.blocks(
                "minecraft:end_gateway",
                "minecraft:bedrock",
                "minecraft:air",
            ) {
                if !defeat::place(patch, p, BlockState::new(block), false)? {
                    return defer();
                }
            }
            let data = patch.terrain.get_mut(&cell(pos)).unwrap();
            if data.gateway_exit(pos)?.is_some() {
                return defer();
            }
            Arc::make_mut(data).set_gateway_exit(pos, from, false)?;
            Ok(Decision::Publish(Some(pos)))
        })
    }
}

fn existing_return(chunk: &ChunkData, from: Pos) -> io::Result<Option<Pos>> {
    for tag in chunk.block_entities().map_err(io::Error::other)? {
        let Tag::Compound(data) = tag else {
            continue;
        };
        if !matches!(data.get("id"),Some(Tag::String(n)) if *n=="minecraft:end_gateway") {
            continue;
        }
        let (Some(&Tag::Int(x)), Some(&Tag::Int(y)), Some(&Tag::Int(z))) =
            (data.get("x"), data.get("y"), data.get("z"))
        else {
            continue;
        };
        let p = [x, y, z];
        if chunk.has_end_exit(p, true)? && chunk.gateway_exit(p)? == Some((from, false)) {
            return Ok(Some(p));
        }
    }
    Ok(None)
}

fn highest_section(data: &ChunkData) -> Option<i32> {
    let filled = |b: &BlockState| {
        *b.name() != "minecraft:air"
            && *b.name() != "minecraft:cave_air"
            && *b.name() != "minecraft:void_air"
    };
    (0..16).rev().find_map(|y| {
        let section = data.section(y)?;
        let states = section.block_palette()?;
        // A palette can retain unused entries after the last block is mined.
        if !states.iter().any(filled) {
            return None;
        }
        (states.len() == 1 || (0..4096).any(|i| section.block_at(i).is_some_and(filled)))
            .then_some(y * 16 + 15)
    })
}

fn nearest_stone(chunk: &ChunkData, registry: &RegistrySnapshot, max: i32) -> Option<Pos> {
    let mut best = None;
    let mut distance = f64::INFINITY;
    let x0 = chunk.pos().x * 16;
    let z0 = chunk.pos().z * 16;
    // BlockPos.betweenClosed visits X first, then Y and finally Z.
    for z in z0..z0 + 16 {
        for y in 30..=max {
            for x in x0..x0 + 16 {
                if !chunk
                    .block(x, y, z)
                    .is_some_and(|s| *s.name() == "minecraft:end_stone")
                {
                    continue;
                }
                if !(1..=2).all(|dy| {
                    y + dy >= 256
                        || chunk
                            .block(x, y + dy, z)
                            .and_then(|s| registry.chunk_metadata(s))
                            .is_some_and(|m| !m.full_collision)
                }) {
                    continue;
                }
                let d = [x, y, z]
                    .map(|v| (f64::from(v) + 0.5).powi(2))
                    .into_iter()
                    .sum::<f64>();
                if d < distance {
                    distance = d;
                    best = Some([x, y, z]);
                }
            }
        }
    }
    best
}

fn tallest(patch: &Patch<'_>, around: Pos) -> io::Result<Pos> {
    let mut best = None;
    let mut tops = HashMap::new();
    for x in around[0] - 16..=around[0] + 16 {
        for z in around[2] - 16..=around[2] + 16 {
            let key = cell([x, 0, z]);
            let chunk = &patch.terrain[&key];
            let top = *tops
                .entry(key)
                .or_insert_with(|| highest_section(chunk).unwrap_or(0));
            let bottom = best.map_or(0, |p: Pos| p[1]);
            for y in (bottom + 1..=top).rev() {
                let Some(block) = chunk.block(x, y, z) else {
                    continue;
                };
                if *block.name() == "minecraft:air" {
                    continue;
                }
                if patch
                    .registry
                    .chunk_metadata(block)
                    .ok_or_else(|| invalid("unknown gateway surface"))?
                    .full_collision
                {
                    best = Some([x, y, z]);
                    break;
                }
            }
        }
    }
    Ok(best.unwrap_or(around))
}
