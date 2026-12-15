use std::{
    collections::BTreeSet,
    fs::File,
    io,
    path::{Path, PathBuf},
    sync::mpsc::{self, Receiver, Sender},
    thread::{self, JoinHandle},
};

use crate::nbt::{Compound, Tag};

use super::super::super::{
    ChunkPos,
    storage::{TagValueInput, ValueInput},
};
use super::{RegionStorageInfo, region};

pub trait ChunkIOErrorReporter {
    fn report_chunk_load_failure(
        &mut self,
        error: &io::Error,
        info: &RegionStorageInfo,
        pos: ChunkPos,
    );
    fn report_chunk_save_failure(
        &mut self,
        error: &io::Error,
        info: &RegionStorageInfo,
        pos: ChunkPos,
    );
    fn report_misplaced_chunk(
        &mut self,
        stored: ChunkPos,
        requested: ChunkPos,
        info: &RegionStorageInfo,
    ) {
        let error = io::Error::new(
            io::ErrorKind::InvalidData,
            format!("chunk {stored:?} stored at {requested:?}"),
        );
        self.report_chunk_load_failure(&error, info, requested);
    }
}

impl ChunkIOErrorReporter for () {
    fn report_chunk_load_failure(
        &mut self,
        _error: &io::Error,
        _info: &RegionStorageInfo,
        _pos: ChunkPos,
    ) {
    }
    fn report_chunk_save_failure(
        &mut self,
        _error: &io::Error,
        _info: &RegionStorageInfo,
        _pos: ChunkPos,
    ) {
    }
}

pub trait ChunkScanAccess {
    fn scan_chunk(&self, pos: ChunkPos, visitor: &mut dyn FnMut(&Compound)) -> io::Result<bool>;
}

enum Request {
    Store(
        ChunkPos,
        Box<dyn FnOnce() -> Option<Compound> + Send>,
        Sender<io::Result<()>>,
    ),
    Load(ChunkPos, Sender<io::Result<Option<Compound>>>),
    Sync(bool, Sender<io::Result<()>>),
    Close(Sender<io::Result<()>>),
}

pub struct IOResult<T>(Receiver<io::Result<T>>);

impl<T> IOResult<T> {
    pub fn join(self) -> io::Result<T> {
        self.0.recv().map_err(|_| closed())?
    }
}

fn closed() -> io::Error {
    io::Error::new(io::ErrorKind::BrokenPipe, "chunk I/O worker closed")
}

pub struct IOWorker {
    info: RegionStorageInfo,
    sender: Sender<Request>,
    handle: Option<JoinHandle<()>>,
}

impl IOWorker {
    pub fn new(info: RegionStorageInfo, path: PathBuf, sync_writes: bool) -> io::Result<Self> {
        let (sender, receiver) = mpsc::channel();
        let handle = thread::Builder::new()
            .name(format!("region-{}", info.kind))
            .spawn(move || {
                let mut dirty = BTreeSet::new();
                while let Ok(request) = receiver.recv() {
                    match request {
                        Request::Store(pos, supplier, reply) => {
                            let value = supplier();
                            let result = region::write(&path, pos, value.as_ref(), sync_writes);
                            dirty.insert(path.join(format!("r.{}.{}.mca", pos.x >> 5, pos.z >> 5)));
                            let _ = reply.send(result);
                        }
                        Request::Load(pos, reply) => {
                            let _ = reply.send(region::read(&path, pos));
                        }
                        Request::Sync(flush, reply) => {
                            let _ = reply.send(if flush {
                                sync_files(&path, &mut dirty)
                            } else {
                                Ok(())
                            });
                        }
                        Request::Close(reply) => {
                            let _ = reply.send(sync_files(&path, &mut dirty));
                            break;
                        }
                    }
                }
            })?;
        Ok(Self {
            info,
            sender,
            handle: Some(handle),
        })
    }

    fn submit<T>(
        &self,
        request: impl FnOnce(Sender<io::Result<T>>) -> Request,
    ) -> io::Result<IOResult<T>> {
        let (reply, result) = mpsc::channel();
        self.sender.send(request(reply)).map_err(|_| closed())?;
        Ok(IOResult(result))
    }

    pub fn store(&self, pos: ChunkPos, value: Option<Compound>) -> io::Result<IOResult<()>> {
        self.store_with(pos, move || value)
    }
    pub fn store_with(
        &self,
        pos: ChunkPos,
        supplier: impl FnOnce() -> Option<Compound> + Send + 'static,
    ) -> io::Result<IOResult<()>> {
        self.submit(|reply| Request::Store(pos, Box::new(supplier), reply))
    }
    pub fn load_async(&self, pos: ChunkPos) -> io::Result<IOResult<Option<Compound>>> {
        self.submit(|reply| Request::Load(pos, reply))
    }
    pub fn synchronize(&self, flush: bool) -> io::Result<IOResult<()>> {
        self.submit(|reply| Request::Sync(flush, reply))
    }

    pub fn close(&mut self) -> io::Result<()> {
        if self.handle.is_none() {
            return Ok(());
        }
        let result = self.submit(Request::Close).and_then(IOResult::join);
        if let Some(handle) = self.handle.take()
            && handle.join().is_err()
        {
            return Err(io::Error::other("chunk I/O worker panicked"));
        }
        result
    }

    pub fn storage_info(&self) -> &RegionStorageInfo {
        &self.info
    }

