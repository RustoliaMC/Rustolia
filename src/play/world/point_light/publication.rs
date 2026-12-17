//! Only a complete light calculation can be reused by the owner. Keep it
//! beside the holder, separate from copied NBT and partial terrain saves.
use super::{Arc, ChunkData, ChunkPos, Light, Point, Terrain, Weak};
use crate::lighting::ChunkLight;
use crate::play::world::World;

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

impl World {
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
