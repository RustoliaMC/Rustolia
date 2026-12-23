//! Native mounts are mirrored in the player file. Java mounts carry their
//! entity tree in the player file until it is restored to the level.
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

    pub(crate) fn java_mount(&self) -> Option<([u8; 16], &Compound)> {
        // A mismatched native checksum never authorizes spawning from a mirror.
        if self.root.get(CHECKSUM).is_some() || self.is_imported() {
            return None;
        }
        let Tag::Compound(vehicle) = self.root.get("RootVehicle")? else {
            return None;
        };
        let Tag::IntArray(parts) = vehicle.get("Attach")? else {
            return None;
        };
        let parts: &[i32; 4] = parts.as_slice().try_into().ok()?;
        let attach = std::array::from_fn(|i| parts[i / 4].to_be_bytes()[i % 4]);
        let Tag::Compound(entity) = vehicle.get("Entity")? else {
            return None;
        };
        Some((attach, entity))
    }

    pub(crate) fn consume_java_mount(&mut self) {
        if self.java_mount().is_some() {
            self.root.remove("RootVehicle");
        }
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

#[test]
fn vanilla_mount_reads_passenger_attach_and_native_mirror_is_ineligible() -> io::Result<()> {
    let uuid = [7; 16];
    let attach = [8; 16];
    let pose = crate::auxiliary::EntityPose::default();
    let passenger = EntityRecord::create("minecraft:horse", attach, pose)?;
    let mut entity = EntityRecord::create("minecraft:minecart", [9; 16], pose)?;
    entity.insert("Passengers", Tag::List(vec![Tag::Compound(passenger)]));
    let mut data = PlayerData::new_creative("Rider", uuid, PlayerPose::default())?;
    let mut mount = Compound::new();
    mount.insert("Attach", uuid_tag(attach));
    mount.insert("Entity", Tag::Compound(entity.clone()));
    data.root.insert("RootVehicle", Tag::Compound(mount));
    assert_eq!(data.java_mount(), Some((attach, &entity)));
    data.root.insert(CHECKSUM, Tag::ByteArray(vec![0; 32]));
    assert!(data.java_mount().is_none());
    data.root.remove(CHECKSUM);
    data.consume_java_mount();
    assert!(data.as_nbt().get("RootVehicle").is_none());
    Ok(())
}
