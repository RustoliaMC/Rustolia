//! Item blocking and Canvas's temporary sword-blocking component.
use super::*;
use crate::consumption::UseTick;
use crate::item_components_crafting::{
    Identifier, component::BlocksAttacks, equipment::Sound, wire::StreamCodec,
};
use crate::protocol::sound;
use crate::random::RandomSource;

const DURATION: u32 = 72_000;
pub(super) const DISABLE_SECONDS: f32 =
    crate::item_components_crafting::component::Weapon::AXE_DISABLES_BLOCKING_FOR_SECONDS;

#[derive(Clone)]
pub(super) enum Guard {
    Native(String),
    Sword(&'static str),
}

impl Guard {
    pub(super) fn for_item(
        item: &Item,
        registry: &RegistrySnapshot,
        imitate: bool,
    ) -> Option<Self> {
        if item.blocks_attacks(Some(registry)).is_some() {
            return Some(Self::Native(item.id.clone()));
        }
        if !imitate
            || item.components().get(BlocksAttacks::ID).is_some()
            || item.components().get(BlocksAttacks::REMOVED).is_some()
        {
            return None;
        }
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
        .find(|&name| name == item.id)
        .map(Self::Sword)
    }

    pub(super) fn equipped(&self, item: Option<&Item>) -> bool {
        let id = match self {
            Self::Native(id) => id.as_str(),
            Self::Sword(id) => id,
        };
        item.is_some_and(|item| item.id == id && item.count > 0)
    }

    fn component(&self, item: &Item, registry: Option<&RegistrySnapshot>) -> Option<BlocksAttacks> {
        item.blocks_attacks(registry).or_else(|| {
            (matches!(self, Self::Sword(_))
                && item.components().get(BlocksAttacks::ID).is_none()
                && item.components().get(BlocksAttacks::REMOVED).is_none())
            .then(BlocksAttacks::sword)
        })
    }

