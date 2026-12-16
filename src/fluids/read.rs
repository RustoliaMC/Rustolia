use super::{FluidKind, FluidState, Fluids, State};
use crate::protocol::invalid;
use crate::registry::RegistrySnapshot;
use std::{
    fs::File,
    io::{self, Read},
    path::Path,
};

const MAX_BYTES: u64 = 8 << 20;

struct Reader<'a>(&'a [u8]);
impl Reader<'_> {
    fn bytes<const N: usize>(&mut self) -> io::Result<[u8; N]> {
        let (head, tail) = self
            .0
            .split_at_checked(N)
            .ok_or_else(|| invalid("truncated fluid snapshot"))?;
        self.0 = tail;
        Ok(head.try_into().unwrap())
    }
    fn int(&mut self) -> io::Result<u32> {
        Ok(u32::from_be_bytes(self.bytes()?))
    }
    fn short(&mut self) -> io::Result<u16> {
        Ok(u16::from_be_bytes(self.bytes()?))
    }
}

impl Fluids {
    pub fn load(path: impl AsRef<Path>, registry: &RegistrySnapshot) -> io::Result<Self> {
        let mut bytes = Vec::new();
        File::open(path)?
            .take(MAX_BYTES + 1)
            .read_to_end(&mut bytes)?;
        Self::from_bytes(&bytes, registry)
    }

    pub fn from_bytes(bytes: &[u8], registry: &RegistrySnapshot) -> io::Result<Self> {
        if !(24..=MAX_BYTES as usize).contains(&bytes.len()) {
            return Err(invalid("invalid fluid snapshot size"));
        }
        let (bytes, tail) = bytes.split_at(bytes.len() - 4);
        let mut crc = flate2::Crc::new();
        crc.update(bytes);
        if crc.sum().to_be_bytes() != tail {
            return Err(invalid("invalid fluid checksum"));
        }
        let mut data = Reader(bytes);
        if data.bytes::<4>()? != *b"RFLD"
            || data.int()? != 1
            || data.int()? != registry.protocol_version()
            || data.int()? != registry.data_version()
            || data.int()? as usize != registry.block_states().len()
        {
            return Err(invalid("incompatible fluid snapshot"));
        }
        let mut fluid_states = Vec::new();
        for raw in registry.fluid_states() {
            if raw.name == "minecraft:empty" {
                fluid_states.push(None);
                continue;
            }
            let kind = FluidKind::from_name(&raw.name)
                .ok_or_else(|| invalid("unsupported fluid registry"))?;
            let mut amount = kind.source().then_some(8);
            let mut falling = None;
            for (name, value) in raw.pairs() {
                match name {
                    "falling" => falling = value.parse().ok(),
                    "level" => amount = value.parse::<u8>().ok().filter(|v| (1..=8).contains(v)),
                    _ => return Err(invalid("unsupported fluid property")),
                }
            }
            fluid_states.push(Some(FluidState {
                kind,
                amount: amount.ok_or_else(|| invalid("invalid fluid amount"))?,
                falling: falling.ok_or_else(|| invalid("invalid falling flag"))?,
            }));
        }
        let mut states = Vec::with_capacity(registry.block_states().len());
        for (i, block) in registry.block_states().iter().enumerate() {
            let id = u32::from(data.short()?);
            let fluid_id = u32::from(data.short()?);
            let flags = data.short()?;
            let wet = data.int()?;
            let mut wet = (wet != u32::MAX).then_some(wet);
            let mut faces = [0; 6];
            for face in &mut faces {
                *face = data.short()?;
            }
            let metadata = registry
                .block_metadata(i as u32)
                .ok_or_else(|| invalid("missing fluid block metadata"))?;
            if registry.name("minecraft:block", id) != Some(block.name.as_str())
                || metadata.fluid_state != fluid_id
                || flags >= 512
            {
                return Err(invalid("invalid fluid block row"));
            }
            let fluid = fluid_states[fluid_id as usize];
            if let Some(raw_wet) = wet {
                let target = registry
                    .block_state(raw_wet)
                    .ok_or_else(|| invalid("unknown waterlogged state"))?;
                if target.name != block.name
                    || !block.pairs().any(|p| p == ("waterlogged", "false"))
                    || !target.pairs().eq(block.pairs().map(|(key, value)| {
                        (key, if key == "waterlogged" { "true" } else { value })
                    }))
                {
                    return Err(invalid("invalid waterlogged state mapping"));
                }
                // The table records setValue(WATERLOGGED, true). CandleBlock and
                // CampfireBlock also clear LIT in placeLiquid before publication.
                if (target.pairs().any(|(key, _)| key == "candles")
                    || crate::chunk::Campfire::named(&target.name))
                    && target.pairs().any(|pair| pair == ("lit", "true"))
                {
                    let pairs: Vec<_> = target
                        .pairs()
                        .map(|(key, value)| (key, if key == "lit" { "false" } else { value }))
                        .collect();
                    wet = Some(
                        registry
                            .block_state_id(&target.name, &pairs)
                            .ok_or_else(|| invalid("unknown extinguished block state"))?,
                    );
                }
            }
            let liquid = matches!(block.name.as_str(), "minecraft:water" | "minecraft:lava");
            states.push(State {
                fluid,
                flags,
                wet,
                faces,
                liquid,
            });
        }
        let face_count = data.int()? as usize;
        if !(1..=2048).contains(&face_count)
            || data.0.len() != face_count * face_count
            || data.0.iter().any(|&b| b > 1)
            || states
                .iter()
                .any(|s| s.faces.iter().any(|&f| usize::from(f) >= face_count))
        {
            return Err(invalid("invalid fluid face table"));
        }
        let levels = |name: &str| -> io::Result<[u32; 16]> {
            let mut ids = [0; 16];
            for (level, id) in ids.iter_mut().enumerate() {
                *id = registry
                    .block_state_id(name, &[("level", &level.to_string())])
                    .ok_or_else(|| invalid("missing liquid level"))?;
            }
            Ok(ids)
        };
        let base = |name: &str| {
            registry
                .default_block_state(name)
                .ok_or_else(|| invalid("missing fluid interaction state"))
        };
        let block_tags = crate::canvas_runtime::world::block::BlockTagCache::from_fluid_holding(
            registry,
            |id| states.get(id as usize).map(|state| state.flags & 1 != 0),
        );
        Ok(Self {
            block_tags: block_tags.into(),
            states: states.into(),
            face_count,
            pass: data.0.into(),
            dimension: None,
            void_air: base("minecraft:void_air")?,
            water: levels("minecraft:water")?,
            lava: levels("minecraft:lava")?,
            air: base("minecraft:air")?,
            obsidian: base("minecraft:obsidian")?,
            cobblestone: base("minecraft:cobblestone")?,
            stone: base("minecraft:stone")?,
            basalt: base("minecraft:basalt")?,
            soul_soil: base("minecraft:soul_soil")?,
            blue_ice: base("minecraft:blue_ice")?,
        })
    }
}
