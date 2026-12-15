//! Throwable items propose one projectile per request,
//! then consumes the held item only after the owner accepts the launch.
use super::*;
use crate::auxiliary::EntityPose;
use crate::consumption::chorus::COOLDOWN;
use crate::protocol::sound;
use crate::random::RandomSource;
use crate::thrown::{Kind, Thrown};

const PEARL_TICKS: i32 = 20; // Items.ENDER_PEARL.useCooldown(1.0F)

const WIND_TICKS: i32 = 10; // Items.WIND_CHARGE.useCooldown(0.5F)

fn cooldown(session: &mut Session<'_>, kind: Kind, ticks: i32) -> io::Result<()> {
    let mut body = Vec::new();
    put_string(&mut body, kind.id());
    put_varint(&mut body, ticks as usize);
    session.conn.send(COOLDOWN, &body)
}

impl Player {
    pub(super) fn pearl_on_cooldown(&self, item: &Item) -> bool {
        self.on_item_cooldown(item)
    }

    fn expire_pearl_cooldown(&mut self) -> bool {
        let Some(ticks) = &mut self.life.pearl_ticks else {
            return false;
        };
        if *ticks > 1 {
            *ticks -= 1;
            return false;
        }
        self.life.pearl_ticks = None;
        true
    }

    pub(super) fn tick_pearl_cooldown(&mut self, session: &mut Session<'_>) -> io::Result<()> {
        if self.expire_pearl_cooldown() {
            cooldown(session, Kind::Pearl, 0)?;
        }
        if let Some(ticks) = &mut self.life.wind_charge_ticks {
            if *ticks > 1 {
                *ticks -= 1;
            } else {
                self.life.wind_charge_ticks = None;
                cooldown(session, Kind::WindCharge, 0)?;
            }
        }
        Ok(())
    }

    fn reject_throw(
        &mut self,
        session: &mut Session<'_>,
        slot: usize,
        kind: Kind,
    ) -> io::Result<bool> {
        let held = self.inventory[slot].clone();
        if kind == Kind::Pearl
            && let Some(item) = &held
        {
            // EnderpearlItem clears the predicted cooldown before re-sending the hand.
            self.correct_item_cooldown(session, item)?;
        }
        self.force_held_slot(session, slot)?;
        if kind != Kind::Pearl
            && let Some(item) = &held
            && (kind == Kind::WindCharge || crate::consumption::custom::cooldown(item).is_some())
        {
            self.correct_item_cooldown(session, item)?;
        }
        Ok(true)
    }

