//! Synchronous admission operations on the configured login roster.

use super::{containers::VisitWord, menus::ReadWord};
use crate::plugins::admission_access;
use rustolia::play::{BanRecord, BanTarget};

const MAX_TEXT: usize = 32_767;
const MAX_REQUEST: usize = 1 + 16 + 3 * (4 + MAX_TEXT) + 16;
const UNAVAILABLE: i32 = -2;
const NO_DATE: i64 = i64::MIN;

fn boolean(value: i32) -> Option<bool> {
    match value {
        0 => Some(false),
        1 => Some(true),
        _ => None,
    }
}

fn ip_list(kind: i32) -> Option<bool> {
    match kind {
        0 | 1 => Some(false), // NAME and PROFILE share the UUID list.
        2 => Some(true),
        _ => None,
    }
}

pub(crate) fn control(op: i32, value: i32) -> Option<i32> {
    let value = boolean(value)?;
    if !(0..=5).contains(&op) {
        return None;
    }
    let Some(access) = admission_access()? else {
        return Some(UNAVAILABLE);
    };
    match op {
        0 => Some(1),
        1 => Some(i32::from(access.has_whitelist())),
        2 => access.set_whitelist(value).ok().map(|()| 0),
        3 => Some(i32::from(access.is_whitelist_enforced())),
        4 => {
            access.set_whitelist_enforced(value);
            Some(0)
        }
        5 => access.reload_whitelist().ok().map(|()| 0),
        _ => None,
    }
}

struct Input<'a>(&'a [u8]);

impl Input<'_> {
    fn take<const N: usize>(&mut self) -> Option<[u8; N]> {
        self.bytes(N)?.try_into().ok()
    }

    fn bytes(&mut self, length: usize) -> Option<&[u8]> {
        let (value, rest) = self.0.split_at_checked(length)?;
        self.0 = rest;
        Some(value)
    }

    fn text(&mut self) -> Option<String> {
        let length = usize::try_from(i32::from_be_bytes(self.take()?)).ok()?;
        self.string(length)
    }

    fn nullable_text(&mut self) -> Option<Option<String>> {
        let length = i32::from_be_bytes(self.take()?);
        if length == -1 {
            return Some(None);
        }
        self.string(usize::try_from(length).ok()?).map(Some)
    }

    fn string(&mut self, length: usize) -> Option<String> {
        if length > MAX_TEXT {
            return None;
        }
        String::from_utf8(self.bytes(length)?.to_vec()).ok()
    }

    fn identity(&mut self) -> Option<(Option<[u8; 16]>, String)> {
        let uuid = match self.take::<1>()?[0] {
            0 => None,
            1 => Some(self.take()?),
            _ => return None,
        };
        Some((uuid, self.text()?))
    }
}

fn target(ip: bool, uuid: Option<[u8; 16]>, name: &str) -> Option<BanTarget<'_>> {
    match (ip, uuid) {
        (true, None) if !name.is_empty() => Some(BanTarget::Ip(name)),
        (false, Some(id)) => Some(BanTarget::Player(id)),
        _ => None,
    }
}

pub(crate) fn edit(op: i32, kind: i32, length: i32, read: ReadWord) -> Option<i32> {
    let length = usize::try_from(length)
        .ok()
        .filter(|&n| (5..=MAX_REQUEST).contains(&n))?;
    let ip = ip_list(kind)?;
    if !(0..=5).contains(&op) || (ip && op < 3) {
        return None;
    }
    let Some(access) = admission_access()? else {
        return Some(UNAVAILABLE);
    };
    let mut payload = Vec::with_capacity(length);
    for offset in (0..length).step_by(8) {
        let word = read(offset as i32).to_be_bytes();
        payload.extend_from_slice(&word[..(length - offset).min(8)]);
    }
    let mut input = Input(&payload);
    let (uuid, name) = input.identity()?;
    let target = target(ip, uuid, &name)?;
    if op == 4 {
        let created_ms = i64::from_be_bytes(input.take()?);
        let expires_ms = i64::from_be_bytes(input.take()?);
        let reason = input.nullable_text()?;
        let source = input.text()?;
        if !input.0.is_empty() {
            return None;
        }
        return access
            .add_ban(BanRecord {
                uuid,
                target: name,
                created_ms,
                expires_ms: (expires_ms != NO_DATE).then_some(expires_ms),
                reason,
                source,
            })
            .ok()
            .map(|()| 0);
    }
    if !input.0.is_empty() {
        return None;
    }
    match op {
        0 => Some(i32::from(access.is_whitelisted(uuid?))),
        1 | 2 => access
            .set_whitelisted(uuid?, &name, op == 1)
            .ok()
            .map(|()| 0),
        3 => Some(i32::from(access.is_banned(target))),
        5 => access.pardon(target).ok().map(|()| 0),
        _ => None,
    }
}

fn identity(row: &mut Vec<u8>, id: Option<[u8; 16]>, name: &str) -> Option<()> {
    row.push(u8::from(id.is_some()));
    if let Some(id) = id {
        row.extend(id);
    }
    text(row, name)
}

fn text(row: &mut Vec<u8>, value: &str) -> Option<()> {
    if value.len() > MAX_TEXT {
        return None;
    }
    row.extend((value.len() as i32).to_be_bytes());
    row.extend(value.as_bytes());
    Some(())
}

fn visit_row(row: &[u8], visit: VisitWord) {
    for (index, bytes) in row.chunks(8).enumerate() {
        let mut word = [0; 8];
        word[..bytes.len()].copy_from_slice(bytes);
        visit(
            row.len() as i32,
            (index * 8) as i32,
            i64::from_be_bytes(word),
        );
    }
}

pub(crate) fn entries(kind: i32, visit: VisitWord) -> Option<i32> {
    let ip = if kind == -1 { false } else { ip_list(kind)? };
    let Some(access) = admission_access()? else {
        return Some(UNAVAILABLE);
    };
    let mut row = Vec::new();
    if kind == -1 {
        for (uuid, name) in access.whitelisted_entries() {
            row.clear();
            identity(&mut row, Some(uuid), &name)?;
            visit_row(&row, visit);
        }
    } else {
        for ban in access.ban_entries(ip).ok()? {
            row.clear();
            identity(&mut row, ban.uuid, &ban.target)?;
            row.extend(ban.created_ms.to_be_bytes());
            row.extend(ban.expires_ms.unwrap_or(NO_DATE).to_be_bytes());
            if let Some(reason) = &ban.reason {
                text(&mut row, reason)?;
            } else {
                row.extend((-1_i32).to_be_bytes());
            }
            text(&mut row, &ban.source)?;
            visit_row(&row, visit);
        }
    }
    Some(0)
}
