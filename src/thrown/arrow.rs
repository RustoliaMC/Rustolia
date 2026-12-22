//! AbstractArrow uses its incoming velocity for the ray. Drag and gravity
//! come after the outcome, including a rejected hit's reverse deflection.
use super::*;
use crate::chunk::BlockState;
use crate::chunk_wire::ChunkIds;
use crate::nbt::{Compound, Tag};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct Arrow {
    pub trident: bool,
    pub dealt_damage: bool,
    pub returning: bool,
    pub stray: bool,
    pub bogged: bool,
    pub parched: bool,
    pub pickup: u8,
    // The original pickup policy identifies mob vs player equipment in
    // older checkpoints. An edit must not change the shooter's identity.
    launch_pickup: Option<u8>,
    pub(crate) drop_on_rejection: bool,
    pub spectral: bool,
    pub critical: bool,
    pub embedded: bool,
    pub fire: i16,
    pub shake: u8,
    pub life: i16,
    embedded_ticks: i16,
    pub(crate) pierce: u8,
    pub(crate) duration: i32,
    damage: u64,
    // Thrown.bow identifies a player shot. Capture a skeleton's actual
    // weapon separately so it cannot turn into a player projectile.
    mob_bow: MobBow,
}

// Strays, bogged and parched add a custom effect to an ordinary arrow.
// Reconstruction below validates the complete component, including duration.
fn skeleton_coating(bogged: bool, parched: bool) -> Tag {
    let (kind, ticks) = if parched {
        ("minecraft:weakness", 600)
    } else if bogged {
        ("minecraft:poison", 100)
    } else {
        ("minecraft:slowness", 600)
    };
    let effect = Tag::Compound(
        [
            ("id", Tag::String(kind.into())),
            ("duration", Tag::Int(ticks)),
        ]
        .into_iter()
        .collect(),
    );
    let contents = Tag::Compound(
        [("custom_effects", Tag::List(vec![effect]))]
            .into_iter()
            .collect(),
    );
    Tag::Compound(
        [("minecraft:potion_contents", contents)]
            .into_iter()
            .collect(),
    )
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum MobBow {
    #[default]
    Plain,
    Enchanted {
        power: u8,
        punch: u8,
    },
    Crossbow(u16),
}

impl MobBow {
    fn from_item(item: &Item) -> Self {
        if item.id == "minecraft:crossbow" && item.damage() < 465 {
            Self::Crossbow(item.damage() as u16)
        } else {
            match (item.enchantment("power"), item.enchantment("punch")) {
                (0, 0) => Self::Plain,
                (power, punch) => Self::Enchanted { power, punch },
            }
        }
    }

    fn stack(self) -> io::Result<Item> {
        let mut bow = Item::new("minecraft:bow", 1)?;
        let (power, punch) = match self {
            Self::Plain => return Ok(bow),
            Self::Crossbow(wear) => {
                let mut crossbow = Item::new("minecraft:crossbow", 1)?;
                if wear != 0 {
                    crossbow.set_damage(wear.into())?;
                }
                return Ok(crossbow);
            }
            Self::Enchanted { power, punch } => (power, punch),
        };
        bow.set_exact_levels(
            "minecraft:enchantments",
            [("minecraft:power", power), ("minecraft:punch", punch)]
                .into_iter()
                .filter(|(_, level)| *level > 0)
                .map(|(name, level)| (name, Tag::Int(level.into())))
                .collect(),
        );
        Ok(bow)
    }
}

impl Arrow {
    pub(crate) fn fired_from_mob_bow(&mut self, bow: &Item) {
        self.mob_bow = MobBow::from_item(bow);
        if self.pillager() {
            self.pierce = bow.enchantment("piercing").min(127);
        }
    }

    pub(crate) fn pillager(self) -> bool {
        matches!(self.mob_bow, MobBow::Crossbow(_))
    }

    pub(crate) fn impact_sound(self) -> &'static str {
        if self.trident {
            "minecraft:item.trident.hit_ground"
        } else if self.pillager() {
            "minecraft:item.crossbow.hit"
        } else {
            "minecraft:entity.arrow.hit"
        }
    }

    pub(crate) fn mob_power(self) -> u8 {
        match self.mob_bow {
            MobBow::Enchanted { power, .. } => power,
            _ => 0,
        }
    }

    pub(crate) fn mob_punch(self) -> u8 {
        match self.mob_bow {
            MobBow::Enchanted { punch, .. } => punch,
            _ => 0,
        }
    }

    pub(super) fn dispensed() -> Self {
        Self {
            launch_pickup: None,
            drop_on_rejection: false,
            pickup: 1,
            critical: false,
            spectral: false,
            stray: false,
            bogged: false,
            parched: false,
            embedded: false,
            fire: 0,
            shake: 0,
            life: 0,
            trident: false,
            dealt_damage: false,
            returning: false,
            embedded_ticks: 0,
            pierce: 0,
            duration: 200,
            mob_bow: MobBow::Plain,
            damage: 2f64.to_bits(),
        }
    }

    pub(super) fn player_trident() -> Self {
        Self {
            trident: true,
            damage: 8f64.to_bits(),
            ..Self::dispensed()
        }
    }

    pub(super) fn rested(self) -> bool {
        self.embedded_ticks > 4
    }

    pub(super) fn apply_launch(
        &mut self,
        damage: f64,
        critical: bool,
        pickup: u8,
        pierce: Option<u8>,
    ) {
        self.launch_pickup.get_or_insert(self.pickup);
        self.pickup = pickup;
        self.critical = critical;
        self.damage = damage.to_bits();
        if let Some(level) = pierce {
            self.pierce = level;
        }
    }

    pub(crate) fn launch_edited(self) -> bool {
        self.launch_pickup.is_some()
    }

    pub(crate) fn source_pickup(self) -> u8 {
        self.launch_pickup.unwrap_or(self.pickup)
    }

    pub(crate) fn base_damage(self) -> f64 {
        f64::from_bits(self.damage)
    }

    pub(crate) fn damage(self, velocity: Point, power: u8) -> f32 {
        if self.trident {
            return self.base_damage() as f32;
        }
        let speed = velocity.into_iter().map(|d| d * d).sum::<f64>().sqrt() as f32;
        // EnchantmentHelper modifies the base before multiplying by speed.
        let mut damage = self.base_damage() as f32;
        if power > 0 {
            damage += 1. + f32::from(power - 1) * 0.5;
        }
        (f64::from(speed) * f64::from(damage))
            .clamp(0., f64::from(i32::MAX))
            .ceil() as f32
    }

    pub(super) fn save(self, data: &mut Compound, shot: &Thrown) -> io::Result<()> {
        data.insert("life", Tag::Short(self.life));
        data.insert("shake", Tag::Byte(self.shake as i8));
        data.insert("inGround", Tag::Byte(self.embedded.into()));
        data.insert("pickup", Tag::Byte(self.pickup as i8));
        if let Some(original) = self.launch_pickup {
            data.insert("Rustolia.LaunchPickup", Tag::Byte(original as i8));
        }
        if self.spectral {
            data.insert("Duration", Tag::Int(self.duration));
        }
        data.insert("damage", Tag::Double(self.damage));
        data.insert("crit", Tag::Byte(self.critical.into()));
        data.insert("PierceLevel", Tag::Byte(self.pierce as i8));
        data.insert("SoundEvent", Tag::String(self.impact_sound().into()));
        let mut item = shot.item.compound(None);
        if (self.stray || self.bogged || self.parched)
            && let Tag::Compound(item) = &mut item
        {
            item.insert("components", skeleton_coating(self.bogged, self.parched));
        }
        data.insert("item", item);
        match shot.bow.as_deref() {
            Some(bow) if self.source_pickup() != 0 && valid_bow(bow) => {
                data.insert("weapon", bow.compound(None));
            }
            None if self.trident => {
                data.insert("DealtDamage", Tag::Byte(self.dealt_damage.into()));
            }
            None if data.get("Rustolia.Ownerless").is_some() => {}
            None if self.source_pickup() == 0 => {
                data.insert("weapon", self.mob_bow.stack()?.compound(None));
            }
            None if self.source_pickup() == 1
                && (!self.critical || self.launch_pickup.is_some())
                && shot.item.id == "minecraft:arrow" =>
            {
                // A dispenser arrow can be picked up but has no weapon.
                // Distinguish it from a broken player-shot checkpoint.
                data.insert("Rustolia.OminousItemSpawner", Tag::Byte(1));
            }
            _ => return Err(invalid("invalid arrow weapon")),
        }
        if self.fire > 0 {
            data.insert("Fire", Tag::Short(self.fire));
        }
        // Keep the decay clock on the native checkpoint so interrupted
        // sessions cannot repeatedly extend the life of a Stray's coating.
        if self.embedded_ticks > 0 {
            data.insert("Rustolia.EmbeddedTicks", Tag::Short(self.embedded_ticks));
        }
        Ok(())
    }

    pub(super) fn load(data: &Compound, trident: bool) -> io::Result<Self> {
        let (
            Some(Tag::Compound(item)),
            Some(&Tag::Double(damage)),
            Some(&Tag::Short(life)),
            Some(&Tag::Byte(shake)),
        ) = (
            data.get("item"),
            data.get("damage"),
            data.get("life"),
            data.get("shake"),
        )
        else {
            return Err(invalid("incomplete arrow checkpoint"));
        };
        let short = |key| match data.get(key) {
            Some(&Tag::Short(v)) => v,
            _ => 0,
        };
        let Some(Tag::Byte(pickup @ 0..=2)) = data.get("pickup") else {
            return Err(invalid("invalid arrow pickup"));
        };
        let launch_pickup = match data.get("Rustolia.LaunchPickup") {
            Some(&Tag::Byte(n @ 0..=2)) => Some(n as u8),
            None => None,
            _ => return Err(invalid("invalid launch pickup policy")),
        };
        let source = launch_pickup.unwrap_or(*pickup as u8);
        let custom = source == 0 && item.get("components").is_some();
        let bogged = custom && item.get("components") == Some(&skeleton_coating(true, false));
        let parched = custom && item.get("components") == Some(&skeleton_coating(false, true));
        let arrow = Self {
            trident,
            dealt_damage: data.get("DealtDamage") == Some(&Tag::Byte(1)),
            returning: false,
            launch_pickup,
            drop_on_rejection: false,
            pickup: *pickup as u8,
            critical: data.get("crit") == Some(&Tag::Byte(1)),
            spectral: data.get("Duration").is_some(),
            stray: custom && !bogged && !parched,
            bogged,
            parched,
            embedded: data.get("inGround") == Some(&Tag::Byte(1)),
            fire: short("Fire"),
            shake: shake as u8,
            life,
            embedded_ticks: short("Rustolia.EmbeddedTicks"),
            duration: match data.get("Duration") {
                Some(&Tag::Int(n @ -1..)) => n,
                None => 200,
                _ => return Err(invalid("invalid spectral arrow duration")),
            },
            pierce: match data.get("PierceLevel") {
                Some(&Tag::Byte(level @ 0..=127)) => level as u8,
                None => 0,
                Some(_) => return Err(invalid("invalid arrow pierce level")),
            },
            mob_bow: match data.get("weapon") {
                Some(Tag::Compound(bow)) if source == 0 => MobBow::from_item(&Item::parse(bow)?),
                _ => MobBow::Plain,
            },
            damage,
        };
        // Thrown::load also checks the complete reconstructed record, including
        // the item, bow, potion effect, sound and pickup policy.
        if !(0..1200).contains(&life)
            || arrow.shake > 7
            || !(0..=if trident { 5 } else { life }).contains(&arrow.embedded_ticks)
            || (arrow.stray || arrow.bogged || arrow.parched) && arrow.embedded_ticks >= 600
            || arrow.fire < 0
            || !arrow.base_damage().is_finite()
            || arrow.base_damage() < 0.
            || arrow.pillager() && custom
            || trident && (arrow.spectral || custom || data.get("weapon").is_some())
            || launch_pickup.is_none()
                && (arrow.pickup == 0
                    && (arrow.critical || arrow.spectral && !arrow.pillager())
                    && data.get("Rustolia.Ownerless").is_none()
                    || (!trident && arrow.pickup != 0 || arrow.pillager())
                        && arrow.base_damage() != 2.
                    || if trident {
                        arrow.critical || arrow.base_damage() != 8.
                    } else {
                        !(1.4..=3.).contains(&arrow.base_damage())
                    })
        {
            return Err(invalid("invalid arrow checkpoint"));
        }
        Ok(arrow)
    }
}

