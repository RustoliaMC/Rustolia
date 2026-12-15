//! Stage an independent 26.3 save. Files and region streams are copied byte
//! for byte so unsupported data survives. Java's session.lock is never copied.
use super::*;
use std::path::PathBuf;

pub(crate) const COPY_MARKER: &[u8] = b"Rustolia disposable world copy v1\n";

/// Claim an existing Java lock while copying. An archived save without a
/// session.lock must stay offline for the duration of the copy.
pub fn copy_world(source: impl AsRef<Path>, destination: impl AsRef<Path>) -> io::Result<PathBuf> {
    let destination = destination.as_ref();
    check_directory(source.as_ref())?;
    let source = source.as_ref().canonicalize()?;
    let parent = destination
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."))
        .canonicalize()?;
    if parent.starts_with(&source) || destination.file_name().is_none() {
        return Err(invalid("cannot create a world copy inside its source"));
    }
    if destination.try_exists()? {
        return Err(ErrorKind::AlreadyExists.into());
    }
    let guard = match SessionLock::try_existing(&source) {
        Ok(guard) => Some(guard),
        Err(e) if e.kind() == ErrorKind::NotFound => None,
        Err(e) => return Err(e),
    };
    let original = LevelMetadata::read(source.join("level.dat"))?;
    original.require_current()?;
    let staging = tempfile::Builder::new()
        .prefix(".rustolia-copy-")
        .tempdir_in(&parent)?;
    let target = staging.path().join("world");
    fs::create_dir(&target)?;
    let mut dirs = vec![(source.clone(), target.clone())];
    while let Some((from, to)) = dirs.pop() {
        for entry in fs::read_dir(&from)? {
            let entry = entry?;
            if from == source && entry.file_name() == "session.lock" {
                continue;
            }
            let kind = entry.file_type()?;
            let output = to.join(entry.file_name());
            if kind.is_dir() {
                fs::create_dir(&output)?;
                dirs.push((entry.path(), output));
            } else if kind.is_file() {
                let mut input = open_regular(&entry.path(), false)?;
                let before = input.metadata()?;
                let mut out = File::create_new(output)?;
                let bytes = io::copy(&mut input, &mut out)?;
                if bytes != before.len() || before.modified()? != input.metadata()?.modified()? {
                    return Err(invalid("source changed while copying"));
                }
                out.sync_all()?;
            } else {
                return Err(invalid(
                    "links and special files are unsupported in a world copy",
                ));
            }
        }
    }
    if guard.is_none() && source.join("session.lock").try_exists()? {
        return Err(invalid("the source was opened during the copy"));
    }
    let copied = LevelSave::inspect(&target)?;
    if copied.source != LevelSource::Primary
        || copied.metadata.as_nbt() != original.as_nbt()
        || LevelMetadata::read(source.join("level.dat"))?.as_nbt() != original.as_nbt()
    {
        return Err(invalid("level metadata changed during copy"));
    }
    drop(SessionLock::create_new(&target)?);
    let marker = staging.path().join("rustolia.copy");
    let mut file = File::create_new(&marker)?;
    file.write_all(COPY_MARKER)?;
    file.sync_all()?;
    drop(file);
    // Reserve a fresh name before moving the staged tree. A failed move
    // leaves no ready marker, so the normal play command cannot write to it.
    fs::create_dir(destination)?;
    let world = destination.join("world");
    fs::rename(target, &world)?;
    fs::rename(marker, destination.join("rustolia.copy"))?;
    #[cfg(unix)]
    {
        File::open(destination)?.sync_all()?;
        File::open(parent)?.sync_all()?;
    }
    Ok(world)
}
