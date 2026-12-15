//! ServerPlayer's camera belongs to the viewer. Remember the target login
//! or entity UUID across handoffs, and never send SET_CAMERA before pairing.
use super::*;
use crate::play::{HitMob, PlayerLocation};
use crate::registry::CollisionBox;
use command::targets::Target;

#[derive(Clone)]
struct Subject {
    id: i32,
    uuid: [u8; 16],
    level: BuiltinDimension,
    pose: Pose,
    body: CollisionBox,
    mob: Option<HitMob>,
}

impl Subject {
    fn player(session: &Session<'_>, id: i32, uuid: Option<[u8; 16]>) -> Option<Self> {
        let (uuid, level, pose, body) = session.slot.camera_player(id, uuid)?;
        let world = session.resolve_world(level.id())?;
        if world
            .visual_settings()
            .dont_track_players_in_entity_tracking
        {
            return None;
        }
        Some(Self {
            id,
            uuid,
            level,
            pose,
            body,
            mob: None,
        })
    }
    fn entity(
        world: &World,
        center: Option<ChunkPos>,
        id: i32,
        uuid: Option<[u8; 16]>,
    ) -> Option<Self> {
        let (mob, _, body) = world.camera_entity(center, id, uuid)?;
        let pose = Pose {
            pos: mob.pose.pos,
            rotation: mob.pose.rotation,
            grounded: mob.pose.grounded,
        };
        Some(Self {
            id,
            uuid: mob.uuid,
            level: world.dimension(),
            pose,
            body,
            mob: Some(mob),
        })
    }
    fn selected(session: &Session<'_>, selected: &Target) -> Option<Self> {
        let actor = selected.actor;
        if selected.player.is_some() {
            Self::player(session, actor.id, Some(actor.uuid))
        } else {
            let level = session.resolve_world(selected.dimension.id())?;
            let center = Pose {
                pos: actor.pos,
                ..Pose::default()
            }
            .chunk();
            Self::entity(level, Some(center), actor.id, Some(actor.uuid))
        }
    }
    fn next(&self, session: &Session<'_>) -> Option<Self> {
        if self.mob.is_none() {
            Self::player(session, self.id, Some(self.uuid))
        } else {
            let world = session.resolve_world(self.level.id())?;
            Self::entity(world, Some(self.pose.chunk()), self.id, Some(self.uuid))
        }
    }
    fn pickable(&self, session: &Session<'_>) -> bool {
        if self.level != session.world.dimension() || !session.sent_chunk(self.pose.chunk()) {
            return false;
        }
        if let Some(mob) = &self.mob {
            if self.body.max[1] <= self.body.min[1]
                || matches!(mob.kind, "minecraft:item" | "minecraft:experience_orb")
            {
                return false;
            }
            // Most projectiles have no pick radius. Wind charges and large
            // fireballs expose a real attackable body.
            if mob.health <= 0.
                && mob.kind != "minecraft:end_crystal"
                && !matches!(
                    mob.kind,
                    "minecraft:wind_charge" | "minecraft:breeze_wind_charge" | "minecraft:fireball"
                )
                && !mob.kind.ends_with("_boat")
                && !mob.kind.ends_with("_raft")
                && !mob.kind.ends_with("minecart")
            {
                return false;
            }
        } else if session
            .slot
            .roster
            .entities()
            .state(self.id)
            .is_none_or(|s| s.mode == GameMode::Spectator)
        {
            return false;
        }
        let border = session.world.border_at(session.level_time.game_time());
        let half = border.size * 0.5;
        let [x, _, z] = self.pose.pos.map(f64::floor);
        x + 1. > border.center_x - half
            && x < border.center_x + half
            && z + 1. > border.center_z - half
            && z < border.center_z + half
    }
}

pub(super) struct Camera {
    subject: Subject,
    paired: bool,
    sampled: Option<i64>,
}

fn send(conn: &mut Socket, id: i32) -> io::Result<()> {
    conn.send(95, &crate::drops::wire::header(id))
}

impl Player {
    fn camera_teleport(&mut self, session: &mut Session<'_>, target: &Subject) -> io::Result<bool> {
        let previous = session.world.dimension();
        let from = self.pose.into();
        let destination = PlayerLocation::from(target.pose);
        let cause = TeleportCause::Api(5); // SPECTATE
        if !self.controlled_teleport_to(session, target.level, destination, cause)? {
            return Ok(false);
        }
        self.post_teleport(session, previous, from, self.pose.into(), cause)?;
        // A redirect must not be undone by the next automatic camera tick.
        Ok(session.world.dimension() == target.level && self.pose.pos == target.pose.pos)
    }

    fn change_camera(
        &mut self,
        session: &mut Session<'_>,
        next: Option<Subject>,
        forced: bool,
    ) -> io::Result<()> {
        let old = self.camera.as_ref().map(|c| &c.subject);
        if old.map(|t| (t.id, t.uuid)) == next.as_ref().map(|t| (t.id, t.uuid)) {
            return Ok(());
        }
        let result = session.control(PlayerControl::Spectate {
            previous: old.map_or(session.slot.id, |t| t.id),
            previous_mob: old.and_then(|t| t.mob.clone()),
            next: next.as_ref().map(|t| t.id),
            next_mob: next.as_ref().and_then(|t| t.mob.clone()),
        })?;
        if result.cancelled && !forced {
            return Ok(());
        }
        let Some(target) = next else {
            self.camera = None;
            session.slot.set_camera(None);
            return send(session.conn, session.slot.id);
        };
        if !self.camera_teleport(session, &target)? {
            if self.camera.take().is_some() {
                session.slot.set_camera(None);
                send(session.conn, session.slot.id)?;
            }
            return Ok(());
        }
        session
            .slot
            .set_camera(Some((target.id, target.mob.clone())));
        self.camera = Some(Camera {
            subject: target,
            paired: false,
            sampled: None,
        });
        Ok(())
    }

