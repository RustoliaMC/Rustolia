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
use std::sync::{RwLock, RwLockReadGuard, RwLockWriteGuard};
use tempfile::TempDir;

const ACTIVE: &str = ".rustolia-pair";
const MANIFEST: &str = "undo";
fn pending(i: usize) -> String {
    format!("new-{i}")
}
const MAGIC: &[u8; 8] = b"RPAIR02\n";
const OLD_MAGIC: &[u8; 8] = b"RPAIR01\n";
const MAX_FILES: usize = 2 * PairJournal::MAX_REGIONS * (SLOTS + 1);
type Digest = [u8; 32];

/// Serialize publication of a region and all of its sidecars.
pub(crate) struct PairJournal {
    healthy: RwLock<bool>,
    #[cfg(test)]
    pub(crate) after_rename: Option<fn()>,
}

impl PairJournal {
    pub(crate) const MAX_REGIONS: usize = 1024;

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
            healthy: RwLock::new(true),
            #[cfg(test)]
            after_rename: None,
        })
    }

    fn lock(&self) -> io::Result<RwLockWriteGuard<'_, bool>> {
        match self.healthy.write() {
            Ok(guard) if *guard => Ok(guard),
            _ => Err(invalid(
                "grouped write failed, reopen the world for recovery",
            )),
        }
    }

    pub(crate) fn read(&self) -> io::Result<RwLockReadGuard<'_, bool>> {
        match self.healthy.read() {
            Ok(guard) if *guard => Ok(guard),
            _ => Err(invalid(
                "grouped write failed, reopen the world for recovery",
            )),
        }
    }

    pub(crate) fn check(&self) -> io::Result<()> {
        self.read().map(drop)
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
        self.edit_many(directory, records.into_iter().map(RegionEdit::from))
    }

    pub(crate) fn edit_many<'a>(
        &self,
        directory: &Path,
        edits: impl IntoIterator<Item = RegionEdit<'a>>,
    ) -> io::Result<()> {
        let groups = grouped(edits)?;
        if groups.len() > Self::MAX_REGIONS
            && !groups.iter().any(|(_, edits)| {
                edits
                    .iter()
                    .any(|edit| matches!(edit, RegionEdit::Delete(_)))
            })
        {
            return Err(invalid("too many regions for one write"));
        }
        if groups.is_empty() {
            return Ok(());
        }
        let mut healthy = self.lock()?;
        if active(directory)? {
            *healthy = false;
            return Err(invalid("unexpected pending region journal"));
        }
        let mut sidecars = Vec::new();
        let mut regions = Vec::with_capacity(groups.len());
        for (region, records) in &groups {
            let old = open_old(directory, *region)?;
            let output = stage_region(directory, *region, old, records, &mut sidecars)?;
            regions.push((*region, output));
        }
        if let [(.., Some(output))] = regions.as_slice()
            && sidecars.is_empty()
        {
            fs::rename(&output.temp, &output.destination)?;
            return sync_directory(directory).inspect_err(|_| *healthy = false);
        }
        let (scratch, changes) = prepare_files(directory, regions, sidecars)?;
        fs::rename(scratch.path(), directory.join(ACTIVE))?;
        if let Err(error) = self.publish(directory, &changes, scratch.path()) {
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

    fn publish(&self, directory: &Path, changes: &[Change], retired: &Path) -> io::Result<()> {
        let journal = directory.join(ACTIVE);
        // The undo directory must be durable before any destination changes.
        sync_directory(directory)?;
        for (i, change) in changes.iter().enumerate() {
            let dest = directory.join(change.target.name());
            if change.after.is_some() {
                fs::rename(journal.join(pending(i)), dest)?;
            } else {
                fs::remove_file(dest)?;
            }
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

enum Target {
    Region(RegionPos),
    Sidecar(ChunkPos),
}

impl Target {
    fn name(&self) -> String {
        match self {
            Self::Region(region) => region.name(),
            Self::Sidecar(chunk) => external_path(Path::new(""), *chunk)
                .into_os_string()
                .into_string()
                .unwrap(),
        }
    }

    fn decode(kind: u8, x: i32, z: i32) -> io::Result<Self> {
        match kind {
            0 => {
                let region = RegionPos { x, z };
                region.chunk(0)?;
                Ok(Self::Region(region))
            }
            1 => Ok(Self::Sidecar(ChunkPos::new(x, z))),
            _ => Err(invalid("invalid region journal target")),
        }
    }
}

struct Change {
    target: Target,
    before: Option<Digest>,
    after: Option<Digest>,
}

impl Change {
    const SIZE: usize = 1 + 8 + 2 * (1 + 32);
    const OLD_SIZE: usize = 8 + 1 + 32 + 32;

    fn encode(&self, bytes: &mut Vec<u8>) {
        let (kind, x, z) = match self.target {
            Target::Region(region) => (0, region.x, region.z),
            Target::Sidecar(chunk) => (1, chunk.x, chunk.z),
        };
        bytes.push(kind);
        bytes.extend(x.to_be_bytes());
        bytes.extend(z.to_be_bytes());
        for digest in [self.before, self.after] {
            bytes.push(u8::from(digest.is_some()));
            bytes.extend(digest.unwrap_or_default());
        }
    }

    fn decode(bytes: &[u8], old: bool) -> io::Result<Self> {
        let (kind, bytes) = if old {
            (0, bytes)
        } else {
            (bytes[0], &bytes[1..])
        };
        let target = Target::decode(kind, read_word(bytes, 0) as i32, read_word(bytes, 4) as i32)?;
        let digest = |bytes: &[u8]| match bytes[0] {
            0 if bytes[1..] == [0; 32] => Ok(None),
            1 => Ok(Some(bytes[1..].try_into().unwrap())),
            _ => Err(invalid("invalid region journal entry")),
        };
        let before = digest(&bytes[8..41])?;
        let after = if old {
            Some(bytes[41..].try_into().unwrap())
        } else {
            digest(&bytes[41..])?
        };
        if after.is_none() && before.is_none() {
            return Err(invalid("invalid region journal removal"));
        }
        Ok(Self {
            target,
            before,
            after,
        })
    }
}

fn scratch(directory: &Path) -> io::Result<TempDir> {
    tempfile::Builder::new()
        .prefix(".rustolia-stage-")
        .tempdir_in(directory)
}

type Group<'a> = (RegionPos, Vec<RegionEdit<'a>>);

fn grouped<'a>(
    records: impl IntoIterator<Item = impl Into<RegionEdit<'a>>>,
) -> io::Result<Vec<Group<'a>>> {
    // Preserve the caller's first-occurrence order, including the original
    // two-chunk API's choice of the first region to publish.
    let mut indices = HashMap::new();
    let mut groups = Vec::new();
    for record in records {
        let record = record.into();
        let p = RegionPos::from(record.chunk());
        let index = *indices.entry((p.x, p.z)).or_insert_with(|| {
            groups.push((p, Vec::new()));
            groups.len() - 1
        });
        let group = &mut groups[index].1;
        if group.len() == SLOTS {
            return Err(invalid("too many writes for one region"));
        }
        group.push(record);
        if groups.len() > 2 * PairJournal::MAX_REGIONS {
            return Err(invalid("too many regions for one write"));
        }
    }
    Ok(groups)
}

#[cfg(test)]
fn prepare(directory: &Path, groups: &[Group<'_>]) -> io::Result<TempDir> {
    let mut sidecars = Vec::new();
    let regions = groups
        .iter()
        .map(|(region, records)| {
            let old = open_old(directory, *region)?;
            let output = stage_region(directory, *region, old, records, &mut sidecars)?;
            Ok((*region, output))
        })
        .collect::<io::Result<Vec<_>>>()?;
    prepare_files(directory, regions, sidecars).map(|(work, _)| work)
}

fn prepare_files(
    directory: &Path,
    regions: Vec<(RegionPos, Option<Staged>)>,
    sidecars: Vec<Sidecar>,
) -> io::Result<(TempDir, Vec<Change>)> {
    let work = scratch(directory)?;
    let targets = regions
        .into_iter()
        .map(|(region, output)| (Target::Region(region), output))
        .chain(
            sidecars
                .into_iter()
                .map(|sidecar| (Target::Sidecar(sidecar.chunk), sidecar.output)),
        );
    let mut bytes = MAGIC.to_vec();
    let mut changes = Vec::new();
    for (i, (target, output)) in targets.enumerate() {
        let name = target.name();
        let backup = work.path().join(&name);
        let before = match fs::hard_link(directory.join(&name), &backup) {
            Ok(()) => fingerprint(&backup)?,
            Err(e) if e.kind() == io::ErrorKind::NotFound => None,
            Err(e) => return Err(e),
        };
        let after = if let Some(output) = output {
            let staged = work.path().join(pending(i));
            fs::rename(&output.temp, &staged)?;
            Some(fingerprint(&staged)?.ok_or_else(|| invalid("missing staged region file"))?)
        } else {
            if before.is_none() {
                return Err(invalid("missing region journal target to remove"));
            }
            None
        };
        let change = Change {
            target,
            before,
            after,
        };
        change.encode(&mut bytes);
        changes.push(change);
    }
    bytes.extend(sha256(&bytes));
    let mut file = File::create_new(work.path().join(MANIFEST))?;
    file.write_all(&bytes)?;
    file.sync_all()?;
    sync_directory(work.path())?;
    Ok((work, changes))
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
    if len < MAGIC.len() + Change::SIZE + 32 {
        return Err(io::ErrorKind::UnexpectedEof.into());
    }
    if len > MAGIC.len() + MAX_FILES * Change::SIZE + 32 {
        return Err(invalid("invalid region journal length"));
    }
    let mut bytes = vec![0; len];
    file.read_exact(&mut bytes)?;
    let body = &bytes[..len - 32];
    let old = body.starts_with(OLD_MAGIC);
    if !(old || body.starts_with(MAGIC)) || sha256(body) != bytes[len - 32..] {
        return Err(invalid("invalid region journal header or digest"));
    }
    let size = if old { Change::OLD_SIZE } else { Change::SIZE };
    let entries = &body[MAGIC.len()..];
    let mut entries = entries.chunks_exact(size);
    if !entries.remainder().is_empty()
        || old && !(2..=PairJournal::MAX_REGIONS).contains(&entries.len())
    {
        return Err(invalid("invalid region journal length"));
    }
    let mut seen = HashSet::new();
    entries
        .by_ref()
        .map(|entry| {
            let change = Change::decode(entry, old)?;
            if !seen.insert(change.target.name()) {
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
    let names: Vec<_> = changes.iter().map(|c| c.target.name()).collect();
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
        if current != change.before && current != change.after
            || fingerprint(&journal.join(&names[i]))? != change.before
            || fingerprint(&journal.join(pending(i)))?.is_some_and(|d| Some(d) != change.after)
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
