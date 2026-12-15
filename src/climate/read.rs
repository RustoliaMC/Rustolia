use super::sampler::{Knot, Spline};
use super::*;
use crate::registry::RegistrySnapshot;
use flate2::Crc;
use std::fs::File;
use std::io::Read;
use std::path::Path;

const MAX_BYTES: usize = 8 * 1024 * 1024;
const BIOMES: &str = "minecraft:worldgen/biome";

struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> io::Result<&'a [u8]> {
        let (bytes, remaining) = self
            .0
            .split_at_checked(n)
            .ok_or_else(|| invalid("truncated climate snapshot"))?;
        self.0 = remaining;
        Ok(bytes)
    }

    fn number(&mut self) -> io::Result<u32> {
        Ok(u32::from_be_bytes(self.take(4)?.try_into().unwrap()))
    }

    fn coordinate(&mut self) -> io::Result<i64> {
        Ok(i64::from(self.number()? as i32))
    }

    fn float(&mut self) -> io::Result<f32> {
        let value = f32::from_bits(self.number()?);
        if !value.is_finite() {
            return Err(invalid("invalid climate spline number"));
        }
        Ok(value)
    }

    fn spline(&mut self, depth: usize, budget: &mut usize) -> io::Result<Spline> {
        if depth > 16 || *budget == 0 {
            return Err(invalid("climate spline exceeds size limits"));
        }
        *budget -= 1;
        let tag = self.take(1)?[0];
        if tag == 0 {
            return Ok(Spline::Constant(self.float()?));
        }
        let count = self.number()? as usize;
        if tag > 3 || !(1..=128).contains(&count) || count > *budget {
            return Err(invalid("invalid climate spline header"));
        }
        let mut knots = Vec::with_capacity(count);
        for _ in 0..count {
            let location = self.float()?;
            if knots.last().is_some_and(|k: &Knot| k.location >= location) {
                return Err(invalid("unsorted climate spline"));
            }
            knots.push(Knot {
                location,
                derivative: self.float()?,
                value: self.spline(depth + 1, budget)?,
            });
        }
        Ok(Spline::Curve {
            axis: usize::from(tag - 1),
            knots,
        })
    }

    fn name(&mut self) -> io::Result<&'a str> {
        let len = u16::from_be_bytes(self.take(2)?.try_into().unwrap());
        std::str::from_utf8(self.take(len as usize)?).map_err(|_| invalid("invalid climate name"))
    }

    fn preset(&mut self, expected: &str, registry: &RegistrySnapshot) -> io::Result<ParameterList> {
        if self.name()? != expected {
            return Err(invalid("missing climate preset"));
        }
        let count = self.number()? as usize;
        if count == 0 || count > MAX_ENTRIES || count > self.0.len() / 54 {
            return Err(invalid("invalid climate point count"));
        }
        let mut points = Vec::with_capacity(count);
        for _ in 0..count {
            let mut axes = [Parameter::point(0.); 6];
            for axis in &mut axes {
                axis.min = self.coordinate()?;
                axis.max = self.coordinate()?;
            }
            let offset = self.coordinate()?;
            let biome = registry
                .id(BIOMES, self.name()?)
                .ok_or_else(|| invalid("unknown climate biome"))?;
            points.push(ParameterPoint {
                axes,
                offset,
                biome,
            });
        }
        ParameterList::new(points)
    }
}

impl Climate {
    pub fn load(path: impl AsRef<Path>, registry: &RegistrySnapshot) -> io::Result<Self> {
        let mut bytes = Vec::new();
        File::open(path)?
            .take(MAX_BYTES as u64 + 1)
            .read_to_end(&mut bytes)?;
        Self::from_bytes(&bytes, registry)
    }

    pub fn from_bytes(data: &[u8], registry: &RegistrySnapshot) -> io::Result<Self> {
        if data.len() > MAX_BYTES {
            return Err(invalid("climate snapshot exceeds size limit"));
        }
        let (body, crc) = data
            .split_last_chunk::<4>()
            .ok_or_else(|| invalid("truncated climate snapshot"))?;
        let mut checksum = Crc::new();
        checksum.update(body);
        if checksum.sum() != u32::from_be_bytes(*crc) {
            return Err(invalid("climate checksum mismatch"));
        }
        let mut input = Reader(body);
        if input.take(4)? != b"RCLM"
            || input.number()? != 2
            || input.number()? != registry.protocol_version()
            || input.number()? != registry.data_version()
        {
            return Err(invalid("incompatible climate snapshot"));
        }
        let overworld = input.preset("minecraft:overworld", registry)?;
        let nether = input.preset("minecraft:nether", registry)?;
        let mut budget = 8192;
        let offsets = [input.spline(0, &mut budget)?, input.spline(0, &mut budget)?];
        if !input.0.is_empty() {
            return Err(invalid("trailing climate snapshot data"));
        }
        Ok(Self {
            overworld,
            nether,
            offsets,
            end: end::EndBiomes::new(registry)?,
        })
    }
}
