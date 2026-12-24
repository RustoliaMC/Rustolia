//! CraftEntity.teleportAsync. A plugin must be able to request a move on
//! its own player from the owning tick, without waiting on the connection.
use super::{Player, Request, Session, io, mpsc};
use crate::play::{PlayerLocation, TeleportCause};

pub(in crate::play) struct Teleport {
    to: String,
    location: PlayerLocation,
    cause: TeleportCause,
    completion: Option<Box<dyn FnOnce(bool) + Send>>,
}

impl Teleport {
    pub(in crate::play) fn enqueue(
        sender: &mpsc::SyncSender<Request>,
        to: String,
        location: PlayerLocation,
        cause: TeleportCause,
        completion: Box<dyn FnOnce(bool) + Send>,
    ) -> bool {
        let request = Self {
            to,
            location,
            cause,
            completion: Some(completion),
        };
        match sender.try_send(Request::Teleport(request)) {
            Ok(()) => true,
            Err(
                mpsc::TrySendError::Full(Request::Teleport(mut request))
                | mpsc::TrySendError::Disconnected(Request::Teleport(mut request)),
            ) => {
                // The launcher still owns the future when enqueue fails.
                drop(request.completion.take());
                false
            }
            Err(_) => unreachable!(),
        }
    }

    pub(super) fn apply(
        mut self,
        player: &mut Player,
        session: &mut Session<'_>,
    ) -> io::Result<()> {
        let origin_world = session.world;
        let origin = origin_world.dimension();
        let origin_chunk = player.pose.chunk();
        let from = player.pose.into();
        let cause = self.cause;
        let accepted = player.confirmed.is_some()
            && !player.waiting
            && !player.dead()
            && player.sleeping_pos().is_none()
            && player.ride.is_none()
            && player.controlled_teleport_to_key(session, &self.to, self.location, cause)?;
        let same_chunk = accepted
            && matches!(cause, TeleportCause::Api(_))
            && std::ptr::eq(origin_world, session.world)
            && origin_chunk == player.pose.chunk();
        if accepted {
            session.recenter(player.pose.chunk())?;
            session.publish(player);
        }
        if same_chunk {
            player.post_teleport(session, origin, from, player.pose.into(), cause)?;
        }
        session.slot.on_owner(&session.world.live, move || {
            if let Some(complete) = self.completion.take() {
                complete(accepted);
            }
        })?;
        if accepted && !same_chunk {
            player.post_teleport(session, origin, from, player.pose.into(), cause)?;
        }
        Ok(())
    }
}

impl Drop for Teleport {
    fn drop(&mut self) {
        // Covers a closed mailbox, a failing connection and a retired owner.
        if let Some(complete) = self.completion.take() {
            complete(false);
        }
    }
}

#[test]
#[ignore = "requires vanilla registry snapshot"]
fn same_chunk_api_teleport_posts_before_completion_after_redirection() -> io::Result<()> {
    use crate::play::game::{
        Connection, ControlReply, PlaySettings, PlayerControl, Profile, RegistrySnapshot, Roster,
        World, time, transport,
    };
    use std::sync::Arc;

    let root = tempfile::tempdir()?;
    let registry = RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?;
    let (world, executor) = World::configured(root.path(), &PlaySettings::default())?;
    let time = time::Time::start(root.path(), &registry, &world, None)?;
    let roster = Roster::default();
    let entities = roster.entities();
    let dimension = world.dimension();
    let start = world.spawn();
    let chunk = start.chunk();
    let mut requested = PlayerLocation::from(start);
    requested.pos[0] += 32.;
    let mut accepted = PlayerLocation::from(start);
    accepted.pos[0] += 1.;
    accepted.rotation = [35., 12.];
    let cause = TeleportCause::Api(1);
    let live = world.live.clone();
    let (send, order) = mpsc::channel();
    let settings = PlaySettings {
        controls: Some(Arc::new({
            let send = send.clone();
            let live = live.clone();
            move |id, event| {
                assert!(live.owns(chunk));
                match event {
                    PlayerControl::Teleport {
                        from,
                        to,
                        cause: reason,
                    } => {
                        assert_eq!((from, to, reason), (start.into(), requested, cause));
                        send.send("teleport").unwrap();
                        ControlReply {
                            destination: Some(accepted),
                            ..Default::default()
                        }
                    }
                    PlayerControl::PostTeleport {
                        to,
                        origin,
                        cause: reason,
                        ..
                    } => {
                        assert_eq!((to, origin, reason), (accepted, dimension, cause));
                        assert_eq!(entities.state(id).unwrap().location, accepted);
                        send.send("post").unwrap();
                        ControlReply::default()
                    }
                    _ => ControlReply::default(),
                }
            }
        })),
        ..Default::default()
    };
    let profile = Profile {
        name: "Traveler".into(),
        id: [7; 16],
        properties: Vec::new(),
    };
    let slot = roster.reserve(&world, &profile)?.unwrap();
    let (view, _) = world.watch(chunk)?;
    let (mut player, _) = Player::load(&world, &profile, &settings, &registry)?;
    player.waiting = false;
    player.confirmed = Some(start);
    let mut conn = Connection::new(transport::Transport::Memory(std::io::Cursor::default()));
    let mut session = Session::new(&mut conn, &registry, &world, &slot, &time, &settings, view);
    session.refresh(&player)?;

    let (mailbox, requests) = mpsc::sync_channel(1);
    assert!(Teleport::enqueue(
        &mailbox,
        dimension.id().to_owned(),
        requested,
        cause,
        Box::new(move |success| {
            assert!(success);
            assert!(live.owns(chunk));
            send.send("complete").unwrap();
        }),
    ));
    let Request::Teleport(request) = requests.try_recv().unwrap() else {
        unreachable!();
    };
    request.apply(&mut player, &mut session)?;
    assert_eq!(
        order.try_iter().collect::<Vec<_>>(),
        ["teleport", "post", "complete"]
    );
    assert_eq!(PlayerLocation::from(player.pose), accepted);
    drop(session);
    drop(slot);
    executor.shutdown().unwrap();
    Ok(())
}