    pub(super) fn tick(&self, elapsed: &mut u32, current: Option<&Item>) -> UseTick {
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

fn active_component(
    active: &eating::Active,
    item: &Item,
    registry: Option<&RegistrySnapshot>,
) -> Option<BlocksAttacks> {
    if let eating::Active::Block { guard, .. } = active {
        guard.component(item, registry)
    } else {
        item.blocks_attacks(registry)
    }
}

pub(super) fn blocking_delay(active: &eating::Active, item: &Item) -> Option<i32> {
    if item.components().get(BlocksAttacks::REMOVED).is_some() {
        return None;
    }
    if let Some(crate::nbt::Tag::ByteArray(bytes)) = item.components().get(BlocksAttacks::ID) {
        // Older saves can carry the stream payload. Its first float is the delay.
        let delay = f32::from_be_bytes(bytes.get(..4)?.try_into().ok()?);
        return Some(
            BlocksAttacks {
                block_delay_seconds: delay,
                ..Default::default()
            }
            .block_delay_ticks(),
        );
    }
    Some(active_component(active, item, None)?.block_delay_ticks())
}

pub(super) fn weapon_disable_seconds(item: &Item) -> f32 {
    use crate::item_components_crafting::component::Weapon;
    const ID: &str = "minecraft:weapon";
    if item.components().get("!minecraft:weapon").is_some() {
        return 0.;
    }
    let weapon: Option<Weapon> = match item.components().get(ID) {
        Some(tag) => serde_json::from_value(
            crate::paper_components_moonrise::adventure::tag_as_json(tag),
        )
        .ok(),
        None => crate::item_behaviors_inventory::ItemId::by_name(&item.id)
            .and_then(|id| id.item().component(ID))
            .and_then(|value| serde_json::from_str(value).ok()),
    };
    weapon.map_or(0., |weapon| weapon.disable_blocking_for_seconds)
}

fn attack_angle(yaw: f32, position: [f64; 3], source: Option<[f64; 3]>) -> f64 {
    let Some(source) = source else {
        return f64::from(std::f32::consts::PI);
    };
    let dx = source[0] - position[0];
    let dz = source[2] - position[2];
    let length = dx.hypot(dz);
    if length < 1.0e-5 {
        return std::f64::consts::FRAC_PI_2;
    }
    let [x, _, z] = crate::targeting::view_vector([yaw, 0.]);
    (dx / length * x + dz / length * z).acos()
}

fn damage_tag(
    registry: &RegistrySnapshot,
    cause: &Identifier,
    tag: &Identifier,
) -> Vec<Identifier> {
    // DamageTags also supplies vanilla membership for snapshots without a tag packet.
    crate::armor::tags::DamageTags::new(registry, cause.as_str())
        .has(tag.as_str())
        .then(|| cause.clone())
        .into_iter()
        .collect()
}

pub(super) struct Block {
    slot: usize,
    disable: Option<(i32, f32)>,
    pub origin: Option<[f64; 3]>,
    angle: f64,
    component: BlocksAttacks,
    cause: Identifier,
}

impl Block {
    pub(super) fn reduction_terms(&self, registry: &RegistrySnapshot) -> Vec<[f32; 2]> {
        self.component
            .damage_reductions
            .iter()
            .filter(|rule| {
                rule.applies(&self.cause, self.angle, &|tag| {
                    damage_tag(registry, &self.cause, tag)
                })
            })
            .map(|rule| [rule.base, rule.factor])
            .collect()
    }

    pub(super) fn reduction(&self, amount: f32, registry: &RegistrySnapshot) -> f32 {
        if amount <= 0. {
            return 0.;
        }
        self.component
            .resolve_blocked_damage(&self.cause, amount, self.angle, &|tag| {
                damage_tag(registry, &self.cause, tag)
            })
    }
}

impl Player {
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

    pub(super) fn blocking_item(
        &self,
        registry: &RegistrySnapshot,
        cause: &str,
        source: Option<[f64; 3]>,
        disable: Option<(i32, f32)>,
        piercing: u8,
    ) -> Option<Block> {
        let (active, _) = self.life.active.as_ref()?;
        let slot = self.hand_slot(active.hand());
        let item = self.inventory[slot].as_ref()?;
        if piercing > 0 || self.has_transient_items() {
            return None;
        }
        let elapsed = active.elapsed_for(item)?;
        let component = active_component(active, item, Some(registry))?;
        let cause = Identifier::parse(cause).ok()?;
        if elapsed < component.block_delay_ticks()
            || component.resolves_bypass(&cause, &|tag| damage_tag(registry, &cause, tag))
        {
            return None;
        }
        Some(Block {
            slot,
            disable,
            origin: source,
            angle: attack_angle(self.pose.rotation[0], self.pose.pos, source),
            component,
            cause,
        })
    }

    fn blocking_sound(
        &mut self,
        session: &Session<'_>,
        event: &Sound,
        volume: f32,
    ) -> io::Result<()> {
        let origin = self.pose.pos;
        let pitch = 0.8 + self.random.next_float() * 0.4;
        match event {
            Sound::Reference(key) => {
                if let Some(id) = session.registry.id("minecraft:sound_event", key.as_str()) {
                    session
                        .world
                        .effects
                        .sound_at(origin, id, sound::PLAYERS, volume, pitch, None);
                }
            }
            Sound::Direct { range, .. } => {
                let mut payload = event.encode(session.registry).map_err(io::Error::other)?;
                payload.push(sound::PLAYERS);
                for coordinate in origin {
                    payload.extend(((coordinate * 8.) as i32).to_be_bytes());
                }
                payload.extend(volume.to_be_bytes());
                payload.extend(pitch.to_be_bytes());
                payload.extend(self.random.next_long().to_be_bytes());
                session
                    .slot
                    .roster
                    .entities_for(session.slot.dimension())
                    .broadcast(
                        origin,
                        f64::from(range.unwrap_or(16.)),
                        Packet {
                            id: sound::SOUND,
                            payload,
                        },
                    );
            }
        }
        Ok(())
    }

    pub(super) fn play_block_sound(
        &mut self,
        session: &mut Session<'_>,
        block: &Block,
    ) -> io::Result<()> {
        if let Some(sound) = &block.component.block_sound {
            self.blocking_sound(session, sound, 1.)?;
        }
        session.flush_effects(true)
    }

    fn disable_guard(
        &mut self,
        session: &mut Session<'_>,
        block: &Block,
        (attacker, seconds): (i32, f32),
        warden: Option<&crate::play::HitMob>,
    ) -> io::Result<()> {
        let mut ticks = block.component.disable_blocking_for_ticks(seconds);
        if ticks <= 0 {
            return Ok(());
        }
        let Some(item) = self.inventory[block.slot].as_ref() else {
            return Ok(());
        };
        let id = item.id.clone();
        let group = crate::consumption::custom::cooldown(item).and_then(|value| value.group);
        if session.controls.is_some() {
            let reply = self.life_event(
                session,
                PlayerControl::ShieldDisable {
                    attacker,
                    item: id.clone(),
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
        self.commit_cooldown(session, group.as_deref().unwrap_or(&id), ticks)?;
        self.cancel_use(session)?;
        if let Some(sound) = &block.component.disabled_sound {
            self.blocking_sound(session, sound, 0.8)?;
        }
        Ok(())
    }

    pub(super) fn apply_block_effects(
        &mut self,
        session: &mut Session<'_>,
        block: &Block,
        damage: f32,
        animate: bool,
        warden: Option<&crate::play::HitMob>,
    ) -> io::Result<bool> {
        let Some(item) = self.inventory[block.slot].as_ref() else {
            return Ok(false);
        };
        let id = item.id.clone();
        let durability = item
            .metadata(session.registry)
            .map_or(0, |meta| meta.max_damage);
        self.stats.increment(session, statistics::USED, &id, 1);
        let cost = block.component.item_damage.apply(damage);
        if cost > 0 && durability > 0 {
            self.wear_equipment(session, block.slot, cost as u32, durability)?;
        }
        let intact = self.inventory[block.slot]
            .as_ref()
            .is_some_and(|item| item.id == id);
        if !intact {
            self.cancel_use(session)?;
        } else {
            if damage > 0.
                && let Some(attacker) = block.disable
            {
                self.disable_guard(session, block, attacker, warden)?;
            }
            if animate {
                self.play_block_sound(session, block)?;
            }
        }
        session.refresh(self)?;
        session.flush_effects(true)?;
        Ok(intact && damage > 0.)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::components::ComponentValueCodec;
    use crate::consumption::Hand;

    fn activate(player: &mut Player, item: Item, guard: Guard, elapsed: u32) {
        player.inventory[40] = Some(item);
        player.life.active = Some((
            eating::Active::Block {
                hand: Hand::Off,
                guard,
                elapsed,
            },
            Instant::now(),
        ));
    }

    #[test]
    fn custom_guard_uses_live_stack_delay_angle_damage_types_wear_and_disable() -> io::Result<()> {
        let registry = crate::registry::component_test_registry();
        let mut item = Item::new("stone", 16)?;
        let value = registry.decode_json(BlocksAttacks::ID, &serde_json::json!({
            "block_delay_seconds": 0.35,
            "disable_cooldown_scale": 0.25,
            "bypassed_by": "#minecraft:bypasses_shield",
            "damage_reductions": [
                {"horizontal_blocking_angle": 30, "type": "minecraft:player_attack", "base": 1, "factor": 0.25},
                {"horizontal_blocking_angle": 10, "base": 2, "factor": 0}
            ],
            "item_damage": {"threshold": 4, "base": 2, "factor": 0.5},
            "disabled_sound": {"sound_id": "example:disabled", "range": 12}
        }))?;
        item.insert_patch_component(BlocksAttacks::ID, value);
        let guard = Guard::for_item(&item, &registry, false).unwrap();
        let mut player = Player::default();
        let [x, y, z] = player.pose.pos;
        let front = Some([x, y, z + 2.]);
        let side = Some([x + 1., y, z + 2.]);
        let block = |p: &Player, cause, origin, pierce| {
            p.blocking_item(
                &registry,
                cause,
                origin,
                Some((12, DISABLE_SECONDS)),
                pierce,
            )
        };
        activate(&mut player, item.clone(), guard.clone(), 6);
        assert!(block(&player, "player_attack", front, 0).is_none());
        activate(&mut player, item, guard, 7);
        assert_eq!(player.plugin_item_use().unwrap().block_delay, Some(7));
        let raised = block(&player, "player_attack", front, 0).unwrap();
        assert_eq!(raised.reduction(8., &registry), 5.);
        assert_eq!(raised.reduction(2., &registry), 2.);
        assert_eq!(raised.component.item_damage.apply(3.99), 0);
        assert_eq!(raised.component.item_damage.apply(5.), 4);
        assert_eq!(
            raised.component.disable_blocking_for_ticks(DISABLE_SECONDS),
            25
        );
        assert!(matches!(
            raised.component.disabled_sound,
            Some(Sound::Direct { .. })
        ));
        assert_eq!(
            block(&player, "player_attack", side, 0)
                .unwrap()
                .reduction(8., &registry),
            3.
        );
        assert_eq!(
            block(&player, "arrow", front, 0)
                .unwrap()
                .reduction(8., &registry),
            2.
        );
        assert!(block(&player, "arrow", front, 1).is_none());
        assert!(block(&player, "fall", front, 0).is_none());
        assert_eq!(
            block(&player, "player_attack", None, 0)
                .unwrap()
                .reduction(8., &registry),
            0.
        );
        player.inventory[40] = Some(Item::new("dirt", 1)?);
        assert!(block(&player, "player_attack", front, 0).is_none());
        Ok(())
    }

    #[test]
    fn default_shield_and_optional_temporary_sword_keep_their_own_rules() -> io::Result<()> {
        let registry = crate::registry::component_test_registry();
        let mut shield = Item::new("shield", 1)?;
        let guard = Guard::for_item(&shield, &registry, false).unwrap();
        let mut player = Player::default();
        activate(&mut player, shield.clone(), guard.clone(), 4);
        let origin = Some(player.pose.pos);
        let block = |p: &Player| p.blocking_item(&registry, "player_attack", origin, None, 0);
        assert!(block(&player).is_none());
        let mut elapsed = 4;
        assert_eq!(
            guard.tick(&mut elapsed, Some(&shield)),
            UseTick::Using { emit: false }
        );
        assert_eq!(elapsed, 5);
        activate(&mut player, shield.clone(), guard, elapsed);
        let raised = block(&player).unwrap();
        assert_eq!(raised.reduction(8., &registry), 8.);
        assert_eq!(raised.component.item_damage.apply(8.), 9);
        shield.insert_patch_component(
            BlocksAttacks::REMOVED,
            crate::nbt::Tag::Compound(Default::default()),
        );
        assert!(Guard::for_item(&shield, &registry, false).is_none());
        player.inventory[40] = Some(shield);
        assert!(block(&player).is_none());

        let sword = Item::new("copper_sword", 1)?;
        assert!(Guard::for_item(&sword, &registry, false).is_none());
        let guard = Guard::for_item(&sword, &registry, true).unwrap();
        activate(&mut player, sword, guard, 0);
        assert_eq!(player.blocking_sword(), Some(40));
        let raised = block(&player).unwrap();
        assert_eq!(raised.reduction(8., &registry), 4.);
        assert_eq!(
            raised.component.disable_blocking_for_ticks(DISABLE_SECONDS),
            0
        );
        assert!(raised.component.block_sound.is_none());
        Ok(())
    }
    #[test]
    fn blocking_wear_and_disable_apply_to_the_active_custom_item() -> io::Result<()> {
        use std::io::Cursor;

        let dir = tempfile::tempdir()?;
        let mut registry = crate::registry::component_test_registry();
        registry.set_test_clocks();
        let settings = PlaySettings::default();
        let (world, executor) = World::configured(dir.path(), &settings)?;
        let clock = time::Time::start(dir.path(), &registry, &world, None)?;
        let roster = Roster::default();
        let slot = roster
            .reserve(
                &world,
                &Profile {
                    name: "Guard".into(),
                    id: [23; 16],
                    properties: Vec::new(),
                },
            )?
            .unwrap();
        let pose = world.spawn();
        let (view, _) = world.watch(pose.chunk())?;
        let mut conn = Connection::new(transport::Transport::Memory(Cursor::default()));
        let mut session =
            Session::new(&mut conn, &registry, &world, &slot, &clock, &settings, view);
        let mut player = Player {
            pose,
            waiting: false,
            abilities: PlayerAbilities::new(GameMode::Survival),
            ..Default::default()
        };
        player.client_load.confirm();
        let mut staff = Item::new("stone", 1)?;
        staff.set_durability(20, 0)?;
        staff.set_stack_size(1, 64, false);
        staff.set_number("minecraft:damage", 0)?;
        staff.insert_patch_component(
            BlocksAttacks::ID,
            registry.decode_json(
                BlocksAttacks::ID,
                &serde_json::json!({
                    "disable_cooldown_scale": 0.25,
                    "damage_reductions": [{"base": 1, "factor": 0.5}],
                    "item_damage": {"threshold": 3, "base": 2, "factor": 0.5}
                }),
            )?,
        );
        player.inventory[40] = Some(staff);
        player.plugin_start_use(
            &mut session,
            crate::play::roster::player_state::ItemUse {
                offhand: true,
                duration: 72_000,
                remaining: 72_000,
                block_delay: None,
            },
        )?;
        let hit = player
            .blocking_item(
                &registry,
                "generic",
                Some(player.pose.pos),
                Some((2, DISABLE_SECONDS)),
                0,
            )
            .unwrap();
        let damage = hit.reduction(8., &registry);
        assert_eq!(damage, 5.);
        assert!(player.apply_block_effects(&mut session, &hit, damage, true, None)?);
        let staff = player.inventory[40].as_ref().unwrap();
        assert_eq!(staff.damage(), 4);
        assert!(player.plugin_item_use().is_none());
        assert!(player.on_item_cooldown(staff));
        drop(session);
        executor.shutdown().unwrap();
        Ok(())
    }
}
