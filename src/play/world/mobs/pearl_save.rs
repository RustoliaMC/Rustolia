//! Bridge Canvas global EnderPearls records to dimension-local flights.
use super::*;
use crate::nbt::Compound;
use crate::thrown::{Kind as Projectile, Thrown};

impl World {
    pub(in crate::play) fn import_pearl(
        &self,
        shooter: [u8; 16],
        uuid: [u8; 16],
        fields: &Compound,
    ) -> io::Result<()> {
        let sim = self
            .mobs
            .get()
            .ok_or_else(|| invalid("missing suspended pearl world"))?;
        // Startup only. The private checkpoint can contain the same pearl
        // with additional motion state. Never duplicate its loading ticket.
        if let Some(flight) = sim
            .shots
            .lock()
            .unwrap()
            .values()
            .flat_map(|group| group.iter())
            .find(|f| f.shot.uuid == uuid)
        {
            if flight.shooter == shooter && flight.shot.kind == Projectile::Pearl {
                return Ok(());
            }
            return Err(invalid(
                "conflicting projectile identity in Canvas pearl data",
            ));
        }
        if sim.reserved(uuid) || self.ground.get().is_some_and(|g| g.has_identity(uuid)) {
            return Err(invalid("Canvas pearl UUID belongs to another entity"));
        }
        let mut shot = Thrown::canvas_pearl(sim.allocate()?, shooter, uuid, fields)?;
        shot.dimension = self.dimension();
        if !crate::menu::supported_with_registry(&shot.item, &sim.registry) {
            return Err(invalid("unsupported Canvas pearl stack"));
        }
        let mut flights = sim.shots.lock().unwrap();
        Arc::make_mut(flights.entry(shot.pose.chunk()).or_default())
            .push(thrown::Flight::new(shot, shooter));
        Ok(())
    }

    /// Mirror the committed generation, including the selective-save
    /// owner's decision about which online projectiles to omit.
    pub(in crate::play) fn saved_pearls(&self) -> io::Result<Vec<(Thrown, [u8; 16])>> {
        let Some(sim) = self.mobs.get() else {
            return Ok(Vec::new());
        };
        sim.store
            .lock()
            .unwrap()
            .as_ref()
            .map_or_else(|| Ok(Vec::new()), store::Store::saved_pearls)
            .map(|mut shots| {
                // Canvas SavedData is keyed by player. Other pearls live
                // exclusively in the dimension's projectile checkpoint.
                shots.retain(|(_, shooter)| *shooter != [0; 16]);
                shots
            })
    }
}
