//! Canvas PlayerTeam.Packed and the membership changes issued by TeamCommand.
//! Preserve unsupported team payloads verbatim while the rest of the board
//! continues to operate. Structural edits reproduce the order of the
//! copy-on-write fastutil table used by Scoreboard.getPlayerTeams.
use super::{display::component, entries, text};
pub(in crate::play) use crate::commands::{
    TEAM_COLLISION as COLLISION, TEAM_COLORS as COLORS, TEAM_VISIBILITY as VISIBILITY, TeamOption,
};
use crate::nbt::{Compound, Tag};
use crate::protocol::invalid;
use std::collections::HashMap;
use std::io;
use std::sync::Arc;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::play) struct Team {
    pub name: String,
    pub display: Tag,
    pub prefix: Tag,
    pub suffix: Tag,
    pub friendly_fire: bool,
    pub see_invisibles: bool,
    pub name_tag: u8,
    pub death_message: u8,
    pub collision: u8,
    pub color: Option<u8>,
    pub players: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::play) enum TeamAction {
    Add(String, Option<Tag>),
    Remove(String),
    Join(String, String),
    Leave(String),
    Modify(String, TeamOption),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::play) enum TeamChange {
    Add(Team),
    Remove(String),
    Modify(Team),
    Join(String, String),
}

fn check_name(value: &str) -> io::Result<()> {
    if value.is_empty() || value.encode_utf16().count() > 32767 {
        return Err(invalid("invalid team or member name"));
    }
    Ok(())
}

fn label(tag: &Tag) -> io::Result<Tag> {
    component(tag).ok_or_else(|| invalid("unsupported scoreboard team label"))
}

fn read_enum(value: &Tag, options: &[&str]) -> io::Result<u8> {
    if let Tag::String(value) = value
        && let Some(index) = options.iter().position(|&s| *value == s)
    {
        return Ok(index as u8);
    }
    Err(invalid("unsupported scoreboard team option"))
}

impl Team {
    fn new(name: String) -> Self {
        Self {
            display: Tag::String(name.as_str().into()),
            name,
            prefix: Tag::String("".into()),
            suffix: Tag::String("".into()),
            friendly_fire: true,
            see_invisibles: true,
            name_tag: 0,
            death_message: 0,
            collision: 0,
            color: None,
            players: Vec::new(),
        }
    }

    pub fn options(&self) -> u8 {
        u8::from(self.friendly_fire) | (u8::from(self.see_invisibles) << 1)
    }

    // METHOD_CHANGE carries parameters only. Do not retain the entire
    // member list in every change in the shared scoreboard journal.
    fn parameters(&self) -> Self {
        Self {
            name: self.name.clone(),
            display: self.display.clone(),
            prefix: self.prefix.clone(),
            suffix: self.suffix.clone(),
            friendly_fire: self.friendly_fire,
            see_invisibles: self.see_invisibles,
            name_tag: self.name_tag,
            death_message: self.death_message,
            collision: self.collision,
            color: self.color,
            players: Vec::new(),
        }
    }

    fn read(fields: &Compound) -> io::Result<(Self, Compound)> {
        let name = text(fields, "Name")?;
        check_name(&name)?;
        let mut team = Self::new(name);
        let mut extra = Compound::new();
        for (key, value) in fields.iter() {
            let flag = || match value {
                Tag::Byte(0) => Ok(false),
                Tag::Byte(1) => Ok(true),
                _ => Err(invalid("invalid scoreboard team flag")),
            };
            match key.to_string_lossy().as_str() {
                "Name" => {}
                "DisplayName" => team.display = label(value)?,
                "MemberNamePrefix" => team.prefix = label(value)?,
                "MemberNameSuffix" => team.suffix = label(value)?,
                "AllowFriendlyFire" => team.friendly_fire = flag()?,
                "SeeFriendlyInvisibles" => team.see_invisibles = flag()?,
                "TeamColor" => team.color = Some(read_enum(value, &COLORS)?),
                "NameTagVisibility" => team.name_tag = read_enum(value, &VISIBILITY)?,
                "DeathMessageVisibility" => team.death_message = read_enum(value, &VISIBILITY)?,
                "CollisionRule" => team.collision = read_enum(value, &COLLISION)?,
                "Players" => {
                    for item in entries(fields, "Players")? {
                        let Tag::String(player) = item else {
                            return Err(invalid("invalid scoreboard team member"));
                        };
                        let player = String::from_utf16(player.as_utf16())
                            .map_err(|_| invalid("invalid scoreboard team member name"))?;
                        check_name(&player)?;
                        team.players.push(player);
                    }
                }
                _ => {
                    extra.insert(key.clone(), value.clone());
                }
            }
        }
        Ok((team, extra))
    }

