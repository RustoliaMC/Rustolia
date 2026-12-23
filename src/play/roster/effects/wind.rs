//! ServerLevel.explode targets local players at strictly less than 64
//! blocks. Only the hit player receives their impulse inside this packet.
use super::*;
use crate::enchantments::Passives;
use crate::play::roster::splash::Shooter;
use crate::play::world::farming::blast::BlastSource;
use std::sync::atomic::{AtomicU64, Ordering};

pub(super) struct Contact {
    hit: crate::play::WindContact,
    shooter: Option<String>,
    life: Arc<AtomicU64>,
    epoch: u64,
}

impl Receiver {
    pub(in crate::play) fn wind_contacts(
        &self,
    ) -> io::Result<impl Iterator<Item = (crate::play::WindContact, Option<String>)> + use<>> {
        let inbox = self.0.borrow();
        let mut queue = inbox.1.wind_contacts.lock().unwrap();
        Ok(std::mem::take(&mut *queue).into_iter().filter_map(|entry| {
            (entry.epoch == entry.life.load(Ordering::Acquire))
                .then_some((entry.hit, entry.shooter))
        }))
    }
}

pub(super) struct Impact {
    velocity: [f64; 3],
    life: Arc<AtomicU64>,
    epoch: u64,
}

impl Impact {
    pub(super) fn current(&self) -> Option<[f64; 3]> {
        (self.life.load(Ordering::Acquire) == self.epoch).then_some(self.velocity)
    }
}

// Damage must run on the receiving player's connection before choosing
// whether their explosion packet contains an impulse.
pub(in crate::play) struct Blast {
    pub center: [f64; 3],
    pub plugin: Option<crate::play::PluginExplosionSource>,
    pub wind_point: Option<[f64; 3]>,
    pub prior: Option<u32>,
    pub crystal: Option<(i32, [u8; 16], bool)>,
    pub creeper: Option<Arc<crate::play::CreeperSource>>,
    pub fireball: Option<Arc<crate::play::FireballHit>>,
    pub tnt: Option<crate::play::TntSource>,
    pub send_packet: bool,
    pub attacker: Option<Arc<Shooter>>,
    pub damage: f32,
    pub visual: Arc<Packet>,
    pub pushed: Arc<Packet>,
    hit: Impact,
}

impl Blast {
    pub(in crate::play) fn velocity(&self) -> Option<[f64; 3]> {
        self.hit.current()
    }
}

impl Inbox {
    fn send_impulse(&self, packet: impl FnOnce() -> Arc<Packet>, impulse: Impact) {
        let mut queue = self.1.impulses.lock().unwrap();
        if impact_room(&queue, "wind impulses") {
            queue.push(Delivery {
                packet: packet(),
                impulse,
            });
        }
    }

    pub(in crate::play) fn blasts(&self) -> io::Result<Vec<Blast>> {
        let mut pending = self.1.blasts.lock().unwrap();
        Ok(std::mem::take(&mut *pending))
    }
}

fn protection(levels: [u8; 4], legacy: bool) -> f64 {
    if legacy {
        let highest = levels.into_iter().max().unwrap();
        (1. - f64::from(highest) * 0.15).max(0.)
    } else {
        1. - Passives {
            blast_protection: levels,
            ..Default::default()
        }
        .explosion_knockback_resistance()
    }
}

fn packet(
    center: [f64; 3],
    radius: f32,
    count: usize,
    particle: u32,
    sound: u32,
    impulse: Option<[f64; 3]>,
    particles: Option<[u32; 2]>,
) -> Arc<Packet> {
    let mut payload = Vec::with_capacity(64);
    for v in center {
        payload.extend(v.to_be_bytes());
    }
    payload.extend(radius.to_be_bytes());
    payload.extend((count as i32).to_be_bytes());
    payload.push(u8::from(impulse.is_some()));
    if let Some(direction) = impulse {
        for v in direction {
            payload.extend(v.to_be_bytes());
        }
    }
    put_varint(&mut payload, particle as usize);
    put_varint(&mut payload, sound as usize + 1);
    if let Some([poof, smoke]) = particles {
        payload.push(2); // Level.DEFAULT_EXPLOSION_BLOCK_PARTICLES
        for (kind, scale) in [(poof, 0.5f32), (smoke, 1.)] {
            put_varint(&mut payload, kind as usize);
            payload.extend(scale.to_be_bytes());
            payload.extend(1f32.to_be_bytes());
            payload.push(1); // weight
        }
    } else {
        payload.push(0);
    }
    payload.push(1); // audible source
    Arc::new(Packet { id: 36, payload })
}

