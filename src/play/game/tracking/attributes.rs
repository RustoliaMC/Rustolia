use super::*;

impl EffectAttributes {
    pub(super) fn of(player: &Player) -> Self {
        let effects = &player.life.effects;
        Self {
            living: crate::effects::LivingModifiers::of(
                effects,
                player.abilities.walk_speed,
                player.motion.sprint,
                player.soul_speed(),
            ),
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