    fn pack(&self, extra: Option<&Compound>) -> Tag {
        let mut fields = extra.cloned().unwrap_or_default();
        fields.insert("Name", Tag::String(self.name.as_str().into()));
        // TeamData.pack always supplies the display name, including when
        // the source record was relying on the literal name default.
        fields.insert("DisplayName", self.display.clone());
        if let Some(id) = self.color {
            fields.insert("TeamColor", Tag::String(COLORS[id as usize].into()));
        }
        if !self.friendly_fire {
            fields.insert("AllowFriendlyFire", Tag::Byte(0));
        }
        if !self.see_invisibles {
            fields.insert("SeeFriendlyInvisibles", Tag::Byte(0));
        }
        for (name, value) in [
            ("MemberNamePrefix", &self.prefix),
            ("MemberNameSuffix", &self.suffix),
        ] {
            if !matches!(value, Tag::String(s) if s.as_utf16().is_empty()) {
                fields.insert(name, value.clone());
            }
        }
        for (name, id, choices) in [
            ("NameTagVisibility", self.name_tag, &VISIBILITY),
            ("DeathMessageVisibility", self.death_message, &VISIBILITY),
            ("CollisionRule", self.collision, &COLLISION),
        ] {
            if id != 0 {
                fields.insert(name, Tag::String(choices[id as usize].into()));
            }
        }
        if !self.players.is_empty() {
            fields.insert(
                "Players",
                Tag::List(
                    self.players
                        .iter()
                        .map(|s| Tag::String(s.as_str().into()))
                        .collect(),
                ),
            );
        }
        Tag::Compound(fields)
    }

    fn modify(&mut self, option: TeamOption) -> io::Result<()> {
        // Only prefix and suffix setters unconditionally notify. Reject
        // invalid or unchanged options before touching the prior value.
        fn set<T: PartialEq>(slot: &mut T, value: T) -> io::Result<()> {
            if *slot == value {
                return Err(invalid("team already has this setting"));
            }
            *slot = value;
            Ok(())
        }
        match option {
            TeamOption::Display(tag) => set(&mut self.display, label(&tag)?)?,
            TeamOption::Prefix(tag) => self.prefix = label(&tag)?,
            TeamOption::Suffix(tag) => self.suffix = label(&tag)?,
            TeamOption::Color(id) if id.is_none_or(|n| (n as usize) < COLORS.len()) => {
                set(&mut self.color, id)?
            }
            TeamOption::FriendlyFire(value) => set(&mut self.friendly_fire, value)?,
            TeamOption::SeeInvisibles(value) => set(&mut self.see_invisibles, value)?,
            TeamOption::NameTag(id) if (id as usize) < VISIBILITY.len() => {
                set(&mut self.name_tag, id)?
            }
            TeamOption::DeathMessage(id) if (id as usize) < VISIBILITY.len() => {
                set(&mut self.death_message, id)?
            }
            TeamOption::Collision(id) if (id as usize) < COLLISION.len() => {
                set(&mut self.collision, id)?
            }
            _ => return Err(invalid("invalid scoreboard team option")),
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Default)]
pub(in crate::play) struct Teams {
    unsupported: bool,
    changed: bool,
    teams: Vec<Team>,
    names: HashMap<String, usize>,
    membership: HashMap<String, usize>,
    extras: HashMap<String, Arc<Compound>>,
}

impl Teams {
    pub fn load(fields: &Compound) -> Self {
        Self::parse(fields).unwrap_or_else(|_| Self {
            unsupported: true,
            ..Self::default()
        })
    }

    fn parse(fields: &Compound) -> io::Result<Self> {
        let mut teams = Self::default();
        let mut positions = HashMap::new();
        let mut order = Vec::new();
        let mut hashes = Vec::new();
        for entry in entries(fields, "Teams")? {
            let Tag::Compound(fields) = entry else {
                return Err(invalid("invalid scoreboard team"));
            };
            let (team, extra) = Team::read(fields)?;
            let index = teams.teams.len();
            if teams.names.insert(team.name.clone(), index).is_some() {
                return Err(invalid("duplicate scoreboard team"));
            }
            if !extra.is_empty() {
                teams.extras.insert(team.name.clone(), Arc::new(extra));
            }
            for (i, member) in team.players.iter().enumerate() {
                // loadPlayerTeam calls addPlayerToTeam, so a later entry
                // supersedes both the previous team and member position.
                positions.insert(member.clone(), (index, i));
            }
            hashes.push(hash(&team.name));
            order = table_order(&hashes, order, Edit::Add(index));
            teams.teams.push(team);
        }
        for (index, team) in teams.teams.iter_mut().enumerate() {
            let mut i = 0;
            team.players.retain(|name| {
                let keep = positions[name] == (index, i);
                i += 1;
                keep
            });
        }
        teams.arrange(order);
        Ok(teams)
    }