enum Explosion<'a> {
    Damage(BlastSource<'a>),
    WindCharged,
    WindProjectile(bool),
    Mace { attacker: i32, strength: f64 },
}

impl PlayerEntities {
    pub(in crate::play) fn wind_charged(&self, gust: &world::Gust<'_>, live: &TickWorld) {
        self.explosion(gust, live, Explosion::WindCharged);
    }

    pub(in crate::play) fn mace_wind_burst(
        &self,
        gust: &world::Gust<'_>,
        live: &TickWorld,
        attacker: i32,
        strength: f64,
    ) {
        self.explosion(gust, live, Explosion::Mace { attacker, strength });
    }

    pub(in crate::play) fn wind_contact(
        &self,
        live: &TickWorld,
        id: i32,
        hit: crate::play::WindContact,
    ) {
        let (Some(region), Some(peers)) = (live.owner(hit.pose.chunk()), self.peers.upgrade())
        else {
            return;
        };
        let peers = peers.lock().unwrap();
        let Some(peer) = self.peer(&peers, id) else {
            return;
        };
        if peer.quitting
            || peer.pose.is_none_or(|(_, at)| at != region)
            || !peer.mob_target(id).is_some_and(|p| p.vulnerable)
        {
            return;
        }
        let shooter = self
            .peer(&peers, hit.owner)
            .filter(|p| hit.shooter_mob.is_none() && p.profile.id == hit.shooter)
            .map(|p| p.profile.name.clone());
        let mut queue = peer.effects.1.wind_contacts.lock().unwrap();
        if impact_room(&queue, "wind charge contacts") {
            queue.push(Contact {
                hit,
                shooter,
                life: peer.hit_epoch.clone(),
                epoch: peer.hit_epoch.load(Ordering::Acquire),
            });
        }
    }

    pub(in crate::play) fn wind_projectile(
        &self,
        gust: &world::Gust<'_>,
        live: &TickWorld,
        breeze: bool,
    ) {
        self.explosion(gust, live, Explosion::WindProjectile(breeze));
    }

    pub(in crate::play) fn damaging_blast(
        &self,
        gust: &world::Gust<'_>,
        live: &TickWorld,
        source: BlastSource,
    ) {
        self.explosion(gust, live, Explosion::Damage(source));
    }

