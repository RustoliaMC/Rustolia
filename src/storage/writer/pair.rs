//! An undo journal for grouped Anvil writes under an exclusive world lock.
//! Callers serialize affected chunks before staging. A single region needs
//! just one rename. For multiple regions, the old files are linked
//! into a private directory, synced, then published as one pending journal.
//! Its presence on open always means rollback (even after all renames).
use super::*;
use crate::crypto::sha256;
use crate::level;
use sha2::{Digest as _, Sha256};
use std::collections::{HashMap, HashSet};
use std::ffi::OsString;
use std::sync::{Mutex, MutexGuard};
use tempfile::TempDir;

const ACTIVE: &str = ".rustolia-pair";
const MANIFEST: &str = "undo";
const MAX_REGIONS: usize = 1024;
fn pending(i: usize) -> String {
    format!("new-{i}")
}
const MAGIC: &[u8; 8] = b"RPAIR01\n";
type Digest = [u8; 32];

/// The stripe guards protect the affected files, including during staging.
/// Only cross-region publication has to serialize at the directory level.
pub(crate) struct PairJournal {
    healthy: Mutex<bool>,
    #[cfg(test)]
    pub(crate) after_rename: Option<fn()>,
}

impl PairJournal {
    /// Other editors must never mutate a partially published file set.
    pub(crate) fn require_clean(directory: &Path) -> io::Result<()> {
        if active(directory)? {
            return Err(invalid(
                "pending region journal, recover the copied world before editing",
            ));
        }
        Ok(())
    }

    pub(crate) fn open(directory: &Path) -> io::Result<Self> {
        if active(directory)? {
            recover(directory)?;
        }
        Ok(Self {
            healthy: Mutex::new(true),
            #[cfg(test)]
            after_rename: None,
        })
    }

    fn lock(&self) -> io::Result<MutexGuard<'_, bool>> {
        match self.healthy.lock() {
            Ok(guard) if *guard => Ok(guard),
            _ => Err(invalid(
                "grouped write failed, reopen the world for recovery",
            )),
        }
    }

    pub(crate) fn check(&self) -> io::Result<()> {
        self.lock().map(drop)
    }

    #[cfg(test)]
    pub(crate) fn replace(
        &self,
        directory: &Path,
        records: [RegionChunk<'_>; 2],
    ) -> io::Result<()> {
        self.replace_many(directory, records)
    }

    pub(crate) fn replace_many<'a>(
        &self,
        directory: &Path,
        records: impl IntoIterator<Item = RegionChunk<'a>>,
    ) -> io::Result<()> {
        self.check()?;
        let groups = grouped(records)?;
        if groups.is_empty() {
            return Ok(());
        }
        if let [(region, records)] = groups.as_slice() {
            let old = open_old(directory, *region)?;
            let output = stage_inline(directory, *region, old, records)?;
            fs::rename(&output.temp, &output.destination)?;
            return sync_directory(directory).inspect_err(|_| {
                if let Ok(mut healthy) = self.healthy.lock() {
                    *healthy = false;
                }
            });
        }
        let scratch = prepare(directory, &groups)?;
        let mut healthy = self.lock()?;
        if active(directory)? {
            *healthy = false;
            return Err(invalid("unexpected pending region journal"));
        }
        fs::rename(scratch.path(), directory.join(ACTIVE))?;
        if let Err(error) = self.publish(directory, &groups, scratch.path()) {
            // An incomplete publication must not be visible on the next
            // access. Keep the journal if immediate rollback also fails.
            if let Err(recovery) = recover(directory) {
                *healthy = false;
                return Err(io::Error::other(format!(
                    "region group save failed ({error}), rollback failed ({recovery})"
                )));
            }
            return Err(error);
        }
        finish(directory, scratch).inspect_err(|_| *healthy = false)
    }

    fn publish(&self, directory: &Path, groups: &[Group<'_>], retired: &Path) -> io::Result<()> {
        let journal = directory.join(ACTIVE);
        // The undo directory must be durable before any destination changes.
        sync_directory(directory)?;
        for (i, (region, _)) in groups.iter().enumerate() {
            fs::rename(journal.join(pending(i)), directory.join(region.name()))?;
            #[cfg(test)]
            if let Some(after_rename) = self.after_rename {
                after_rename();
            }
        }
        sync_directory(&journal)?;
        sync_directory(directory)?;
        fs::rename(journal, retired)
    }
}

