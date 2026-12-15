//! Self snapshots in PlayerList.sendAllPlayerInfo following a transfer.
//! Tracking peers continue to receive ordinary deltas.
use super::*;
use crate::effects::Kind;

#[derive(Clone, Copy)]
pub(super) struct Appearance {
    pub(super) arm: u8,
    skin: u8,
}

impl Default for Appearance {
    fn default() -> Self {
        // ClientInformation.createDefault
        Self { arm: 1, skin: 0 }
    }
}

impl From<&ClientInformation> for Appearance {
    fn from(info: &ClientInformation) -> Self {
        Self {
            arm: u8::from(info.main_hand == 1),
            skin: info.skin_parts,
        }
    }
}

impl Player {
    pub(super) fn refresh_self_data(&self, session: &mut Session<'_>) -> io::Result<()> {
        let id = session.slot.id;
        let registry = session.registry;
        let attributes = self.transfer_attributes(
            id,
            registry,
            session.armor,
            session
                .world
                .combat_settings()
                .restore_old_attack_delay_mechanics,
        )?;
        let metadata = self.transfer_metadata(
            id,
            registry,
            session.appearance,
            &session.world.visual_settings(),
        )?;
        session
            .conn
            .send(crate::armor::UPDATE_ATTRIBUTES, &attributes)?;
        if let Some(packet) = &self.attribute_packet {
            session.conn.send(crate::armor::UPDATE_ATTRIBUTES, packet)?;
        }
        session.conn.send(101, &metadata)
    }

    fn transfer_attributes(
        &self,
        id: i32,
        registry: &RegistrySnapshot,
        armor: Option<&crate::armor::Armor>,
        legacy: bool,
    ) -> io::Result<Vec<u8>> {
        let mut body = crate::drops::wire::header(id);
        let count = body.len();
        body.push(0); // At most 18 materialized attributes, one VarInt byte.
        let attribute = |body: &mut Vec<u8>,
                         name: &str,
                         base: f64,
                         modifier: Option<(&str, f64)>|
         -> io::Result<()> {
            let key = registry
                .id("minecraft:attribute", name)
                .ok_or_else(|| invalid("missing player attribute"))?;
            put_varint(body, key as usize);
            body.extend(base.to_be_bytes());
            body.push(u8::from(modifier.is_some()));
            if let Some((key, amount)) = modifier {
                put_string(body, key);
                body.extend(amount.to_be_bytes());
                body.push(0);
            }
            body[count] += 1;
            Ok(())
        };
        // ServerPlayer.updatePlayerAttributes runs even outside creative.
        let creative = self.abilities.mode == GameMode::Creative;
        attribute(
            &mut body,
            "minecraft:block_interaction_range",
            4.5,
            creative.then_some(("minecraft:creative_mode_block_range", 0.5)),
        )?;
        attribute(
            &mut body,
            "minecraft:entity_interaction_range",
            3.,
            creative.then_some(("minecraft:creative_mode_entity_range", 2.)),
        )?;
        let effects = &self.life.effects;
        // Shared attributes are written once, including when only the
        // negative effect is active.
        for kind in [Kind::Speed, Kind::JumpBoost, Kind::Absorption, Kind::Luck] {
            if kind == Kind::Speed
                || effects.level(kind) > 0
                || (kind == Kind::Luck && effects.level(Kind::Unluck) > 0)
            {
                let added = effects.write_attribute(
                    &mut body,
                    kind,
                    registry,
                    self.abilities.walk_speed,
                    self.motion.sprint,
                    self.soul_speed(),
                )?;
                body[count] += u8::from(added);
            }
        }
        if self.soul_speed() != 0. {
            attribute(
                &mut body,
                "minecraft:movement_efficiency",
                0.,
                Some((crate::effects::ActiveEffects::SOUL_SPEED, 1.)),
            )?;
        }
        if let Some(table) = armor {
            let stats = table.stats(&self.inventory, registry)?;
            if stats != Default::default() {
                stats.write_attributes(&mut body, registry)?;
                body[count] += 2;
            }
        }
        let modifiers = self
            .passives()
            .write_attributes(&mut body, registry, false)?;
        body[count] += modifiers;
        let held = self.inventory[self.selected]
            .as_ref()
            .and_then(|item| attack::held_speed(&item.id));
        let speed = effects.attack_speed();
        if legacy || held.is_some() || speed != crate::effects::AttackSpeed::default() {
            speed.write(&mut body, registry, held, legacy)?;
            body[count] += 1;
        }
        // CraftPlayer.injectScaledMaxHealth replaces any previous entry.
        attribute(
            &mut body,
            "minecraft:max_health",
            f64::from(self.max_health()),
            None,
        )?;
        Ok(body)
    }

