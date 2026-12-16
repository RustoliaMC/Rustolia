//! Store suspended flights with the same generation as any hatched mobs.
use super::*;

pub(super) fn write(root: &mut Compound, shots: &[(&Thrown, [u8; 16])]) -> io::Result<()> {
    let mut pending: Vec<_> = shots
        .iter()
        .filter(|(shot, _)| shot.hit.is_none())
        .collect();
    if !pending.is_empty() {
        pending.sort_unstable_by_key(|(shot, _)| shot.uuid);
        let entities = pending
            .into_iter()
            .map(|(shot, shooter)| shot.save(*shooter).map(Tag::Compound))
            .collect::<io::Result<_>>()?;
        root.insert(PROJECTILES, Tag::List(entities));
    }
    Ok(())
}

pub(super) fn read(
    projectiles: Option<&Tag>,
    uuids: &mut HashSet<[u8; 16]>,
    mut allocate: impl FnMut() -> io::Result<i32>,
) -> io::Result<Vec<SavedShot>> {
    let Some(projectiles) = projectiles else {
        return Ok(Vec::new());
    };
    let Tag::List(list) = projectiles else {
        return Err(invalid("invalid checkpoint projectile list"));
    };
    let mut shots = Vec::new();
    for entry in list {
        let Tag::Compound(data) = entry else {
            return Err(invalid("invalid projectile entry"));
        };
        let (shot, shooter) = Thrown::load(allocate()?, data)?;
        if !uuids.insert(shot.uuid) {
            return Err(invalid("duplicate projectile or mob UUID"));
        }
        shots.push((shot, shooter));
    }
    if shots.iter().any(|(shot, shooter)| {
        !shot.mob_owned() && !shot.kind.redirectable() && uuids.contains(shooter)
    }) {
        return Err(invalid("projectile shooter is not a player"));
    }
    Ok(shots)
}

impl Store {
    // A selective save starts from the last validated checkpoint. Reject
    // external changes before decoding it and again just before replacement.
    fn durable(&self, source: &Source) -> io::Result<Compound> {
        let bytes = self.read()?;
        if bytes.as_deref().map(sha256) != source.digest {
            return Err(invalid("mob checkpoint changed outside the server"));
        }
        match bytes {
            Some(bytes) => {
                let raw =
                    Compression::Gzip.decode(&bytes, Limits::uncompressed().max_bytes as usize)?;
                nbt::read_file(&raw, Limits::uncompressed()).map_err(invalid)
            }
            None => checkpoint(&[], &HashSet::new(), &HashSet::new(), &[], &[]),
        }
    }

    pub(in crate::play::world::mobs) fn saved_pearls(&self) -> io::Result<Vec<SavedShot>> {
        let source = self.source.lock().unwrap();
        let Some(previous) = source.as_ref() else {
            return Err(invalid("mob checkpoint has not been loaded"));
        };
        if !previous.has_pearls {
            return Ok(Vec::new());
        }
        let root = self.durable(previous)?;
        let mut saved = read(root.get(PROJECTILES), &mut HashSet::new(), || Ok(1))?;
        saved.retain(|(shot, _)| shot.kind == ShotKind::Pearl);
        Ok(saved)
    }

