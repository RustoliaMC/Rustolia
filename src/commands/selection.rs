//! Permission applies to selector arguments. Literal names, an implicit
//! source, and arbitrary message or NBT text do not require this grant.
use super::{
    BossBarCommand, BossBarOption, Command, ScoreboardCommand, TeamCommand,
    data::{Accessor, Selector},
    execute::{Context, Destination, Run},
    item::{Source, Target},
};

fn selector(s: &Selector) -> bool {
    matches!(s, Selector::SelfPlayer | Selector::Search(_))
}
fn access(a: &Accessor) -> bool {
    matches!(a,Accessor::Entity(s) if selector(s))
}
fn target(t: &Target) -> bool {
    matches!(t,Target::Entity(s) if selector(s))
}
fn named(s: &str) -> bool {
    s.starts_with('@')
}
fn optional(s: &Option<String>) -> bool {
    s.as_deref().is_some_and(named)
}

fn score(c: &ScoreboardCommand) -> bool {
    use ScoreboardCommand::*;
    match c {
        ListPlayers(holder) => optional(holder),
        Get(holder, _)
        | Set(holder, ..)
        | AddScore(holder, ..)
        | RemoveScore(holder, ..)
        | Reset(holder, _)
        | Enable(holder, _) => named(holder),
        Operation(left, _, _, right, _) => named(left) || named(right),
        _ => false,
    }
}

impl Command {
    pub(crate) fn uses_selector(&self, input: &str) -> bool {
        let args = input
            .split_once(' ')
            .map_or("", |(_, args)| args.trim_start());
        match self {
            Self::Dialog(
                super::vanilla::Dialog::Show(target, _) | super::vanilla::Dialog::Clear(target),
            ) => selector(&target.0),
            Self::FetchProfile(super::vanilla::ProfileQuery::Entity(target)) => selector(&target.0),
            Self::Admin(r) => r.targets.as_ref().is_some_and(|p| selector(&p.0)),
            Self::Attribute(r) => selector(&r.target),
            Self::View(r) => r.uses_selector(selector),
            Self::EntityTag(r) => selector(&r.targets),
            Self::Particle(p) => p.viewers.as_ref().is_some_and(|v| selector(&v.0)),
            Self::GameModeTargets(_, p) => selector(&p.0),
            Self::Harm(h) => {
                !args.is_empty()
                    && (selector(&h.targets)
                        || h.direct.as_ref().is_some_and(selector)
                        || h.cause.as_ref().is_some_and(selector))
            }
            Self::Data(d) => access(&d.target) || d.source_accessor().is_some_and(access),
            Self::Loot(r) => {
                use super::loot::{Destination, Source};
                matches!(&r.source, Source::Kill(s) if selector(s))
                    || matches!(&r.destination, Destination::Give(s) if selector(&s.0))
                    || matches!(&r.destination, Destination::Replace(t,..) if target(t))
            }
            Self::Item(r) => {
                target(&r.target) || matches!(&r.source,Source::From(t,..) if target(t))
            }
            Self::Execute(e) => {
                let in_context = e
                    .contexts
                    .iter()
                    .any(|c| matches!(c,Context::As(s)|Context::At(s) if named(s)));
                in_context
                    || match &e.run {
                        Run::Teleport {
                            target,
                            destination,
                        } => {
                            optional(target)
                                || matches!(destination,Destination::Entity(s) if named(s))
                        }
                        Run::SpawnPoint(who, _) => optional(who),
                        _ => false,
                    }
            }
            Self::SpreadPlayers(s) => named(&s.target),
            Self::TeleportTo {
                target,
                destination,
            } => optional(target) || named(destination),
            Self::Teleport(_) => args.starts_with("@s "),
            Self::Sound { target, .. }
            | Self::SpawnPoint { target, .. }
            | Self::RegionBar { target, .. } => optional(target),
            Self::BossBar(BossBarCommand::Set(_, BossBarOption::Players(t))) => optional(t),
            Self::Team(TeamCommand::Join(_, t)) => optional(t),
            Self::Team(TeamCommand::Leave(t)) => named(t),
            Self::Scoreboard(s) => score(s),
            Self::Clear { target, .. } => !args.is_empty() && named(target),
            Self::Effect { target, .. } => args != "clear" && named(target),
            Self::TellRaw { target, .. }
            | Self::Title { target, .. }
            | Self::Recipe { target, .. }
            | Self::Advancement { target, .. }
            | Self::Enchant { target, .. }
            | Self::Experience { target, .. }
            | Self::Give { target, .. } => named(target),
            _ => false,
        }
    }
}