    pub(super) fn use_throwable(
        &mut self,
        session: &mut Session<'_>,
        slot: usize,
    ) -> io::Result<bool> {
        let Some(held) = &self.inventory[slot] else {
            return Ok(false);
        };
        if held.id == "minecraft:ender_eye" {
            return self.throw_eye(session, slot);
        }
        let Some(kind) = Kind::for_item(&held.id) else {
            return Ok(false);
        };
        if self.pearl_on_cooldown(held) {
            // ServerPlayerGameMode.useItem returns PASS before the launch event.
            return Ok(true);
        }
        // The projectile always carries one item, even when a patched
        // MAX_STACK_SIZE permits the hand to hold several splash bottles.
        let mut one = held.clone();
        one.count = 1;
        if !kind.supports(&one, session.world.brewing().map(Arc::as_ref)) {
            return self.reject_throw(session, slot, kind);
        }
        const NEUTRAL: u8 = 6;
        let (sound_name, category) = match kind {
            Kind::Arrow(_)
            | Kind::Spit
            | Kind::BreezeWindCharge
            | Kind::DragonFireball
            | Kind::SmallFireball { .. }
            | Kind::LargeFireball { .. }
            | Kind::WitherSkull { .. }
            | Kind::Firework { .. } => {
                return Ok(false);
            }
            Kind::Experience => ("minecraft:entity.experience_bottle.throw", NEUTRAL),
            Kind::Pearl => ("minecraft:entity.ender_pearl.throw", NEUTRAL),
            Kind::WindCharge => ("minecraft:entity.wind_charge.throw", NEUTRAL),
            Kind::Egg => ("minecraft:entity.egg.throw", sound::PLAYERS),
            Kind::Splash => ("minecraft:entity.splash_potion.throw", sound::PLAYERS),
            Kind::Lingering => ("minecraft:entity.lingering_potion.throw", NEUTRAL),
            Kind::Snowball => ("minecraft:entity.snowball.throw", NEUTRAL),
        };
        let sound = session
            .registry
            .id("minecraft:sound_event", sound_name)
            .ok_or_else(|| invalid("missing projectile throw sound"))?;
        let original = held.clone();
        let Some(consume) = self.launch_throwable(session, slot, one)? else {
            return self.reject_throw(session, slot, kind);
        };
        let changed = consume && self.abilities.mode != GameMode::Creative;
        if changed {
            let stack = self.inventory[slot].as_mut().unwrap();
            stack.count -= 1;
            if stack.count == 0 {
                self.inventory[slot] = None;
            }
        } else if !consume {
            // PlayerLaunchProjectileEvent.shouldConsume=false still launches.
            self.force_held_slot(session, slot)?;
        }
        let pitch = 0.4 / (self.random.next_float() * 0.4 + 0.8);
        session
            .world
            .effects
            .sound_at(self.pose.pos, sound, category, 0.5, pitch, None);
        session.flush_effects(true)?;
        // ItemStack applies USE_COOLDOWN to the stack from before a successful
        // instant use, even for the last pearl, Creative or shouldConsume=false.
        let default = match kind {
            Kind::Pearl => Some(PEARL_TICKS),
            Kind::WindCharge => Some(WIND_TICKS),
            _ => None,
        };
        self.stats
            .increment(session, statistics::USED, &original.id, 1);
        self.complete_item_action(session, slot, &original, default)?;
        if changed {
            self.sync_inventory_hand(session, slot, false)?;
        }
        self.swing_interaction(session, slot == 40, true)?;
        session.refresh(self)?;
        Ok(true)
    }

    // EnderEyeItem.use is a server-only swing, with no projectile launch
    // or pearl cooldown. A frame under the crosshair owns the use-on path.
    fn throw_eye(&mut self, session: &mut Session<'_>, slot: usize) -> io::Result<bool> {
        use crate::chunk_wire::ChunkIds;
        let held = self.inventory[slot].as_ref().unwrap();
        if self.waiting
            || self.dead()
            || session.world.copied()
            || self.life.active.is_some()
            || self.has_transient_items()
            || crate::drops::stack_limit(held, session.registry).is_err()
        {
            return Ok(true);
        }
        let Some(table) = session.targeting else {
            return Ok(true);
        };
        let creative = self.abilities.mode == GameMode::Creative;
        let [x, y, z] = self.pose.pos;
        let hit = table.cast(
            [x, y + self.geometry().eye(), z],
            self.pose.rotation,
            self.block_range(),
            false,
            |p| session.registry.block_id(&session.view.block(p)?),
        );
        if hit
            .and_then(|h| session.registry.block_state(h.state))
            .is_some_and(|s| s.name == "minecraft:end_portal_frame")
        {
            return Ok(true);
        }
        let origin = self.pose.pos.map(|v| v.floor() as i32);
        let Some(target) = session
            .world
            .eye_target(origin, session.level_time.game_time())
        else {
            return Ok(true);
        };
        let launch = session
            .registry
            .id("minecraft:sound_event", "minecraft:entity.ender_eye.launch")
            .ok_or_else(|| invalid("missing ender eye launch sound"))?;
        let body = self.geometry().body(self.pose.pos);
        let start = [x, y + (body.max[1] - body.min[1]) * 0.5, z];
        if !session
            .world
            .launch_eye(&session.view, start, target, held.clone())?
        {
            self.force_held_slot(session, slot)?;
            return Ok(true);
        }
        let original = self.inventory[slot]
            .clone()
            .ok_or_else(|| invalid("missing launched eye"))?;
        let pitch = 0.33 + self.random.next_float() * (0.5 - 0.33);
        if !creative {
            let held = self.inventory[slot].as_mut().unwrap();
            held.count -= 1;
            if held.count == 0 {
                self.inventory[slot] = None;
            }
        }
        session
            .world
            .effects
            .sound_at(self.pose.pos, launch, 6, 1., pitch, None);
        session.flush_effects(true)?;
        self.stats
            .increment(session, statistics::USED, &original.id, 1);
        self.complete_item_action(session, slot, &original, None)?;
        if !creative {
            self.sync_inventory_hand(session, slot, false)?;
        }
        self.swing_interaction(session, slot == 40, false)?;
        session.refresh(self)?;
        Ok(true)
    }

