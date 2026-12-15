use super::*;
use crate::noise::EndIslands;
use crate::registry::RegistrySnapshot;

pub(super) struct EndBiomes {
    pub outer: ParameterList,
    pub ids: [u32; 5],
}

impl EndBiomes {
    pub fn new(registry: &RegistrySnapshot) -> io::Result<Self> {
        let mut ids = [0; 5];
        for (out, name) in ids.iter_mut().zip([
            "the_end",
            "end_highlands",
            "end_midlands",
            "small_end_islands",
            "end_barrens",
        ]) {
            *out = registry
                .id("minecraft:worldgen/biome", &format!("minecraft:{name}"))
                .ok_or_else(|| invalid("unknown End biome"))?;
        }
        // An erosion-only search has no chunk coordinates. This index is
        // for quantized outer-island queries only. Real chunk resolution
        // checks the main island radius first and keeps the raw float.
        let points = [
            (2501, 10000, ids[1]),
            (-625, 2500, ids[2]),
            (-10000, -2188, ids[3]),
            (-2187, -626, ids[4]),
        ]
        .map(|(min, max, biome)| {
            let mut axes = [Parameter::point(0.); 6];
            axes[3] = Parameter { min, max };
            ParameterPoint {
                axes,
                offset: 0,
                biome,
            }
        });
        Ok(Self {
            outer: ParameterList::new(points.into())?,
            ids,
        })
    }

    pub fn resolve(&self, islands: &EndIslands, cx: i32, cz: i32) -> u32 {
        let [center, high, mid, small, barren] = self.ids;
        if cx.unsigned_abs() <= 64 && cz.unsigned_abs() <= 64 && cx * cx + cz * cz <= 4096 {
            return center;
        }
        let value = islands.erosion((cx << 4) + 8, (cz << 4) + 8);
        if value > 0.25 {
            high
        } else if value >= -0.0625 {
            mid
        } else if value < -0.21875 {
            small
        } else {
            barren
        }
    }
}
