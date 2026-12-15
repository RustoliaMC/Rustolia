//! AllayAi hears note blocks only. Vibration travel continues when the
//! allay moves; the destination remembered on arrival is the source block.
use crate::level::BuiltinDimension;

pub(crate) type Pos = [i32; 3];
#[derive(Debug, Clone, Copy)]
pub(crate) struct Deposit {
    pub dimension: BuiltinDimension,
    pub pos: Pos,
    pub ticks: i32,
}

#[derive(Debug, Clone, Copy)]
pub(crate) enum Flight {
    Candidate(i64),
    Traveling { remaining: i32, particle: bool },
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct Note {
    pub pos: Pos,
    pub distance: f32,
    pub source: Option<[u8; 16]>,
    pub flight: Flight,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct Listener {
    pub liked: Option<Deposit>,
    pub note: Option<Note>,
}

impl Listener {
    pub fn accepts(&self, dimension: BuiltinDimension, pos: Pos) -> bool {
        self.liked
            .is_none_or(|liked| liked.dimension == dimension && liked.pos == pos)
    }

    pub fn traveling(&self) -> bool {
        self.note
            .is_some_and(|n| matches!(n.flight, Flight::Traveling { .. }))
    }

    pub fn propose(&mut self, tick: i64, pos: Pos, distance: f32, source: Option<[u8; 16]>) {
        if let Some(old) = self.note
            && (!matches!(old.flight,Flight::Candidate(t) if t==tick) || old.distance <= distance)
        {
            return;
        }
        self.note = Some(Note {
            pos,
            distance,
            source,
            flight: Flight::Candidate(tick),
        });
    }

    pub fn tick(
        &mut self,
        now: i64,
        dimension: BuiltinDimension,
        valid: impl FnOnce(Pos) -> bool,
        particle: impl FnOnce(Pos, f32, i32),
    ) {
        if let Some(liked) = &mut self.liked {
            liked.ticks -= 1;
            if liked.ticks <= 0 || liked.dimension != dimension || !valid(liked.pos) {
                self.liked = None;
            }
        }
        let Some(mut note) = self.note else { return };
        let (remaining, show) = match note.flight {
            Flight::Candidate(tick) if tick >= now => return,
            Flight::Candidate(_) => (note.distance.floor() as i32, true),
            Flight::Traveling {
                remaining,
                particle,
            } => (remaining, particle),
        };
        if show {
            particle(note.pos, note.distance, remaining);
        }
        if remaining > 1 {
            note.flight = Flight::Traveling {
                remaining: remaining - 1,
                particle: false,
            };
            self.note = Some(note);
        } else {
            self.note = None;
            if self.accepts(dimension, note.pos) {
                self.liked = Some(Deposit {
                    dimension,
                    pos: note.pos,
                    ticks: 600,
                });
            }
        }
    }
}