    fn launch_throwable(
        &mut self,
        session: &mut Session<'_>,
        slot: usize,
        one: Item,
    ) -> io::Result<Option<bool>> {
        let held = self.inventory[slot].as_ref().unwrap();
        if session.world.copied()
            || self.life.active.is_some()
            || self.has_transient_items()
            || crate::drops::stack_limit(held, session.registry).is_err()
        {
            return Ok(None);
        }
        let Some(id) = session.world.allocate_shot()? else {
            return Ok(None);
        };
        let shooter = EntityPose {
            pos: self.pose.pos,
            motion: self.attack.known_movement(),
            rotation: self.pose.rotation,
            grounded: self.pose.grounded,
        };
        let mut shot = match Thrown::launch(
            id,
            session.slot.id,
            one,
            shooter,
            self.geometry().eye(),
            &mut self.random,
        ) {
            Ok(shot) => shot,
            Err(error) if error.kind() == io::ErrorKind::InvalidData => return Ok(None),
            Err(error) => return Err(error),
        };
        let Some(consume) = self.call_launch(session, &mut shot, held.clone())? else {
            return Ok(None);
        };
        Ok(session
            .world
            .launch_shot(&session.view, shot, session.slot.profile_id)?
            .then_some(consume))
    }
}

#[test]
fn thrown_items_use_all_three_axes_until_an_idle_client_tick() {
    let mut player = Player::default();
    let delta = [0.125, -0.75, 0.25];
    player.attack.moved([0.; 3], delta);
    assert_eq!(player.attack.known_movement(), delta);
    player.attack.client_tick_end();
    assert_eq!(player.attack.known_movement(), delta);
    player.attack.client_tick_end();
    assert_eq!(player.attack.known_movement(), [0.; 3]);
}

#[test]
fn pearl_cooldown_follows_the_item_across_hands_and_expires_once() {
    let mut player = Player::default();
    let pearl = Item::new("minecraft:ender_pearl", 1).unwrap();
    let snowball = Item::new("minecraft:snowball", 1).unwrap();
    assert!(!player.pearl_on_cooldown(&pearl));
    player.life.pearl_ticks = Some(PEARL_TICKS);
    player.inventory[40] = Some(pearl.clone());
    for _ in 1..20 {
        assert!(player.pearl_on_cooldown(player.inventory[40].as_ref().unwrap()));
        assert!(!player.pearl_on_cooldown(&snowball));
        assert!(!player.expire_pearl_cooldown());
    }
    assert!(player.pearl_on_cooldown(&pearl));
    assert!(player.expire_pearl_cooldown());
    assert!(!player.pearl_on_cooldown(&pearl));
    assert!(!player.expire_pearl_cooldown());
}

#[test]
fn zero_duration_pearl_cooldown_expires_without_blocking() {
    let mut player = Player::default();
    player.life.pearl_ticks = Some(0);
    assert!(!player.pearl_on_cooldown(&Item::new("minecraft:ender_pearl", 1).unwrap()));
    assert!(player.expire_pearl_cooldown());
    assert!(!player.expire_pearl_cooldown());
}
