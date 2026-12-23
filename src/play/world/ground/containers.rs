//! Containers.dropContents and dropItemStack. The random position is
//! sampled even for empty slots, before checking the count. Splits from
//! an occupied slot share the position but get independent velocities.
use super::*;
use crate::random::RandomSource;

impl Ground {
    pub(in crate::play::world) fn scatter_contents(
        &self,
        chunks: &Chunks,
        pos: [f64; 3],
        contents: &[Option<Item>],
        random: &mut impl RandomSource,
    ) -> io::Result<Vec<GroundItem>> {
        let key = ChunkPos::new((pos[0].floor() as i32) >> 4, (pos[2].floor() as i32) >> 4);
        self.scatter_contents_inner(pos, contents, self.can_store(chunks, key), random)
    }

    // The block edit already holds a writable snapshot of this column.
    pub(in crate::play::world) fn scatter_owned_contents(
        &self,
        pos: [i32; 3],
        contents: &[Option<Item>],
        random: &mut impl RandomSource,
    ) -> io::Result<Vec<GroundItem>> {
        let key = ChunkPos::new(pos[0] >> 4, pos[2] >> 4);
        self.scatter_contents_inner(
            pos.map(f64::from),
            contents,
            self.writable_entities(key),
            random,
        )
    }

    fn scatter_contents_inner(
        &self,
        pos: [f64; 3],
        contents: &[Option<Item>],
        writable: bool,
        random: &mut impl RandomSource,
    ) -> io::Result<Vec<GroundItem>> {
        let [x, y, z] = pos.map(f64::floor);
        let mut drops = Vec::new();
        for stack in contents {
            let at = [
                x + random.next_double() * 0.75 + 0.125,
                y + random.next_double() * 0.75,
                z + random.next_double() * 0.75 + 0.125,
            ];
            if let Some(stack) = stack {
                if !writable {
                    return Err(invalid("container drop outside loaded region"));
                }
                self.scatter_stack(at, stack, random, &mut drops)?;
            }
        }
        Ok(drops)
    }

    pub(in crate::play::world) fn scatter_at(
        &self,
        chunks: &Chunks,
        pos: [f64; 3],
        stack: &Item,
        random: &mut impl RandomSource,
        drops: &mut Vec<GroundItem>,
    ) -> io::Result<()> {
        if !self.can_store(
            chunks,
            ChunkPos::new((pos[0].floor() as i32) >> 4, (pos[2].floor() as i32) >> 4),
        ) {
            return Err(invalid("container drop outside loaded region"));
        }
        self.scatter_stack(pos, stack, random, drops)
    }

    fn scatter_stack(
        &self,
        pos: [f64; 3],
        stack: &Item,
        random: &mut impl RandomSource,
        drops: &mut Vec<GroundItem>,
    ) -> io::Result<()> {
        let mut remaining = stack.count;
        while remaining > 0 {
            let mut part = stack.clone();
            part.count = remaining.min((random.next_bounded(21) + 10) as u8);
            remaining -= part.count;
            let mut drop = self.spawn(Source::Mob(pos), part)?;
            drop.scatter_container(random);
            drops.push(drop);
        }
        Ok(())
    }
}
