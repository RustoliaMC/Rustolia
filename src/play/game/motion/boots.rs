//! Feet enchantments run on location and equipment changes. Soul Speed
//! has separate conditions for its modifiers, damage and trail.
//! A jump can retain an active modifier without wearing the boots.
use super::*;
use crate::effects::{ActiveEffects, Kind};
use crate::play::world::farming::trample;
use crate::protocol::sound;
use crate::random::RandomSource;

const FEET: usize = 36;

#[derive(Default)]
pub(super) struct SoulSpeed {
    last_block: Option<[i32; 3]>,
    equipped: Option<Item>,
    active: u8,
}

fn bonus(level: u8) -> f64 {
    if level == 0 {
        0.
    } else {
        f64::from(0.0405f32 + 0.0105f32 * f32::from(level - 1))
    }
}

fn applies(on_soul: bool, grounded: bool, flying: bool, active: bool) -> bool {
    !flying && (on_soul || (active && !grounded))
}

impl Player {
    pub(in crate::play::game) fn soul_speed(&self) -> f64 {
        bonus(self.motion.boots.active)
    }

    fn enchanted_boots(&self, registry: &RegistrySnapshot) -> Option<(u8, u8, u32)> {
        let item = self.inventory[FEET].as_ref()?;
        let level = item.enchantment("minecraft:soul_speed");
        let frost = item.enchantment("minecraft:frost_walker");
        if (level == 0 && frost == 0) || item.count != 1 {
            return None;
        }
        let meta = registry.item_metadata(registry.id("minecraft:item", &item.id)?)?;
        (meta.enabled && meta.equipment_slot == Some(2) && item.damage() < meta.max_damage)
            .then_some((level, frost, meta.max_damage))
    }

    /// Entity.getOnPos uses the supporting column even at a block edge.
    pub(in crate::play::game) fn supporting_pos(
        &self,
        session: &Session<'_>,
        pose: Pose,
        old: [f64; 3],
        offset: f32,
    ) -> [i32; 3] {
        let block = |x, y, z| {
            let chunk = session.view.chunk(ChunkPos::new(x >> 4, z >> 4))?;
            session.registry.block_id(chunk.block(x, y, z)?)
        };
        let pos @ [x, y, z] = pose.pos;
        let below = (y - f64::from(offset)).floor() as i32;
        let mut column = [x.floor() as i32, below, z.floor() as i32];
        if pose.grounded {
            let body = self.geometry().body(pos);
            if let Some([x, y, z]) = trample::support(session.registry, body, pos, old, &block) {
                let tall = block(x, y, z)
                    .and_then(|id| session.registry.block_state(id))
                    .is_some_and(|s| {
                        s.name.ends_with("_wall")
                            || s.name.ends_with("_fence_gate")
                            || (offset <= 0.5 && s.name.ends_with("_fence"))
                    });
                column = [x, if tall { y } else { below }, z];
            }
        }
        column
    }

    fn on_soul_block(&self, session: &Session<'_>, old: [f64; 3]) -> bool {
        let column = self.supporting_pos(session, self.pose, old, 0.500001);
        session.view.block(column).is_some_and(|s| {
            *s.name() == "minecraft:soul_sand" || *s.name() == "minecraft:soul_soil"
        })
    }

    fn soul_attributes(&self, session: &mut Session<'_>) -> io::Result<()> {
        let mut data = crate::drops::wire::header(session.slot.id);
        data.push(2);
        self.living_modifiers()
            .write(&mut data, Kind::Speed, session.registry)?;
        let efficiency = session
            .registry
            .id("minecraft:attribute", "minecraft:movement_efficiency")
            .ok_or_else(|| invalid("missing movement efficiency attribute"))?;
        put_varint(&mut data, efficiency as usize);
        data.extend(0f64.to_be_bytes());
        let active = self.motion.boots.active != 0;
        data.push(u8::from(active));
        if active {
            put_string(&mut data, ActiveEffects::SOUL_SPEED);
            data.extend(1f64.to_be_bytes());
            data.push(0); // ADD_VALUE
        }
        session.conn.send(crate::armor::UPDATE_ATTRIBUTES, &data)
    }

