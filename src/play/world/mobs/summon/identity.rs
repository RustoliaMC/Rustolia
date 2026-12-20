//! Only explicit UUIDs need a world-wide check. Keep the same exclusive
//! checkpoint barrier from lookup through publication. Each collection lock
//! is released before the next collection is visited.
use super::*;

pub(super) fn take(fields: &mut Compound) -> io::Result<Option<[u8; 16]>> {
    let Some(value) = fields.remove("UUID") else {
        return Ok(None);
    };
    let uuid = match value {
        Tag::IntArray(parts) if parts.len() == 4 => {
            std::array::from_fn(|i| parts[i / 4].to_be_bytes()[i % 4])
        }
        Tag::String(raw) => crate::play::operators::parse_uuid(&raw.to_string_lossy())
            .map_err(|_| invalid("invalid entity UUID"))?,
        _ => return Err(invalid("invalid entity UUID")),
    };
    // The retained entity codecs require the same RFC 4122 v4 identities
    // produced by Entity.randomUUID at creation.
    if uuid[6] >> 4 != 4 || uuid[8] >> 6 != 2 {
        return Err(invalid("unsupported entity UUID version"));
    }
    Ok(Some(uuid))
}

pub(super) fn fresh() -> io::Result<[u8; 16]> {
    let mut uuid = [0; 16];
    getrandom::fill(&mut uuid).map_err(io::Error::other)?;
    uuid[6] = (uuid[6] & 15) | 64;
    uuid[8] = (uuid[8] & 63) | 128;
    Ok(uuid)
}

impl Simulation {
    pub(in crate::play::world::mobs) fn reserved(&self, uuid: [u8; 16]) -> bool {
        if self.players.current_id(uuid).is_some() {
            return true;
        }
        {
            let state = self.state.lock().unwrap();
            if state
                .by_chunk
                .values()
                .any(|g| g.iter().any(|m| m.uuid == uuid))
                || state.parked.values().any(|m| m.contains(uuid))
            {
                return true;
            }
        }
        let mut pending = Vec::new();
        self.portals.snapshot(&mut pending);
        if pending.iter().any(|g| g.iter().any(|m| m.uuid == uuid)) {
            return true;
        }
        let pending = self.portals.checkpoint_objects(Default::default());
        if pending.bullets.iter().any(|m| m.uuid == uuid)
            || pending.tnt.iter().any(|m| m.uuid == uuid)
            || pending.stands.iter().any(|m| m.uuid == uuid)
            || pending
                .falls
                .iter()
                .any(|g| g.iter().any(|m| m.uuid == uuid))
            || pending.boats.iter().any(|m| m.uuid == uuid)
        {
            return true;
        }
        // A checkpoint must never reinterpret a player UUID stored on a
        // suspended projectile or cloud as a mob target.
        if self
            .checkpoint_flights()
            .iter()
            .any(|g| g.iter().any(|f| f.shot.uuid == uuid || f.shooter == uuid))
        {
            return true;
        }
        if self
            .clouds
            .lock()
            .unwrap()
            .values()
            .any(|g| g.iter().any(|c| c.uuid == uuid || c.shooter == Some(uuid)))
        {
            return true;
        }
        macro_rules! grouped {
            ($($name:ident),*)=>{$(
                if self.$name.lock().unwrap().values().any(|g|g.iter().any(|m|m.uuid==uuid)) {return true;}
            )*}
        }
        grouped!(boats, stands, displays, falls, bullets, eyes, tnt);
        if self
            .cushions
            .lock()
            .unwrap()
            .values()
            .any(|e| e.uuid == uuid)
        {
            return true;
        }
        if self
            .frames
            .lock()
            .unwrap()
            .values()
            .flatten()
            .any(|e| e.uuid == uuid)
        {
            return true;
        }
        if self
            .paintings
            .lock()
            .unwrap()
            .values()
            .any(|p| p.uuid == uuid)
        {
            return true;
        }
        if self.fangs.lock().unwrap().values().any(|e| e.uuid == uuid) {
            return true;
        }
        if self
            .ominous
            .lock()
            .unwrap()
            .values()
            .any(|e| e.uuid == uuid)
        {
            return true;
        }
        if self
            .dragon
            .upgrade()
            .and_then(|d| d.active_dragon())
            .is_some_and(|d| d.uuid == uuid)
        {
            return true;
        }
        self.all_crystals().iter().any(|e| e.uuid == uuid)
    }

    pub(super) fn publish_summon<T>(
        &self,
        ground: Option<&ground::Ground>,
        root: Option<[u8; 16]>,
        passenger: Option<[u8; 16]>,
        publish: impl FnOnce() -> io::Result<T>,
    ) -> io::Result<T> {
        if root.is_none() && passenger.is_none() {
            let _guard = self.rewards.read().unwrap();
            return publish();
        }
        let _guard = self.rewards.write().unwrap();
        for uuid in root.into_iter().chain(passenger) {
            if root == passenger
                || self.reserved(uuid)
                || ground.is_some_and(|g| g.has_identity(uuid))
            {
                return Err(invalid("Unable to summon entity due to duplicate UUIDs"));
            }
        }
        publish()
    }
}
