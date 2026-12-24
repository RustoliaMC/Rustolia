//! Player block and fluid contacts. Sample the whole player box
//! for contact, but use the eye position for suffocation and breathing.
use super::*;
use crate::play::world::gateway::{PortalBlock, PortalEntry};
use crate::registry::{BlockMetadata, CollisionBox};

mod cauldron;

#[derive(Default, Clone, Copy, PartialEq)]
pub(super) struct Cooldown {
    remaining: u8,
    last: f32,
}

impl Cooldown {
    pub fn set_last(&mut self, value: f32) {
        self.last = value;
    }
    pub fn tick(&mut self) {
        self.remaining = self.remaining.saturating_sub(1);
    }

    fn blocked(&self, amount: f32) -> bool {
        self.remaining > 10 && amount <= self.last
    }

    /// Returns (health cost, broadcast hurt animation). A stronger hit
    /// within the first half of the cooldown charges only the difference.
    pub fn apply_for(&mut self, amount: f32, bypass: bool) -> Option<(f32, bool)> {
        if bypass {
            self.last = amount;
            self.remaining = 20;
            Some((amount, true))
        } else {
            self.apply(amount)
        }
    }

    pub fn apply(&mut self, amount: f32) -> Option<(f32, bool)> {
        let partial = self.remaining > 10;
        if partial && self.blocked(amount) {
            return None;
        }
        let previous = std::mem::replace(&mut self.last, amount);
        if partial {
            Some((amount - previous, false))
        } else {
            self.remaining = 20;
            Some((amount, true))
        }
    }
}

enum Extinguisher {
    Powder,
    Layered(BlockState, u8),
}

#[derive(Default)]
pub(super) struct Contact {
    pub water: bool,
    pub lava: bool,
    lava_depth: f64,
    lava_cauldron: bool,
    extinguishers: Vec<([i32; 3], Extinguisher)>,
    pub underwater: bool,
    bubble: bool,
    columns: Vec<[i32; 3]>,
    water_at_feet: bool,
    water_block: bool,
    portals: Vec<([i32; 3], PortalBlock)>,
    pub powder: bool,
    web: bool,
    campfire: u8,
    pub berry: bool,
    pub damaging_berry: bool,
    pub climbable: bool,
    wall: bool,
    cactus: bool,
    wither_rose: bool,
    pub honey_slide: Option<[f64; 3]>,
    fire: u8,
}

impl Contact {
    fn environment_flags(&self, feet: [i32; 3], rain: bool) -> u8 {
        u8::from(self.water)
            | u8::from(self.underwater) << 1
            | u8::from(self.lava) << 2
            | u8::from(self.columns.contains(&feet)) << 3
            | u8::from(self.powder) << 4
            | u8::from(rain) << 5
    }

    pub fn resets_fall(&self) -> bool {
        self.water || self.web || self.berry || self.climbable
    }

    fn shape(&mut self, meta: &BlockMetadata, pos: [i32; 3], eyes: CollisionBox) {
        if meta.suffocating
            && meta
                .collision
                .iter()
                .any(|shape| shape.translated(pos.map(f64::from)).intersects(&eyes))
        {
            self.wall = true;
        }
    }

