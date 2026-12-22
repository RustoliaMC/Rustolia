use super::*;

impl EffectAttributes {
    pub(super) fn of(player: &Player) -> Self {
        let effects = &player.life.effects;
        Self {
            living: player.living_modifiers(),
            attack: effects.attack_speed(),
            luck: effects.luck_modifiers(),
            health_boost: effects.level(Kind::HealthBoost),
        }
    }

    // ServerEntity sends dirty attributes after metadata. An observer needs
    // the modifier set even when the effect's particles are hidden.
    pub(super) fn delta(
        self,
        previous: Self,
        id: i32,
        registry: &RegistrySnapshot,
        legacy: bool,
        hands: [Option<&Item>; 2],
    ) -> io::Result<Option<Vec<u8>>> {
        let held = |index: usize| hands[index].and_then(|item| attack::held_speed(&item.id));
        let attack = self.attack != previous.attack
            || (!legacy && self.attack != Default::default() && held(0) != held(1));
        let luck = self.luck != previous.luck;
        let health = self.health_boost != previous.health_boost;
        let living = self.living.changes(previous.living);
        let count = u8::from(attack)
            + u8::from(luck)
            + u8::from(health)
            + living.iter().flatten().count() as u8;
        if count == 0 {
            return Ok(None);
        }
        let mut body = crate::drops::wire::header(id);
        body.push(count);
        for changed in living.into_iter().flatten() {
            self.living.write(&mut body, changed, registry)?;
        }
        if attack {
            self.attack.write(&mut body, registry, held(1), legacy)?;
        }
        if luck {
            self.luck.write(&mut body, registry)?;
        }
        if health {
            crate::effects::write_max_health(&mut body, registry, 20., self.health_boost)?;
        }
        Ok(Some(body))
    }
}

#[test]
#[ignore = "requires a vanilla registry snapshot"]
fn observer_syncs_hidden_modifiers_and_their_removal() -> io::Result<()> {
    use crate::effects::Details;
    let registry = RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?;
    let mut player = Player::default();
    let mut last = EffectAttributes::default();
    let mut check = |player: &Player, kind| -> io::Result<()> {
        let current = EffectAttributes::of(player);
        let delta = current.delta(last, 211, &registry, false, [None; 2])?;
        assert!(delta.is_some());
        assert_eq!(
            delta,
            player
                .life
                .effects
                .attribute_packet(kind, 211, &registry, 0.1, false)?
        );
        assert_eq!(
            current.delta(current, 211, &registry, false, [None; 2])?,
            None
        );
        last = current;
        Ok(())
    };
    let kinds = [
        Kind::Speed,
        Kind::Slowness,
        Kind::JumpBoost,
        Kind::Absorption,
        Kind::Haste,
        Kind::MiningFatigue,
        Kind::Luck,
        Kind::Unluck,
        Kind::HealthBoost,
    ];
    for kind in kinds {
        assert!(
            player
                .life
                .effects
                .give(
                    kind,
                    Details {
                        duration: -1,
                        amplifier: 2,
                        ambient: false,
                        visible: false,
                        icon: false,
                    }
                )?
                .is_some()
        );
        check(&player, kind)?;
    }
    for kind in kinds {
        assert!(player.life.effects.remove(kind).is_some());
        check(&player, kind)?;
    }
    Ok(())
}

#[test]
fn frost_dirty_speed_includes_sprint_and_command_base() {
    use crate::attributes::Key;
    let mut player = Player::default();
    let previous = EffectAttributes::of(&player);
    player.life.frost = -0.025;
    let frozen = EffectAttributes::of(&player);
    assert_eq!(
        frozen.living.changes(previous.living),
        [Some(Kind::Speed), None, None]
    );
    assert_eq!(frozen.living.changes(frozen.living), [None; 3]);
    player.motion.sprint = true;
    let sprinting = EffectAttributes::of(&player);
    assert_eq!(
        sprinting.living.changes(frozen.living)[0],
        Some(Kind::Speed)
    );
    player.attributes.set(Key::MovementSpeed, 0.2);
    let speed = player.command_value(Key::MovementSpeed, 0.);
    assert_eq!(
        speed,
        (0.2 - f64::from(0.025f32)) * (1. + f64::from(0.3f32))
    );
    player.life.frost = 0.;
    assert_eq!(
        EffectAttributes::of(&player)
            .living
            .changes(sprinting.living)[0],
        Some(Kind::Speed)
    );
}

#[test]
#[ignore = "requires the Canvas registry and loot snapshots"]
fn frozen_speed_reaches_owner_and_observer_through_thaw_and_support_changes() -> io::Result<()> {
    use crate::attributes::Key;
    use std::io::Cursor;
    mining::tests::with_event_session(Default::default(), |player, session, _| {
        player.abilities = PlayerAbilities::new(GameMode::Survival);
        player.pose.pos = [40.5, 70., 40.5];
        player.pose.grounded = true;
        let mut previous = EffectAttributes::of(player);
        let mut packets = Vec::new();
        for (ticks, support, expected) in [
            (70, "stone", -0.025f32),
            (150, "stone", -0.05),
            (70, "stone", -0.025),
            (70, "air", 0.),
            (70, "stone", -0.025),
            (0, "stone", 0.),
        ] {
            session.world.set_block(
                &session.view,
                [40, 69, 40],
                BlockState::new(format!("minecraft:{support}")),
            )?;
            player.life.exposure.frozen = ticks;
            player.update_frost(session)?;
            player.update_frost(session)?;
            let speed = player.native_attribute(Key::MovementSpeed, Default::default(), false);
            assert_eq!(
                player
                    .attributes
                    .amount(Key::MovementSpeed, &speed, "minecraft:powder_snow"),
                (expected != 0.).then_some(f64::from(expected))
            );
            let current = EffectAttributes::of(player);
            let delta = current
                .delta(
                    previous,
                    session.slot.id,
                    session.registry,
                    false,
                    [None; 2],
                )?
                .unwrap();
            let mut body = crate::drops::wire::header(session.slot.id);
            body.push(1);
            put_varint(
                &mut body,
                session
                    .registry
                    .id("minecraft:attribute", "minecraft:movement_speed")
                    .unwrap() as usize,
            );
            body.extend(f64::from(player.abilities.walk_speed).to_be_bytes());
            body.push(u8::from(expected != 0.));
            if expected != 0. {
                put_string(&mut body, "minecraft:powder_snow");
                body.extend(f64::from(expected).to_be_bytes());
                body.push(0);
            }
            assert_eq!(delta, body);
            packets.push(body);
            previous = current;
        }
        session.conn.flush_packets()?;
        let transport::Transport::Memory(stream) = session.conn.stream() else {
            unreachable!()
        };
        let mut client = Connection::new(Cursor::new(stream.get_ref().clone()));
        for expected in packets {
            let packet = client.receive()?;
            assert_eq!(packet.id, crate::armor::UPDATE_ATTRIBUTES);
            assert_eq!(packet.payload, expected);
        }
        assert_eq!(client.stream().position(), stream.position());
        Ok(())
    })
}
