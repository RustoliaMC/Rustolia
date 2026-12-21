//! Projectile + ShulkerBullet NBT inside the native resident checkpoint.
//! Shooter and target references use UUIDs; runtime IDs are local to a boot.
use super::*;
use crate::auxiliary::EntityRecord;
use crate::nbt::{Compound, Tag};

fn reference(uuid: [u8; 16]) -> Tag {
    Tag::IntArray(
        uuid.as_chunks::<4>()
            .0
            .iter()
            .copied()
            .map(i32::from_be_bytes)
            .collect(),
    )
}

fn uuid(tag: Option<&Tag>) -> io::Result<[u8; 16]> {
    let Some(Tag::IntArray(parts)) = tag else {
        return Err(invalid("missing bullet UUID"));
    };
    if parts.len() != 4 {
        return Err(invalid("invalid bullet UUID"));
    }
    Ok(std::array::from_fn(|i| parts[i / 4].to_be_bytes()[i % 4]))
}

impl Bullet {
    fn save(&self) -> io::Result<Compound> {
        if self.id <= 0
            || self.uuid[6] >> 4 != 4
            || self.uuid[8] >> 6 != 2
            || self.shooter == [0; 16]
            || self.shooter == self.uuid
            || self.target == Some(self.uuid)
            || self.target == Some(self.shooter)
            || self.target == Some([0; 16])
            || self.ticks < 0
            || self.pose.grounded
            || self.direction.is_some_and(|d| d >= 6)
            || !(0..=50).contains(&self.steps)
            || !self.delta.iter().all(|v| v.is_finite() && v.abs() <= 1.)
        {
            return Err(invalid("invalid shulker bullet"));
        }
        let mut fields = EntityRecord::create("minecraft:shulker_bullet", self.uuid, self.pose)?;
        fields.insert("Spigot.ticksLived", Tag::Int(self.ticks));
        if self.portal_cooldown != 0 {
            fields.insert("PortalCooldown", Tag::Int(self.portal_cooldown));
        }
        fields.insert("Owner", reference(self.shooter));
        if let Some(target) = self.target {
            fields.insert("Target", reference(target));
        }
        if self.left_owner {
            fields.insert("LeftOwner", Tag::Byte(1));
        }
        fields.insert("HasBeenShot", Tag::Byte(i8::from(self.ticks > 0)));
        if let Some(dir) = self.direction {
            fields.insert("Dir", Tag::Byte(dir as i8));
        }
        fields.insert("Steps", Tag::Int(self.steps));
        for (name, value) in ["TXD", "TYD", "TZD"].into_iter().zip(self.delta) {
            fields.insert(name, Tag::Double(value.to_bits()));
        }
        Ok(fields)
    }

    fn load(id: i32, fields: &Compound) -> io::Result<Self> {
        let record = EntityRecord::read(fields)?;
        let direction = match fields.get("Dir") {
            None => None,
            Some(Tag::Byte(n)) => Some(*n as u8),
            _ => return Err(invalid("invalid bullet direction")),
        };
        let Some(&Tag::Int(steps)) = fields.get("Steps") else {
            return Err(invalid("missing bullet steps"));
        };
        let mut delta = [0.; 3];
        for (name, n) in ["TXD", "TYD", "TZD"].into_iter().zip(&mut delta) {
            let Some(&Tag::Double(value)) = fields.get(name) else {
                return Err(invalid("missing bullet target delta"));
            };
            *n = f64::from_bits(value);
        }
        let mut shot = Self {
            id,
            uuid: record.uuid,
            owner: 0,
            pose: record.pose,
            ticks: record.ticks_lived,
            portal_cooldown: record.state.portal_cooldown,
            impulse_revision: 0,
            last_deflector: None,
            redirected_contact: None,
            shooter: uuid(fields.get("Owner"))?,
            target: fields.get("Target").map(|v| uuid(Some(v))).transpose()?,
            left_owner: fields.get("LeftOwner") == Some(&Tag::Byte(1)),
            direction,
            steps,
            delta,
            random: LegacyRandomSource::new(i64::from_be_bytes(
                record.uuid[..8].try_into().unwrap(),
            )),
        };
        if &shot.save()? != fields {
            return Err(invalid("noncanonical shulker bullet"));
        }
        shot.pose.motion = shot.pose.loaded_motion();
        Ok(shot)
    }

