//! A copy has a single Java session.lock and one set of region writers
//! per dimension. The last active dimension releases both world locks.
use super::*;
use crate::level::BuiltinDimension;
use std::sync::atomic::Ordering;

struct Owner {
    lock: SessionLock,
    active: AtomicU8,
}

pub(super) struct Lease {
    owner: Arc<Owner>,
    pub(super) id: BuiltinDimension,
    pub(super) paper_spawn: bool,
    pub(super) uid: Option<[u8; 16]>,
}

fn mask(id: BuiltinDimension) -> u8 {
    match id {
        BuiltinDimension::Overworld => 0,
        BuiltinDimension::Nether => 1,
        BuiltinDimension::End => 2,
    }
}

impl Lease {
    pub(super) fn primary(lock: SessionLock) -> Self {
        Self {
            owner: Arc::new(Owner {
                lock,
                active: AtomicU8::new(0),
            }),
            id: BuiltinDimension::Overworld,
            paper_spawn: false,
            uid: None,
        }
    }

    /// Read once while the copied dimension and its session are validated.
    /// A save without Paper metadata can still be mounted, but has no UID.
    pub(super) fn load_uid(&mut self, root: &Path) {
        let id = self.id.id();
        self.uid = crate::auxiliary::Auxiliary::with_lock(root, id, &self.owner.lock)
            .and_then(|aux| aux.checked_world_uuid(id))
            .ok();
    }

    fn child(&self, id: BuiltinDimension) -> io::Result<Self> {
        if self.id != BuiltinDimension::Overworld || id == self.id {
            return Err(invalid(
                "additional copies must open from the primary dimension",
            ));
        }
        if self.owner.active.fetch_or(mask(id), Ordering::AcqRel) & mask(id) != 0 {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                "copied dimension already open",
            ));
        }
        Ok(Self {
            owner: self.owner.clone(),
            id,
            paper_spawn: false,
            uid: None,
        })
    }
}

impl Drop for Lease {
    fn drop(&mut self) {
        self.owner
            .active
            .fetch_and(!mask(self.id), Ordering::Release);
    }
}

impl World {
    /// Additional copies require their own initialized Paper spawn.
    /// Missing dimensions are never created or seeded from the Overworld.
    pub(in crate::play) fn open_copied_dimension(
        &self,
        settings: &PlaySettings,
        id: BuiltinDimension,
    ) -> io::Result<Option<(Self, Executor)>> {
        let session = self
            .save
            .session
            .as_ref()
            .ok_or_else(|| invalid("expected a disposable world copy"))?;
        self.save.check_writer()?;
        let root = self.save.root();
        let Some(save) = Save::open_copy(
            root.join("world"),
            self.save.lock.as_ref().expect("copy marker lock").clone(),
            session.child(id)?,
        )?
        else {
            return Ok(None);
        };
        Self::start(root, settings, save).map(Some)
    }
}

impl Save {
    pub(super) fn check_copied_path(&self) -> io::Result<()> {
        let session = self.session.as_ref().unwrap();
        let world = self.root().join("world");
        if !session.owner.lock.guards(&world)? {
            return Err(invalid("copied world session lock was replaced"));
        }
        let dimension = level::dimension_path(&world, session.id.id())?;
        let mut current = world.clone();
        for part in dimension.strip_prefix(&world).unwrap() {
            current.push(part);
            level::check_directory(&current)?;
        }
        if self.directory != dimension.join("region") {
            return Err(invalid("copied dimension directory mismatch"));
        }
        level::check_directory(&self.directory)
    }

    pub(super) fn empty_copy_chunk(
        &self,
        pos: ChunkPos,
    ) -> Result<ChunkData, crate::chunk::ChunkError> {
        let dimension = self.dimension();
        let biome = match dimension {
            BuiltinDimension::Overworld => "minecraft:plains",
            BuiltinDimension::Nether => "minecraft:nether_wastes",
            BuiltinDimension::End => "minecraft:the_end",
        };
        ChunkData::new_flat(
            pos,
            dimension.min_section(),
            dimension.sections(),
            &[],
            biome,
        )
    }
}