    pub fn is_old_chunk_around(&self, pos: ChunkPos, range: u32) -> io::Result<bool> {
        let radius = i32::try_from(range).map_err(|_| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "chunk radius exceeds signed coordinates",
            )
        })?;
        for x in pos.x.saturating_sub(radius)..=pos.x.saturating_add(radius) {
            for z in pos.z.saturating_sub(radius)..=pos.z.saturating_add(radius) {
                if let Some(tag) = self.load_async(ChunkPos { x, z })?.join()? {
                    let input = TagValueInput::without_context(&tag);
                    if input.get_int_or("DataVersion", 0) < 4997
                        || input.child("blending_data").is_some()
                    {
                        return Ok(true);
                    }
                }
            }
        }
        Ok(false)
    }
}

fn sync_files(path: &Path, dirty: &mut BTreeSet<PathBuf>) -> io::Result<()> {
    for file in dirty.iter() {
        match File::open(file).and_then(|file| file.sync_all()) {
            Ok(()) => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }
    }
    #[cfg(unix)]
    if !dirty.is_empty() && path.exists() {
        File::open(path)?.sync_all()?;
    }
    dirty.clear();
    Ok(())
}

impl Drop for IOWorker {
    fn drop(&mut self) {
        let _ = self.close();
    }
}

impl ChunkScanAccess for IOWorker {
    fn scan_chunk(&self, pos: ChunkPos, visitor: &mut dyn FnMut(&Compound)) -> io::Result<bool> {
        let Some(tag) = self.load_async(pos)?.join()? else {
            return Ok(false);
        };
        visitor(&tag);
        Ok(true)
    }
}

pub type ChunkDataFixer = dyn Fn(Compound, i32, i32) -> io::Result<Compound> + Send + Sync;

pub struct SimpleRegionStorage {
    pub worker: IOWorker,
    target_version: i32,
    fixer: Option<Box<ChunkDataFixer>>,
}

impl SimpleRegionStorage {
    pub fn new(worker: IOWorker, target_version: i32) -> Self {
        Self {
            worker,
            target_version,
            fixer: None,
        }
    }
    pub fn with_fixer(
        mut self,
        fixer: impl Fn(Compound, i32, i32) -> io::Result<Compound> + Send + Sync + 'static,
    ) -> Self {
        self.fixer = Some(Box::new(fixer));
        self
    }
    pub fn target_version(&self) -> i32 {
        self.target_version
    }
    pub fn read(&self, pos: ChunkPos) -> io::Result<Option<Compound>> {
        self.worker.load_async(pos)?.join()
    }
    pub fn write(&self, pos: ChunkPos, value: Option<Compound>) -> io::Result<()> {
        if let Some(value) = &value
            && self.storage_info().kind == "chunk"
        {
            let input = TagValueInput::without_context(value);
            let root = if input.get_int_or("DataVersion", -1) < 2842 {
                input.child_or_empty("Level")
            } else {
                input
            };
            let stored = ChunkPos {
                x: root.get_int_or("xPos", 0),
                z: root.get_int_or("zPos", 0),
            };
            if stored != pos {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    format!("chunk coordinates {stored:?} do not match {pos:?}"),
                ));
            }
        }
        self.worker.store(pos, value)?.join()
    }
    pub fn synchronize(&self, flush: bool) -> io::Result<()> {
        self.worker.synchronize(flush)?.join()
    }
    pub fn close(&mut self) -> io::Result<()> {
        self.worker.close()
    }
    pub fn storage_info(&self) -> &RegionStorageInfo {
        self.worker.storage_info()
    }
    pub fn chunk_scanner(&self) -> &impl ChunkScanAccess {
        &self.worker
    }
    // Canvas's region-backed facade conservatively enables blending.
    pub fn is_old_chunk_around(&self, _pos: ChunkPos, _range: u32) -> bool {
        true
    }

    pub fn inject_datafixing_context(tag: &mut Compound, context: Option<Compound>) {
        if let Some(context) = context {
            tag.insert("__context", Tag::Compound(context));
        }
    }

    pub fn upgrade_chunk_tag(
        &self,
        mut tag: Compound,
        default_version: i32,
        context: Option<Compound>,
    ) -> io::Result<Compound> {
        let version =
            TagValueInput::without_context(&tag).get_int_or("DataVersion", default_version);
        if version >= self.target_version {
            return Ok(tag);
        }
        let Some(fixer) = &self.fixer else {
            return Ok(tag);
        };
        Self::inject_datafixing_context(&mut tag, context);
        let mut upgraded = fixer(tag, version, self.target_version)?;
        upgraded.remove("__context");
        upgraded.insert("DataVersion", Tag::Int(self.target_version));
        Ok(upgraded)
    }
}

pub struct RecreatingSimpleRegionStorage {
    pub source: SimpleRegionStorage,
    write_worker: IOWorker,
    scratch: tempfile::TempDir,
}

impl RecreatingSimpleRegionStorage {
    pub fn new(
        source: SimpleRegionStorage,
        write_info: RegionStorageInfo,
        scratch_parent: &Path,
        sync_writes: bool,
    ) -> io::Result<Self> {
        let scratch = tempfile::tempdir_in(scratch_parent)?;
        let write_worker = IOWorker::new(write_info, scratch.path().to_owned(), sync_writes)?;
        Ok(Self {
            source,
            write_worker,
            scratch,
        })
    }
    pub fn read(&self, pos: ChunkPos) -> io::Result<Option<Compound>> {
        self.source.read(pos)
    }
    pub fn write(&self, pos: ChunkPos, value: Option<Compound>) -> io::Result<()> {
        self.write_worker.store(pos, value)?.join()
    }
    pub fn synchronize(&self, flush: bool) -> io::Result<()> {
        self.source.synchronize(flush)?;
        self.write_worker.synchronize(flush)?.join()
    }
    pub fn write_folder(&self) -> &Path {
        self.scratch.path()
    }
    pub fn close(mut self) -> io::Result<()> {
        let source = self.source.close();
        let write = self.write_worker.close();
        let scratch = self.scratch.close();
        source.and(write).and(scratch)
    }
}
