use super::*;
use crate::protocol::invalid;
use crate::registry::RegistrySnapshot;
use std::{
    fs::File,
    io::{self, Read},
    path::Path,
};

const LIMIT: usize = 16 << 20;
struct Reader<'a>(&'a [u8]);
impl Reader<'_> {
    fn bytes<const N: usize>(&mut self) -> io::Result<[u8; N]> {
        let (v, rest) = self
            .0
            .split_at_checked(N)
            .ok_or_else(|| invalid("truncated target snapshot"))?;
        self.0 = rest;
        Ok(v.try_into().unwrap())
    }
    fn int(&mut self) -> io::Result<u32> {
        Ok(u32::from_be_bytes(self.bytes()?))
    }
    fn short(&mut self) -> io::Result<u16> {
        Ok(u16::from_be_bytes(self.bytes()?))
    }
}

impl Targeting {
    pub fn load(path: impl AsRef<Path>, registry: &RegistrySnapshot) -> io::Result<Self> {
        let mut bytes = Vec::new();
        File::open(path)?
            .take(LIMIT as u64 + 1)
            .read_to_end(&mut bytes)?;
        Self::from_bytes(&bytes, registry)
    }

    pub fn from_bytes(bytes: &[u8], registry: &RegistrySnapshot) -> io::Result<Self> {
        if !(24..=LIMIT).contains(&bytes.len()) {
            return Err(invalid("invalid target snapshot size"));
        }
        let (body, tail) = bytes.split_at(bytes.len() - 4);
        let mut crc = flate2::Crc::new();
        crc.update(body);
        let mut input = Reader(body);
        if crc.sum().to_be_bytes() != tail
            || input.bytes::<4>()? != *b"RTGT"
            || input.int()? != 1
            || input.int()? != registry.protocol_version()
            || input.int()? != registry.data_version()
            || input.int()? as usize != registry.block_states().len()
        {
            return Err(invalid("incompatible target snapshot"));
        }
        let mut states = Vec::with_capacity(registry.block_states().len());
        for state in registry.block_states() {
            let block = u32::from(input.short()?);
            let [flags] = input.bytes()?;
            let horizontal = f32::from_bits(input.int()?);
            let vertical = f32::from_bits(input.int()?);
            if registry.id("minecraft:block", &state.name) != Some(block)
                || flags > 127
                || !(0.0..=1.).contains(&horizontal)
                || !(0.0..=1.).contains(&vertical)
            {
                return Err(invalid("invalid target block"));
            }
            states.push(TargetState {
                flags,
                horizontal,
                vertical,
                outlines: [input.short()?, input.short()?, input.short()?],
            });
        }
        let count = input.int()? as usize;
        if count > 65536
            || states
                .iter()
                .any(|s| s.outlines.iter().any(|&id| usize::from(id) >= count))
        {
            return Err(invalid("invalid target shape index"));
        }
        let mut shapes = Vec::with_capacity(count);
        for _ in 0..count {
            let n = input.int()? as usize;
            if n > 4096 {
                return Err(invalid("invalid target box count"));
            }
            let mut boxes = vec![[0.; 6]; n];
            for b in &mut boxes {
                for v in &mut *b {
                    *v = f64::from_be_bytes(input.bytes()?);
                }
                if b.iter().any(|v| !(-16.0..=16.).contains(v)) || (0..3).any(|i| b[i] >= b[i + 3])
                {
                    return Err(invalid("invalid target box"));
                }
            }
            shapes.push(boxes);
        }
        if !input.0.is_empty() {
            return Err(invalid("trailing target data"));
        }
        Ok(Self { states, shapes })
    }
}
