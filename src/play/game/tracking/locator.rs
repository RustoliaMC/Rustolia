//! Canvas RegionizedWaypointManager connections. Use the same published
//! owner snapshots as entity tracking, including peers outside the view.
use super::*;
use crate::play::roster::Peer;
use crate::protocol::waypoint::{self, Location, WAYPOINT};
use crate::random::{RandomSource, XoroshiroRandomSource};
use time::teams::Teams;

pub(super) struct Waypoint {
    location: Location,
    observed: [f64; 3],
    revision: u64,
}

pub(super) struct Receiver {
    pose: Pose,
    range: f64,
    spectator: bool,
    moved: bool,
    teams: Arc<Teams>,
    previous: Option<Arc<Teams>>,
    scale: f64,
    random: XoroshiroRandomSource,
}

impl Tracker {
    pub(in crate::play::game) fn sync_mob_waypoints(
        &mut self,
        conn: &mut Socket,
        world: &World,
        riding: Option<i32>,
    ) -> io::Result<()> {
        let mut retired = std::mem::take(&mut self.mob_waypoints);
        if let Some(receiver) = &mut self.receiver {
            for source in world.mob_waypoints(false).iter() {
                if (!receiver.spectator && riding == Some(source.id))
                    || !world
                        .live
                        .chunk_state(source.pose.chunk())
                        .is_some_and(|s| s.status == crate::ticket::FullChunkStatus::EntityTicking)
                {
                    continue;
                }
                let mut previous = retired.remove(&source.uuid);
                let pose = Pose {
                    pos: source.pose.pos,
                    grounded: source.pose.grounded,
                    rotation: source.pose.rotation,
                };
                let holder = crate::play::operators::format_uuid(source.uuid);
                sync_source(
                    conn,
                    receiver,
                    &mut previous,
                    source.uuid,
                    &holder,
                    pose,
                    &source.icon,
                    source.range,
                )?;
                if let Some(previous) = previous {
                    self.mob_waypoints.insert(source.uuid, previous);
                }
            }
        }
        for id in retired.into_keys() {
            disconnect(conn, id)?;
        }
        Ok(())
    }

    pub(in crate::play::game) fn set_locator(
        &mut self,
        player: &Player,
        time: &time::Time,
        settings: &PlaySettings,
        enabled: bool,
        id: i32,
    ) {
        let range = player.command_value(crate::attributes::Key::Receive, 6.0e7);
        if settings.disable_locator_bar_in_all_worlds || !enabled || range <= 0. {
            self.receiver = None;
            return;
        }
        let pose = player.pose;
        let spectator = player.abilities.mode == GameMode::Spectator;
        let teams = time.teams();
        if let Some(receiver) = &mut self.receiver {
            receiver.moved = receiver.pose.pos != pose.pos
                || receiver.spectator != spectator
                || receiver.range != range;
            receiver.range = range;
            receiver.pose = pose;
            receiver.spectator = spectator;
            receiver.previous = (!Arc::ptr_eq(&receiver.teams, &teams))
                .then(|| std::mem::replace(&mut receiver.teams, teams));
        } else {
            self.receiver = Some(Receiver {
                pose,
                range,
                spectator,
                moved: true,
                teams,
                previous: None,
                scale: settings.waypoint_update_scale,
                // Receivers sample independently. Never advance another
                // region owner's entity RNG from a connection worker.
                random: XoroshiroRandomSource::new(i64::from(id)),
            });
        }
    }
}

fn transmitting(metadata: Metadata, helmet: Option<&str>) -> bool {
    metadata.stance != Stance::Crouching
        && metadata.flags & 0x20 == 0 // invisibility
        && !matches!(
            helmet,
            Some(
                "minecraft:carved_pumpkin"
                    | "minecraft:skeleton_skull"
                    | "minecraft:wither_skeleton_skull"
                    | "minecraft:player_head"
                    | "minecraft:zombie_head"
                    | "minecraft:creeper_head"
                    | "minecraft:dragon_head"
                    | "minecraft:piglin_head"
            )
        )
}

impl Peer {
    pub(in crate::play) fn transmits(&self) -> bool {
        self.attribute_values.transmit_range() > 0.
            && transmitting(
                self.metadata,
                self.equipment[5].as_ref().map(|item| item.id.as_str()),
            )
    }
}

fn color(index: u8) -> i32 {
    // Waypoint.Icon.cloneAndAssignStyle lifts black to a visible gray.
    if index == 0 {
        -13619152
    } else {
        beds::announce::RGB[index as usize] as i32
    }
}

pub(super) fn disconnect(conn: &mut Socket, id: [u8; 16]) -> io::Result<()> {
    conn.send(WAYPOINT, &waypoint::remove(id))
}

/// A broken connection is replaced with TRACK, without an intervening
/// UNTRACK. Canvas compares against the last sent position, including the
/// last sent chunk when it tests which chunks the receiver can now see.
fn location(
    source: Pose,
    receiver: Pose,
    far: bool,
    previous: Option<Location>,
) -> (Location, bool) {
    let center = receiver.chunk();
    let chunk = source.chunk();
    let block = source.pos.map(|v| v.floor() as i32);
    let azimuth = || {
        Location::Azimuth(waypoint::angle(
            receiver.pos[0] - source.pos[0],
            receiver.pos[2] - source.pos[2],
        ))
    };
    match previous {
        Some(Location::Block([x, y, z]))
            if x.abs_diff(block[0]) + y.abs_diff(block[1]) + z.abs_diff(block[2]) <= 1 =>
        {
            return (Location::Block(block), false);
        }
        Some(Location::Chunk([x, z]))
            if x.abs_diff(chunk.x).max(z.abs_diff(chunk.z)) <= 1
                && !world::visible(center, ChunkPos::new(x, z)) =>
        {
            return (Location::Chunk([chunk.x, chunk.z]), false);
        }
        Some(Location::Azimuth(_)) if far && !world::visible(center, chunk) => {
            return (azimuth(), false);
        }
        _ => {}
    }
    let next = if far {
        azimuth()
    } else if world::visible(center, chunk) {
        Location::Block(block)
    } else {
        Location::Chunk([chunk.x, chunk.z])
    };
    (next, true)
}

