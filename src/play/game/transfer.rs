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
    pub(super) fn refresh_self_data(&mut self, session: &mut Session<'_>) -> io::Result<()> {
        let id = session.slot.id;
        let registry = session.registry;
        let visuals = session.world.visual_settings();
        let legacy = session
            .world
            .combat_settings()
            .restore_old_attack_delay_mechanics;
        let mut stats = self.equipment_attribute_stats(session)?;
        let attributes = self.attributes.player_snapshot(
            id,
            registry,
            |key| self.native_attribute(key, stats, legacy),
            self.max_health(),
        )?;
        let command = self.command_attributes_packet(session, stats, legacy)?;
        let next = self.metadata(&visuals);
        let metadata = self.transfer_metadata(id, registry, session.appearance, next)?;
        session
            .conn
            .send(crate::armor::UPDATE_ATTRIBUTES, &attributes)?;
        session.conn.send(101, &metadata)?;

        self.cache_attributes(session, command);
        self.attributes.apply_armor(&mut stats, 0.);
        self.attributes.apply_resistance(&mut stats);
        self.life.armor = stats;
        self.life.passives = self.passives();
        self.life.metadata = next;
        self.life.sent_max_health = Some(self.max_health());
        Ok(())
    }

    fn transfer_metadata(
        &self,
        id: i32,
        registry: &RegistrySnapshot,
        appearance: Appearance,
        next: roster::Metadata,
    ) -> io::Result<Vec<u8>> {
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

#[test]
#[ignore = "requires the Canvas registry and loot snapshots"]
fn death_respawn_sends_full_self_state_and_reseeds_outbound_caches() -> io::Result<()> {
    use crate::attributes::Key;
    use std::io::Cursor;

    mining::tests::with_event_session(PlaySettings::default(), |player, session, _| {
        player.abilities.change_mode(GameMode::Survival, true);
        player.pose = session.world.spawn();
        player.confirmed = Some(player.pose);
        session.refresh(player)?;
        player.attributes.set(Key::Scale, 1.25);
        player.attributes.set(Key::MaxHealth, 32.);
        player.publish_attributes(session)?;
        let cached = player.attribute_packet.clone().unwrap();
        player.life.effects.give(
            Kind::HealthBoost,
            crate::effects::Details {
                duration: 600,
                amplifier: 1,
                ambient: false,
                visible: false,
                icon: true,
            },
        )?;
        player.life.exposure.air = -18;
        player.life.metadata.air = -18;
        player.life.state.health = 0.;
        player.respawn(session)?;

        let transport::Transport::Memory(stream) = session.conn.stream() else {
            unreachable!()
        };
        let mut wire = Connection::new(Cursor::new(stream.get_ref().clone()));
        loop {
            if wire.receive()?.id == 84 {
                break;
            }
        }
        let mut full_attributes = 0;
        let mut full_metadata = 0;
        while (wire.stream().position() as usize) < stream.get_ref().len() {
            let packet = wire.receive()?;
            let mut fields = packet.payload.as_slice();
            match packet.id {
                crate::armor::UPDATE_ATTRIBUTES => {
                    assert_eq!(varint(&mut fields, 5)? as i32, session.slot.id);
                    let n = varint(&mut fields, 5)?;
                    assert_eq!(n, 31);
                    let mut values = std::collections::HashMap::new();
                    for _ in 0..n {
                        let key = varint(&mut fields, 5)?;
                        let base = f64::from_be_bytes(read(&mut fields)?);
                        assert_eq!(varint(&mut fields, 5)?, 0);
                        assert_eq!(values.insert(key, base), None);
                    }
                    assert!(fields.is_empty());
                    for (key, expected) in [
                        (Key::MaxHealth, 32.),
                        (Key::Scale, 1.25),
                        (Key::Armor, 0.),
                        (Key::Gravity, 0.08),
                        (Key::AttackSpeed, 4.),
                    ] {
                        let id = session
                            .registry
                            .id("minecraft:attribute", key.id())
                            .unwrap();
                        assert_eq!(values[&id], expected);
                    }
                    full_attributes += 1;
                }
                101 => {
                    assert_eq!(varint(&mut fields, 5)? as i32, session.slot.id);
                    assert_eq!(&fields[..5], &[0, 0, 0, 1, 1]);
                    fields = &fields[5..];
                    assert_eq!(varint(&mut fields, 5)?, 300);
                    assert_eq!(&fields[fields.len() - 4..], &[20, 19, 0, 0xff]);
                    full_metadata += 1;
                }
                _ => {}
            }
        }
        assert_eq!((full_attributes, full_metadata), (1, 1));
        assert_eq!(player.life.state.health, 32.);
        assert_eq!(player.life.sent_max_health, Some(32.));
        assert_eq!(
            player.life.metadata,
            player.metadata(&session.world.visual_settings())
        );
        assert_eq!(player.attribute_packet.as_deref(), Some(cached.as_ref()));
        let before = stream.get_ref().len();
        player.publish_attributes(session)?;
        let transport::Transport::Memory(stream) = session.conn.stream() else {
            unreachable!()
        };
        assert_eq!(stream.get_ref().len(), before);
        Ok(())
    })
}