    fn soul_trail(&mut self, session: &mut Session<'_>, [dx, dz]: [f64; 2]) -> io::Result<()> {
        let [x, y, z] = self.pose.pos;
        let body = self.geometry().body(self.pose.pos);
        let width = (body.max[0] - body.min[0]) as f32;
        let center = [
            x + (self.random.next_double() - 0.5) * f64::from(width),
            y + f64::from(0.1f32),
            z + (self.random.next_double() - 0.5) * f64::from(width),
        ];
        let horizontal = |v: f64| (v * f64::from(-0.2f32)) as f32;
        attack::particles(
            session,
            "minecraft:soul",
            None,
            center,
            [horizontal(dx), 0.1, horizontal(dz), 1., 1., 1.],
            0,
        )?;
        if self.random.next_float() < 0.35 {
            let id = session
                .registry
                .id("minecraft:sound_event", "minecraft:particle.soul_escape")
                .ok_or_else(|| invalid("missing Soul Speed sound"))?;
            let pitch = 0.6 + self.random.next_float() * (1. - 0.6);
            session
                .world
                .effects
                .sound_at(self.pose.pos, id, sound::PLAYERS, 0.6, pitch, None);
            session.flush_effects(true)?;
        }
        Ok(())
    }

    fn soul_location(
        &mut self,
        session: &mut Session<'_>,
        on_soul: bool,
        level: u8,
        max_damage: u32,
    ) -> io::Result<()> {
        let active = applies(
            on_soul,
            self.pose.grounded,
            self.abilities.flying,
            self.motion.boots.active != 0,
        );
        self.motion.boots.active = if active { level } else { 0 };
        // ChangeItemDamage is a separate effect with its own grounded test.
        if self.pose.grounded && on_soul && self.random.next_float() < 0.04 {
            self.wear_equipment(session, FEET, 1, max_damage)?;
            if self.inventory[FEET].is_none() {
                self.motion.boots.active = 0;
            }
            session.refresh(self)?;
        }
        Ok(())
    }

    /// LivingEntity.checkFallDamage invokes onChangedBlock independently
    /// of the following baseTick check. Equipment changes are detected last.
    pub(in crate::play::game) fn update_boots(
        &mut self,
        session: &mut Session<'_>,
        landing: Option<Pose>,
    ) -> io::Result<()> {
        if self.dead() || self.waiting || !self.client_load.ready() {
            return Ok(());
        }
        let previous = self.motion.boots.active;
        let pos = self.pose.pos.map(|c| c.floor() as i32);
        let changed = landing.is_some() || self.motion.boots.last_block.replace(pos) != Some(pos);
        let feet = self.enchanted_boots(session.registry);
        if let Some((level, frost, max)) =
            feet.filter(|_| self.abilities.mode != GameMode::Spectator)
        {
            let [dx, dz] = self.attack.horizontal;
            let trail = level != 0
                && landing.is_none()
                && self.life.age.is_multiple_of(5)
                && self.pose.grounded
                && !self.abilities.flying
                && (dx * 20.).powi(2) + (dz * 20.).powi(2) >= f64::from(1.0e-5f32).powi(2);
            let equipped = self.motion.boots.equipped != self.inventory[FEET];
            if !changed && !trail && !equipped {
                return Ok(());
            }
            if frost != 0 && self.pose.grounded && (changed || equipped) {
                session
                    .world
                    .frost_walk(&session.view, session.slot, self.pose.pos, frost)?;
            }
            let [x, y, z] = self.pose.pos;
            let old = landing.map_or([x - dx, y, z - dz], |pose| pose.pos);
            let on_soul = level != 0 && self.on_soul_block(session, old);
            if trail && on_soul {
                self.soul_trail(session, [dx, dz])?;
            }
            if changed {
                self.soul_location(session, on_soul, level, max)?;
            }
            if landing.is_none() && self.motion.boots.equipped != self.inventory[FEET] {
                // Equipment changes stop the old effects before running the
                // new stack. Even a damage change counts in ItemStack.matches.
                self.motion.boots.active = 0;
                if self.inventory[FEET].is_some() {
                    self.soul_location(session, on_soul, level, max)?;
                }
                self.motion.boots.equipped.clone_from(&self.inventory[FEET]);
            }
        } else {
            self.motion.boots.equipped = None;
            self.motion.boots.active = 0;
        }
        if previous != self.motion.boots.active {
            self.soul_attributes(session)?;
        }
        Ok(())
    }
}

