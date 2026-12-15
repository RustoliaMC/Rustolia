//! Native per-dimension missed shape updates. A record authorizes a live
//! support check, never a write to a saved chunk or a search for other signs.
use super::*;
use crate::chunk::DATA_VERSION;
use crate::level::saved;
use crate::nbt::{Compound, Tag};
use crate::protocol::{pack_position, unpack_position};

const FILE: &str = "sign_support.dat";
// Keep both the encoded long array and the restored queue bounded.
const MAX_PAIRS: usize = 1 << 20;

impl Seams {
    pub(in crate::play::world) fn open(save: &Save) -> io::Result<Self> {
        let queue = Self::default();
        if save.is_copy() {
            return Ok(queue);
        }
        let Some(root) = saved::read_saved_in(save.root(), "rustolia", FILE)? else {
            return Ok(queue);
        };
        let data = saved::data(&root)?;
        let Some(Tag::LongArray(values)) = data.get("pairs") else {
            return Err(invalid("missing sign support pairs"));
        };
        if root.len() != 2
            || data.len() != 3
            || data.get("format") != Some(&Tag::Int(1))
            || data.get("dimension") != Some(&Tag::String(save.dimension().id().into()))
            || values.len() > 2 * MAX_PAIRS
            || !values.len().is_multiple_of(2)
        {
            return Err(invalid("invalid sign support checkpoint"));
        }
        let height = save.dimension().build_range();
        let mut previous = None;
        for pair in values.as_chunks::<2>().0 {
            let at = unpack_position(pair[0]);
            let from = unpack_position(pair[1]);
            if !height.contains(&at[1])
                || !height.contains(&from[1])
                || !(0..6).any(|side| crate::redstone::offset(from, side) == at)
                || previous.is_some_and(|old| old >= (at, from))
            {
                return Err(invalid("invalid sign support neighbor"));
            }
            queue.defer(at, from);
            previous = Some((at, from));
        }
        queue.changed.store(false, Ordering::Release);
        Ok(queue)
    }

    // Serialized by Dirty::checkpoint. Owner callbacks never wait for file I/O.
    pub(in crate::play::world) fn checkpoint(&self, save: &Save) -> io::Result<()> {
        if save.is_copy() || !self.changed.load(Ordering::Acquire) {
            return Ok(());
        }
        let mut checks: Vec<_> = {
            let pending = self.pending.lock().unwrap();
            let count: usize = pending.values().map(Checks::len).sum();
            if count > MAX_PAIRS {
                return Err(invalid("too many deferred sign support checks"));
            }
            let checks = pending
                .values()
                .flat_map(|group| group.iter().copied())
                .collect();
            self.changed.store(false, Ordering::Release);
            checks
        };
        checks.sort_unstable();
        let pairs = checks
            .into_iter()
            .flat_map(|(at, from)| [pack_position(at), pack_position(from)])
            .collect();
        let data: Compound = [
            ("format", Tag::Int(1)),
            ("dimension", Tag::String(save.dimension().id().into())),
            ("pairs", Tag::LongArray(pairs)),
        ]
        .into_iter()
        .collect();
        let root = [
            ("DataVersion", Tag::Int(DATA_VERSION)),
            ("data", Tag::Compound(data)),
        ]
        .into_iter()
        .collect();
        save.check_writer()
            .and_then(|()| saved::write_saved_in(save.root(), "rustolia", FILE, &root))
            .inspect_err(|_| self.changed.store(true, Ordering::Release))
    }
}
