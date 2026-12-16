//! RootVehicle mirrors one native vehicle. The region checkpoint owns the
//! entity and its equipment, including after an interrupted pair of saves.
use super::*;
use crate::auxiliary::EntityRecord;
use crate::crypto::sha256;

const CHECKSUM: &str = "rustolia:root_vehicle_sha256";

impl PlayerData {
    /// Never replace another producer's RootVehicle, even if it contains
    /// a supported species or has been extended since our previous save.
    pub(crate) fn native_mount(&self) -> Option<[u8; 16]> {
        let Tag::Compound(vehicle) = self.root.get("RootVehicle")? else {
            return None;
        };
        let Tag::ByteArray(expected) = self.root.get(CHECKSUM)? else {
            return None;
        };
        if vehicle.len() != 2
            || sha256(&crate::nbt::write_file(vehicle).ok()?).as_slice() != expected.as_slice()
        {
            return None;
        }
        let Tag::Compound(entity) = vehicle.get("Entity")? else {
            return None;
        };
        let uuid = EntityRecord::read(entity).ok()?.uuid;
        (vehicle.get("Attach") == Some(&uuid_tag(uuid))).then_some(uuid)
    }

    pub(crate) fn set_native_mount(
        &mut self,
        mount: Option<([u8; 16], Compound)>,
    ) -> io::Result<()> {
        if self.is_imported()
            || ((self.root.get("RootVehicle").is_some() || self.root.get(CHECKSUM).is_some())
                && self.native_mount().is_none())
        {
            return Ok(());
        }
        if let Some((uuid, entity)) = mount {
            let vehicle: Compound = [
                ("Attach", uuid_tag(uuid)),
                ("Entity", Tag::Compound(entity)),
            ]
            .into_iter()
            .collect();
            let bytes = crate::nbt::write_file(&vehicle).map_err(|e| invalid(e.to_string()))?;
            self.root
                .insert(CHECKSUM, Tag::ByteArray(sha256(&bytes).to_vec()));
            self.root.insert("RootVehicle", Tag::Compound(vehicle));
        } else {
            self.root.remove(CHECKSUM);
            self.root.remove("RootVehicle");
        }
        Ok(())
    }
}