    pub(in crate::play::world::mobs) fn read_all(
        tag: Option<&Tag>,
        uuids: &mut HashSet<[u8; 16]>,
        allocate: &mut impl FnMut() -> io::Result<i32>,
    ) -> io::Result<Vec<Self>> {
        let Some(tag) = tag else {
            return Ok(Vec::new());
        };
        let Tag::List(values) = tag else {
            return Err(invalid("invalid shulker bullet list"));
        };
        let mut shots = Vec::new();
        for value in values {
            let Tag::Compound(fields) = value else {
                return Err(invalid("invalid shulker bullet record"));
            };
            let shot = Self::load(allocate()?, fields)?;
            if !uuids.insert(shot.uuid) {
                return Err(invalid("duplicate shulker bullet UUID"));
            }
            shots.push(shot);
        }
        Ok(shots)
    }

    pub(in crate::play::world::mobs) fn write_all(
        root: &mut Compound,
        mut shots: Vec<Self>,
    ) -> io::Result<()> {
        if shots.is_empty() {
            return Ok(());
        }
        shots.sort_unstable_by_key(|shot| shot.uuid);
        let fields = shots
            .iter()
            .map(|s| s.save().map(Tag::Compound))
            .collect::<io::Result<_>>()?;
        root.insert("ShulkerBullets", Tag::List(fields));
        Ok(())
    }
}

impl Simulation {
    pub(in crate::play::world::mobs) fn restore_bullets(
        &mut self,
        shots: Vec<Bullet>,
        mobs: &[Mob],
    ) -> io::Result<()> {
        if shots.is_empty() {
            return Ok(());
        }
        if self
            .registry
            .id("minecraft:entity_type", "minecraft:shulker_bullet")
            .is_none()
        {
            return Err(invalid("saved shulker bullet absent from registry"));
        }
        let owners = mobs
            .iter()
            .filter(|m| m.kind == Kind::Shulker)
            .map(|m| (m.uuid, m.id))
            .collect::<HashMap<_, _>>();
        let groups = self.bullets.get_mut().unwrap();
        for mut shot in shots {
            shot.owner = owners.get(&shot.shooter).copied().unwrap_or(0);
            groups.entry(shot.pose.chunk()).or_default().push(shot);
        }
        Ok(())
    }
}

#[test]
#[ignore = "requires the vanilla registry snapshot"]
fn shulker_bullet_reacquires_a_villager_from_its_saved_uuid() -> io::Result<()> {
    thrown::projectile_region(|sim, chunks, live, ground| {
        let mut shooter = sim.spawn(Kind::Shulker, [36.5, 70., 36.5], false)?;
        let villager = sim.spawn(Kind::Villager, [39.5, 70., 36.5], false)?;
        let target = illagers::target(&villager);
        let health = villager.health;
        sim.state.lock().unwrap().insert(villager);
        sim.fire_shulker(&mut shooter, &target, chunks)?;
        sim.state.lock().unwrap().insert(shooter);
        {
            let mut groups = sim.bullets.lock().unwrap();
            let bullet = &mut groups.get_mut(&CENTER).unwrap()[0];
            *bullet = Bullet::load(sim.allocate()?, &bullet.save()?)?;
        }
        for _ in 0..24 {
            sim.tick_bullets(chunks, live, ground)?;
        }
        let residents = sim.mob_snapshot(CENTER);
        let victim = residents
            .iter()
            .flat_map(|g| g.iter())
            .find(|m| m.id == target.id)
            .unwrap();
        assert!(victim.health < health);
        assert_eq!(
            victim
                .effects
                .get(crate::effects::Kind::Levitation)
                .unwrap()
                .current()
                .duration,
            200
        );
        assert!(sim.bullets.lock().unwrap().is_empty());
        Ok(())
    })
}