pub(super) fn sync(
    conn: &mut Socket,
    receiver: Option<&mut Receiver>,
    last: &mut Option<Waypoint>,
    peer: &Peer,
    pose: Pose,
) -> io::Result<()> {
    let id = peer.profile.id;
    let receiver =
        receiver.filter(|r| (r.spectator || peer.mode != GameMode::Spectator) && peer.transmits());
    let Some(receiver) = receiver else {
        if last.take().is_some() {
            disconnect(conn, id)?;
        }
        return Ok(());
    };
    sync_source(
        conn,
        receiver,
        last,
        id,
        &peer.profile.name,
        pose,
        &peer.waypoint,
        peer.attribute_values.transmit_range(),
    )
}

#[allow(clippy::too_many_arguments)]
fn sync_source(
    conn: &mut Socket,
    receiver: &mut Receiver,
    last: &mut Option<Waypoint>,
    id: [u8; 16],
    name: &str,
    pose: Pose,
    icon: &waypoint::Icon,
    transmission: f64,
) -> io::Result<()> {
    if last
        .as_ref()
        .is_some_and(|old| old.revision != icon.revision)
    {
        disconnect(conn, id)?;
        *last = None;
    }
    let remake = receiver
        .previous
        .as_ref()
        .is_some_and(|old| old.by_member(name) != receiver.teams.by_member(name));
    let range = receiver.range.min(transmission);
    let [dx, dy, dz] = std::array::from_fn(|i| (receiver.pose.pos[i] - pose.pos[i]) as f32);
    let distance = (dx * dx + dy * dy + dz * dz).sqrt();
    if range <= 0. || !receiver.spectator && f64::from(distance) >= range {
        if last.take().is_some() {
            disconnect(conn, id)?;
        }
        return Ok(());
    }
    if !remake && !receiver.moved && last.as_ref().is_some_and(|w| w.observed == pose.pos) {
        return Ok(());
    }
    let far = distance > 332.0;
    let previous = if let Some(old) = last.as_mut().filter(|_| !remake) {
        old.observed = pose.pos;
        // Only a distant source's movement is sampled. Do not re-roll a
        // missed update on each idle poll, or throttle receiver movement.
        if far && !receiver.moved {
            let scaled = f64::from(distance) / receiver.scale;
            if receiver.random.next_double() >= 1.0 / (1.0 + scaled * scaled) {
                return Ok(());
            }
        }
        Some(old.location)
    } else {
        None
    };
    let (next, track) = location(pose, receiver.pose, far, previous);
    if track || previous.is_some_and(|old| old.should_update(next)) {
        let rgb = receiver
            .teams
            .by_member(name)
            .and_then(|team| team.color)
            .map(color);
        conn.send(
            WAYPOINT,
            &waypoint::styled(track, id, icon.style(), icon.color.or(rgb), next),
        )?;
        *last = Some(Waypoint {
            location: next,
            observed: pose.pos,
            revision: icon.revision,
        });
    }
    Ok(())
}

#[test]
fn waypoint_transmit_range_hides_crouch_invisibility_and_headgear() {
    let mut metadata = Metadata::default();
    assert!(transmitting(metadata, Some("minecraft:diamond_helmet")));
    assert!(!transmitting(metadata, Some("minecraft:carved_pumpkin")));
    assert!(!transmitting(metadata, Some("minecraft:player_head")));
    metadata.flags = 0x20;
    assert!(!transmitting(metadata, None));
    metadata.flags = 0;
    metadata.stance = Stance::Crouching;
    assert!(!transmitting(metadata, None));
    assert_eq!(color(0), -13619152);
    assert_eq!(color(12), 0xff5555);
}

#[test]
fn waypoint_connections_move_one_cell_before_replacement() {
    let receiver = Pose::default();
    let select = |x: f64, previous| {
        let mut source = receiver;
        source.pos[0] = x;
        location(source, receiver, x - receiver.pos[0] > 332., previous)
    };
    let block = Location::Block([40, 64, 40]);
    assert_eq!(select(40.5, None), (block, true));
    assert_eq!(
        select(41., Some(block)),
        (Location::Block([41, 64, 40]), false)
    );
    assert_eq!(
        select(43., Some(block)),
        (Location::Block([43, 64, 40]), true)
    );
    let chunk = Location::Chunk([5, 2]);
    assert_eq!(select(80., Some(block)), (chunk, true));
    assert_eq!(select(96., Some(chunk)), (Location::Chunk([6, 2]), false));
    assert_eq!(select(372.5, None), (Location::Chunk([23, 2]), true));
    let (azimuth, track) = select(373., Some(chunk));
    assert!(matches!(azimuth, Location::Azimuth(_)) && track);
    assert_eq!(select(40.5, Some(azimuth)), (block, true));
}
