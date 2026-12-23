//! Entity selectors shared by commands and data accessors. Selection remembers the
//! login or actor identity, never a borrowed entity across an owner dispatch.
use super::{Tag, USAGE, invalid, snbt, word};
use std::io;

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Selector {
    SelfPlayer,
    Player(String),
    Uuid([u8; 16]),
    Search(Box<Filter>),
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Filter {
    limit: usize,
    players: bool,
    current: bool,
    kind: Option<(bool, String)>,
    names: Vec<(bool, String)>,
    excluded: Vec<String>,
    tests: Conditions,
    distance: Option<(f64, f64)>,
    origin: [Option<f64>; 3],
    sort: Option<Order>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Order {
    Nearest,
    Furthest,
    Arbitrary,
    Random,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Candidate {
    pub id: i32,
    pub uuid: [u8; 16],
    pub pos: [f64; 3],
    pub kind: &'static str,
    score: f64,
}

pub(crate) trait CandidateSink {
    fn include(&mut self, selected: Candidate);
}

impl CandidateSink for Option<Candidate> {
    fn include(&mut self, next: Candidate) {
        if self.is_none_or(|old| {
            next.score < old.score || (next.score == old.score && next.id < old.id)
        }) {
            *self = Some(next);
        }
    }
}

impl CandidateSink for Vec<Candidate> {
    fn include(&mut self, next: Candidate) {
        self.push(next);
    }
}

fn distance(raw: &str) -> io::Result<(f64, f64)> {
    let number = |s: &str| {
        s.parse::<f64>()
            .ok()
            .filter(|v| v.is_finite() && *v >= 0.)
            .ok_or_else(|| invalid(USAGE))
    };
    if let Some((lo, hi)) = raw.split_once("..") {
        let min = if lo.is_empty() { 0. } else { number(lo)? };
        let max = if hi.is_empty() {
            f64::INFINITY
        } else {
            number(hi)?
        };
        if (lo.is_empty() && hi.is_empty()) || max < min {
            return Err(invalid(USAGE));
        }
        Ok((min * min, max * max))
    } else {
        let n = number(raw)?;
        Ok((n * n, n * n))
    }
}

impl Selector {
    pub(crate) fn integer_interval(text: &str) -> io::Result<(i32, i32)> {
        integer_interval(text)
    }

    pub(crate) fn merge_compound(target: &mut super::Compound, patch: &super::Compound) -> bool {
        super::merge(target, patch)
    }

    pub(crate) fn matches_compound(expected: super::Compound, actual: super::Compound) -> bool {
        super::path::matches_tag(&Tag::Compound(expected), &Tag::Compound(actual))
    }

    pub(crate) fn read(rest: &mut &str) -> io::Result<Self> {
        Self::read_entities(rest, false)
    }

    pub(crate) fn read_entities(rest: &mut &str, multiple: bool) -> io::Result<Self> {
        let options = rest.starts_with('@')
            && rest.is_char_boundary(2)
            && rest.as_bytes().get(2) == Some(&b'[');
        let raw = if options {
            let input = *rest;
            let raw = &input[..2];
            *rest = &input[3..];
            raw
        } else {
            word(rest)
        };
        if raw == "@s" && !options {
            return Ok(Self::SelfPlayer);
        }
        if !raw.starts_with('@') {
            if let Ok(uuid) = crate::play::parse_uuid(raw) {
                return Ok(Self::Uuid(uuid));
            }
            if (1..=16).contains(&raw.len())
                && raw.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
            {
                return Ok(Self::Player(raw.into()));
            }
            return Err(invalid(USAGE));
        }
        let mut filter = Filter {
            players: matches!(raw, "@p" | "@a" | "@r"),
            current: raw == "@s",
            ..Filter::default()
        };
        let nearest = matches!(raw, "@n" | "@p");
        if !nearest && !filter.current && !matches!(raw, "@e" | "@a" | "@r") {
            return Err(invalid(USAGE));
        }
        filter.limit = if nearest || filter.current || raw == "@r" {
            1
        } else {
            i32::MAX as usize
        };
        let mut limited = filter.current;
        let mut args = if options { rest.trim_start() } else { "" };
        while options && !args.starts_with(']') {
            let (key, value) = args.split_once('=').ok_or_else(|| invalid(USAGE))?;
            let key = key.trim();
            let value = value.trim_start();
            let negated = value.starts_with('!');
            let value = value.strip_prefix('!').unwrap_or(value).trim_start();
            if negated && !matches!(key, "name" | "type" | "tag" | "team" | "gamemode" | "nbt" | "predicate") {
                return Err(invalid(USAGE));
            }
            // Brigadier's readString accepts quoted names, so a comma or a
            // closing bracket inside the quotes does not end this option.
            let quoted;
            let value = if key == "scores" && value.starts_with('{') {
                let end = value.find('}').ok_or_else(|| invalid(USAGE))?;
                args = value[end + 1..].trim_start();
                &value[1..end]
            } else if key == "advancements" {
                if filter.tests.advancements.is_some() {
                    return Err(invalid(USAGE));
                }
                let (tests, tail) = advancement_options(value)?;
                filter.tests.advancements = Some(tests);
                args = tail.trim_start();
                ""
            } else if key == "nbt" {
                let (tag @ Tag::Compound(_), tail) = snbt::prefix(value)? else {
                    return Err(invalid(USAGE));
                };
                filter.tests.nbt.push((negated, tag));
                args = tail.trim_start();
                ""
            } else if key == "name" && value.starts_with(['"', '\'']) {
                let (Tag::String(name), tail) = snbt::prefix(value)? else {
                    return Err(invalid(USAGE));
                };
                args = tail.trim_start();
                quoted = name.to_string_lossy();
                quoted.as_str()
            } else {
                let end = value.find([',', ']']).ok_or_else(|| invalid(USAGE))?;
                args = &value[end..];
                value[..end].trim_end()
            };
            match key {
                "limit" if !limited => {
                    filter.limit = value
                        .parse::<i32>()
                        .ok()
                        .filter(|n| *n > 0)
                        .ok_or_else(|| invalid("Limit must be at least 1"))?
                        as usize;
                    limited = true;
                }
                "nbt" => {}
                "advancements" if value.is_empty() && filter.tests.advancements.is_some() => {}
                "scores" if filter.tests.scores.is_none() => {
                    let mut scores = Vec::new();
                    for pair in value.split_terminator(',').filter(|v| !v.trim().is_empty()) {
                        let (name, range) = pair.split_once('=').ok_or_else(|| invalid(USAGE))?;
                        if name.trim().is_empty() {
                            return Err(invalid(USAGE));
                        }
                        scores.push((name.trim().to_owned(), integer_interval(range.trim())?));
                    }
                    filter.tests.scores = Some(scores);
                }
                "dx" | "dy" | "dz" => {
                    let slot = &mut filter.tests.delta[usize::from(key.as_bytes()[1] - b'x')];
                    if slot.is_some() {
                        return Err(invalid(USAGE));
                    }
                    *slot = Some(super::scale(value).ok_or_else(|| invalid(USAGE))?);
                }
                "level" if filter.tests.level.is_none() => {
                    let (low, high) = integer_interval(value)?;
                    if high < 0 || low < 0 && !value.starts_with("..") {
                        return Err(invalid(USAGE));
                    }
                    filter.tests.level = Some((low.max(0), high));
                }
                "predicate" => {
                    let id = crate::data_core::Identifier::parse(value).map_err(|_| invalid(USAGE))?;
                    filter.tests.predicates.push((negated, id.to_string()));
                }
                "tag" => filter.tests.tags.push((negated, value.to_owned())),
                "team" if filter.tests.teams.iter().all(|(neg, _)| *neg) => {
                    filter.tests.teams.push((negated, value.to_owned()));
                }
                "gamemode" if filter.tests.modes.iter().all(|(neg, _)| *neg) => {
                    use crate::properties::GameMode::*;
                    let mode = match value {
                        "creative" => Creative,
                        "survival" => Survival,
                        "adventure" => Adventure,
                        "spectator" => Spectator,
                        _ => return Err(invalid(USAGE)),
                    };
                    filter.tests.modes.push((negated, mode));
                }
                "x_rotation" | "y_rotation" => {
                    let slot = &mut filter.tests.rotations[usize::from(key == "x_rotation")];
                    if slot.is_some() {
                        return Err(invalid(USAGE));
                    }
                    let angle = |s: &str| {
                        s.parse::<f32>()
                            .ok()
                            .filter(|n| n.is_finite())
                            .map(wrap_degrees)
                            .ok_or_else(|| invalid(USAGE))
                    };
                    *slot = Some(if let Some((min, max)) = value.split_once("..") {
                        if min.is_empty() && max.is_empty() {
                            return Err(invalid(USAGE));
                        }
                        (
                            if min.is_empty() { 0. } else { angle(min)? },
                            if max.is_empty() { -1. } else { angle(max)? },
                        )
                    } else {
                        let n = angle(value)?;
                        (n, n)
                    });
                }
                "type" if value.starts_with('#') && filter.kind.is_none() && !filter.players => {
                    let id = &value[1..];
                    if id.is_empty() {
                        return Err(invalid(USAGE));
                    }
                    filter.tests.type_tags.push((
                        negated,
                        if id.contains(':') {
                            id.to_owned()
                        } else {
                            format!("minecraft:{id}")
                        },
                    ));
                }
                "distance" if filter.distance.is_none() => filter.distance = Some(distance(value)?),
                "x" | "y" | "z" => {
                    let i = usize::from(key.as_bytes()[0] - b'x');
                    if filter.origin[i].is_some() {
                        return Err(invalid(USAGE));
                    }
                    filter.origin[i] = Some(super::scale(value).ok_or_else(|| invalid(USAGE))?);
                }
                "sort" if !filter.current && filter.sort.is_none() => {
                    filter.sort = Some(match value {
                        "nearest" => Order::Nearest,
                        "furthest" => Order::Furthest,
                        "arbitrary" => Order::Arbitrary,
                        "random" => Order::Random,
                        _ => return Err(invalid(USAGE)),
                    })
                }
                "type" if filter.kind.is_none() && !filter.players => {
                    let id = if value.contains(':') {
                        value.to_owned()
                    } else {
                        format!("minecraft:{value}")
                    };
                    if !matches!(
                        id.as_str(),
                        "minecraft:player"
                            | "minecraft:end_crystal"
                            | "minecraft:tnt"
                            | "minecraft:area_effect_cloud"
                            | "minecraft:falling_block"
                            | "minecraft:shulker_bullet"
                            | "minecraft:evoker_fangs"
                            | "minecraft:ender_dragon"
                            | "minecraft:painting"
                            | "minecraft:cushion"
                            | "minecraft:item_frame"
                            | "minecraft:glow_item_frame"
                            | "minecraft:item"
                            | "minecraft:experience_orb"
                    ) && !crate::play::can_summon(&id)
                    {
                        return Err(invalid("Unsupported entity type"));
                    }
                    if negated {
                        filter.excluded.push(id)
                    } else {
                        filter.kind = Some((false, id));
                    }
                }
                "name" if filter.names.iter().all(|(neg, _)| *neg) => {
                    filter.names.push((negated, value.into()));
                }
                _ => return Err(invalid(USAGE)),
            }
            if let Some(tail) = args.strip_prefix(',') {
                args = tail.trim_start();
            } else if !args.starts_with(']') {
                return Err(invalid(USAGE));
            }
        }
        if options {
            let tail = &args[1..];
            if !tail.is_empty() && !tail.starts_with(' ') {
                return Err(invalid(USAGE));
            }
            *rest = tail.trim_start();
        }
        if !multiple && filter.limit != 1 {
            return Err(invalid("Only one entity is allowed"));
        }
        if nearest {
            filter.sort.get_or_insert(Order::Nearest);
        } else if raw == "@r" {
            filter.sort.get_or_insert(Order::Random);
        }
        Ok(Self::Search(Box::new(filter)))
    }

    pub(crate) fn players_only(&self) -> bool {
        match self {
            Self::Player(_) | Self::SelfPlayer => true,
            Self::Search(f) => {
                f.current
                    || f.players
                    || f.tests.advancements.is_some()
                    || f.tests.level.is_some()
                    || !f.tests.modes.is_empty()
                    || matches!(&f.kind,Some((false,id)) if id=="minecraft:player")
            }
            Self::Uuid(_) => false,
        }
    }

    pub(crate) fn world_limited(&self) -> bool {
        matches!(self, Self::Search(filter) if filter.origin.iter().any(Option::is_some) || filter.distance.is_some() || filter.tests.delta.iter().any(Option::is_some))
    }

    pub(crate) fn finish(&self, targets: &mut Vec<Candidate>) {
        let limit = if let Self::Search(filter) = self {
            filter.limit
        } else {
            1
        };
        targets.sort_by(|a, b| a.score.total_cmp(&b.score).then(a.id.cmp(&b.id)));
        targets.truncate(limit);
    }

    pub(crate) fn current_only(&self) -> bool {
        matches!(self, Self::Search(f) if f.current)
    }

    pub(crate) fn all_entities() -> Self {
        Self::Search(Box::new(Filter {
            limit: i32::MAX as usize,
            ..Filter::default()
        }))
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "Keep independent operation inputs explicit in the existing interface"
    )]
    pub(crate) fn consider(
        &self,
        best: &mut impl CandidateSink,
        origin: [f64; 3],
        pos: [f64; 3],
        id: i32,
        uuid: [u8; 16],
        kind: &'static str,
        name: Option<&str>,
    ) {
        let score = match self {
            Self::Uuid(want) if *want == uuid => 0.,
            Self::Player(requested)
                if kind == "minecraft:player"
                    && name.is_some_and(|n| n.eq_ignore_ascii_case(requested)) =>
            {
                0.
            }
            Self::SelfPlayer if kind == "minecraft:player" => 0.,
            Self::Search(f) => {
                if (f.players && kind != "minecraft:player")
                    || f.kind
                        .as_ref()
                        .is_some_and(|(neg, test)| *neg == (test == kind))
                    || f.excluded.iter().any(|id| id == kind)
                    || f.names
                        .iter()
                        .any(|(neg, test)| *neg == (Some(test.as_str()) == name))
                {
                    return;
                }
                let [x, y, z] = std::array::from_fn(|i| pos[i] - f.origin[i].unwrap_or(origin[i]));
                let d2 = x * x + y * y + z * z;
                if f.distance.is_some_and(|(min, max)| d2 < min || d2 > max) {
                    return;
                }
                match f.sort {
                    Some(Order::Nearest) => d2,
                    Some(Order::Furthest) => -d2,
                    Some(Order::Arbitrary) | None => 0.,
                    Some(Order::Random) => f64::from(getrandom::u32().unwrap_or(id as u32)),
                }
            }
            _ => return,
        };
        best.include(Candidate {
            id,
            uuid,
            pos,
            kind,
            score,
        });
    }
}

fn integer_interval(text: &str) -> io::Result<(i32, i32)> {
    let number = |s: &str| s.parse::<i32>().map_err(|_| invalid(USAGE));
    if let Some((a, b)) = text.split_once("..") {
        if a.is_empty() && b.is_empty() {
            return Err(invalid(USAGE));
        }
        let min = if a.is_empty() { i32::MIN } else { number(a)? };
        let max = if b.is_empty() { i32::MAX } else { number(b)? };
        if min > max {
            return Err(invalid(USAGE));
        }
        Ok((min, max))
    } else {
        let v = number(text)?;
        Ok((v, v))
    }
}

fn wrap_degrees(angle: f32) -> f32 {
    let n = angle % 360.;
    if n >= 180. {
        n - 360.
    } else if n < -180. {
        n + 360.
    } else {
        n
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum AdvancementTest {
    Complete(bool),
    Criteria(Vec<(String, bool)>),
}

fn advancement_options(mut input: &str) -> io::Result<(Vec<(String, AdvancementTest)>, &str)> {
    input = input.strip_prefix('{').ok_or_else(|| invalid(USAGE))?;
    let mut tests = Vec::new();
    loop {
        input = input.trim_start();
        if let Some(tail) = input.strip_prefix('}') {
            return Ok((tests, tail));
        }
        let (raw, tail) = input.split_once('=').ok_or_else(|| invalid(USAGE))?;
        let id = super::super::stopwatch_id(raw.trim())
            .filter(|id| !id.ends_with(':'))
            .ok_or_else(|| invalid(USAGE))?;
        let tail = tail.trim_start();
        let test = if let Some(criteria) = tail.strip_prefix('{') {
            let (criteria, tail) = criteria.split_once('}').ok_or_else(|| invalid(USAGE))?;
            input = tail.trim_start();
            let mut values = Vec::new();
            for entry in criteria.trim().split_terminator(',') {
                let (key, value) = entry.split_once('=').ok_or_else(|| invalid(USAGE))?;
                let key = key.trim();
                if key.is_empty() || key.contains(['{', '}', '[', ']', ' ']) {
                    return Err(invalid(USAGE));
                }
                values.push((
                    key.to_owned(),
                    value.trim().parse::<bool>().map_err(|_| invalid(USAGE))?,
                ));
            }
            AdvancementTest::Criteria(values)
        } else {
            let end = tail.find([',', '}']).ok_or_else(|| invalid(USAGE))?;
            input = &tail[end..];
            AdvancementTest::Complete(
                tail[..end]
                    .trim()
                    .parse::<bool>()
                    .map_err(|_| invalid(USAGE))?,
            )
        };
        tests.push((id, test));
        if let Some(tail) = input.strip_prefix(',') {
            input = tail;
        } else if !input.starts_with('}') {
            return Err(invalid(USAGE));
        }
    }
}

impl AdvancementTest {
    pub(crate) fn matches(
        &self,
        complete: bool,
        criteria: &[String],
        times: &[Option<i64>],
    ) -> bool {
        match self {
            Self::Complete(wanted) => complete == *wanted,
            Self::Criteria(tests) => tests.iter().all(|(key, wanted)| {
                criteria
                    .iter()
                    .position(|name| name == key)
                    .and_then(|index| times.get(index))
                    .is_some_and(|time| time.is_some() == *wanted)
            }),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Conditions {
    pub delta: [Option<f64>; 3],
    pub rotations: [Option<(f32, f32)>; 2],
    pub level: Option<(i32, i32)>,
    pub modes: Vec<(bool, crate::properties::GameMode)>,
    pub tags: Vec<(bool, String)>,
    pub teams: Vec<(bool, String)>,
    pub scores: Option<Vec<(String, (i32, i32))>>,
    pub advancements: Option<Vec<(String, AdvancementTest)>>,
    pub type_tags: Vec<(bool, String)>,
    pub nbt: Vec<(bool, Tag)>,
    pub predicates: Vec<(bool, String)>,
}

impl Selector {
    pub(crate) fn conditions(&self) -> Option<&Conditions> {
        let Self::Search(f) = self else { return None };
        (f.tests != Conditions::default()).then_some(&f.tests)
    }

    pub(crate) fn matches_bounds(
        &self,
        origin: [f64; 3],
        actor: Candidate,
        rotation: [f32; 2],
        [width, height]: [f64; 2],
    ) -> bool {
        let Self::Search(f) = self else { return true };
        for (angle, interval) in rotation.into_iter().zip(f.tests.rotations) {
            if let Some((min, max)) = interval {
                let n = wrap_degrees(angle);
                let pass = if max < min {
                    n >= min || n <= max
                } else {
                    n >= min && n <= max
                };
                if !pass {
                    return false;
                }
            }
        }
        if f.tests.delta.iter().all(Option::is_none) {
            return true;
        }
        // EntitySelectorParser.createAabb includes the full terminal block
        // for either sign and tests intersection with the actor's hit box.
        (0..3).all(|i| {
            let base = f.origin[i].unwrap_or(origin[i]);
            let span = f.tests.delta[i].unwrap_or(0.);
            let min = base + span.min(0.);
            let max = base + span.max(0.) + 1.;
            let bottom = actor.pos[i] - if i == 1 { 0. } else { width / 2. };
            let top = bottom + if i == 1 { height } else { width };
            min < top && max > bottom
        })
    }

    pub(crate) fn matches_nbt(&self, actual: Tag) -> bool {
        let Self::Search(f) = self else { return true };
        f.tests
            .nbt
            .iter()
            .all(|(neg, expected)| super::path::matches_tag(expected, &actual) != *neg)
    }
}

#[test]
fn advancement_selector_keeps_nested_criteria_and_following_arguments() {
    let mut input =
        "@a[advancements={story/root=true,story/mine_stone={get_stone=false}},limit=2] diamond 1";
    let selector = Selector::read_entities(&mut input, true).unwrap();
    assert_eq!(input, "diamond 1");
    let tests = selector
        .conditions()
        .unwrap()
        .advancements
        .as_ref()
        .unwrap();
    assert_eq!(
        tests[0],
        (
            "minecraft:story/root".into(),
            AdvancementTest::Complete(true)
        )
    );
    assert!(tests[1].1.matches(false, &["get_stone".into()], &[None]));
    assert!(!tests[1].1.matches(true, &["get_stone".into()], &[Some(1)]));
    for mut malformed in [
        "@a[advancements={story/root=maybe}]",
        "@a[advancements={story/root={foo=true}]",
        "@a[advancements={},advancements={}]",
        "@é[limit=1]",
    ] {
        assert!(Selector::read_entities(&mut malformed, true).is_err());
    }
}

#[test]
fn predicate_selector_parses_repeated_and_inverted_keys() -> std::io::Result<()> {
    let mut input = "@e[predicate=eligible,predicate= ! demo:protected] next";
    let selector = Selector::read_entities(&mut input, true)?;
    assert_eq!(input, "next");
    assert_eq!(
        selector.conditions().unwrap().predicates,
        [(false, "minecraft:eligible".into()), (true, "demo:protected".into())],
    );
    for mut input in ["@e[predicate=]", "@e[predicate=!#demo:tag]", "@e[predicate=demo:UPPER]"] {
        assert!(Selector::read_entities(&mut input, true).is_err());
    }
    Ok(())
}