    pub fn supported(&self) -> bool {
        !self.unsupported
    }
    pub fn all(&self) -> &[Team] {
        &self.teams
    }
    pub fn get(&self, name: &str) -> Option<&Team> {
        self.names.get(name).map(|&index| &self.teams[index])
    }
    pub fn by_member(&self, member: &str) -> Option<&Team> {
        self.membership.get(member).map(|&index| &self.teams[index])
    }

    pub fn store(&self, fields: &mut Compound) {
        if !self.changed {
            return;
        }
        if self.teams.is_empty() {
            fields.remove("Teams");
        } else {
            // packPlayerTeams uses values().stream(), whose spliterator
            // traverses ascending slots, opposite to PlayerList's iterator.
            fields.insert(
                "Teams",
                Tag::List(
                    self.teams
                        .iter()
                        .rev()
                        .map(|team| team.pack(self.extras.get(&team.name).map(Arc::as_ref)))
                        .collect(),
                ),
            );
        }
    }

    fn index(&self, name: &str) -> io::Result<usize> {
        self.names
            .get(name)
            .copied()
            .ok_or_else(|| invalid("unknown scoreboard team"))
    }

    fn arrange(&mut self, order: Vec<usize>) {
        let mut rows: Vec<_> = self.teams.drain(..).map(Some).collect();
        self.names.clear();
        self.membership.clear();
        for index in order {
            let team = rows[index].take().unwrap();
            self.names.insert(team.name.clone(), self.teams.len());
            for member in &team.players {
                self.membership.insert(member.clone(), self.teams.len());
            }
            self.teams.push(team);
        }
    }

    fn reorder(&mut self, edit: Edit, previous: usize) {
        let hashes: Vec<_> = self.teams.iter().map(|team| hash(&team.name)).collect();
        self.arrange(table_order(&hashes, (0..previous).collect(), edit));
    }

    fn unlink(&mut self, member: &str) -> bool {
        let Some(team) = self.membership.remove(member) else {
            return false;
        };
        self.teams[team].players.retain(|player| player != member);
        true
    }