    pub fn at(session: &Session<'_>, player: &Player, suffocation: bool) -> io::Result<Self> {
        let mut out = Self {
            climbable: attack::climbable(&session.view, player.pose.pos.map(|n| n.floor() as i32)),
            ..Default::default()
        };
        let [px, py, pz] = player.pose.pos;
        let body = player.geometry().body(player.pose.pos);
        // AbstractBoat.modifyPassengerFluidInteractionBox clips water below
        // a floating hull, but stops doing so once the hull is submerged.
        let bottom_of_fluid_box = player
            .ride
            .as_ref()
            .and_then(|ride| ride.hull_top())
            .map_or(py, |top| py.max(top));
        let [x0, y0, z0] = body.min.map(|v| (v + 0.001).floor() as i32);
        let [x1, y1, z1] = body.max.map(|v| (v - 0.001).ceil() as i32 - 1);
        let eye = py + player.geometry().eye();
        let r = f64::from(player.geometry().dimensions()[0] as f32 * 0.8) / 2.;
        let eyes = CollisionBox {
            min: [px - r, eye - 5e-7, pz - r],
            max: [px + r, eye + 5e-7, pz + r],
        };
        let registry = session.registry;
        let build = session.world.build_range();
        for x in x0..=x1 {
            for z in z0..=z1 {
                let chunk = session
                    .view
                    .chunk(ChunkPos::new(x >> 4, z >> 4))
                    .ok_or_else(|| invalid("missing player contact chunk"))?;
                for y in y0.max(build.start)..=y1.min(build.end - 1) {
                    let Some(state) = chunk.block(x, y, z) else {
                        continue;
                    };
                    if *state.name() == "minecraft:air" {
                        continue;
                    }
                    let id = registry
                        .block_id(state)
                        .ok_or_else(|| invalid("unknown contact state"))?;
                    let meta = registry
                        .block_metadata(id)
                        .ok_or_else(|| invalid("missing contact metadata"))?;
                    if suffocation && !out.wall {
                        out.shape(meta, [x, y, z], eyes);
                    }
                    match state.name().to_string_lossy().as_str() {
                        // EnterBlockTrigger tests the water block's full
                        // inside shape, not a fluid level or waterlogging.
                        "minecraft:water" => out.water_block = true,
                        "minecraft:bubble_column" => out.columns.push([x, y, z]),
                        "minecraft:end_gateway" => {
                            out.portals.push(([x, y, z], PortalBlock::Gateway))
                        }
                        "minecraft:nether_portal" => {
                            out.portals.push(([x, y, z], PortalBlock::Nether))
                        }
                        "minecraft:end_portal"
                            if life::end::intersects(body.min[1], body.max[1], y) =>
                        {
                            out.portals.push(([x, y, z], PortalBlock::End));
                        }
                        "minecraft:cactus" => out.cactus = true,
                        "minecraft:wither_rose" => out.wither_rose = true,
                        "minecraft:honey_block" if out.honey_slide.is_none() => {
                            out.honey_slide =
                                body.honey_slide([x, y, z], player.pose.grounded, player.velocity);
                        }
                        "minecraft:powder_snow" => {
                            out.powder = true;
                            out.extinguishers.push(([x, y, z], Extinguisher::Powder));
                        }
                        "minecraft:cobweb" => out.web = true,
                        "minecraft:lava_cauldron"
                        | "minecraft:water_cauldron"
                        | "minecraft:powder_snow_cauldron" => {
                            let pos = [x, y, z];
                            match crate::fluids::containers::cauldron_contact(
                                registry, id, pos, body,
                            ) {
                                Some(0) => out.lava_cauldron = true,
                                Some(level) => out
                                    .extinguishers
                                    .push((pos, Extinguisher::Layered(state.clone(), level))),
                                None => {}
                            }
                        }
                        "minecraft:sweet_berry_bush" => {
                            out.berry = true;
                            out.damaging_berry |=
                                state.property("age").is_some_and(|age| *age != "0")
                        }
                        name @ ("minecraft:campfire" | "minecraft:soul_campfire")
                            if state.property("lit").is_none_or(|lit| *lit == "true") =>
                        {
                            out.campfire = out.campfire.max(if name == "minecraft:soul_campfire" {
                                2
                            } else {
                                1
                            });
                        }
                        "minecraft:fire" => out.fire = out.fire.max(1),
                        "minecraft:soul_fire" => out.fire = 2,
                        _ => {}
                    }
                    let Some((kind, height)) = registry.fluid_properties(meta)? else {
                        continue;
                    };
                    let above = (y + 1 < build.end)
                        .then(|| chunk.block(x, y + 1, z))
                        .flatten()
                        .and_then(|s| registry.chunk_metadata(s));
                    let full = above
                        .map(|s| registry.fluid_properties(s))
                        .transpose()?
                        .flatten()
                        .is_some_and(|(name, _)| name == kind);
                    let bottom = f64::from(y);
                    let top = bottom + if full { 1. } else { f64::from(height) };
                    if top < bottom_of_fluid_box + 0.001 || bottom_of_fluid_box >= body.max[1] {
                        continue;
                    }
                    if kind == "lava" {
                        out.lava = true;
                        out.lava_depth = out.lava_depth.max(top - (bottom_of_fluid_box + 0.001));
                    } else {
                        out.water = true;
                        out.water_at_feet |= x == px.floor() as i32
                            && z == pz.floor() as i32
                            && y == py.floor() as i32;
                        let camera_top = if registry.covered_source(meta, above) {
                            bottom + 1.
                        } else {
                            top
                        };
                        out.underwater |= x == px.floor() as i32
                            && z == pz.floor() as i32
                            && (bottom..=camera_top).contains(&eye);
                    }
                }
            }
        }
        if out.underwater
            && session
                .view
                .block([px.floor() as i32, eye.floor() as i32, pz.floor() as i32])
                .is_some_and(|s| *s.name() == "minecraft:bubble_column")
        {
            out.bubble = true;
        }
        // BlockPos.betweenClosed visits X first, then Y and Z. An earlier
        // successful cauldron can extinguish before a later powder contact.
        out.extinguishers
            .sort_unstable_by_key(|([x, y, z], _)| (*z, *y, *x));
        Ok(out)
    }
}

impl Player {
    pub(super) fn ignite_player(&mut self, ticks: i32) {
        let ticks = self.ignite_ticks(ticks);
        let exposure = &mut self.life.exposure;
        exposure.fire = exposure.fire.max(ticks);
        if !exposure.freeze_locked {
            exposure.frozen = 0;
        }
    }

