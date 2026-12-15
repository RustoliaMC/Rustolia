//! MiscOverworldFeatures.SULFUR_SPRING. A weighted choice first scatters
//! tuff, then embeds a randomly rotated structure template seven blocks down.
use super::*;
use crate::terrain::ore::template_feature::Template;

const GROUPS: [(&str, usize); 4] = [
    ("small", 4),
    ("medium", 3),
    ("large", 2),
    ("extra_large", 1),
];

pub(super) struct Spring {
    tuff: u32,
    templates: Vec<Template>,
}

impl Spring {
    pub(super) fn read(root: &Value, registry: &RegistrySnapshot) -> io::Result<Self> {
        let mut templates = Vec::new();
        for (group, count) in GROUPS {
            for i in 1..=count {
                let key = format!("minecraft:spring/sulfur_spring_{group}_{i}");
                templates.push(Template::read(
                    &root["feature_templates"][key],
                    root,
                    registry,
                )?);
            }
        }
        Ok(Self {
            templates,
            tuff: registry
                .default_block_state("minecraft:tuff")
                .ok_or_else(|| invalid("missing tuff"))?,
        })
    }

    pub(super) fn place(
        &self,
        grid: &mut Grid,
        random: &mut Random,
        [x, y, z]: Pos,
    ) -> io::Result<bool> {
        let (count, spread, choices) = match random.next_bounded(315) {
            0..=199 => (64, 7, &self.templates[0..4]),
            200..=289 => (80, 8, &self.templates[4..7]),
            290..=309 => (96, 9, &self.templates[7..9]),
            _ => (128, 10, &self.templates[9..10]),
        };
        let mut covered = false;
        for _ in 0..count {
            let px = x + super::spread(random, spread + 1);
            let py = y + super::spread(random, 4);
            let pz = z + super::spread(random, spread + 1);
            if let Some(yy) = (py - 4..=py)
                .rev()
                .find(|&yy| grid.state([px, yy, pz]).legacy_solid)
            {
                grid.set([px, yy, pz], self.tuff);
                covered = true;
            }
        }
        if !covered {
            return Ok(false);
        }
        let template = &choices[random.next_bounded(choices.len() as i32) as usize];
        template.place(grid, random, [x, y - 7, z])?;
        Ok(true)
    }
}