    pub(super) fn command_camera(
        &mut self,
        session: &mut Session<'_>,
        selected: Option<&Target>,
    ) -> io::Result<bool> {
        let target = if let Some(selected) = selected {
            let Some(target) = Subject::selected(session, selected) else {
                return Ok(false);
            };
            Some(target)
        } else {
            None
        };
        self.change_camera(session, target, false)?;
        Ok(true)
    }

    pub(super) fn stop_camera(
        &mut self,
        session: &mut Session<'_>,
        forced: bool,
    ) -> io::Result<()> {
        if self.camera.is_some() {
            self.change_camera(session, None, forced)?
        }
        Ok(())
    }

    pub(super) fn camera_request(
        &mut self,
        session: &mut Session<'_>,
        id: Option<i32>,
    ) -> io::Result<()> {
        if self.dead() || self.waiting || self.abilities.mode != GameMode::Spectator {
            return Ok(());
        }
        let Some(id) = id else {
            return self.stop_camera(session, false);
        };
        if let Some(subject) = Subject::player(session, id, None)
            .or_else(|| Subject::entity(session.world, None, id, None))
        {
            self.change_camera(session, Some(subject), false)?;
        }
        Ok(())
    }

    pub(super) fn spectator_action(
        &mut self,
        session: &mut Session<'_>,
        packet: u32,
        mut data: &[u8],
    ) -> io::Result<()> {
        if packet == 64 {
            // ServerboundTeleportToEntityPacket moves a spectator to the
            // entity without attaching the camera. Resolve only live UUIDs.
            let uuid = read::<16>(&mut data)?;
            end(data)?;
            let Some(worlds) = session.worlds else {
                return Ok(());
            };
            let selector = crate::commands::data::Selector::Uuid(uuid);
            let selected = command::targets::select(
                worlds,
                session.world,
                &session.slot.roster,
                Some(session.slot.id),
                self.pose.pos,
                &selector,
            );
            if let Some(subject) = selected.first().and_then(|t| Subject::selected(session, t)) {
                self.stop_camera(session, false)?;
                if self.camera.is_none() {
                    self.camera_teleport(session, &subject)?;
                }
            }
            return Ok(());
        }
        // ByteBufCodecs.OPTIONAL_VAR_INT reserves zero for no selection.
        let raw = varint(&mut data, 5)?;
        end(data)?;
        if raw == 0 {
            return Ok(());
        }
        let id = raw.wrapping_sub(1) as i32;
        if id == session.slot.id {
            return self.stop_camera(session, false);
        }
        let Some(subject) = Subject::player(session, id, None)
            .or_else(|| Subject::entity(session.world, Some(session.view.center), id, None))
            .filter(|s| s.pickable(session))
        else {
            return Ok(());
        };
        let mut eye = self.pose.pos;
        eye[1] += self.geometry().eye();
        let reach = self.command_value(crate::attributes::Key::EntityRange, 3.) + 3.;
        if roster::combat::reachable(eye, &subject.body, reach) {
            self.change_camera(session, Some(subject), false)?;
        }
        Ok(())
    }

    pub(super) fn poll_camera(&mut self, session: &mut Session<'_>) -> io::Result<()> {
        if self.camera.is_none() {
            return Ok(());
        }
        if self.dead() || self.abilities.mode != GameMode::Spectator {
            return self.stop_camera(session, true);
        }
        if self.waiting || !self.client_load.ready() {
            return Ok(());
        }
        let tick = session.slot.tick();
        let Some(camera) = self.camera.as_mut() else {
            return Ok(());
        };
        if camera.sampled == Some(tick) {
            return Ok(());
        }
        camera.sampled = Some(tick);
        let Some(target) = camera.subject.next(session) else {
            return self.stop_camera(session, true);
        };
        if self.motion.shift {
            return self.stop_camera(session, false);
        }
        if target.level != session.world.dimension()
            || !world::visible(session.view.center, target.pose.chunk())
        {
            if !self.camera_teleport(session, &target)? {
                return self.stop_camera(session, true);
            }
            if let Some(c) = self.camera.as_mut() {
                c.paired = false;
            }
        } else if self.pose != target.pose {
            if !session.follow_spectator(target.pose.chunk())? {
                return self.stop_camera(session, true);
            }
            self.pose = target.pose;
            self.last_move = Some(self.pose.into());
            session.refresh(self)?;
            self.confirm_pose(session.world);
        }
        session
            .slot
            .set_camera(Some((target.id, target.mob.clone())));
        if let Some(c) = self.camera.as_mut() {
            c.subject = target;
        }
        Ok(())
    }

    pub(super) fn pair_camera(
        &mut self,
        session: &mut Session<'_>,
        shown: impl FnOnce(i32) -> bool,
    ) -> io::Result<()> {
        if let Some(camera) = &mut self.camera {
            let shown =
                camera.subject.level == session.world.dimension() && shown(camera.subject.id);
            if shown && !camera.paired {
                send(session.conn, camera.subject.id)?;
            }
            camera.paired = shown;
        }
        Ok(())
    }
}