#[test]
fn soul_speed_only_retains_an_active_jump_until_landing() {
    assert_eq!(bonus(0), 0.);
    assert_eq!(bonus(1), f64::from(0.0405f32));
    assert_eq!(bonus(3), f64::from(0.0405f32 + 0.021f32));
    assert!(applies(true, true, false, false));
    assert!(applies(false, false, false, true));
    assert!(!applies(false, false, false, false));
    assert!(!applies(false, true, false, true));
    assert!(!applies(true, false, true, true));
}

#[test]
#[ignore = "requires the vanilla registry snapshot"]
fn soul_speed_boots_apply_and_clear_loaded_movement_attributes() -> io::Result<()> {
    use std::io::Cursor;
    let registry = Arc::new(RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?);
    let settings = PlaySettings::default();
    let dir = tempfile::tempdir()?;
    let (mut world, executor) = World::open(dir.path(), TickRate::new(20.).unwrap())?;
    world.registry = Some(registry.clone());
    let roster = Roster::default();
    world.effects.attach(roster.entities())?;
    let time = time::Time::start(dir.path(), &registry, &world, None)?;
    let profile = Profile {
        name: "Ada".into(),
        id: [3; 16],
        properties: Vec::new(),
    };
    let slot = roster.reserve(&world, &profile)?.unwrap();
    let (view, _) = world.watch(CENTER)?;
    let mut conn = Connection::new(transport::Transport::Memory(Cursor::default()));
    let mut session = Session::new(&mut conn, &registry, &world, &slot, &time, &settings, view);
    let mut player = Player {
        pose: Pose {
            pos: [40.5, 65., 40.5],
            rotation: [0.; 2],
            grounded: true,
        },
        waiting: false,
        abilities: PlayerAbilities::new(GameMode::Survival),
        ..Default::default()
    };
    player.client_load.confirm();
    session.refresh(&player)?;
    assert!(world.set_block(
        &session.view,
        [40, 64, 40],
        BlockState::new("minecraft:soul_soil")
    )?);
    assert!(world.set_block(
        &session.view,
        [41, 64, 40],
        BlockState::new("minecraft:stone")
    )?);
    let mut boots = Item::new("iron_boots", 1)?;
    boots.set_enchantment("soul_speed", 3, &registry)?;
    player.inventory[0] = Some(boots);
    player.update_boots(&mut session, None)?;
    assert_eq!(player.soul_speed(), 0.);
    player.inventory.swap(0, FEET);
    player.motion.sprint = true;
    player.update_boots(&mut session, None)?;
    assert_eq!(player.soul_speed(), bonus(3));
    player.pose.grounded = false;
    player.pose.pos = [41.5, 66., 40.5];
    player.update_boots(&mut session, None)?;
    assert_eq!(player.soul_speed(), bonus(3));
    player.pose.grounded = true;
    player.pose.pos[1] = 65.;
    player.update_boots(&mut session, None)?;
    assert_eq!(player.soul_speed(), 0.);
    session.conn.flush_packets()?;
    let transport::Transport::Memory(stream) = session.conn.stream() else {
        unreachable!()
    };
    let mut client = Connection::new(Cursor::new(stream.get_ref().clone()));
    let mut counts = Vec::new();
    while client.stream().position() < stream.position() {
        let packet = client.receive()?;
        if packet.id == crate::armor::UPDATE_ATTRIBUTES {
            let key = ActiveEffects::SOUL_SPEED.as_bytes();
            counts.push(
                packet
                    .payload
                    .windows(key.len())
                    .filter(|s| *s == key)
                    .count(),
            );
            let sprint = b"minecraft:sprinting";
            assert!(packet.payload.windows(sprint.len()).any(|s| s == sprint));
        }
    }
    assert_eq!(counts, [2, 0]);
    executor.shutdown().unwrap();
    Ok(())
}
