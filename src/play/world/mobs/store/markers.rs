//! Two bitmaps per region, one per independent generation pass.
//! A pending directory becomes authoritative only when the mob checkpoint
//! names its sequence. Replay then merges it into the committed pages.
use super::{invalid, open_regular};
use crate::region::ChunkPos;
use std::collections::HashSet;
use std::fs;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

pub(in crate::play::world::mobs) const STRUCTURE: u8 = 1;
pub(in crate::play::world::mobs) const POPULATION: u8 = 2;
const SIDE: usize = 32;
const PAGE: usize = SIDE * SIDE / 8;
type Bits = [u8; 2 * PAGE];

pub(super) struct Index {
    root: PathBuf,
    sequence: i64,
}

fn page(chunk: ChunkPos) -> (i32, i32) {
    (chunk.x.div_euclid(SIDE as i32), chunk.z.div_euclid(SIDE as i32))
}

fn bit(chunk: ChunkPos) -> (usize, u8) {
    let index = chunk.z.rem_euclid(SIDE as i32) as usize * SIDE
        + chunk.x.rem_euclid(SIDE as i32) as usize;
    (index / 8, 1 << (index % 8))
}

fn name((x, z): (i32, i32)) -> String {
    format!("r.{x}.{z}.bits")
}

fn is_page(name: &std::ffi::OsStr) -> bool {
    name.to_str().is_some_and(|name| name.starts_with("r.") && name.ends_with(".bits"))
}

fn read(path: &Path) -> io::Result<Bits> {
    let mut file = match open_regular(path, false) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok([0; 2 * PAGE]),
        Err(error) => return Err(error),
    };
    let mut bits = [0; 2 * PAGE];
    file.read_exact(&mut bits)?;
    if file.read(&mut [0])? != 0 {
        return Err(invalid("invalid generation marker page size"));
    }
    Ok(bits)
}

fn write(dir: &Path, path: &Path, bits: &Bits, durable: bool) -> io::Result<()> {
    let mut stage = tempfile::NamedTempFile::new_in(dir)?;
    stage.write_all(bits)?;
    if durable {
        stage.as_file().sync_all()?;
    }
    stage.persist(path)?;
    Ok(())
}

fn sync(dir: &Path) -> io::Result<()> {
    #[cfg(unix)]
    fs::File::open(dir)?.sync_all()?;
    #[cfg(not(unix))]
    let _ = dir;
    Ok(())
}

fn has(bits: &Bits, (byte, mask): (usize, u8)) -> u8 {
    u8::from(bits[byte] & mask != 0) * STRUCTURE
        | u8::from(bits[PAGE + byte] & mask != 0) * POPULATION
}

fn set(bits: &mut Bits, (byte, mask): (usize, u8), flags: u8) {
    if flags & STRUCTURE != 0 {
        bits[byte] |= mask;
    }
    if flags & POPULATION != 0 {
        bits[PAGE + byte] |= mask;
    }
}

impl Index {
    pub(super) fn new(world: &Path) -> Self {
        Self {
            root: world.join("rustolia.generation"),
            sequence: 0,
        }
    }

    fn pending(&self, sequence: i64) -> PathBuf {
        self.root.join(format!("pending.{sequence}"))
    }

    fn next(&self) -> io::Result<i64> {
        self.sequence.checked_add(1).ok_or_else(|| invalid("generation marker sequence exhausted"))
    }

    fn create(&self) -> io::Result<()> {
        if self.root.exists() {
            return self.check_root();
        }
        match fs::create_dir(&self.root) {
            Ok(()) => sync(self.root.parent().unwrap()),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => self.check_root(),
            Err(error) => Err(error),
        }
    }

    fn check_root(&self) -> io::Result<()> {
        if fs::symlink_metadata(&self.root)?.file_type().is_dir() {
            return Ok(());
        }
        Err(invalid("generation marker index must be a directory"))
    }