    pub fn apply(&mut self, action: TeamAction) -> io::Result<Vec<TeamChange>> {
        if !self.supported() {
            return Err(invalid("unsupported saved scoreboard teams"));
        }
        let changes = match action {
            TeamAction::Add(name, label_tag) => {
                check_name(&name)?;
                if self.names.contains_key(&name) {
                    return Err(invalid("team already exists"));
                }
                let display = label_tag.as_ref().map(label).transpose()?;
                let mut team = Team::new(name);
                // TeamCommand creates the default team first, then calls
                // setDisplayName even when the display name was omitted.
                let add = TeamChange::Add(team.clone());
                if let Some(display) = display {
                    team.display = display;
                }
                let modify = TeamChange::Modify(team.clone());
                let index = self.teams.len();
                self.teams.push(team);
                self.reorder(Edit::Add(index), index);
                vec![add, modify]
            }
            TeamAction::Remove(name) => {
                let index = self.index(&name)?;
                self.extras.remove(&name);
                self.reorder(Edit::Remove(index), self.teams.len());
                vec![TeamChange::Remove(name)]
            }
            TeamAction::Join(name, member) => {
                check_name(&member)?;
                let index = self.index(&name)?;
                // Canvas removes any previous association silently, even
                // when rejoining the same team, then appends the member.
                self.unlink(&member);
                self.teams[index].players.push(member.clone());
                self.membership.insert(member.clone(), index);
                vec![TeamChange::Join(name, member)]
            }
            TeamAction::Leave(member) => {
                if !self.unlink(&member) {
                    return Err(invalid("member is not on a team"));
                }
                // One-argument Scoreboard.removePlayerFromTeam bypasses
                // the notifying ServerScoreboard two-argument override.
                Vec::new()
            }
            TeamAction::Modify(name, option) => {
                let index = self.index(&name)?;
                let team = &mut self.teams[index];
                team.modify(option)?;
                vec![TeamChange::Modify(team.parameters())]
            }
        };
        self.changed = true;
        Ok(changes)
    }
}

// Each structural mutation copies the current Object2ObjectOpenHashMap
// before editing it. Iteration follows occupied slots in descending order.
// Members use a separate CopyOnWriteArraySet, retaining insertion order.
enum Edit {
    Add(usize),
    Remove(usize),
}

pub(super) fn hash(name: &str) -> usize {
    let code = name
        .encode_utf16()
        .fold(0u32, |h, c| h.wrapping_mul(31).wrapping_add(u32::from(c)));
    let mixed = code.wrapping_mul(0x9e37_79b9);
    (mixed ^ (mixed >> 16)) as usize
}

fn table_order(hashes: &[usize], mut order: Vec<usize>, edit: Edit) -> Vec<usize> {
    const EMPTY: usize = usize::MAX;
    let capacity = |size: usize| (size * 4).div_ceil(3).max(2).next_power_of_two();
    let put = |slots: &mut [usize], index: usize| {
        let mask = slots.len() - 1;
        let mut i = hashes[index] & mask;
        while slots[i] != EMPTY {
            i = (i + 1) & mask;
        }
        slots[i] = index;
    };
    let count = order.len();
    let mut slots = vec![EMPTY; capacity(count)];
    for index in order.drain(..) {
        put(&mut slots, index);
    }
    match edit {
        Edit::Add(index) => {
            put(&mut slots, index);
            if count >= (slots.len() * 3).div_ceil(4).min(slots.len() - 1) {
                let mut expanded = vec![EMPTY; capacity(count + 2)];
                for index in slots.into_iter().rev().filter(|&i| i != EMPTY) {
                    put(&mut expanded, index);
                }
                slots = expanded;
            }
        }
        Edit::Remove(index) => {
            let mask = slots.len() - 1;
            let mut i = slots.iter().position(|&item| item == index).unwrap();
            slots[i] = EMPTY;
            // Closing the cluster is equivalent to fastutil shiftKeys.
            i = (i + 1) & mask;
            while slots[i] != EMPTY {
                let next = std::mem::replace(&mut slots[i], EMPTY);
                put(&mut slots, next);
                i = (i + 1) & mask;
            }
        }
    }
    order.extend(slots.into_iter().rev().filter(|&i| i != EMPTY));
    order
}

#[test]
fn team_table_copy_and_removal_match_canvas_fastutil_order() -> io::Result<()> {
    use TeamAction::{Add, Remove};
    // Object2ObjectOpenHashMap 8.5.18. The Aa/BB pairs collide, and the
    // two supplementary characters each hash as two UTF-16 units.
    let mut board = Teams::default();
    for name in [
        "Aa", "BB", "plain", "gold", "AaAa", "BBBB", "AaBB", "BBAa", "🙂", "Mira", "temp", "🌲",
        "x", "z", "q",
    ] {
        board.apply(Add(name.into(), None))?;
    }
    for name in ["BBBB", "plain", "Aa", "q"] {
        board.apply(Remove(name.into()))?;
    }
    let expected = [
        "🙂", "BB", "gold", "🌲", "z", "x", "BBAa", "temp", "Mira", "AaAa", "AaBB",
    ];
    assert!(
        board
            .all()
            .iter()
            .map(|team| team.name.as_str())
            .eq(expected)
    );
    let mut fields = Compound::new();
    board.store(&mut fields);
    let saved = entries(&fields, "Teams")?.iter().map(|tag| {
        let Tag::Compound(team) = tag else { panic!() };
        text(team, "Name").unwrap()
    });
    assert!(saved.eq(expected.into_iter().rev()));
    Ok(())
}

#[test]
fn team_unsupported_records_and_rejected_actions_are_non_destructive() -> io::Result<()> {
    use TeamAction::{Add, Join, Leave, Modify};
    let mut record = Compound::new();
    record.insert("Name", Tag::String("alpha".into()));
    record.insert("extension", Tag::Long(77));
    record.insert("NameTagVisibility", Tag::String("future".into()));
    let fields = |team: Compound| {
        [("Teams", Tag::List(vec![Tag::Compound(team)]))]
            .into_iter()
            .collect::<Compound>()
    };
    let mut original = fields(record.clone());
    let mut board = Teams::load(&original);
    assert!(!board.supported());
    assert!(board.apply(Add("beta".into(), None)).is_err());
    board.store(&mut original);
    assert_eq!(original, fields(record.clone()));
    record.remove("NameTagVisibility");
    let mut valid = fields(record);
    let mut board = Teams::load(&valid);
    assert!(board.supported());
    for player in ["Ben", "Ada", "Ben"] {
        board.apply(Join("alpha".into(), player.into()))?;
    }
    assert!(board.apply(Join("missing".into(), "Ben".into())).is_err());
    assert!(
        board
            .apply(Modify("alpha".into(), TeamOption::Collision(4)))
            .is_err()
    );
    assert_eq!(board.by_member("Ben").unwrap().players, ["Ada", "Ben"]);
    assert!(board.by_member("ben").is_none());
    assert!(board.apply(Leave("Ada".into()))?.is_empty());
    board.store(&mut valid);
    let Tag::Compound(team) = &entries(&valid, "Teams")?[0] else {
        panic!()
    };
    assert_eq!(team.get("extension"), Some(&Tag::Long(77)));
    assert_eq!(Teams::load(&valid).get("alpha").unwrap().players, ["Ben"]);
    Ok(())
}
