//! PlayerList sends each displayed objective once, followed by every slot
//! referring to it and its visible scores. Each connection has its own
//! position in the stream of subsequent score changes.
use super::{Session, time};
use crate::nbt::{Tag, write_network};
use crate::protocol::{put_string, put_varint};
use std::io;
use time::{DisplayScore, ScoreChange, ScoreFormat, ScoreUpdate};
#[cfg(test)]
mod edit_comparison;
#[cfg(test)]
mod team_comparison;
mod teams;

const RESET_SCORE: u32 = 80;
const SET_DISPLAY_OBJECTIVE: u32 = 100;
const SET_OBJECTIVE: u32 = 108;
const SET_SCORE: u32 = 112;

fn component(body: &mut Vec<u8>, tag: &Tag) -> io::Result<()> {
    body.extend(write_network(tag).map_err(io::Error::other)?);
    Ok(())
}

fn number_format(body: &mut Vec<u8>, format: Option<&ScoreFormat>) -> io::Result<()> {
    // NumberFormatTypes.bootstrap registers blank, styled, then fixed.
    match format {
        None => body.push(0),
        Some(ScoreFormat::Blank) => body.extend([1, 0]),
        Some(ScoreFormat::Styled(style)) => {
            body.extend([1, 1]);
            component(body, style)?;
        }
        Some(ScoreFormat::Fixed(value)) => {
            body.extend([1, 2]);
            component(body, value)?;
        }
    }
    Ok(())
}

fn score(row: &DisplayScore) -> io::Result<Vec<u8>> {
    let mut body = Vec::new();
    put_string(&mut body, &row.owner);
    put_string(&mut body, &row.objective);
    put_varint(&mut body, row.value as u32 as usize);
    body.push(row.display.is_some() as u8);
    if let Some(display) = &row.display {
        component(&mut body, display)?;
    }
    number_format(&mut body, row.format.as_ref())?;
    Ok(body)
}

fn send_update(
    update: ScoreUpdate,
    mut send: impl FnMut(u32, &[u8]) -> io::Result<()>,
) -> io::Result<()> {
    fn display(
        slot: u8,
        name: &str,
        send: &mut dyn FnMut(u32, &[u8]) -> io::Result<()>,
    ) -> io::Result<()> {
        let mut body = Vec::new();
        put_varint(&mut body, usize::from(slot));
        put_string(&mut body, name);
        send(SET_DISPLAY_OBJECTIVE, &body)
    }
    let start = |objective: &time::DisplayObjective,
                 method: u8,
                 send: &mut dyn FnMut(u32, &[u8]) -> io::Result<()>|
     -> io::Result<()> {
        let mut body = Vec::new();
        put_string(&mut body, &objective.name);
        body.push(method);
        component(&mut body, &objective.display)?;
        body.push(objective.hearts as u8);
        number_format(&mut body, objective.format.as_ref())?;
        send(SET_OBJECTIVE, &body)?;
        if method == 2 {
            return Ok(());
        }
        for &slot in &objective.slots {
            display(slot, &objective.name, send)?;
        }
        for row in &objective.scores {
            send(SET_SCORE, &score(row)?)?;
        }
        Ok(())
    };

    // PlayerList sends teams before the first objective and its slots.
    for change in update.changes {
        match change {
            ScoreChange::Start(objective) => start(&objective, 0, &mut send)?,
            ScoreChange::Modify(objective) => start(&objective, 2, &mut send)?,
            ScoreChange::Slot(slot, name) => {
                display(slot, name.as_deref().unwrap_or(""), &mut send)?
            }
            ScoreChange::Remove(name) => {
                let mut body = Vec::new();
                put_string(&mut body, &name);
                body.push(1); // METHOD_REMOVE
                send(SET_OBJECTIVE, &body)?;
            }
            ScoreChange::Reset(owner, objective) => {
                let mut body = Vec::new();
                put_string(&mut body, &owner);
                body.push(u8::from(objective.is_some()));
                if let Some(name) = objective {
                    put_string(&mut body, &name);
                }
                send(RESET_SCORE, &body)?;
            }
            ScoreChange::Team(packet) => teams::send(&packet, &mut send)?,
            ScoreChange::Row(row) => send(SET_SCORE, &score(&row)?)?,
        }
    }
    for objective in &update.objectives {
        start(objective, 0, &mut send)?;
    }
    Ok(())
}

impl Session<'_> {
    pub(super) fn channel_packets(&mut self) -> io::Result<Vec<(crate::protocol::Packet, bool)>> {
        self.slot.play_packets(|assignment, end, packets| {
            let mut enqueue = |id, body: &[u8]| {
                packets.push((crate::protocol::Packet { id, payload: body.to_vec() }, false));
                Ok(())
            };
            let update = if let Some(private) = assignment {
                let Some(clear) = self.scores.assign(private) else { return Ok(()) };
                send_update(clear, &mut enqueue)?;
                self.time.scoreboard(&mut self.scores)
            } else {
                self.time.scoreboard_through(&mut self.scores, end)
            };
            if let Some(update) = update {
                send_update(update, enqueue)?;
            }
            Ok(())
        })
    }

    pub(super) fn sync_scoreboard(&mut self) -> io::Result<()> {
        if !self.slot.scoreboard_queued()
            && let Some(update) = self.time.scoreboard(&mut self.scores)
        {
            send_update(update, |id, body| self.conn.send(id, body))?;
        }
        Ok(())
    }
}

#[test]
#[ignore = "requires vanilla registry, JDK 25 and assembled Canvas classes"]
fn scoreboard_initial_changes_and_rejoin_match_canvas() -> io::Result<()> {
    use super::*;
    use std::fs;
    use team_comparison::packets;
    use time::ScoreCursor;

    let trace = team_comparison::trace("scoreboard_packets.gradle", "rustoliaScoreboardPackets")?;
    let dir = trace.path();
    let rows = fs::read_to_string(dir.join("packets.tsv"))?;
    let phase = |name: &str| {
        rows.lines()
            .map(|line| line.split_once('\t').unwrap())
            .filter_map(|(phase, body)| (phase == name).then_some(body))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        ["join", "alive", "dead", "rejoin"].map(|name| phase(name).len()),
        [14, 3, 1, 16]
    );
    let root = dir.join("world");
    let registry = Arc::new(RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?);
    let start = || LocalServer::with_settings(&root, 0, registry.clone(), Default::default());
    let live = start()?;
    let mut a = ScoreCursor::default();
    let mut b = ScoreCursor::default();
    assert_eq!(packets(&live.time, &mut a)?, phase("join"));
    assert_eq!(packets(&live.time, &mut b)?, phase("join"));
    let vitals = [13, 8, -1, 3, 16_777_216, 0];
    live.time.score_vitals("Victim", vitals);
    assert_eq!(packets(&live.time, &mut a)?, phase("alive"));
    live.time.score_vitals("Victim", vitals);
    assert!(packets(&live.time, &mut a)?.is_empty());
    live.time.score_death("Victim");
    assert_eq!(packets(&live.time, &mut a)?, phase("dead"));
    assert_eq!(
        packets(&live.time, &mut b)?,
        [phase("alive"), phase("dead")].concat()
    );
    assert_eq!(
        packets(&live.time, &mut ScoreCursor::default())?,
        phase("rejoin")
    );
    live.shutdown()?;
    let live = start()?;
    assert_eq!(
        packets(&live.time, &mut ScoreCursor::default())?,
        phase("rejoin")
    );
    live.shutdown()
}
