use super::*;
use crate::consumption::chorus::LEVEL_EVENT;
use crate::protocol::pack_position;

pub(super) fn impact(
    shot: &Thrown,
    brewing: Option<&Brewing>,
    viewer: [f64; 3],
    send: &mut impl FnMut(u32, &[u8]) -> io::Result<()>,
) -> io::Result<()> {
    if !shot.show_effect {
        return Ok(());
    }
    // ServerLevel.levelEvent broadcasts from the integer corner, including Y.
    let pos = shot.pose.pos.map(|v| v.floor() as i32);
    let distance_sq = viewer
        .into_iter()
        .zip(pos)
        .map(|(v, p)| (v - f64::from(p)).powi(2))
        .sum::<f64>();
    if distance_sq >= 64. * 64. {
        return Ok(());
    }
    // ThrownExperienceBottle always uses the water color (-13083194),
    // regardless of XP awarded. Never read potion effects from that item.
    let bottle = if shot.kind == ThrownKind::Experience {
        None
    } else {
        crate::consumption::drink::Bottle::from_item(&shot.item)
    };
    let effects = bottle
        .as_ref()
        .and_then(|b| b.raw_effects(brewing))
        .unwrap_or_default();
    let color = bottle
        .and_then(|b| b.color.map(|c| c as u32))
        .or_else(|| crate::effects::potion_color(&effects))
        .unwrap_or(0xff385dc6);
    let (particles, sound): (i32, i32) = if effects.iter().any(|effect| effect.instant) {
        (2007, 1054)
    } else {
        (2002, 1053)
    };
    let mut packet = [0; 17];
    packet[4..12].copy_from_slice(&pack_position(pos).to_be_bytes());
    for (event, data) in [(particles, color), (sound, 0)] {
        packet[..4].copy_from_slice(&event.to_be_bytes());
        packet[12..16].copy_from_slice(&data.to_be_bytes());
        send(LEVEL_EVENT, &packet)?;
    }
    Ok(())
}

#[test]
#[ignore = "requires vanilla registry and brewing snapshots"]
fn splash_level_events_use_block_radius_once_even_without_pairing() -> io::Result<()> {
    let registry = RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?;
    let brewing = Brewing::load(crate::brewing::VANILLA_BREWING, &registry)?;
    let mut rng = crate::random::XoroshiroRandomSource::new(19);
    let pose = EntityPose::default();
    use ThrownKind::{Experience, Splash};
    let water = (2002_i32, 1053_i32, 0xff385dc6_u32);
    for (kind, potion, show, (particles, sound, color)) in [
        (Splash, None, true, water),
        (Splash, Some("water"), true, water),
        (Splash, Some("swiftness"), true, (2002, 1053, 0xff33ebff)),
        (
            Splash,
            Some("healing"),
            true,
            (2007, 1054, 0xff000000 | 16262179),
        ),
        (Experience, None, true, water),
        (Experience, None, false, water),
    ] {
        let mut item = Item::new(kind.id(), 1)?;
        if let Some(name) = potion {
            item.set_potion(name, &registry)?;
        }
        let mut shot = Thrown::launch(42, 300, item, pose, 1.62, &mut rng)?;
        shot.show_effect = show;
        shot.hit = Some(crate::thrown::Hit::Block([0, 1, 1], 2));
        shot.pose.pos = [-0.25, 1.5, 1.0];
        let expected = |event: i32, data: u32| {
            let mut body = event.to_be_bytes().to_vec();
            body.extend(pack_position([-1, 1, 1]).to_be_bytes());
            body.extend(data.to_be_bytes());
            body.push(0);
            (47_u32, body)
        };
        let hits = [expected(particles, color), expected(sound, 0)];
        for position in [[0., 1., 1.], [48., 1., 1.], [-1., 65., 1.]] {
            let mut tracker = Tracker::new(
                false,
                false,
                crate::config::TrackingRange {
                    horizontal: 100,
                    vertical: None,
                },
            );
            let center = EntityPose {
                pos: position,
                ..pose
            }
            .chunk();
            let mut packets = Vec::new();
            let terminal = std::slice::from_ref(&shot);
            let empty: &[Thrown] = &[];
            for shots in [empty, terminal, terminal, empty] {
                tracker.sample(
                    &registry,
                    kind.is_potion().then_some(&brewing),
                    center,
                    (301, position),
                    shots,
                    |_| false,
                    |kind, data| {
                        packets.push((kind, data.to_vec()));
                        Ok(())
                    },
                )?;
            }
            if position[0] == 48. {
                if show {
                    assert_eq!(packets, hits);
                } else {
                    assert!(packets.is_empty());
                }
            } else if !show || position[1] == 65. {
                // Suppression or the 64-block cutoff only skips the level events.
                assert_eq!(
                    packets.iter().map(|p| p.0).collect::<Vec<_>>(),
                    [0, 1, 101, 0, 35, 78]
                );
            } else {
                assert_eq!(
                    packets.iter().map(|p| p.0).collect::<Vec<_>>(),
                    [0, 1, 101, 0, 35, 47, 47, 78]
                );
                assert_eq!(&packets[5..7], &hits);
            }
        }
    }
    Ok(())
}