    pub(super) fn tick_hazards(
        &mut self,
        session: &mut Session<'_>,
        optimize: bool,
    ) -> io::Result<bool> {
        self.life.cooldown.tick();
        self.life.age = self.life.age.wrapping_add(1);
        let suffocation = self.vulnerable()
            && !self.life.controls.no_physics
            && (!optimize || (self.life.age.is_multiple_of(10) && !self.life.cooldown.blocked(1.)));
        let spectator = self.abilities.mode == GameMode::Spectator;
        let spectator_contact = spectator.then(|| Contact::at(session, self, false)).transpose()?;
        let mut c = if spectator {
            Contact::default()
        } else {
            Contact::at(session, self, suffocation)?
        };
        session.recipe_watch.active_tick(c.water_block);
        if self.life.age.is_multiple_of(20) {
            self.advance_location(session)?;
        }
        if self.abilities.mode == GameMode::Spectator {
            self.life.portal_path.clear();
        } else {
            self.life.portal_path.collect(
                &session.view,
                self.pose.pos,
                self.geometry(),
                &mut c.portals,
            );
        }
        let portal = self.portal_entry(session, std::mem::take(&mut c.portals))?;
        let eyes_in_water = if self.abilities.mode == GameMode::Spectator
            && self.turtle_helmet_effect(session.registry, false).is_some()
        {
            spectator_contact.as_ref().is_some_and(|contact| contact.underwater)
        } else {
            c.underwater
        };
        let rain = session.world.rain_on_player(
            &session.view,
            self.pose.pos,
            self.geometry().body(self.pose.pos).max[1],
        );
        self.life.environment_flags = spectator_contact.as_ref().unwrap_or(&c)
            .environment_flags(self.pose.pos.map(|axis| axis.floor() as i32), rain);
        self.apply_contacts(session, c)?;
        if self.vulnerable()
            && !self.life.controls.no_physics
            && !self.dead()
            && let Some(limit) =
                crate::mobs::cramming_limit(session.level_time.rules().max_entity_cramming)
            && session.world.player_crammed(
                session.slot.id,
                self.pose.pos,
                self.geometry().body(self.pose.pos),
                limit,
                |feet| attack::climbable(&session.view, feet),
                &mut self.random,
            )
        {
            self.hurt(session, "cramming", 6.)?;
        }
        match portal {
            Some(PortalEntry::Gateway(entry)) => self.tick_gateway(session, entry)?,
            Some(PortalEntry::End(entry)) => self.tick_end(session, entry)?,
            Some(PortalEntry::Nether(entry)) => self.tick_portal(session, Some(entry)),
            None => self.tick_portal(session, None),
        }
        Ok(eyes_in_water)
    }

    fn turtle_helmet_effect(
        &self,
        registry: &RegistrySnapshot,
        eyes_in_water: bool,
    ) -> Option<crate::effects::Details> {
        if eyes_in_water {
            return None;
        }
        [self.selected, 40, 36, 37, 38, 39]
            .into_iter()
            .enumerate()
            .any(|(slot, index)| {
                self.inventory[index].as_ref().is_some_and(|item| {
                    item.id == "minecraft:turtle_helmet"
                        && item.metadata(registry).is_some_and(|meta| {
                            meta.enabled && meta.equipment_slot == Some(slot as u8)
                        })
                })
            })
            .then_some(crate::effects::Details {
                duration: 200,
                amplifier: 0,
                ambient: false,
                visible: false,
                icon: true,
            })
    }

    pub(super) fn refresh_turtle_helmet(
        &mut self,
        session: &mut Session<'_>,
        eyes_in_water: bool,
    ) -> io::Result<()> {
        let kind = crate::effects::Kind::WaterBreathing;
        if let Some(details) = self.turtle_helmet_effect(session.registry, eyes_in_water)
            && let Some(change) = self.allow_effect(
                session,
                kind,
                Some(details),
                None,
                false,
                crate::play::EffectCause::TurtleHelmet,
            )?
        {
            let event = change.apply(&mut self.life.effects)?;
            self.effect_events(session, event.into_iter().collect())?;
        }
        Ok(())
    }

    fn push_current(
        &mut self,
        registry: &RegistrySnapshot,
        fluids: &crate::fluids::Fluids,
        fast_lava: bool,
        block: impl FnMut(i32, i32, i32) -> Option<u32>,
    ) -> io::Result<()> {
        if self.abilities.flying {
            return Ok(());
        }
        let mut bounds = self.geometry().body(self.pose.pos);
        if let Some(top) = self.ride.as_ref().and_then(|ride| ride.hull_top()) {
            bounds.min[1] = bounds.min[1].max(top);
            if bounds.max[1] - bounds.min[1] < 0.002 {
                return Ok(());
            }
        }
        let body = crate::fluids::FluidBody {
            bounds,
            eye_y: self.pose.pos[1] + self.geometry().eye(),
        };
        let currents = fluids.contact(registry, body, block)?;
        self.velocity = currents.push(self.velocity, true, fast_lava);
        Ok(())
    }