fn valid_bow(item: &Item) -> bool {
    matches!(item.id.as_str(), "minecraft:bow" | "minecraft:crossbow")
        && item.count == 1
        && crate::menu::supported(item)
}

impl Thrown {
    pub(crate) fn bow(
        id: i32,
        owner: i32,
        pose: EntityPose,
        bow: Item,
        creative_only: bool,
        critical: bool,
        ammo: Item,
    ) -> io::Result<Self> {
        let arrow = Arrow {
            stray: false,
            bogged: false,
            parched: false,
            launch_pickup: None,
            drop_on_rejection: false,
            pickup: if creative_only { 2 } else { 1 },
            spectral: ammo.id == "minecraft:spectral_arrow",
            critical,
            fire: if bow.enchantment("flame") > 0 {
                2000
            } else {
                0
            },
            embedded: false,
            shake: 0,
            life: 0,
            trident: false,
            dealt_damage: false,
            returning: false,
            embedded_ticks: 0,
            duration: 200,
            pierce: bow.enchantment("piercing").min(127),
            mob_bow: MobBow::Plain,
            damage: 2f64.to_bits(),
        };
        let kind = Kind::Arrow(arrow);
        if id <= 0
            || owner <= 0
            || id == owner
            || !valid_bow(&bow)
            || !kind.matches_stack(&ammo)
            || !crate::menu::supported(&ammo)
        {
            return Err(invalid("invalid player arrow"));
        }
        let mut shot = Self::fresh(id, owner, kind, ammo, pose)?;
        shot.bow = Some(Box::new(bow));
        Ok(shot)
    }