    /// Keep every unrelated field, including unresolved eggs and clouds,
    /// at its previous generation when player autosaves are disabled.
    pub(in crate::play::world::mobs) fn save_pearls(
        &self,
        pearls: &[(&Thrown, [u8; 16])],
    ) -> io::Result<()> {
        let mut source = self.source.lock().unwrap();
        let Some(previous) = source.as_mut() else {
            return Err(invalid("mob checkpoint has not been loaded"));
        };
        if !previous.has_pearls && pearls.is_empty() {
            return Ok(());
        }
        let mut root = self.durable(previous)?;
        let before = root.remove(PROJECTILES);
        let saved = read(before.as_ref(), &mut HashSet::new(), || Ok(1))?;
        let mut shots = saved
            .iter()
            .filter(|(shot, _)| shot.kind != ShotKind::Pearl)
            .map(|(shot, owner)| (shot, *owner))
            .collect::<Vec<_>>();
        shots.extend_from_slice(pearls);
        write(&mut root, &shots)?;
        if root.get(PROJECTILES) != before.as_ref() {
            // commit revalidates all UUIDs together before replacing the file.
            self.commit(previous, root)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::auxiliary::EntityPose;
    use crate::player_data::Item;
    use crate::random::LegacyRandomSource;
    use crate::thrown::Hit;
    use std::fs;

    const SHOOTER: [u8; 16] = [0x8a; 16];

    fn launch(name: &str) -> io::Result<Thrown> {
        let mut item = Item::new(name, 3)?;
        item.set_custom_name(Some("Travel"))?;
        let pose = EntityPose {
            pos: [-0.25, 78., 15.75],
            grounded: true,
            ..Default::default()
        };
        Thrown::launch(10, 9, item, pose, 1.62, &mut LegacyRandomSource::new(13))
    }

    #[test]
    fn only_unresolved_shots_reopen_with_new_ids_and_no_stale_login() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join(FILE);
        fs::write(
            dir.path().join("rustolia.flat"),
            b"Rustolia disposable flat world v1\n",
        )?;
        let store = Store::open(dir.path())?;
        let (_, processed, populated, empty, _) = store.load(|| unreachable!())?;
        assert!(empty.is_empty());
        let shot = launch("blue_egg")?;
        let mut retired = launch("snowball")?;
        retired.hit = Some(Hit::Entity(3));
        store.save(&[], &processed, &populated, &[(&retired, SHOOTER)], &[])?;
        assert!(!path.exists());
        store.save(
            &[],
            &processed,
            &populated,
            &[(&shot, SHOOTER), (&retired, SHOOTER)],
            &[],
        )?;
        let bytes = fs::read(&path)?;
        let reopened = Store::open(dir.path())?;
        let (_, _, _, shots, _) = reopened.load(|| Ok(15))?;
        let [(active, shooter)] = shots.as_slice() else {
            panic!("expected one live shot")
        };
        assert_eq!((*shooter, active.id, active.owner), (SHOOTER, 15, 0));
        assert_eq!(active.save(*shooter)?, shot.save(SHOOTER)?);
        let dup = [(&shot, SHOOTER), (&shot, SHOOTER)];
        assert!(
            reopened
                .save(&[], &processed, &populated, &dup, &[])
                .is_err()
        );
        assert_eq!(fs::read(&path)?, bytes);
        reopened.save(&[], &processed, &populated, &[], &[])?;
        assert!(reopened.load(|| unreachable!())?.3.is_empty());
        // A stale store cannot put a retired egg back after a hatch.
        assert!(
            store
                .save(&[], &processed, &populated, &[(&shot, SHOOTER)], &[])
                .is_err()
        );
        Ok(())
    }

    fn cloud() -> io::Result<Resident> {
        let mut uuid = [3; 16];
        uuid[6] = 0x40;
        uuid[8] = 0x80;
        let pose = EntityPose {
            pos: [4000., 70., -7000.],
            ..Default::default()
        };
        let mut tag =
            crate::auxiliary::EntityRecord::create("minecraft:area_effect_cloud", uuid, pose)?;
        tag.insert("Spigot.ticksLived", Tag::Int(0));
        crate::effects::cloud::Cloud::default().save(&mut tag)?;
        Resident::load(33, &tag)
    }

    #[test]
    fn pearl_only_save_refuses_collisions_and_stale_sources() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        fs::write(
            dir.path().join("rustolia.flat"),
            b"Rustolia disposable flat world v1\n",
        )?;
        let store = Store::open(dir.path())?;
        let (_, huts, animals, _, _) = store.load(|| unreachable!())?;
        let egg = launch("egg")?;
        let cloud = cloud()?;
        let pearl = launch("ender_pearl")?;
        store.save(&[], &huts, &animals, &[(&egg, SHOOTER)], &[&cloud])?;
        let path = dir.path().join(FILE);
        let before = fs::read(&path)?;
        for uuid in [egg.uuid, cloud.uuid] {
            let mut duplicate = pearl.clone();
            duplicate.uuid = uuid;
            assert!(store.save_pearls(&[(&duplicate, SHOOTER)]).is_err());
            assert_eq!(fs::read(&path)?, before);
        }
        store.save_pearls(&[(&pearl, SHOOTER)])?;
        let older = Store::open(dir.path())?;
        let (_, _, _, shots, clouds) = older.load(|| Ok(22))?;
        assert_eq!(shots.len(), 2);
        assert_eq!(clouds[0].save()?, cloud.save()?);
        store.save_pearls(&[])?;
        assert!(older.save_pearls(&[(&pearl, SHOOTER)]).is_err());
        let (_, _, _, shots, clouds) = store.load(|| Ok(23))?;
        assert_eq!(shots.len(), 1);
        assert_eq!(shots[0].0.save(SHOOTER)?, egg.save(SHOOTER)?);
        assert_eq!(clouds[0].save()?, cloud.save()?);
        Ok(())
    }

