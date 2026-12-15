use super::*;

impl EffectParticles {
    pub(super) fn of(player: &Player) -> Self {
        let effects = &player.life.effects;
        if player.abilities.mode == GameMode::Spectator || effects.is_empty() {
            // ServerPlayer and LivingEntity remove only the particle list.
            return Self {
                all_ambient: player.life.metadata.particles.all_ambient,
                ..Self::default()
            };
        }
        let mut next = Self {
            all_ambient: true,
            ..Self::default()
        };
        for (i, effect) in effects.iter().filter(|e| e.current().visible).enumerate() {
            let ambient = effect.current().ambient;
            next.kinds[i] = Some(effect.kind);
            next.ambient_mask |= u64::from(ambient) << i;
            next.all_ambient &= ambient;
        }
        next
    }

    pub(in crate::play::game) fn write_list(
        self,
        data: &mut Vec<u8>,
        registry: &RegistrySnapshot,
    ) -> io::Result<()> {
        data.extend([10, 17]); // DATA_EFFECT_PARTICLES, PARTICLES
        let count = self.kinds.iter().take_while(|kind| kind.is_some()).count();
        put_varint(data, count);
        for (i, kind) in self.kinds.into_iter().flatten().enumerate() {
            transfer::particle(data, registry, kind, self.ambient_mask & (1 << i) != 0)?;
        }
        Ok(())
    }

    pub(super) fn append(
        self,
        data: &mut Vec<u8>,
        previous: Self,
        registry: &RegistrySnapshot,
    ) -> io::Result<()> {
        if self.kinds != previous.kinds || self.ambient_mask != previous.ambient_mask {
            self.write_list(data, registry)?;
        }
        if self.all_ambient != previous.all_ambient {
            data.extend([11, 8, u8::from(self.all_ambient)]);
        }
        Ok(())
    }
}

#[test]
#[ignore = "requires a vanilla registry snapshot"]
fn observer_sees_only_visible_particles_and_clears_them_in_spectator() -> io::Result<()> {
    let registry = RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?;
    let mut player = Player::default();
    let effect = |kind: Kind, visible| crate::brewing::Effect {
        effect: kind.name().into(),
        duration: 60,
        amplifier: 0,
        ambient: visible,
        visible,
        icon: true,
        instant: false,
    };
    player
        .life
        .effects
        .drink(&[effect(Kind::Speed, true), effect(Kind::Invisibility, false)])?;
    let visuals = Visuals::default();
    let initial = Metadata::default();
    let paired = player.metadata(&visuals);
    let mut expected = vec![5, 0, 0, 32, 10, 17, 1];
    let particle = registry
        .id("minecraft:particle_type", "minecraft:entity_effect")
        .unwrap();
    put_varint(&mut expected, particle as usize);
    expected.extend((3402751u32 | 38 << 24).to_be_bytes());
    expected.extend([11, 8, 1, 0xff]);
    assert_eq!(initial.delta(5, paired, Some(&registry))?, expected);
    assert_eq!(initial.delta(5, paired, None)?, [5, 0, 0, 32, 0xff]);
    player.life.metadata = paired;
    player.abilities.mode = GameMode::Spectator;
    let hidden = player.metadata(&visuals);
    assert_eq!(
        paired.delta(5, hidden, Some(&registry))?,
        [5, 10, 17, 0, 0xff]
    );
    player.life.effects.clear();
    player.abilities.mode = GameMode::Survival;
    let removed = player.metadata(&visuals);
    assert_eq!(
        hidden.delta(5, removed, Some(&registry))?,
        [5, 0, 0, 0, 0xff]
    );
    Ok(())
}