    pub(crate) fn mob_projectile(
        id: i32,
        owner: i32,
        mut pos: Point,
        target: crate::mobs::Target,
        shooter: crate::mobs::Kind,
        (difficulty, uncertainty): (i32, i32),
        random: &mut impl RandomSource,
    ) -> io::Result<Self> {
        let crossbow = matches!(
            shooter,
            crate::mobs::Kind::Pillager | crate::mobs::Kind::Piglin
        );
        let trident = shooter == crate::mobs::Kind::Drowned;
        // CrossbowItem creates a normal arrow without the skeleton's damage roll.
        let damage = if trident {
            8.
        } else if crossbow {
            2.
        } else {
            2. + random.triangle(f64::from(difficulty) * 0.11, 0.57425)
        };
        let arrow = Arrow {
            stray: shooter == crate::mobs::Kind::Stray,
            bogged: shooter == crate::mobs::Kind::Bogged,
            parched: shooter == crate::mobs::Kind::Parched,
            launch_pickup: None,
            drop_on_rejection: false,
            pickup: 0,
            critical: false,
            spectral: false,
            embedded: false,
            fire: 0,
            shake: 0,
            life: 0,
            trident,
            dealt_damage: false,
            returning: false,
            embedded_ticks: 0,
            pierce: 0,
            duration: 200,
            mob_bow: MobBow::Plain,
            damage: damage.to_bits(),
        };
        pos[1] -= f64::from(0.1f32);
        let x = target.pos[0] - pos[0];
        let z = target.pos[2] - pos[2];
        let y = target.pos[1] + (target.body.max[1] - target.body.min[1]) * (1. / 3.) - pos[1]
            + (x * x + z * z).sqrt() * f64::from(0.2f32);
        // The centered projectile passes through JOML Vector3f.normalize()
        // before the shared Projectile.shoot spread calculation.
        let [x, y, z] = if crossbow {
            let v = [x as f32, y as f32, z as f32];
            let scale = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
            if scale > 0. {
                v.map(|d| f64::from(d * scale.recip()))
            } else {
                [0.; 3]
            }
        } else {
            [x, y, z]
        };
        let len = (x * x + y * y + z * z).sqrt();
        let spread = 0.0172275 * f64::from(uncertainty.wrapping_sub(difficulty * 4).max(0) as f32);
        let motion = [x, y, z].map(|d| {
            let unit = if len < 1.0e-5 { 0. } else { d / len };
            (unit + random.triangle(0., spread)) * f64::from(1.6f32)
        });
        let pose = EntityPose {
            pos,
            motion,
            rotation: rotation(motion),
            grounded: false,
        };
        Self::fresh(
            id,
            owner,
            Kind::Arrow(arrow),
            Item::new(
                if trident {
                    "minecraft:trident"
                } else {
                    "minecraft:arrow"
                },
                1,
            )?,
            pose,
        )
    }

