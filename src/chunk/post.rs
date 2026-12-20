//! Section-local PostProcessing offsets in the order saved by the generator.
use super::*;
use std::sync::Arc;

const DONE: &str = "rustolia:fluid_post_processed";

impl ChunkData {
    pub(crate) fn fluid_post_positions(&self) -> Option<Vec<[i32; 3]>> {
        if self.fields.get(DONE).is_some() {
            return None;
        }
        let Tag::List(sections) = self.fields.get("PostProcessing")? else {
            return None;
        };
        if sections.len() > 24 {
            return None;
        }
        let mut positions = Vec::new();
        for (index, section) in sections.iter().enumerate() {
            let Tag::List(entries) = section else {
                return None;
            };
            if entries.len() > 24 * 4096 - positions.len() {
                return None;
            }
            let y = (self.min_section_y() + index as i32) << 4;
            for entry in entries {
                let Tag::Short(packed @ 0..=4095) = entry else {
                    return None;
                };
                let offset = i32::from(*packed);
                positions.push([
                    (self.pos().x << 4) + (offset & 15),
                    y + ((offset >> 4) & 15),
                    (self.pos().z << 4) + (offset >> 8),
                ]);
            }
        }
        (!positions.is_empty()).then_some(positions)
    }

    /// Keep non-liquid positions (including waterlogged shapes) available
    /// for later shape processing, without repeating their fluid pass.
    pub(crate) fn finish_fluid_posts(&mut self, consumed: &[bool]) {
        let Some(Tag::List(sections)) = Arc::make_mut(&mut self.fields).get_mut("PostProcessing")
        else {
            return;
        };
        let mut mask = consumed.iter();
        for section in sections {
            if let Tag::List(entries) = section {
                entries.retain(|_| !*mask.next().expect("validated PostProcessing entry"));
            }
        }
        debug_assert!(mask.next().is_none());
        if consumed.contains(&false) {
            Arc::make_mut(&mut self.fields).insert(DONE, Tag::Byte(1));
        }
    }
}