    fn transfer_metadata(
        &self,
        id: i32,
        registry: &RegistrySnapshot,
        appearance: Appearance,
        visuals: &crate::config::Visuals,
    ) -> io::Result<Vec<u8>> {
        let next = self.metadata(visuals);
        let mut body = crate::drops::wire::header(id);
        // Entity.refreshEntityData sends packAll, including fields at their
        // construction values (name, name visibility, silent, no gravity).
        let flags = next.flags | (u8::from(self.abilities.mode == GameMode::Spectator) << 5);
        body.extend([0, 0, flags, 1, 1]);
        put_varint(&mut body, next.air as u32 as usize);
        body.extend([
            2,
            6,
            0,
            3,
            8,
            0,
            4,
            8,
            0,
            5,
            8,
            0,
            6,
            20,
            next.stance as u8,
            7,
            1,
        ]);
        put_varint(&mut body, next.frozen as usize);
        body.extend([8, 0, next.living, 9, 3]);
        body.extend(self.life.state.health.to_be_bytes());
        next.particles.write_list(&mut body, registry)?;
        // Effect ambience, embedded arrows and stingers, sleeping position.
        body.extend([11, 8, u8::from(next.particles.all_ambient), 12, 1]);
        put_varint(&mut body, next.arrow_count as u32 as usize);
        body.extend([13, 1]);
        put_varint(&mut body, next.stinger_count as u32 as usize);
        body.extend([14, 11, u8::from(next.sleeping_pos.is_some())]);
        if let Some(pos) = next.sleeping_pos {
            body.extend(crate::protocol::pack_position(pos).to_be_bytes());
        }
        body.extend([15, 42, appearance.arm, 16, 0, appearance.skin]);
        body.extend(crate::effects::absorption_field(f32::from_bits(
            next.absorption_bits,
        )));
        body.extend([18, 1]);
        put_varint(&mut body, self.experience.score as u32 as usize);
        body.extend([19, 19, next.shoulders[0], 20, 19, next.shoulders[1], 0xff]);
        Ok(body)
    }
}

/// MobEffects particle options and MobEffect's ambient alpha, verified by the
/// pinned particle stream codec for every effect tracked by the player.
pub(super) fn particle(
    body: &mut Vec<u8>,
    registry: &RegistrySnapshot,
    kind: Kind,
    ambient: bool,
) -> io::Result<()> {
    use Kind::*;
    let write_type = |body: &mut Vec<u8>, name: &str| -> io::Result<()> {
        let key = registry
            .id("minecraft:particle_type", name)
            .ok_or_else(|| invalid("missing effect particle"))?;
        put_varint(body, key as usize);
        Ok(())
    };
    let rgb: u32 = match kind {
        // The explicit SimpleParticleType in these MobEffect constructors
        // has no color payload, even for ambient effects.
        Infested => return write_type(body, "minecraft:infested"),
        Oozing => return write_type(body, "minecraft:item_slime"),
        Weaving => return write_type(body, "minecraft:item_cobweb"),
        WindCharged => return write_type(body, "minecraft:small_gust"),
        Speed => 3402751,
        Slowness => 9154528,
        Haste => 14270531,
        MiningFatigue => 4866583,
        ConduitPower => 1950417,
        Strength => 16762624,
        HealthBoost => 16284963,
        JumpBoost => 16646020,
        Nausea => 5578058,
        Regeneration => 13458603,
        Resistance => 9520880,
        FireResistance => 16750848,
        WaterBreathing => 10017472,
        BreathOfTheNautilus => 65518,
        DolphinsGrace => 8954814,
        Invisibility => 16185078,
        Blindness => 2039587,
        NightVision => 12779366,
        Hunger => 5797459,
        Weakness => 4738376,
        Poison => 8889187,
        Wither => 7561558,
        Absorption => 2445989,
        Saturation | InstantHealth => 16262179,
        InstantDamage => 11101546,
        Luck => 5882118,
        Unluck => 12624973,
        SlowFalling => 15978425,
        Levitation => 13565951,
        BadOmen => 745784,
        HeroOfTheVillage => 4521796,
        TrialOmen => return write_type(body, "minecraft:trial_omen"),
        RaidOmen => return write_type(body, "minecraft:raid_omen"),
        Glowing => 9740385,
        Darkness => 2696993,
    };
    write_type(body, "minecraft:entity_effect")?;
    let alpha = if ambient { 38 } else { 255 };
    body.extend((rgb | (alpha << 24)).to_be_bytes());
    Ok(())
}