    /// Embedded arrows perform no flight ray or target sweep. A changed
    /// support only releases the arrow when its small attachment box is free.
    pub(super) fn tick_embedding(
        &mut self,
        registry: &RegistrySnapshot,
        read: &mut impl FnMut(Pos) -> Option<u32>,
    ) -> Option<bool> {
        let Kind::Arrow(mut arrow) = self.kind else {
            return Some(false);
        };
        let pos = self.pose.pos;
        let cell = pos.map(|n| n.floor() as i32);
        let state = read(cell)?;
        let inside = registry.collision_boxes(state)?.iter().any(|b| {
            let b = b.translated(cell.map(f64::from));
            (0..3).all(|i| pos[i] >= b.min[i] && pos[i] < b.max[i])
        });
        if !arrow.embedded && !inside {
            return Some(false);
        }
        let mut supported = inside
            || self
                .last_state
                .as_deref()
                .and_then(|s| registry.block_id(s))
                == Some(state);
        if !supported {
            let body = inflate(CollisionBox { min: pos, max: pos }, 0.06);
            let [x0, y0, z0] = body.min.map(|n| n.floor() as i32);
            let [x1, y1, z1] = body.max.map(|n| n.floor() as i32);
            'check: for y in y0 - 1..=y1 {
                for z in z0..=z1 {
                    for x in x0..=x1 {
                        let p = [x, y, z];
                        if registry
                            .collision_boxes(read(p)?)?
                            .iter()
                            .any(|b| b.translated(p.map(f64::from)).intersects(&body))
                        {
                            supported = true;
                            break 'check;
                        }
                    }
                }
            }
        }
        if supported != arrow.embedded {
            self.impulse_revision = self.impulse_revision.wrapping_add(1);
        }
        if arrow.trident && arrow.embedded_ticks > 4 {
            arrow.dealt_damage = true;
        }
        arrow.embedded = supported;
        arrow.shake = arrow.shake.saturating_sub(1);
        if supported {
            if arrow.pickup != 1 || self.loyalty() == 0 {
                arrow.life += 1;
            }
            if !arrow.trident || !arrow.rested() {
                arrow.embedded_ticks += 1;
            }
            if arrow.embedded_ticks >= 600
                && coating::decays(&self.item, arrow.stray || arrow.bogged || arrow.parched)
            {
                arrow.stray = false;
                arrow.bogged = false;
                arrow.parched = false;
                self.item = Item::new("minecraft:arrow", 1).ok()?;
            }
            self.pose.motion = [0.; 3];
        } else {
            // onHitBlock zeroes the velocity. An external impulse can leave
            // the shaft moving when the supporting block is removed.
            if self.pose.motion != [0.; 3] {
                let mut random =
                    crate::random::LegacyRandomSource::new(getrandom::u64().ok()? as i64);
                self.pose.motion = self
                    .pose
                    .motion
                    .map(|d| d * f64::from(random.next_float() * 0.2));
            }
            arrow.embedded_ticks = 0;
        }
        self.kind = Kind::Arrow(arrow);
        self.ticks = self.ticks.saturating_add(1);
        Some(true)
    }

    pub(crate) fn replace_motion(&mut self, velocity: Point) -> bool {
        if !velocity.into_iter().all(|d| d.abs() <= MAX_COMPONENT) {
            return false;
        }
        self.pose.motion = velocity;
        true
    }

    fn embedded_pos(&self) -> Point {
        std::array::from_fn(|axis| {
            let v = self.pose.motion[axis];
            self.pose.pos[axis]
                - if v == 0. {
                    0.
                } else {
                    v.signum() * f64::from(0.05f32)
                }
        })
    }

    pub(crate) fn embedding_chunk(&self) -> crate::region::ChunkPos {
        EntityPose {
            pos: self.embedded_pos(),
            ..self.pose
        }
        .chunk()
    }

    pub(crate) fn embed(&mut self, block: BlockState) {
        let Kind::Arrow(ref mut arrow) = self.kind else {
            return;
        };
        self.piercing = None;
        arrow.pierce = 0;
        arrow.embedded = true;
        arrow.critical = false;
        arrow.shake = 7;
        self.last_state = Some(Box::new(block));
        self.pose.pos = self.embedded_pos();
        self.pose.motion = [0.; 3];
        self.hit = None;
    }

    /// Advance only through the unused part of this tick's ray. Runtime
    /// IDs, like AbstractArrow.piercingIgnoreEntityIds, do not go on disk.
    pub(crate) fn pierce_victim(&mut self) {
        let (Kind::Arrow(arrow), Some(Hit::Entity(id)), Some(ray)) =
            (&mut self.kind, self.hit, self.piercing.as_mut())
        else {
            return;
        };
        ray.victims.push(id);
        if ray.victims.len() <= usize::from(arrow.pierce) {
            self.hit = None;
        } else {
            // Terminal impacts are retained briefly for observers only.
            arrow.pickup = 0;
            ray.end = None;
        }
    }

    pub(crate) fn continuing_arrow(&self) -> bool {
        self.hit.is_none() && self.piercing.as_ref().is_some_and(|ray| ray.end.is_some())
    }

    pub(crate) fn arrow_drag(&mut self) {
        if let Some(ray) = &mut self.piercing {
            ray.end = None;
        }
        if !self.in_water {
            self.pose.motion = self.pose.motion.map(|d| d * f64::from(0.99f32));
        }
        self.pose.motion[1] -= 0.05;
    }

    pub(crate) fn recoil_trident(&mut self, random: &mut impl RandomSource) {
        // ThrownTrident.onHitEntity uses a different deflection for each axis.
        self.pose.rotation[0] += 170. + random.next_float() * 20.;
        let [x, y, z] = self.pose.motion;
        self.pose.motion = [-0.01 * x, -0.1 * y, -0.01 * z];
        self.hit = None;
        self.impulse_revision = self.impulse_revision.wrapping_add(1);
        self.arrow_drag();
    }

    pub(crate) fn reverse_arrow(&mut self, random: &mut impl RandomSource) {
        // A shield or rejected damage can reverse the arrow through the
        // same body on the next tick. AbstractArrow already recorded its ID.
        if let (Some(ray), Some(Hit::Entity(id))) = (&mut self.piercing, self.hit) {
            ray.victims.push(id);
            ray.end = None;
        }
        reverse(&mut self.pose, 0.2, random);
        if self.pose.motion.into_iter().map(|d| d * d).sum::<f64>() >= 1e-7 {
            if let (Kind::Arrow(arrow), Some(ray)) = (&self.kind, &self.piercing)
                && ray.victims.len() > usize::from(arrow.pierce)
            {
                return;
            }
            self.hit = None;
            self.impulse_revision = self.impulse_revision.wrapping_add(1);
            self.arrow_drag();
        } else if let Kind::Arrow(arrow) = &mut self.kind {
            arrow.drop_on_rejection = arrow.pickup == 1;
            arrow.pickup = 0;
        }
    }
}

// ProjectileUtil.getManyEntityHitResult tries an exact hit first. Inflated
// grazes require unobstructed access to the real target surface.
pub(super) fn clip(
    registry: &RegistrySnapshot,
    from: Point,
    to: Point,
    bounds: CollisionBox,
    margin: f64,
    read: &mut impl FnMut(Pos) -> Option<u32>,
) -> Option<Option<Point>> {
    if let Some(p) = clip_entity(from, to, bounds) {
        return Some(Some(p));
    }
    if margin <= 0. {
        return Some(None);
    }
    let Some(p) = clip_entity(from, to, inflate(bounds, margin)) else {
        return Some(None);
    };
    let center = std::array::from_fn(|i| (bounds.min[i] + bounds.max[i]) * 0.5);
    let toward = clip_path(registry, p, center, read)?.map_or(center, |block| block.location);
    Some(clip_entity(p, toward, bounds).map(|_| p))
}