    fn explosion(&self, gust: &world::Gust<'_>, live: &TickWorld, explosion: Explosion<'_>) {
        let (source, breeze, mace_attacker, strength) = match explosion {
            Explosion::Damage(source) => (Some(source), None, None, 1.),
            Explosion::WindCharged => (None, None, None, 1.),
            Explosion::WindProjectile(breeze) => (
                None,
                Some(breeze),
                None,
                if breeze { 1. } else { f64::from(1.22f32) },
            ),
            Explosion::Mace { attacker, strength } => (None, None, Some(attacker), strength),
        };
        let [x, _, z] = gust.center;
        let chunk = ChunkPos::new(x.floor() as i32 >> 4, z.floor() as i32 >> 4);
        let (Some(region), Some(peers)) = (live.owner(chunk), self.peers.upgrade()) else {
            return;
        };
        if !live.owns(chunk) {
            return;
        }
        // ServerExplosion.hurtEntities precedes EntityExplodeEvent. Cancelling
        // that event suppresses the visual packet, not the damage or push.
        let send_packet = !matches!(
            source,
            Some(
                BlastSource::Creeper { visual: false, .. }
                    | BlastSource::Tnt { visual: false, .. }
                    | BlastSource::Fireball { visual: false, .. }
                    | BlastSource::Plugin { visual: false, .. }
            )
        );
        let small = gust.radius < 2. || source.is_some_and(BlastSource::keeps_blocks);
        let particle_id = |name| gust.registry.id("minecraft:particle_type", name);
        let (particle, sound, particles) = if source.is_some() {
            let (Some(poof), Some(smoke)) = (
                particle_id("minecraft:poof"),
                particle_id("minecraft:smoke"),
            ) else {
                return;
            };
            (
                if small {
                    "minecraft:explosion"
                } else {
                    "minecraft:explosion_emitter"
                },
                "minecraft:entity.generic.explode",
                Some([poof, smoke]),
            )
        } else {
            (
                if small {
                    "minecraft:gust_emitter_small"
                } else {
                    "minecraft:gust_emitter_large"
                },
                if breeze == Some(false) || mace_attacker.is_some() {
                    "minecraft:entity.wind_charge.wind_burst"
                } else {
                    "minecraft:entity.breeze.wind_burst"
                },
                None,
            )
        };
        let (Some(particle), Some(sound)) = (
            particle_id(particle),
            gust.registry.id("minecraft:sound_event", sound),
        ) else {
            return;
        };
        let burst = |velocity| {
            packet(
                gust.center,
                gust.radius,
                gust.count,
                particle,
                sound,
                velocity,
                particles,
            )
        };
        let visual = burst(None);
        let plugin = source.and_then(BlastSource::plugin_source);
        let mut victims = Vec::new();
        let attacker;
        {
            let peers = peers.lock().unwrap();
            attacker = match source {
                _ if let Some((id, uuid)) = plugin.and_then(|actor| actor.causing) => self.peer(&peers, id)
                    .filter(|peer| peer.profile.id == uuid)
                    .map(|peer| Arc::new(Shooter {
                        id,
                        uuid,
                        name: peer.profile.name.clone(),
                    })),
                Some(BlastSource::Fireball { shot, .. }) if shot.player() => {
                    shot.player_name.as_deref().map(|name| {
                        Arc::new(Shooter {
                            id: shot.owner,
                            uuid: shot.shooter,
                            name: name.to_owned(),
                        })
                    })
                }
                Some(
                    BlastSource::Crystal { attacker: id, .. }
                    | BlastSource::Tnt {
                        source: crate::play::TntSource { player: id, .. },
                        ..
                    },
                ) if id > 0 => self.peer(&peers, id).map(|peer| {
                    Arc::new(Shooter {
                        id,
                        uuid: peer.profile.id,
                        name: peer.profile.name.clone(),
                    })
                }),
                _ => None,
            };
            let mace_source = mace_attacker.and_then(|id| self.peer(&peers, id).map(|p| (id, p)));
            for (&id, peer) in self.iter(&peers) {
                let Some((pose, at)) = peer.pose else {
                    continue;
                };
                if mace_attacker == Some(id)
                    || mace_source.is_some_and(|(sender, source)| {
                        !peer.visibility.sees(sender, &source.visibility)
                    })
                    || (at != region && mace_attacker.is_none())
                    || peer.quitting
                    || peer.kick.get().is_some()
                {
                    continue;
                }
                let distance: f64 = pose
                    .pos
                    .into_iter()
                    .zip(gust.center)
                    .map(|(a, b)| (a - b).powi(2))
                    .sum();
                let diameter = 2. * f64::from(gust.radius);
                if distance >= 4096. && (source.is_none() || distance > diameter.powi(2)) {
                    continue;
                }
                if at != region
                    || plugin.is_some_and(|actor| actor.exclude && actor.id == id && actor.uuid == peer.profile.id)
                    || !peer.mob_active
                    || peer.mode == GameMode::Spectator
                    || (peer.mode == GameMode::Creative && peer.metadata.flying)
                    || distance > diameter.powi(2)
                {
                    if send_packet {
                        peer.effects.send(&visual);
                    }
                    continue;
                }
                let levels = std::array::from_fn(|i| {
                    peer.equipment[i + 2]
                        .as_ref()
                        .map_or(0, |item| item.enchantment("minecraft:blast_protection"))
                });
                victims.push((
                    peer.effects.clone(),
                    peer.hit_epoch.clone(),
                    peer.hit_epoch.load(Ordering::Acquire),
                    pose.pos,
                    peer.metadata.geometry(),
                    peer.metadata.flying,
                    peer.metadata.flags & 0x80 != 0 || peer.metadata.living & 4 != 0,
                    peer.mode,
                    levels,
                    peer.attribute_values.clone(),
                ));
            }
        }
        let fireball = match source {
            Some(BlastSource::Fireball { shot, .. }) => Some(Arc::new(shot.clone())),
            _ => None,
        };
        let tnt = match source {
            Some(BlastSource::Tnt { source, .. }) => Some(source),
            _ => None,
        };
        let creeper = match source {
            Some(BlastSource::Creeper {
                entity,
                uuid,
                pose,
                health,
                powered,
                radius,
                ..
            }) => Some(Arc::new(crate::play::CreeperSource {
                id: entity,
                uuid,
                pose,
                health,
                powered,
                radius,
            })),
            _ => None,
        };
        // Exposure traces can cross chunk edges. Never hold the roster mutex
        // while testing the immutable terrain or waiting for a delivery.
        for (inbox, life, epoch, pos, stance, flying, flight, mode, levels, attributes) in victims {
            let [x, y, z] = pos;
            let eye = [x, y + stance.eye(), z];
            let factor = if !gust.legacy_blast && attributes.has(crate::attributes::Key::Explosion)
            {
                attributes.explosion_multiplier(levels)
            } else {
                protection(levels, gust.legacy_blast)
            };
            if let Some(source) = source {
                let (prior, crystal) = match source {
                    BlastSource::Pillar
                    | BlastSource::Plugin { .. }
                    | BlastSource::Creeper { .. }
                    | BlastSource::Tnt { .. }
                    | BlastSource::Fireball { .. } => (None, None),
                    BlastSource::Block { prior, .. } => (Some(prior), None),
                    BlastSource::Crystal {
                        entity,
                        uuid,
                        showing_base,
                        ..
                    } => (None, Some((entity, uuid, showing_base))),
                };
                let Some((damage, velocity)) = gust.impact(pos, eye, stance.body(pos), factor)
                else {
                    if send_packet {
                        inbox.send(&visual);
                    }
                    continue;
                };
                let velocity = if gust.disable_player_knockback {
                    [0.; 3]
                } else {
                    velocity
                };
                let mut pending = inbox.1.blasts.lock().unwrap();
                if impact_room(&pending, "explosion damage") {
                    pending.push(Blast {
                        center: gust.center,
                        plugin,
                        prior,
                        wind_point: None,
                        crystal,
                        creeper: creeper.clone(),
                        fireball: fireball.clone(),
                        tnt,
                        send_packet,
                        attacker: attacker.clone(),
                        damage: if mode == GameMode::Creative {
                            0.
                        } else {
                            damage
                        },
                        visual: visual.clone(),
                        pushed: burst(Some(velocity)),
                        hit: Impact {
                            velocity,
                            life,
                            epoch,
                        },
                    });
                }
                continue;
            }
            let velocity = if flying || gust.disable_player_knockback {
                Some([0.; 3])
            } else {
                gust.scaled_impulse(pos, eye, stance.body(pos), factor * strength)
            };
            let Some(velocity) = velocity else {
                inbox.send(&visual);
                continue;
            };
            if breeze.is_some() || mace_attacker.is_some() || flight {
                // Apply to the connection's current motion. Only a player
                // wind charge grants fall grace from the feet at impact.
                let mut pending = inbox.1.blasts.lock().unwrap();
                if impact_room(&pending, "explosion motion") {
                    pending.push(Blast {
                        center: gust.center,
                        plugin: None,
                        prior: None,
                        wind_point: (breeze == Some(false)).then_some(pos),
                        crystal: None,
                        creeper: None,
                        fireball: None,
                        tnt: None,
                        send_packet: true,
                        attacker: None,
                        damage: 0.,
                        visual: visual.clone(),
                        pushed: burst(Some(velocity)),
                        hit: Impact {
                            velocity,
                            life,
                            epoch,
                        },
                    });
                }
                continue;
            }
            inbox.send_impulse(
                || burst(Some(velocity)),
                Impact {
                    velocity,
                    life,
                    epoch,
                },
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wind_burst_matches_protocol_777() {
        // ClientboundExplodePacket encoded by the pinned GameProtocols codec.
        for (velocity, motion) in [
            (None, "00"),
            (
                Some([-0.5, 1.125, 0.25]),
                "01bfe00000000000003ff20000000000003fd0000000000000",
            ),
            (
                Some([0.; 3]),
                "01000000000000000000000000000000000000000000000000",
            ),
        ] {
            let event = packet([1.25, 65., -3.], 3.5, 37, 33, 210, velocity, None);
            let expected = format!(
                "243ff40000000000004050400000000000c0080000000000004060000000000025{motion}21d3010001"
            );
            let mut encoded = vec![event.id as u8];
            encoded.extend_from_slice(&event.payload);
            assert_eq!(
                encoded,
                (0..expected.len())
                    .step_by(2)
                    .map(|i| u8::from_str_radix(&expected[i..i + 2], 16).unwrap())
                    .collect::<Vec<_>>()
            );
        }
    }

    #[test]
    fn anchor_explosion_keeps_default_block_particles_even_at_zero_count() {
        let event = packet([0.; 3], 5., 0, 19, 210, None, Some([58, 63]));
        assert_eq!(
            &event.payload[32..],
            &[
                0, 19, 211, 1, 2, 58, 63, 0, 0, 0, 63, 128, 0, 0, 1, 63, 63, 128, 0, 0, 63, 128, 0,
                0, 1, 1
            ]
        );
    }

    #[test]
    fn wind_impulse_burst_keeps_queued_impulses_in_order_at_capacity() -> io::Result<()> {
        let inbox = Inbox::default();
        let life = Arc::new(AtomicU64::new(0));
        let cosmetic = Arc::new(Packet {
            id: 47,
            payload: vec![],
        });
        let visual = Arc::new(Packet {
            id: 36,
            payload: vec![],
        });
        for i in 0..IMPACT_CAPACITY * 2 {
            inbox.send(&cosmetic);
            inbox.send_impulse(
                || visual.clone(),
                Impact {
                    velocity: [i as f64, 0., 0.],
                    life: life.clone(),
                    epoch: 0,
                },
            );
        }
        assert_eq!(inbox.0.lock().unwrap().len(), CAPACITY);
        assert_eq!(inbox.1.impulses.lock().unwrap().len(), IMPACT_CAPACITY);
        let receiver = Receiver(RefCell::new(Arc::new(inbox)));
        assert!(
            receiver
                .deliveries(false)?
                .filter_map(|(_, velocity)| velocity.map(|v| v[0] as usize))
                .eq(0..IMPACT_CAPACITY)
        );
        assert!(receiver.deliveries(false)?.next().is_none());
        Ok(())
    }

    #[test]
    fn wind_resistance_and_life_boundary() {
        assert_eq!(protection([0; 4], false), 1.);
        assert_eq!(protection([4, 4, 0, 0], false), 0.);
        assert_eq!(protection([4, 4, 0, 0], true), 0.4);
        let life = Arc::new(AtomicU64::new(9));
        let inbox = Inbox::default();
        let velocity = [0.25, 0.125, 0.];
        inbox.1.impulses.lock().unwrap().push(Delivery {
            packet: packet([0.; 3], 4., 0, 33, 210, Some(velocity), None),
            impulse: Impact {
                velocity,
                life: life.clone(),
                epoch: 9,
            },
        });
        assert!(inbox.drain(true).unwrap().is_empty());
        life.fetch_add(1, Ordering::Release);
        assert!(inbox.drain(false).unwrap().is_empty());
    }
}
