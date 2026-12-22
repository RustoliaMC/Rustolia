//! Only a complete light calculation can be reused by the owner. Keep it
//! beside the holder, separate from copied NBT and partial terrain saves.
use super::{Arc, ChunkData, ChunkPos, Light, Point, Terrain, Weak};
use crate::lighting::ChunkLight;
use crate::play::world::{RequestMode, World};
use std::collections::{HashMap, HashSet};
use std::io;
use std::sync::atomic::Ordering;

// Most light arrays are either empty or entirely sunlit.
enum Nibbles {
    Uniform(u8),
    Packed(Box<[u8]>),
}

impl Nibbles {
    fn pack(layer: Option<&[u8]>) -> Self {
        match layer {
            None => Self::Uniform(0),
            Some(b) if b == [0; 2048] => Self::Uniform(0),
            Some(b) if b == [255; 2048] => Self::Uniform(15),
            Some(b) => Self::Packed(b.into()),
        }
    }

    fn bytes(&self) -> &[u8] {
        match self {
            Self::Uniform(0) => &[0; 2048],
            Self::Uniform(_) => &[255; 2048],
            Self::Packed(bytes) => bytes,
        }
    }

    fn get(&self, offset: usize) -> u8 {
        match self {
            Self::Uniform(level) => *level,
            Self::Packed(bytes) => (bytes[offset >> 1] >> (4 * (offset & 1))) & 15,
        }
    }
}

pub(in crate::play::world) struct PublishedLight {
    inputs: Box<[Weak<ChunkData>]>,
    bottom: i32,
    sections: Box<[(Option<Nibbles>, Nibbles)]>,
}

impl PublishedLight {
    pub(in crate::play::world) fn packet(
        &self,
        center: ChunkPos,
        inputs: &std::collections::HashMap<ChunkPos, &Arc<ChunkData>>,
    ) -> Option<crate::chunk_wire::LightPacket> {
        if !neighbors(center).zip(&self.inputs).all(|(pos, source)| {
            inputs
                .get(&pos)
                .is_some_and(|&data| source.as_ptr() == Arc::as_ptr(data))
        }) {
            return None;
        }
        Some(crate::chunk_wire::LightPacket::from_layers(
            center,
            self.sections
                .iter()
                .map(|(sky, block)| (sky.as_ref().map(Nibbles::bytes), Some(block.bytes()))),
        ))
    }
}

fn neighbors(center: ChunkPos) -> impl Iterator<Item = ChunkPos> {
    (-1..=1).flat_map(move |dz| (-1..=1).map(move |dx| ChunkPos::new(center.x + dx, center.z + dz)))
}

fn same_blocks(a: &ChunkData, b: &ChunkData) -> bool {
    fn sections(chunk: &ChunkData) -> impl Iterator<Item = &crate::chunk::ChunkSection> {
        chunk
            .sections()
            .iter()
            .filter(|s| s.block_palette().is_some())
    }
    let packed = |section: &crate::chunk::ChunkSection| section.y();
    sections(a).map(packed).eq(sections(b).map(packed))
        && sections(a).zip(sections(b)).all(|(a, b)| {
            a.block_palette() == b.block_palette() && a.block_storage() == b.block_storage()
        })
}