    pub(super) fn load(
        &mut self,
        sequence: i64,
        mut structures: Vec<i64>,
        mut population: Vec<i64>,
    ) -> io::Result<()> {
        self.sequence = sequence;
        if self.root.exists() {
            self.check_root()?;
            self.finish()?;
            // Any newer pages belong to an interrupted or failed checkpoint.
            for entry in fs::read_dir(&self.root)? {
                let entry = entry?;
                if entry.file_name().to_str().and_then(|name| name.strip_prefix("pending."))
                    .is_some_and(|suffix| suffix.parse::<i64>().is_ok())
                {
                    if !entry.file_type()?.is_dir() {
                        return Err(invalid("invalid pending generation marker directory"));
                    }
                    fs::remove_dir_all(entry.path())?;
                }
            }
            sync(&self.root)?;
        } else if sequence != 0 {
            return Err(invalid("missing generation marker index"));
        }

        // A failed migration leaves the legacy arrays authoritative. Merging
        // them again is idempotent and uses a single region page at a time.
        for (chunks, flags) in [(&mut structures, STRUCTURE), (&mut population, POPULATION)] {
            if chunks.is_empty() {
                continue;
            }
            self.create()?;
            chunks.sort_unstable_by_key(|&packed| (page(ChunkPos::from_packed(packed)), packed));
            for group in chunks.chunk_by(|&a, &b| {
                page(ChunkPos::from_packed(a)) == page(ChunkPos::from_packed(b))
            }) {
                let pos = ChunkPos::from_packed(group[0]);
                let path = self.root.join(name(page(pos)));
                let mut bits = read(&path)?;
                for &packed in group {
                    let pos = ChunkPos::from_packed(packed);
                    set(&mut bits, bit(pos), flags);
                }
                write(&self.root, &path, &bits, true)?;
            }
            sync(&self.root)?;
        }
        Ok(())
    }

    pub(in crate::play::world::mobs) fn flags(&self, chunk: ChunkPos) -> io::Result<u8> {
        let name = name(page(chunk));
        let bit = bit(chunk);
        if self.root.exists() {
            self.check_root()?;
        }
        Ok(has(&read(&self.root.join(&name))?, bit)
            | has(&read(&self.pending(self.sequence).join(&name))?, bit)
            | has(&read(&self.pending(self.next()?).join(&name))?, bit))
    }

    pub(in crate::play::world::mobs) fn record(&mut self, chunk: ChunkPos, requested: u8) -> io::Result<u8> {
        let fresh = requested & !self.flags(chunk)?;
        if fresh == 0 {
            return Ok(0);
        }
        self.create()?;
        let pending = self.pending(self.next()?);
        match fs::create_dir(&pending) {
            Ok(()) => {}
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists
                && fs::symlink_metadata(&pending)?.file_type().is_dir() => {}
            Err(error) => return Err(error),
        }
        let path = pending.join(name(page(chunk)));
        let mut bits = read(&path)?;
        set(&mut bits, bit(chunk), fresh);
        write(&pending, &path, &bits, false)?;
        Ok(fresh)
    }

    pub(super) fn stage(&self) -> io::Result<i64> {
        // The previous receipt must be durable before its overlay can be
        // folded into the base pages and the next receipt can replace it.
        self.finish()?;
        let next = self.next()?;
        let pending = self.pending(next);
        if !pending.exists() {
            return Ok(self.sequence);
        }
        for entry in fs::read_dir(&pending)? {
            let entry = entry?;
            if is_page(&entry.file_name()) {
                open_regular(&entry.path(), true)?.sync_all()?;
            }
        }
        sync(&pending)?;
        sync(&self.root)?;
        Ok(next)
    }

    pub(super) fn committed(&mut self, sequence: i64) {
        self.sequence = sequence;
    }

    fn finish(&self) -> io::Result<()> {
        let pending = self.pending(self.sequence);
        if !pending.exists() {
            return Ok(());
        }
        if !fs::symlink_metadata(&pending)?.file_type().is_dir() {
            return Err(invalid("invalid committed generation marker directory"));
        }
        sync(self.root.parent().unwrap())?;
        for entry in fs::read_dir(&pending)? {
            let entry = entry?;
            let file_name = entry.file_name();
            // Temporary files can survive an interrupted write. Only the
            // atomic page replacements participate in a receipt.
            if !is_page(&file_name) {
                continue;
            }
            let path = self.root.join(file_name);
            let mut base = read(&path)?;
            let bits = read(&entry.path())?;
            for (base, bits) in base.iter_mut().zip(bits) {
                *base |= bits;
            }
            write(&self.root, &path, &base, true)?;
        }
        sync(&self.root)?;
        fs::remove_dir_all(pending)?;
        sync(&self.root)
    }
}

#[derive(Default)]
pub(in crate::play::world::mobs) struct Mounted {
    structures: HashSet<ChunkPos>,
    population: HashSet<ChunkPos>,
}

impl Mounted {
    pub(in crate::play::world::mobs) fn flags(&self, chunk: ChunkPos) -> u8 {
        u8::from(self.structures.contains(&chunk)) * STRUCTURE
            | u8::from(self.population.contains(&chunk)) * POPULATION
    }

    pub(in crate::play::world::mobs) fn record(&mut self, chunk: ChunkPos, flags: u8) -> u8 {
        let fresh = flags & !self.flags(chunk);
        if fresh & STRUCTURE != 0 {
            self.structures.insert(chunk);
        }
        if fresh & POPULATION != 0 {
            self.population.insert(chunk);
        }
        fresh
    }
}