    #[test]
    #[ignore = "requires a current vanilla registry snapshot"]
    fn pearl_autosave_tracks_suspended_owners_and_preserves_other_entities() -> io::Result<()> {
        use crate::config::Autosave;
        use crate::play::{LocalServer, Profile};
        use crate::properties::GameMode;
        use crate::registry::{RegistrySnapshot, VANILLA_SNAPSHOT};
        use std::sync::{Arc, mpsc};
        use std::time::Duration;

        let root = tempfile::tempdir()?;
        let registry = Arc::new(RegistrySnapshot::load(VANILLA_SNAPSHOT)?);
        LocalServer::start(root.path(), 0, registry.clone())?.shutdown()?;
        let store = Store::open(root.path())?;
        let (_, huts, animals, _, _) = store.load(|| unreachable!())?;
        // Keep the shots in an unloaded chunk, independent of wall-clock ticks.
        let mut egg = launch("egg")?;
        egg.pose.pos = [4000., 70., -7000.];
        let mut pearl = launch("ender_pearl")?;
        pearl.pose.pos = egg.pose.pos;
        let cloud = cloud()?;
        store.save(
            &[],
            &huts,
            &animals,
            &[(&egg, SHOOTER), (&pearl, SHOOTER)],
            &[&cloud],
        )?;
        let check = |has_pearl: bool| -> io::Result<()> {
            let (_, _, _, shots, clouds) = store.load(|| Ok(9))?;
            assert_eq!(shots.len(), 1 + usize::from(has_pearl));
            for (shot, owner) in shots {
                assert_eq!(owner, SHOOTER);
                let expected = if shot.kind == ShotKind::Pearl {
                    &pearl
                } else {
                    &egg
                };
                assert_eq!(shot.save(owner)?, expected.save(owner)?);
            }
            assert_eq!(clouds[0].save()?, cloud.save()?);
            Ok(())
        };

        let host = LocalServer::start(root.path(), 0, registry)?;
        let (view, _) = host.world.watch(host.world.spawn().chunk())?;
        let profile = Profile {
            name: "Thrower".into(),
            id: SHOOTER,
            properties: Vec::new(),
        };
        let slot = host.roster.reserve(&host.world, &profile)?.unwrap();
        slot.stage(
            host.world.spawn(),
            Default::default(),
            GameMode::Survival,
            Default::default(),
        );
        let (ready, wait) = mpsc::channel();
        assert!(slot.entity_handle().execute(
            2,
            move |_| {
                let _ = ready.send(());
            },
            None
        ));
        wait.recv_timeout(Duration::from_secs(5)).unwrap();

        let disabled = Autosave {
            autosave_pearls: false,
            ..Default::default()
        };
        host.autosave(&disabled)?;
        host.save_all_console(true, false)?;
        check(true)?;
        host.save_all_console(false, true)?;
        check(false)?;
        host.save_all(false)?;
        check(true)?;
        host.autosave(&Autosave::default())?;
        check(false)?;
        slot.notify_quit();
        let active = host.roster.checkpoints.register();
        host.autosave(&Autosave {
            autosave_players: false,
            ..Default::default()
        })?;
        check(true)?;
        drop(active);
        drop(slot);
        drop(view);
        host.world.discard_pearls(SHOOTER);
        host.autosave(&disabled)?;
        check(true)?;
        host.shutdown()?;
        check(false)
    }

    #[test]
    fn checkpoint_checks_live_motion_item_flags_and_foreign_fields() -> io::Result<()> {
        let mut shot = launch("snowball")?;
        shot.ticks = 24;
        let mut tag = shot.save(SHOOTER)?;
        tag.insert("LeftOwner", Tag::Byte(1));
        tag.insert("Rustolia.InWater", Tag::Byte(1));
        let (loaded, owner) = Thrown::load(25, &tag)?;
        assert_eq!(loaded.save(owner)?, tag);
        for (k, v) in [
            ("Owner", Tag::IntArray(vec![0; 4])),
            ("id", Tag::String("minecraft:egg".into())),
            ("LeftOwner", Tag::Byte(2)),
            ("HasBeenShot", Tag::Byte(0)),
            ("Spigot.ticksLived", Tag::Int(-1)),
            ("Motion", Tag::List(vec![Tag::Double(17f64.to_bits()); 3])),
            ("Item", Item::new("snowball", 2)?.compound(None)),
            ("RuntimeOwner", Tag::Int(9)),
        ] {
            let mut bad = tag.clone();
            bad.insert(k, v);
            assert!(Thrown::load(25, &bad).is_err(), "{k}");
        }
        Ok(())
    }
}