impl World {
    pub(in crate::play::world) fn persist_stream_light<'a>(
        &self,
        center: ChunkPos,
        chunks: &mut [Arc<ChunkData>],
        lights: impl Iterator<Item = &'a ChunkLight>,
    ) -> io::Result<()> {
        if (self.save.is_copy() && !self.in_place_java()) || self.dirty.stream_light_backpressured()
        {
            return Ok(());
        }
        let inputs: HashMap<_, _> = chunks.iter().map(|c| (c.pos(), c)).collect();
        let mut updates = HashMap::new();
        for light in lights {
            let pos = light.pos();
            // Only the tile interior has a complete halo. Preserve existing
            // complete Anvil layers even if they predate the lit marker.
            if !neighbors(pos).all(|p| inputs.get(&p).is_some_and(|c| c.block_revision() == 0)) {
                continue;
            }
            let source = inputs[&pos];
            let bottom = source.min_section_y() - 1;
            if self.save.saved_light_invalidated(pos)
                || source.is_lit()
                || light.layers().enumerate().all(|(i, (sky, _))| {
                    source.section(bottom + i as i32).is_some_and(|section| {
                        section.block_light_bytes().is_some()
                            && (sky.is_none() || section.sky_light_bytes().is_some())
                    })
                })
            {
                continue;
            }
            let mut lit = (**source).clone();
            for (i, (sky, block)) in light.layers().enumerate() {
                lit.set_section_light(
                    bottom + i as i32,
                    block.map(<[u8]>::to_vec),
                    sky.map(<[u8]>::to_vec),
                )
                .map_err(io::Error::other)?;
            }
            lit.mark_lit();
            updates.insert(pos, Arc::new(lit));
        }
        if updates.is_empty() {
            return Ok(());
        }
        let inputs: HashMap<_, _> = inputs.into_iter().map(|(p, c)| (p, c.clone())).collect();
        let dirty = self.dirty.clone();
        let applied = self.dispatch(center, RequestMode::FullTile, move |live| {
            if dirty.stream_light_backpressured() {
                updates.clear();
                return updates;
            }
            // Validate against the entire original halo on its owner before
            // swapping any pointers. An overlapping tile may have published
            // light on a neighbor since capture, so compare its block data
            // when the publication identity alone cannot establish validity.
            let unchanged: HashSet<_> = inputs
                .iter()
                .filter_map(|(&pos, source)| {
                    let loaded = live.get(&pos)?;
                    let current = loaded.chunk.read().unwrap();
                    (loaded.writing.strong_count() == 0
                        && loaded.chunk.light.load(Ordering::Acquire) == 0
                        && current.block_revision() == 0
                        && (Arc::ptr_eq(&current, source) || same_blocks(&current, source)))
                    .then_some(pos)
                })
                .collect();
            updates.retain(|&pos, _| {
                neighbors(pos).all(|p| unchanged.contains(&p))
                    && live.get(&pos).is_some_and(|c| {
                        c.editable && Arc::ptr_eq(&c.chunk.read().unwrap(), &inputs[&pos])
                    })
            });
            // Different region owners share the same budget. Check it as
            // each publication enters the dirty set.
            updates.retain(|&pos, lit| dirty.try_publish_stream_light(&live[&pos], lit));
            updates
        })?;
        for chunk in chunks {
            if let Some(lit) = applied.get(&chunk.pos()) {
                *chunk = lit.clone();
            }
        }
        Ok(())
    }

    pub(in crate::play) fn publish_light<'a>(
        &self,
        columns: impl Iterator<Item = &'a Arc<ChunkData>>,
        lights: &[ChunkLight],
    ) {
        if (self.save.is_copy() && !self.in_place_java()) || lights.len() < 9 {
            return;
        }
        let inputs = columns
            .map(|c| (c.pos(), c))
            .collect::<std::collections::HashMap<_, _>>();
        for light in lights {
            let center = light.pos();
            if !neighbors(center).all(|p| inputs.contains_key(&p)) {
                continue;
            }
            let holder = self
                .index
                .lock()
                .unwrap()
                .get(&center)
                .and_then(Weak::upgrade);
            let Some(holder) = holder else { continue };
            let snapshot = inputs[&center];
            if !Arc::ptr_eq(&holder.read().unwrap(), snapshot) {
                continue;
            }
            let result = PublishedLight {
                inputs: neighbors(center)
                    .map(|p| Arc::downgrade(inputs[&p]))
                    .collect(),
                bottom: snapshot.min_section_y() - 1,
                sections: light
                    .layers()
                    .map(|(sky, block)| {
                        (
                            sky.map(|sky| Nibbles::pack(Some(sky))),
                            Nibbles::pack(block),
                        )
                    })
                    .collect(),
            };
            *holder.light_data.lock().unwrap() = Some(result);
        }
    }
}

impl Light {
    // Never wait on a connection or a light worker from an owner. Also
    // reject a result after a local copy-on-write edit in a farming batch.
    pub(super) fn published(&self, terrain: &Terrain, [x, y, z]: Point) -> Option<(u8, u8)> {
        let center = ChunkPos::new(x >> 4, z >> 4);
        let holder = self
            .holders
            .as_ref()?
            .try_lock()
            .ok()?
            .get(&center)?
            .upgrade()?;
        let guard = holder.light_data.try_lock().ok()?;
        let light = guard.as_ref()?;
        for (p, source) in neighbors(center).zip(&light.inputs) {
            if source.as_ptr() != Arc::as_ptr(terrain.get(&p)?) {
                return None;
            }
        }
        let (sky, block) = light.sections.get(((y >> 4) - light.bottom) as usize)?;
        let offset = ((x & 15) | ((z & 15) << 4) | ((y & 15) << 8)) as usize;
        Some((
            sky.as_ref().map_or(0, |sky| sky.get(offset)),
            block.get(offset),
        ))
    }
}
