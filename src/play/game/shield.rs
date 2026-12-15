//! Ordinary shields and Canvas temporary sword blocking. Melee hits reach this code only after the source,
//! target, region, game rules and reach have been checked by the attack path.
use super::*;
use crate::consumption::{UseTick, chorus::COOLDOWN};
use crate::protocol::sound;
use crate::random::RandomSource;

const SHIELD: &str = "minecraft:shield";
const RAISE_TICKS: u32 = 5; // BlocksAttacks.blockDelayTicks(0.25s)
const DURATION: u32 = 72_000;
const DISABLE_TICKS: i32 = 100; // Weapon.AXE_DISABLES_BLOCKING_FOR_SECONDS
const DURABILITY: u32 = 336;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Guard {
    Shield,
    Sword(&'static str),
}

impl Guard {
    pub(super) fn for_item(id: &str, imitate: bool) -> Option<Self> {
        if id == SHIELD {
            return Some(Self::Shield);
        }
        if !imitate {
            return None;
        }
        // Exactly the SwordItem registrations. The item identity matters
        // when the player replaces a raised sword in the same slot.
        [
            "minecraft:wooden_sword",
            "minecraft:stone_sword",
            "minecraft:copper_sword",
            "minecraft:golden_sword",
            "minecraft:iron_sword",
            "minecraft:diamond_sword",
            "minecraft:netherite_sword",
        ]
        .into_iter()
        .find(|&name| name == id)
        .map(Self::Sword)
    }

    pub(super) fn equipped(self, item: Option<&Item>) -> bool {
        let id = match self {
            Self::Shield => SHIELD,
            Self::Sword(id) => id,
        };
        item.is_some_and(|item| item.id == id && item.count == 1)
    }

    pub(super) fn tick(self, elapsed: &mut u32, current: Option<&Item>) -> UseTick {
        // LivingEntity updates the backing stack when the same item remains in
        // hand (including after wear). Only food receives wall-clock compensation.
        if !self.equipped(current) {
            return UseTick::Cancelled;
        }
        *elapsed += 1;
        if *elapsed >= DURATION {
            UseTick::Complete
        } else {
            UseTick::Using { emit: false }
        }
    }
}

// LivingEntity.applyItemBlocking projects onto the horizontal plane.
// A piercing arrow bypasses the item. A coincident source normalizes to
// Vec3.ZERO, exactly on the included 90-degree boundary.
fn blocks(yaw: f32, position: [f64; 3], source: [f64; 3], pierce: u8) -> bool {
    if pierce > 0 {
        return false;
    }
    let dx = source[0] - position[0];
    let dz = source[2] - position[2];
    let length = (dx * dx + dz * dz).sqrt();
    if length < f64::from(1.0e-5f32) {
        return true;
    }
    let [x, _, z] = crate::targeting::view_vector([yaw, 0.]);
    let angle = (dx / length * x + dz / length * z).acos();
    // The Java comparison rejects only angles greater than the float
    // limit, including its behavior for table-rounded dot products outside ±1.
    angle <= f64::from(std::f32::consts::FRAC_PI_2) || angle.is_nan()
}

fn wear(blocked: f32) -> u32 {
    if blocked < 3. {
        0
    } else {
        (1. + blocked).floor() as u32
    }
}

fn cooldown(session: &mut Session<'_>, ticks: i32) -> io::Result<()> {
    let mut body = Vec::new();
    put_string(&mut body, SHIELD);
    put_varint(&mut body, ticks as usize);
    session.conn.send(COOLDOWN, &body)
}

#[derive(Clone, Copy)]
pub(super) struct Block {
    slot: usize,
    axe: Option<i32>,
    pub origin: [f64; 3],
    guard: Guard,
}

impl Block {
    pub(super) fn reduction(self, amount: f32) -> f32 {
        match self.guard {
            Guard::Shield => amount,
            Guard::Sword(_) => amount * 0.5,
        }
    }
}

impl Player {
    /// Wire-only overlay. The persisted inventory never owns a temporary
    /// BLOCKS_ATTACKS component, including on abrupt disconnect.
    pub(super) fn blocking_sword(&self) -> Option<usize> {
        let (
            eating::Active::Block {
                hand,
                guard: guard @ Guard::Sword(_),
                ..
            },
            _,
        ) = self.life.active.as_ref()?
        else {
            return None;
        };
        let slot = self.hand_slot(*hand);
        guard
            .equipped(self.inventory[slot].as_ref())
            .then_some(slot)
    }

    pub(super) fn blocking_item(&self, source: [f64; 3], axe: Option<i32>) -> Option<Block> {
        let (
            eating::Active::Block {
                hand,
                elapsed,
                guard,
            },
            _,
        ) = self.life.active.as_ref()?
        else {
            return None;
        };
        let slot = self.hand_slot(*hand);
        if (*guard == Guard::Shield && *elapsed < RAISE_TICKS)
            || !guard.equipped(self.inventory[slot].as_ref())
            || self.has_transient_items()
            || !blocks(self.pose.rotation[0], self.pose.pos, source, 0)
        {
            return None;
        }
        Some(Block {
            slot,
            axe,
            origin: source,
            guard: *guard,
        })
    }

    pub(super) fn tick_shield_cooldown(&mut self, session: &mut Session<'_>) -> io::Result<()> {
        if self.life.shield_ticks > 0 {
            self.life.shield_ticks -= 1;
            if self.life.shield_ticks == 0 {
                cooldown(session, 0)?;
            }
        }
        Ok(())
    }

    fn shield_sound(&mut self, session: &Session<'_>, name: &str, volume: f32) -> io::Result<()> {
        let sound = session
            .registry
            .id("minecraft:sound_event", name)
            .ok_or_else(|| invalid("missing shield sound"))?;
        session.world.effects.sound_at(
            self.pose.pos,
            sound,
            sound::PLAYERS,
            volume,
            0.8 + self.random.next_float() * 0.4,
            None,
        );
        Ok(())
    }

    fn disable_shield(
        &mut self,
        session: &mut Session<'_>,
        slot: usize,
        attacker: i32,
        warden: Option<&crate::play::HitMob>,
    ) -> io::Result<()> {
        // BlocksAttacks supplies the duration. ItemCooldowns still resolves
        // the cooldown group from the actual hand stack after wear.
        let group = self.inventory[slot]
            .as_ref()
            .and_then(crate::consumption::custom::cooldown)
            .and_then(|value| value.group);
        let mut ticks = DISABLE_TICKS;
        if session.controls.is_some() {
            let reply = self.life_event(
                session,
                PlayerControl::ShieldDisable {
                    attacker,
                    group: group.clone(),
                    cooldown: ticks,
                    warden: warden.cloned(),
                },
            )?;
            if reply.cancelled {
                return Ok(());
            }
            if let Some(change) = reply.life {
                let LifeChange::ShieldCooldown(value) = change else {
                    return Ok(());
                };
                ticks = value.max(0);
            }
        }
        // An item cooldown veto still stops blocking and plays the disable
        // sound. The client receives the previous remaining duration (zero).
        self.commit_cooldown(session, group.as_deref().unwrap_or(SHIELD), ticks)?;
        self.cancel_use(session)?;
        self.shield_sound(session, "minecraft:item.shield.break", 0.8)
    }

    // Axes and Warden melee disable a surviving shield. An item break has
    // already sent the appropriate hand's break event and cleared its slot.
    pub(super) fn apply_block_effects(
        &mut self,
        session: &mut Session<'_>,
        block: Block,
        damage: f32,
        animate: bool,
        warden: Option<&crate::play::HitMob>,
    ) -> io::Result<bool> {
        // Canvas SwordItem supplies zero disable scale, no block or break
        // sounds, and an item wear threshold of Integer.MAX_VALUE.
        if let Guard::Sword(_) = block.guard {
            return Ok(true);
        }
        let cost = wear(damage);
        if cost > 0 {
            self.wear_equipment(session, block.slot, cost, DURABILITY)?;
        }
        let intact = block.guard.equipped(self.inventory[block.slot].as_ref());
        if !intact {
            self.cancel_use(session)?;
        } else {
            if damage > 0.
                && let Some(attacker) = block.axe
            {
                self.disable_shield(session, block.slot, attacker, warden)?;
            }
            if animate {
                self.shield_sound(session, "minecraft:item.shield.block", 1.)?;
            }
        }
        session.refresh(self)?;
        session.flush_effects(true)?;
        Ok(intact)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::consumption::Hand;

    #[test]
    fn shield_direction_and_durability_boundaries() {
        let at = [1., 63., 0.];
        assert!(blocks(0., at, [1., 65., 1.], 0));
        assert!(blocks(0., at, [0., 63., 0.], 0));
        assert!(blocks(0., at, [1., 70., 0.], 0));
        assert!(!blocks(0., at, [1., 63., -1.], 0));
        assert!(blocks(90., at, [0., 64., 0.], 0));
        assert!(!blocks(90., at, [0., 64., 0.], 1));
        assert_eq!([2.99, 3., 3.99, 9.].map(wear), [0, 4, 4, 10]);
    }

    #[test]
    fn shield_raises_after_five_ticks_and_rechecks_the_hand() {
        let mut player = Player::default();
        player.inventory[40] = Some(Item::new(SHIELD, 1).unwrap());
        let mut elapsed = 0;
        for t in 0..=5 {
            player.life.active = Some((
                eating::Active::Block {
                    hand: Hand::Off,
                    guard: Guard::Shield,
                    elapsed,
                },
                Instant::now(),
            ));
            assert_eq!(
                player.blocking_item(player.pose.pos, None).is_some(),
                t == 5
            );
            assert_eq!(
                Guard::Shield.tick(&mut elapsed, player.inventory[40].as_ref()),
                UseTick::Using { emit: false }
            );
        }
        player.inventory[40] = None;
        assert!(player.blocking_item(player.pose.pos, None).is_none());
        assert_eq!(Guard::Shield.tick(&mut elapsed, None), UseTick::Cancelled);
        let mut elapsed = DURATION - 1;
        let stack = Item::new(SHIELD, 1).unwrap();
        assert_eq!(
            Guard::Shield.tick(&mut elapsed, Some(&stack)),
            UseTick::Complete
        );
    }

    #[test]
    fn sword_blocking_is_immediate_optional_and_bound_to_the_used_item() {
        let sword = "minecraft:copper_sword";
        assert!(Guard::for_item(sword, false).is_none());
        assert!(Guard::for_item("minecraft:iron_axe", true).is_none());
        let guard = Guard::for_item(sword, true).unwrap();
        for (hand, slot) in [(Hand::Main, 0), (Hand::Off, 40)] {
            let mut player = Player::default();
            player.inventory[slot] = Some(Item::new(sword, 1).unwrap());
            player.life.active = Some((
                eating::Active::Block {
                    hand,
                    elapsed: 0,
                    guard,
                },
                Instant::now(),
            ));
            assert_eq!(player.blocking_sword(), Some(slot));
            let block = player.blocking_item(player.pose.pos, Some(1)).unwrap();
            assert_eq!(block.reduction(9.), 4.5);
            player.inventory[slot] = Some(Item::new("minecraft:iron_sword", 1).unwrap());
            assert_eq!(player.blocking_sword(), None);
            assert!(player.blocking_item(player.pose.pos, None).is_none());
            assert_eq!(
                guard.tick(&mut 1, player.inventory[slot].as_ref()),
                UseTick::Cancelled
            );
        }
    }
}