fn active(directory: &Path) -> io::Result<bool> {
    match directory.join(ACTIVE).symlink_metadata() {
        Ok(meta) if meta.is_dir() => Ok(true),
        Ok(_) => Err(invalid("invalid pending region journal")),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e),
    }
}

fn fingerprint(path: &Path) -> io::Result<Option<Digest>> {
    let mut file = match level::open_regular(path, false) {
        Ok(file) => file,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e),
    };
    let len = file.metadata()?.len();
    if len > (HEADER + 255 * SECTOR * SLOTS) as u64 {
        return Err(invalid("region too large for a paired write"));
    }
    let mut hash = Sha256::new();
    let mut buf = [0; 32 * 1024];
    let mut remaining = len;
    while remaining > 0 {
        let n = remaining.min(buf.len() as u64) as usize;
        file.read_exact(&mut buf[..n])?;
        hash.update(&buf[..n]);
        remaining -= n as u64;
    }
    Ok(Some(hash.finalize().into()))
}

struct Change {
    region: RegionPos,
    before: Option<Digest>,
    after: Digest,
}

impl Change {
    const SIZE: usize = 8 + 1 + 32 + 32;

    fn encode(&self, bytes: &mut Vec<u8>) {
        bytes.extend(self.region.x.to_be_bytes());
        bytes.extend(self.region.z.to_be_bytes());
        bytes.push(u8::from(self.before.is_some()));
        bytes.extend(self.before.unwrap_or_default());
        bytes.extend(self.after);
    }

    fn decode(bytes: &[u8]) -> io::Result<Self> {
        let region = RegionPos {
            x: read_word(bytes, 0) as i32,
            z: read_word(bytes, 4) as i32,
        };
        region.chunk(0)?;
        let before = match bytes[8] {
            0 if bytes[9..41] == [0; 32] => None,
            1 => Some(bytes[9..41].try_into().unwrap()),
            _ => return Err(invalid("invalid region journal entry")),
        };
        Ok(Self {
            region,
            before,
            after: bytes[41..].try_into().unwrap(),
        })
    }
}

fn scratch(directory: &Path) -> io::Result<TempDir> {
    tempfile::Builder::new()
        .prefix(".rustolia-stage-")
        .tempdir_in(directory)
}

type Group<'a> = (RegionPos, Vec<RegionChunk<'a>>);

fn grouped<'a>(records: impl IntoIterator<Item = RegionChunk<'a>>) -> io::Result<Vec<Group<'a>>> {
    // Preserve the caller's first-occurrence order, including the original
    // two-chunk API's choice of the first region to publish.
    let mut indices = HashMap::new();
    let mut groups = Vec::new();
    for record in records {
        let p = RegionPos::from(record.chunk);
        let index = *indices.entry((p.x, p.z)).or_insert_with(|| {
            groups.push((p, Vec::new()));
            groups.len() - 1
        });
        let group = &mut groups[index].1;
        if group.len() == SLOTS {
            return Err(invalid("too many writes for one region"));
        }
        group.push(record);
        if groups.len() > MAX_REGIONS {
            return Err(invalid("too many regions for one write"));
        }
    }
    Ok(groups)
}