    // Entity.updateSwimming uses distinct predicates for entry and
    // continuation. Entry needs last tick's eye-water sample (wasEyeInWater)
    // combined with the current body water contact and a water fluid at the
    // feet block; continuation only needs the current body water contact.
    fn next_swimming(
        swimming: bool,
        sprint: bool,
        riding: bool,
        flying: bool,
        previous_eye_in_water: bool,
        contact: &Contact,
    ) -> bool {
        if riding || flying {
            return false;
        }
        if swimming {
            sprint && contact.water
        } else {
            sprint && previous_eye_in_water && contact.water && contact.water_at_feet
        }
    }

    fn apply_contacts(&mut self, session: &mut Session<'_>, mut c: Contact) -> io::Result<()> {
        // Sample once per simulation tick. Contact::at is also used for
        // queries such as takeoff, which must never apply a second impulse.
        if (c.water || c.lava)
            && let Some(fluids) = session.world.player_fluids()
        {
            self.push_current(
                session.registry,
                fluids,
                session.world.dimension() == BuiltinDimension::Nether,
                |x, y, z| {
                    let chunk = session.view.chunk(ChunkPos::new(x >> 4, z >> 4))?;
                    session.registry.block_id(chunk.block(x, y, z)?)
                },
            )?;
        }
        if !c.columns.is_empty() {
            self.velocity = session.world.player_columns(
                &session.view,
                session.slot,
                std::mem::take(&mut c.columns),
                self.abilities.flying,
                self.velocity,
            )?;
        }
        self.motion.liquid = if c.water {
            Some(motion::Liquid::Water)
        } else if c.lava {
            Some(motion::Liquid::Lava(c.lava_depth))
        } else {
            None
        };
        // Entity.baseTick copies the preceding eye-water sample into
        // wasEyeInWater before refreshing fluid interaction, so swim entry
        // sees last tick's eye immersion while continuation reads the current
        // body contact. Preserve that ordering: read the preserved sample,
        // then refresh it with this tick's eye contact.
        let previous_eye_in_water = self.motion.eye_in_water_previous;
        self.motion.eye_in_water_previous = c.underwater;
        self.motion.swimming = Self::next_swimming(
            self.motion.swimming,
            self.motion.sprint,
            self.ride.is_some(),
            self.abilities.flying,
            previous_eye_in_water,
            &c,
        );
        // WebBlock.entityInside calls Entity.makeStuckInBlock, which resets
        // falls for both multipliers. The client already applies Weaving's
        // (0.5, 0.25, 0.5) or the usual (0.25, 0.05, 0.25) to its movement.
        // Like ServerGamePacketListenerImpl.handleMovePlayer, accept the
        // checked target without scaling the reported displacement again.
        if c.resets_fall() {
            self.life.state.fall_distance = 0.;
        } else if c.lava {
            self.life.state.fall_distance *= 0.5;
        }
        let effects = self.passives();
        use crate::attributes::{Attributes, Key};
        let burning_time = self.command_value(Key::Burning, effects.burning_time());
        let oxygen = self.command_value(Key::Oxygen, f64::from(effects.respiration));
        // Powder snow and layered cauldrons run before EXTINGUISH, after
        // the base burn tick and any new fire or lava ignition.
        let before_fire = self.life.exposure.fire;
        let deferred = c.lava_cauldron || !c.extinguishers.is_empty();
        let wet = c.water && !deferred;
        if self
            .life
            .exposure
            .burn_with(wet, c.lava, Attributes::ignite_ticks(burning_time, 300))
        {
            self.hurt(session, "on_fire", 1.)?;
        }
        let dimension = session.world.dimension();
        let y = self.pose.pos[1];
        let (void_damage, void_offset) = session.world.runtime_void();
        if self.vulnerable()
            && session
                .world
                .portal_settings
                .ceiling(dimension)
                .is_some_and(|limit| y >= f64::from(limit))
        {
            self.hurt(session, "out_of_world", 4.)?;
        } else if void_damage > 0. && y < f64::from(dimension.build_range().start) + void_offset {
            self.hurt(session, "out_of_world", void_damage)?;
        }
        if c.wall {
            self.hurt(session, "in_wall", 1.)?;
        } else if self.vulnerable() && !self.dead() {
            let border = session.world.border_at(session.level_time.game_time());
            if let Some(damage) = border.damage(
                session.world.border.limit,
                self.pose.pos,
                self.geometry().body(self.pose.pos),
            ) {
                self.hurt(session, "outside_border", damage)?;
            }
        }
        if self.dead() {
            return Ok(());
        }
        let vulnerable = self.vulnerable();
        // LivingEntity.baseTick checks #dismounts_underwater independently
        // of Water Breathing and invulnerability. Both land mounts are tagged.
        if let Some(ride) = &mut self.ride {
            ride.submerged = ride.animal() && !ride.underwater_mount() && c.underwater && !c.bubble;
        }
        if self.life.exposure.breathe_with_effects(
            c.underwater && !c.bubble,
            vulnerable,
            &self.life.effects,
            |air| Attributes::decrease_air(oxygen, air, &mut self.random),
        ) {
            let mut body = session.slot.id.to_be_bytes().to_vec();
            body.push(67);
            session.entity_event(34, &body)?;
            self.hurt(session, "drown", 2.)?;
        }
        if self.dead() {
            return Ok(());
        }
        if self.pose.grounded && !self.motion.shift && self.vulnerable() {
            let [x, y, z] = self.pose.pos;
            if session
                .view
                .block([x.floor() as i32, (y - 0.2).floor() as i32, z.floor() as i32])
                .is_some_and(|s| *s.name() == "minecraft:magma_block")
            {
                self.hurt(session, "hot_floor", 1.)?;
            }
        }
        if c.campfire > 0 {
            self.hurt(session, "campfire", f32::from(c.campfire))?;
        }
        if c.lava_cauldron {
            // Cauldron contents ignite and hurt without counting as a fluid
            // for swimming, falling or the base tick's isInLava check.
            self.life.exposure.fire = self
                .life
                .exposure
                .fire
                .max(Attributes::ignite_ticks(burning_time, 300));
        }
        if c.lava || c.lava_cauldron {
            let before = self.life.cooldown;
            self.hurt(session, "lava", 4.)?;
            if c.lava_cauldron && self.life.cooldown != before {
                self.cauldron_burn_sound(session)?;
            }
        }
        if c.fire > 0 && !self.dead() {
            if !wet {
                let fire = &mut self.life.exposure.fire;
                if *fire < 0 {
                    *fire += 1;
                } else {
                    use crate::random::RandomSource;
                    *fire =
                        (*fire + 1 + i32::from(self.random.next_boolean())).min(i16::MAX.into());
                }
                if *fire >= 0 {
                    self.ignite_player(160);
                }
            }
            self.hurt(session, "in_fire", f32::from(c.fire))?;
        } else if self.life.exposure.fire <= 0 {
            self.life.exposure.fire = -20;
        }
        if !self.vulnerable() {
            self.life.exposure.fire = self.life.exposure.fire.min(1);
        }
        if (deferred || self.life.exposure.fire > 0)
            && self.abilities.mode != GameMode::Spectator
            && !self.dead()
        {
            self.extinguish_contacts(session, &c, before_fire)?;
        }
        if c.cactus {
            self.hurt(session, "cactus", 1.)?;
        }
        // WitherRoseBlock.entityInside skips Peaceful and invulnerable
        // players, then adds Wither for two seconds.
        if c.wither_rose
            && self.vulnerable()
            && session.difficulty.0 != crate::properties::Difficulty::Peaceful
            && let Some(change) = self.allow_effect(
                session,
                crate::effects::Kind::Wither,
                Some(crate::effects::Details {
                    duration: 40,
                    amplifier: 0,
                    ambient: false,
                    visible: true,
                    icon: true,
                }),
                None,
                false,
                crate::play::EffectCause::Unknown,
            )?
            && let Some(event) = change.apply(&mut self.life.effects)?
        {
            self.effect_events(session, vec![event])?;
        }
        let immune = self.abilities.mode == GameMode::Spectator
            || self.inventory[36..40].iter().flatten().any(|item| {
                matches!(
                    item.id.as_str(),
                    "minecraft:leather_helmet"
                        | "minecraft:leather_boots"
                        | "minecraft:leather_chestplate"
                        | "minecraft:leather_leggings"
                        | "minecraft:leather_horse_armor"
                )
            });
        let freezing_damage = self.life.exposure.freeze(
            c.powder,
            immune,
            c.lava || c.lava_cauldron || c.fire > 0,
            self.life.age,
        );
        self.update_frost(session)?;
        if freezing_damage {
            self.hurt(session, "freeze", 1.)?;
        }
        if !self.dead() {
            self.resolve_stance(session)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn player_currents_average_still_cells_scale_shallows_and_skip_flight() -> io::Result<()> {
        let (registry, fluids) = crate::fluids::Fluids::spread_fixture();
        let mut player = Player::default();
        player.abilities = PlayerAbilities::new(GameMode::Survival);
        player.pose.pos = [1., 64., 0.5];
        // Only the eastern of two intersected sources flows over the ledge.
        let blocks = |x, y, z| Some(match [x, y, z] {
            [0 | 1, 64, 0] | [2, 63, 0] => 1,
            _ => 0,
        });
        player.velocity = [0.1, 0.2, 0.];
        player.push_current(&registry, &fluids, false, blocks)?;
        assert!((player.velocity[0] - 0.107).abs() < 1e-10);
        assert_eq!(player.velocity[1], 0.2);
        player.pose.pos[1] += 0.7;
        player.push_current(&registry, &fluids, false, blocks)?;
        let shallow = 0.107 + 0.007 * (f64::from(8.0f32 / 9.) - 0.7);
        assert!((player.velocity[0] - shallow).abs() < 1e-9);
        let before = player.velocity;
        player.abilities.flying = true;
        player.push_current(&registry, &fluids, false, blocks)?;
        assert_eq!(player.velocity, before);
        Ok(())
    }

    #[test]
    fn lava_current_uses_dimension_scale_and_minimum_stationary_push() -> io::Result<()> {
        let (registry, fluids) = crate::fluids::Fluids::spread_fixture();
        let mut player = Player::default();
        player.abilities = PlayerAbilities::new(GameMode::Survival);
        player.pose.pos = [0.5, 64., 0.5];
        let blocks = |x, y, z| Some(match [x, y, z] {
            [0, 64, 0] | [1, 63, 0] => 2,
            _ => 0,
        });
        for (fast, start, impulse) in [
            (false, 0., 0.0045),
            (false, 0.1, 0.007 / 3.),
            (true, 0.1, 0.007),
        ] {
            player.velocity = [start, 0., 0.];
            player.push_current(&registry, &fluids, fast, blocks)?;
            assert!((player.velocity[0] - start - impulse).abs() < 1e-10);
        }
        Ok(())
    }

    #[test]
    #[ignore = "requires the vanilla registry and brewing snapshots"]
    fn cobweb_resets_falls_with_and_without_weaving() -> io::Result<()> {
        use crate::brewing::{Brewing, VANILLA_BREWING};
        use std::io::Cursor;

        let dir = tempfile::tempdir()?;
        let registry = Arc::new(RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?);
        let brewing = Brewing::load(VANILLA_BREWING, &registry)?;
        let (mut world, executor) = World::open(dir.path(), TickRate::new(50.).unwrap())?;
        world.registry = Some(registry.clone());
        let roster = Roster::default();
        world.effects.attach(roster.entities())?;
        let profile = Profile {
            name: "Weaver".into(),
            id: [6; 16],
            properties: Vec::new(),
        };
        let slot = roster.reserve(&world, &profile)?.unwrap();
        let time = time::Time::start(dir.path(), &registry, &world, None)?;
        let (view, _) = world.watch(CENTER)?;
        let mut conn = Connection::new(transport::Transport::Memory(Cursor::default()));
        let settings = PlaySettings::default();
        let mut session = Session::new(&mut conn, &registry, &world, &slot, &time, &settings, view);
        let mut player = Player::default();
        player.abilities.change_mode(GameMode::Survival, true);
        player.client_load.confirm();
        player.pose.pos = [42.5, 65.25, 40.5];
        session.refresh(&player)?;
        assert!(world.set_block(
            &session.view,
            [42, 66, 40],
            BlockState::new("minecraft:cobweb")
        )?);
        for weaving in [false, true] {
            if weaving {
                player
                    .life
                    .effects
                    .drink(brewing.effects("minecraft:weaving").unwrap())?;
            }
            for (x, remaining) in [(43.5, 9.), (42.5, 0.)] {
                player.pose.pos[0] = x;
                player.life.state.fall_distance = 9.;
                player.tick_hazards(&mut session, false)?;
                assert_eq!(player.life.state.fall_distance, remaining);
            }
        }
        executor.shutdown().unwrap();
        Ok(())
    }

    #[test]
    fn stronger_hits_charge_only_the_excess_without_resetting_cooldown() {
        let mut c = Cooldown::default();
        assert_eq!(c.apply(1.), Some((1., true)));
        for _ in 0..8 {
            c.tick();
            assert_eq!(c.apply(1.), None);
        }
        assert_eq!(c.apply(4.), Some((3., false)));
        c.tick();
        assert_eq!(c.apply(3.), None);
        c.tick();
        assert_eq!(c.apply(1.), Some((1., true)));
    }

    #[test]
    fn swim_entry_uses_previous_eye_immersion_not_the_current_sample() {
        // A sprinting player drops into water: on the first submerged tick the
        // eye is underwater but the preserved sample still says dry, so entry
        // must not fire until the following tick.
        let submerged = Contact {
            water: true,
            underwater: true,
            water_at_feet: true,
            ..Contact::default()
        };
        let mut swimming = false;
        let mut previous_eye_in_water = false;
        // Tick 1: eyes just crossed the surface (current = true, previous = false).
        let current_eye_in_water = submerged.underwater;
        swimming = Player::next_swimming(
            swimming,
            true,
            false,
            false,
            previous_eye_in_water,
            &submerged,
        );
        previous_eye_in_water = current_eye_in_water;
        assert!(!swimming, "must not start swimming on the first submerged tick");
        // Tick 2: the preserved sample is now true, so swimming begins.
        swimming = Player::next_swimming(
            swimming,
            true,
            false,
            false,
            previous_eye_in_water,
            &submerged,
        );
        assert!(swimming, "swimming starts once the previous eye sample is set");
    }

    #[test]
    fn swim_continuation_drops_when_body_leaves_water_but_entry_still_needs_feet_fluid() {
        let deep = Contact {
            water: true,
            underwater: true,
            water_at_feet: true,
            ..Contact::default()
        };
        // Continuation only checks current body water: with the eye dry but the
        // body still in water the swimmer keeps swimming.
        assert!(Player::next_swimming(true, true, false, false, false, &deep));
        // Once the body leaves the water entirely, continuation stops.
        let dry = Contact { water: false, ..Contact::default() };
        assert!(!Player::next_swimming(true, true, false, false, true, &dry));
        // Entry additionally requires the feet block to hold water; a body that
        // is in water with submerged eyes but no feet fluid cannot start.
        let no_feet_fluid = Contact {
            water: true,
            underwater: true,
            water_at_feet: false,
            ..Contact::default()
        };
        assert!(!Player::next_swimming(false, true, false, false, true, &no_feet_fluid));
        // Sprint, riding, and flight gates apply to both predicates.
        assert!(!Player::next_swimming(true, false, false, false, true, &deep));
        assert!(!Player::next_swimming(false, true, true, false, true, &deep));
        assert!(!Player::next_swimming(false, true, false, true, true, &deep));
    }

    #[test]
    #[ignore = "requires the Canvas registry snapshot"]
    fn stronger_hits_apply_only_the_player_damage_delta() -> io::Result<()> {
        use std::io::Cursor;

        let dir = tempfile::tempdir()?;
        let registry = Arc::new(RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?);
        let (mut world, executor) = World::open(dir.path(), TickRate::default())?;
        world.registry = Some(registry.clone());
        let roster = Roster::default();
        let profile = Profile {
            name: "Fighter".into(),
            id: [8; 16],
            properties: Vec::new(),
        };
        let slot = roster.reserve(&world, &profile)?.unwrap();
        let time = time::Time::start(dir.path(), &registry, &world, None)?;
        let (view, _) = world.watch(CENTER)?;
        let mut conn = Connection::new(transport::Transport::Memory(Cursor::default()));
        let settings = PlaySettings::default();
        let mut session = Session::new(&mut conn, &registry, &world, &slot, &time, &settings, view);
        let mut player = Player {
            abilities: PlayerAbilities::new(GameMode::Survival),
            waiting: false,
            ..Default::default()
        };
        player.client_load.confirm();
        player.hurt(&mut session, "generic", 2.)?;
        assert_eq!(player.life.state.health, 18.);
        for _ in 0..9 {
            player.life.cooldown.tick();
        }
        player.hurt(&mut session, "generic", 5.)?;
        assert_eq!(player.life.state.health, 15.);
        assert_eq!(player.life.cooldown.remaining, 11);
        player.hurt(&mut session, "generic", 4.)?;
        assert_eq!(player.life.state.health, 15.);
        player.life.cooldown.tick();
        player.hurt(&mut session, "generic", 2.)?;
        assert_eq!(player.life.state.health, 13.);
        assert_eq!(player.life.cooldown.remaining, 20);
        drop(session);
        executor.shutdown().unwrap();
        Ok(())
    }
}

#[test]
fn generic_kill_takes_full_player_damage_during_cooldown() {
    let mut cooldown = Cooldown::default();
    assert_eq!(cooldown.apply_for(8., false), Some((8., true)));
    assert_eq!(cooldown.apply_for(2., false), None);
    assert_eq!(cooldown.apply_for(2., true), Some((2., true)));
    assert_eq!(cooldown.apply_for(3., false), Some((1., false)));
}

#[test]
#[ignore = "requires the Canvas registry and loot snapshots"]
fn turtle_helmet_refreshes_only_while_equipped_and_eyes_are_outside_water() -> io::Result<()> {
    use crate::effects::Kind::WaterBreathing;

    mining::tests::with_event_session(PlaySettings::default(), |player, session, _| {
        player.abilities.change_mode(GameMode::Survival, true);
        player.pose.pos = [40.5, 70., 40.5];
        player.confirmed = Some(player.pose);
        session.refresh(player)?;
        let settings = PlaySettings::default();
        let tick = |player: &mut Player, session: &mut Session<'_>| {
            player.life.tick = Some(session.slot.tick().wrapping_sub(1));
            player.tick_life(session, &settings)
        };
        player.inventory[0] = Some(Item::new("turtle_helmet", 1)?);
        tick(player, session)?;
        assert!(player.life.effects.get(WaterBreathing).is_none());
        player.inventory[39] = player.inventory[0].take();
        for _ in 0..2 {
            tick(player, session)?;
            let effect = player.life.effects.get(WaterBreathing).unwrap().current();
            assert_eq!((effect.duration, effect.amplifier), (200, 0));
            assert!(!effect.ambient && !effect.visible && effect.icon);
        }

        // Wet feet do not stop the refresh. Eyes entering the water do.
        let water = BlockState::new("minecraft:water").with_property("level", "0");
        session
            .world
            .set_block(&session.view, [40, 70, 40], water.clone())?;
        tick(player, session)?;
        assert_eq!(
            player
                .life
                .effects
                .get(WaterBreathing)
                .unwrap()
                .current()
                .duration,
            200
        );
        session
            .world
            .set_block(&session.view, [40, 71, 40], water)?;
        tick(player, session)?;
        assert_eq!(player.life.exposure.air, 300);
        assert_eq!(
            player
                .life
                .effects
                .get(WaterBreathing)
                .unwrap()
                .current()
                .duration,
            199
        );
        for _ in 0..198 {
            player.tick_effects(session)?;
        }
        tick(player, session)?;
        assert!(player.life.effects.get(WaterBreathing).is_none());
        assert_eq!(player.life.exposure.air, 300);
        tick(player, session)?;
        assert_eq!(player.life.exposure.air, 299);
        Ok(())
    })
}

#[test]
#[ignore = "requires the Canvas registry and loot snapshots"]
fn honey_wall_uses_tracked_player_velocity_and_preserves_top_landings() -> io::Result<()> {
    mining::tests::with_event_session(Default::default(), |player, session, _| {
        player.abilities = PlayerAbilities::new(GameMode::Survival);
        session.world.set_block(
            &session.view,
            [40, 65, 40],
            BlockState::new("minecraft:honey_block"),
        )?;
        player.pose.pos = [
            40.9375 + player.geometry().dimensions()[0] * 0.5,
            65.5,
            40.5,
        ];
        player.pose.grounded = false;
        let mut old = player.pose;
        old.pos[1] += 0.5;
        player.life.state.fall_distance = 5.;
        player.velocity = [0., -0.12, 0.];
        player.fall(session, old)?;
        assert_eq!(player.life.state.fall_distance, 5.5);
        let drag = f64::from(0.98_f32);
        player.velocity = [0., (-0.4 - 0.08) * drag, 0.2];
        player.fall(session, old)?;
        assert_eq!(player.velocity, [0., -0.13 * drag, 0.025]);
        assert_eq!(player.life.state.fall_distance, 0.);
        player.pose.pos = [40.5, 65.9375, 40.5];
        player.pose.grounded = true;
        old.pos = [40.5, 66.4375, 40.5];
        player.life.state.fall_distance = 12.5;
        player.fall(session, old)?;
        assert_eq!(player.life.state.health, 18.);
        Ok(())
    })
}

#[test]
#[ignore = "requires the Canvas registry and loot snapshots"]
fn accepted_ascent_climbing_and_both_berry_ages_interrupt_descent() -> io::Result<()> {
    mining::tests::with_event_session(Default::default(), |player, session, _| {
        player.abilities = PlayerAbilities::new(GameMode::Survival);
        player.pose.grounded = false;
        player.pose.pos = [40.5, 70., 40.5];
        let mut old = player.pose;
        old.pos[1] -= 0.01;
        player.life.state.fall_distance = 9.;
        player.fall(session, old)?;
        assert_eq!(player.life.state.fall_distance, 0.);
        old.pos[1] = 70.5;
        player.fall(session, old)?;
        assert_eq!(player.life.state.fall_distance, 0.5);
        let pos = [40, 70, 40];
        session.world.set_block(
            &session.view,
            pos,
            BlockState::new("minecraft:ladder")
                .with_property("facing", "north")
                .with_property("waterlogged", "false"),
        )?;
        player.life.state.fall_distance = 9.;
        player.fall(session, old)?;
        assert_eq!(player.life.state.fall_distance, 0.);
        player.motion.shift = true;
        player.velocity = [0., -1., 0.];
        player.tick_impulse_velocity(session, false)?;
        assert_eq!(player.velocity[1], -0.08 * f64::from(0.98f32));
        session.world.set_block(
            &session.view,
            pos,
            BlockState::new("minecraft:scaffolding")
                .with_property("bottom", "false")
                .with_property("distance", "0")
                .with_property("waterlogged", "false"),
        )?;
        player.velocity = [0., -1., 0.];
        player.tick_impulse_velocity(session, false)?;
        assert_eq!(
            player.velocity[1],
            (-f64::from(0.15f32) - 0.08) * f64::from(0.98f32)
        );
        old.pos[0] -= 0.1;
        for (age, health) in [("0", 20.), ("1", 19.)] {
            session.world.set_block(
                &session.view,
                pos,
                BlockState::new("minecraft:sweet_berry_bush").with_property("age", age),
            )?;
            player.life.state.fall_distance = 9.;
            player.fall(session, old)?;
            assert_eq!(player.life.state.fall_distance, 0.);
            assert_eq!(player.life.state.health, health);
            player.life.state.fall_distance = 9.;
            player.tick_hazards(session, false)?;
            assert_eq!(player.life.state.fall_distance, 0.);
        }
        Ok(())
    })
}

#[test]
fn plugin_environment_flags_distinguish_eye_contact_and_weather() {
    let mut contact = Contact { water: true, ..Contact::default() };
    assert_eq!(contact.environment_flags([0; 3], false), 1);
    contact.underwater = true;
    contact.columns.push([0; 3]);
    assert_eq!(contact.environment_flags([0; 3], true), 1 | 2 | 8 | 32);
    assert_eq!(Contact { lava: true, powder: true, ..Contact::default() }.environment_flags([0; 3], false), 4 | 16);
}
