//! ServerBossEvent for the nearest active raid. The player login owns
//! only the sent appearance. Health and membership come from the world.
use super::{Player, Session, command::team::translation};
use crate::level::BuiltinDimension;
use crate::nbt::Tag;
use crate::play::RaidStatus;
use crate::protocol::boss::{BOSS_EVENT, Bar, Color, Overlay, remove_packet};
use std::io;
use std::sync::OnceLock;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RaidBar {
    pub id: i32,
    pub progress: f32,
    pub remaining: i32,
    pub status: RaidStatus,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Title {
    Raid,
    Remaining(i32),
    Victory,
    Defeat,
}

impl Title {
    fn name(self) -> Tag {
        let key = match self {
            Self::Victory => "event.minecraft.raid.victory.full",
            Self::Defeat => "event.minecraft.raid.defeat.full",
            _ => "event.minecraft.raid",
        };
        let mut name = translation(key, vec![]);
        if let Self::Remaining(count) = self {
            let remaining = translation(
                "event.minecraft.raid.raiders_remaining",
                vec![Tag::Int(count)],
            );
            name.insert(
                "extra",
                Tag::List(vec![Tag::String(" - ".into()), Tag::Compound(remaining)]),
            );
        }
        Tag::Compound(name)
    }
}

impl RaidBar {
    fn title(self) -> Title {
        match self.status {
            RaidStatus::Victory => Title::Victory,
            RaidStatus::Loss => Title::Defeat,
            RaidStatus::Ongoing if matches!(self.remaining, 1 | 2) => {
                Title::Remaining(self.remaining)
            }
            _ => Title::Raid,
        }
    }

    fn progress(self) -> f32 {
        if self.status == RaidStatus::Victory || !self.progress.is_finite() {
            0.
        } else {
            self.progress.clamp(0., 1.)
        }
    }

    // Raid saves its numeric id but not the boss UUID. Use a per-process
    // random namespace so every viewer observes the same event even on
    // a rejoin. Numeric ids are local to the dimension.
    fn uuid(self, world: BuiltinDimension) -> io::Result<[u8; 16]> {
        static NONCE: OnceLock<[u8; 16]> = OnceLock::new();
        if NONCE.get().is_none() {
            let mut random = [0; 16];
            getrandom::fill(&mut random).map_err(io::Error::other)?;
            random[6] = (random[6] & 15) | 0x40;
            random[8] = (random[8] & 63) | 0x80;
            let _ = NONCE.set(random);
        }
        let mut uuid = *NONCE.get().unwrap();
        uuid[11] ^= world as u8;
        for (out, byte) in uuid[12..].iter_mut().zip(self.id.to_be_bytes()) {
            *out ^= byte;
        }
        Ok(uuid)
    }
}

struct Visible {
    raid: i32,
    title: Title,
    bar: Bar,
}

#[derive(Default)]
pub(super) struct Tracker {
    polled: Option<i64>,
    visible: Option<Visible>,
}

impl Tracker {
    pub(super) fn reset(&mut self, session: &mut Session<'_>) -> io::Result<()> {
        self.polled = None;
        self.hide(session)
    }

    fn hide(&mut self, session: &mut Session<'_>) -> io::Result<()> {
        if let Some(visible) = self.visible.take() {
            session.slot.effects.show_raid(None);
            session
                .conn
                .send(BOSS_EVENT, &remove_packet(visible.bar.id))?;
        }
        Ok(())
    }

    pub(super) fn sync(&mut self, session: &mut Session<'_>, player: &Player) -> io::Result<()> {
        if player.dead()
            || player.waiting
            || player.confirmed.is_none()
            || !player.client_load.ready()
        {
            return self.reset(session);
        }
        // Raid.updatePlayers normally adds viewers once per second.
        // Existing viewers also receive changes on individual damage ticks.
        let tick = session.slot.tick();
        if self.polled.is_some_and(|last| {
            tick == last || (self.visible.is_none() && tick.wrapping_sub(last) < 20)
        }) {
            return Ok(());
        }
        self.polled = Some(tick);
        let Some(snapshot) = session
            .world
            .raid_boss(player.pose.pos)
            .filter(|r| r.status != RaidStatus::Stopped)
        else {
            return self.hide(session);
        };
        if self
            .visible
            .as_ref()
            .is_some_and(|visible| visible.raid != snapshot.id)
        {
            self.hide(session)?;
        }
        let title = snapshot.title();
        let progress = snapshot.progress();
        if let Some(current) = &mut self.visible {
            if current.bar.progress != progress {
                current.bar.progress = progress;
                session
                    .conn
                    .send(BOSS_EVENT, &current.bar.progress_packet())?;
            }
            if current.title != title {
                current.title = title;
                current.bar.name = title.name();
                session.conn.send(BOSS_EVENT, &current.bar.name_packet()?)?;
            }
        } else {
            let mut bar = Bar::new(snapshot.uuid(session.world.dimension())?, title.name());
            bar.progress = progress;
            bar.color = Color::Red;
            bar.overlay = Overlay::Notched10;
            session.conn.send(BOSS_EVENT, &bar.add_packet()?)?;
            session.slot.effects.show_raid(Some(snapshot.id));
            self.visible = Some(Visible {
                raid: snapshot.id,
                title,
                bar,
            });
        }
        Ok(())
    }
}