fn prepare(directory: &Path, groups: &[Group<'_>]) -> io::Result<TempDir> {
    let work = scratch(directory)?;
    let mut bytes = MAGIC.to_vec();
    for (i, (region, records)) in groups.iter().enumerate() {
        let region = *region;
        let old = open_old(directory, region)?;
        let backup = work.path().join(region.name());
        if old.is_some() {
            fs::hard_link(directory.join(region.name()), &backup)?;
        }
        let output = stage_inline(directory, region, old, records)?;
        let staged = work.path().join(pending(i));
        fs::rename(&output.temp, &staged)?;
        Change {
            region,
            before: fingerprint(&backup)?,
            after: fingerprint(&staged)?.ok_or_else(|| invalid("missing staged region"))?,
        }
        .encode(&mut bytes);
    }
    bytes.extend(sha256(&bytes));
    let mut file = File::create_new(work.path().join(MANIFEST))?;
    file.write_all(&bytes)?;
    file.sync_all()?;
    sync_directory(work.path())?;
    Ok(work)
}

fn finish(directory: &Path, retired: TempDir) -> io::Result<()> {
    // Retain the backup links if retiring them wasn't durably recorded.
    if let Err(e) = sync_directory(directory) {
        let _ = retired.keep();
        return Err(e);
    }
    Ok(())
}

fn read_manifest(journal: &Path) -> io::Result<Vec<Change>> {
    // Retain compatibility with original two-region journals. Every entry has
    // fixed size and the checksum covers the complete entry sequence.
    let mut file = level::open_regular(&journal.join(MANIFEST), false)?;
    let len = usize::try_from(file.metadata()?.len())
        .map_err(|_| invalid("region journal size overflow"))?;
    if len < MAGIC.len() + 2 * Change::SIZE + 32 {
        return Err(io::ErrorKind::UnexpectedEof.into());
    }
    if len > MAGIC.len() + MAX_REGIONS * Change::SIZE + 32
        || !(len - 32 - MAGIC.len()).is_multiple_of(Change::SIZE)
    {
        return Err(invalid("invalid region journal length"));
    }
    let mut bytes = vec![0; len];
    file.read_exact(&mut bytes)?;
    let body = &bytes[..len - 32];
    if !body.starts_with(MAGIC) || sha256(body) != bytes[len - 32..] {
        return Err(invalid("invalid region journal header or digest"));
    }
    let mut seen = HashSet::new();
    body[MAGIC.len()..]
        .as_chunks::<{ Change::SIZE }>()
        .0
        .iter()
        .map(|entry| {
            let change = Change::decode(entry)?;
            if !seen.insert((change.region.x, change.region.z)) {
                return Err(invalid("duplicate region journal entry"));
            }
            Ok(change)
        })
        .collect()
}

/// Check the entire before/after set before restoring any destination.
/// A torn journal or an unrelated replacement fails closed.
fn recover(directory: &Path) -> io::Result<()> {
    let journal = directory.join(ACTIVE);
    level::check_directory(&journal)?;
    let changes = read_manifest(&journal)?;
    let names: Vec<_> = changes.iter().map(|c| c.region.name()).collect();
    let mut expected = HashSet::<OsString>::from([MANIFEST.into()]);
    for (i, name) in names.iter().enumerate() {
        expected.insert(pending(i).into());
        expected.insert(name.into());
    }
    for entry in fs::read_dir(&journal)? {
        let entry = entry?;
        if !entry.file_type()?.is_file() || !expected.contains(&entry.file_name()) {
            return Err(invalid("unexpected file in region journal"));
        }
    }
    let mut restore = vec![false; changes.len()];
    for (i, change) in changes.iter().enumerate() {
        let dest = directory.join(&names[i]);
        let current = fingerprint(&dest)?;
        if current != change.before && current != Some(change.after)
            || fingerprint(&journal.join(&names[i]))? != change.before
            || fingerprint(&journal.join(pending(i)))?.is_some_and(|d| d != change.after)
        {
            return Err(invalid("region journal disagrees with files on disk"));
        }
        restore[i] = current != change.before;
    }
    let retired = scratch(directory)?;
    for (i, change) in changes.iter().enumerate() {
        if !restore[i] {
            continue;
        }
        let dest = directory.join(&names[i]);
        if change.before.is_some() {
            // Keep both backup links valid through a second interruption.
            let temp = retired.path().join(&names[i]);
            fs::hard_link(journal.join(&names[i]), &temp)?;
            fs::rename(temp, dest)?;
        } else {
            fs::remove_file(dest)?;
        }
    }
    sync_directory(directory)?;
    fs::rename(journal, retired.path().join("finished"))?;
    finish(directory, retired)
}

#[cfg(test)]
mod tests;
