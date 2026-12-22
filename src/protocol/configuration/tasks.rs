//! Optional vanilla configuration tasks, resolved once per server.
use super::prompt;
use crate::properties::ServerProperties;
use crate::protocol::{custom, invalid, name_uuid};
use std::{collections::VecDeque, fs, io, path::Path};

#[derive(Clone, Default)]
pub struct ConfigurationTasks {
    pub clicks: std::sync::Arc<custom::ClickCallbacks>,
    // Keep directory enumeration order for the last-resort language fallback.
    codes: Vec<(String, String)>,
    pub(super) pack: Option<ResourcePack>,
    pub(super) bug_link: Option<String>,
}

impl ConfigurationTasks {
    pub fn load(properties: &ServerProperties, root: &Path) -> io::Result<Self> {
        Ok(Self {
            clicks: Default::default(),
            codes: if properties.enable_code_of_conduct {
                read_codes(&root.join("codeofconduct"))?
            } else {
                Vec::new()
            },
            pack: ResourcePack::from_properties(properties),
            bug_link: custom::bug_link(&properties.bug_report_link),
        })
    }

    pub(crate) fn pack_response(data: &[u8]) -> io::Result<Option<([u8; 16], u8)>> {
        match custom::pack_status(data) {
            Ok(response) => Ok(Some(response)),
            Err(error) => {
                // An unknown action is an extension if the UUID and action
                // still form a complete response.
                if let Some((_, mut action)) = data.split_first_chunk::<16>()
                    && crate::protocol::varint(&mut action, 5).is_ok_and(|id| id > 7)
                    && action.is_empty()
                {
                    return Ok(None);
                }
                Err(error)
            }
        }
    }

    pub(crate) fn track_pack(pending: &mut VecDeque<([u8; 16], u8)>, push: bool, payload: &[u8]) {
        if push {
            let Some((id, _)) = payload.split_first_chunk::<16>() else {
                return;
            };
            pending.retain(|(uuid, _)| uuid != id);
            if pending.len() == 4096 {
                pending.pop_front();
            }
            pending.push_back((*id, 0));
        } else if let [0] = payload {
            pending.clear();
        } else if let Some((&1, rest)) = payload.split_first()
            && let Ok(id) = <&[u8; 16]>::try_from(rest)
        {
            pending.retain(|(uuid, _)| uuid != id);
        }
    }

    pub(crate) fn accept_pack_response(
        pending: &mut VecDeque<([u8; 16], u8)>,
        id: [u8; 16],
        action: u8,
    ) -> bool {
        let Some(index) = pending.iter().position(|(uuid, _)| *uuid == id) else {
            return false;
        };
        if matches!(action, 3 | 4) {
            let (_, seen) = &mut pending[index];
            let flag = 1 << action;
            if *seen & flag != 0 {
                return false;
            }
            *seen |= flag;
        } else {
            pending.remove(index);
        }
        true
    }

    pub(super) fn is_empty(&self) -> bool {
        self.codes.is_empty() && self.pack.is_none()
    }

    pub(super) fn conduct(&self, language: &str) -> Option<&str> {
        let find = |name: &str| self.codes.iter().find(|(key, _)| key == name);
        find(&language.to_lowercase())
            .or_else(|| find("en_us"))
            .or_else(|| self.codes.first())
            .map(|(_, text)| text.as_str())
    }
}

fn read_codes(dir: &Path) -> io::Result<Vec<(String, String)>> {
    if !fs::symlink_metadata(dir)?.is_dir() {
        return Err(invalid("expected a codeofconduct directory"));
    }
    let dir = dir.canonicalize()?;
    let mut codes = Vec::new();
    for file in fs::read_dir(&dir)? {
        let file = file?;
        let filename = file.file_name();
        let Some(language) = filename.to_str().and_then(|s| s.strip_suffix(".txt")) else {
            continue;
        };
        let path = file.path().canonicalize()?;
        if path.parent() != Some(&dir) || !path.is_file() {
            return Err(invalid(
                "code of conduct must be a file inside codeofconduct",
            ));
        }
        let language = language.to_lowercase();
        if codes.iter().any(|(key, _)| key == &language) {
            return Err(invalid("duplicate code of conduct language"));
        }
        let text = fs::read_to_string(path)?
            .replace("\r\n", "\n")
            .replace('\r', "\n");
        // Files.readAllLines followed by String.join removes one final separator.
        let text = text.strip_suffix('\n').unwrap_or(&text);
        let is_color_code =
            |ch: &char| matches!(ch.to_ascii_lowercase(), '0'..='9' | 'a'..='f' | 'k'..='o' | 'r');
        let mut chars = text.chars().peekable();
        let mut stripped = String::new();
        while let Some(c) = chars.next() {
            if c != '§' || chars.next_if(is_color_code).is_none() {
                stripped.push(c);
            }
        }
        codes.push((language, stripped));
    }
    Ok(codes)
}

#[derive(Clone)]
pub(super) struct ResourcePack {
    id: [u8; 16],
    pub(super) required: bool,
    // Canvas reports an oversized hash when the task starts, after registry sync.
    pub(super) payload: Option<Vec<u8>>,
}

// UUID.fromString also accepts shortened fields, e.g. "1-2-3-4-5".
fn parse_id(id: &str) -> Option<[u8; 16]> {
    if id.len() > 36 {
        return None;
    }
    let mut fields = id.split('-');
    let mut uuid = 0_u128;
    for bits in [32, 16, 16, 16, 48] {
        let value = i64::from_str_radix(fields.next()?, 16).ok()?;
        uuid = (uuid << bits) | (value as u128 & ((1 << bits) - 1));
    }
    fields.next().is_none().then_some(uuid.to_be_bytes())
}

impl ResourcePack {
    fn from_properties(properties: &ServerProperties) -> Option<Self> {
        let url = &properties.resource_pack;
        if url.is_empty() {
            return None;
        }
        let id = if properties.resource_pack_id.is_empty() {
            name_uuid(url.as_bytes())
        } else {
            parse_id(&properties.resource_pack_id)?
        };
        let required = properties.require_resource_pack;
        let hash = &properties.resource_pack_hash;
        let prompt = prompt::encode(&properties.resource_pack_prompt);
        let payload =
            custom::pack_push(id, url, hash, required, prompt.as_deref()).map(|p| p.payload);
        Some(Self {
            id,
            required,
            payload,
        })
    }
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum PackReply {
    Ignore,
    Wait,
    Finish,
    Disconnect,
}

#[cfg(test)]
fn response(pack: Option<&ResourcePack>, data: &[u8]) -> io::Result<PackReply> {
    Ok(
        ConfigurationTasks::pack_response(data)?.map_or(PackReply::Ignore, |(id, action)| {
            pack_reply(pack, id, action)
        }),
    )
}

pub(super) fn pack_reply(pack: Option<&ResourcePack>, id: [u8; 16], action: u8) -> PackReply {
    let Some(pack) = pack.filter(|pack| pack.id == id) else {
        return PackReply::Ignore;
    };
    match action {
        1 if pack.required => PackReply::Disconnect,
        3 | 4 => PackReply::Wait,
        _ => PackReply::Finish,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use PackReply::{Disconnect, Finish, Ignore, Wait};

    #[test]
    fn required_decline_and_terminal_status_require_the_offered_id() {
        for required in [false, true] {
            let pack = ResourcePack {
                id: [4; 16],
                required,
                payload: None,
            };
            for action in 0..8 {
                let mut status = vec![4; 16];
                status.push(action);
                let expected = match action {
                    1 if required => Disconnect,
                    3 | 4 => Wait,
                    _ => Finish,
                };
                assert_eq!(response(Some(&pack), &status).unwrap(), expected);
                status[8] ^= 1;
                assert_eq!(response(Some(&pack), &status).unwrap(), Ignore);
                assert_eq!(response(None, &status).unwrap(), Ignore);
            }
        }
        for status in [vec![0; 15], vec![0; 16], vec![0; 18], vec![128; 17]] {
            assert!(response(None, &status).is_err());
        }
    }

    #[test]
    fn pack_responses_ignore_unknown_actions_and_are_idempotent_per_offer() {
        assert_eq!(response(None, &[8; 17]).unwrap(), Ignore);
        let mut pending = VecDeque::new();
        let first = [1; 16];
        let second = [2; 16];
        ConfigurationTasks::track_pack(&mut pending, true, &first);
        ConfigurationTasks::track_pack(&mut pending, true, &second);
        assert!(!ConfigurationTasks::accept_pack_response(
            &mut pending,
            [3; 16],
            1
        ));
        assert!(ConfigurationTasks::accept_pack_response(
            &mut pending,
            first,
            3
        ));
        assert!(ConfigurationTasks::accept_pack_response(
            &mut pending,
            first,
            4
        ));
        assert!(!ConfigurationTasks::accept_pack_response(
            &mut pending,
            first,
            3
        ));
        assert!(ConfigurationTasks::accept_pack_response(
            &mut pending,
            first,
            0
        ));
        assert!(!ConfigurationTasks::accept_pack_response(
            &mut pending,
            first,
            1
        ));
        ConfigurationTasks::track_pack(&mut pending, false, &[0]);
        assert!(!ConfigurationTasks::accept_pack_response(
            &mut pending,
            second,
            0
        ));
    }

    #[test]
    fn code_of_conduct_uses_normalized_locale_then_english_then_first_file() {
        let base = tempfile::tempdir().unwrap();
        let root = base.path();
        let off = ServerProperties::from_bytes(b"").unwrap();
        assert!(ConfigurationTasks::load(&off, root).unwrap().is_empty());
        let on = off
            .with_overrides([("enable-code-of-conduct", "true")])
            .unwrap();
        assert!(ConfigurationTasks::load(&on, root).is_err());
        let codes = root.join("codeofconduct");
        fs::create_dir(&codes).unwrap();
        fs::write(codes.join("readme.TXT"), "ignored").unwrap();
        assert!(ConfigurationTasks::load(&on, root).unwrap().is_empty());
        fs::write(codes.join("FR_fr.txt"), "§dSalut §K§x\r\n\rFin§R\n\n").unwrap();
        let fr = ConfigurationTasks::load(&on, root).unwrap();
        assert_eq!(fr.conduct("de_de"), Some("Salut §x\n\nFin\n"));
        fs::write(codes.join("eN_Us.txt"), "Welcome").unwrap();
        let both = ConfigurationTasks::load(&on, root).unwrap();
        assert_eq!(both.conduct("fr_FR"), fr.conduct("de_de"));
        assert_eq!(both.conduct("de_de"), Some("Welcome"));
        fs::write(codes.join("bad.txt"), [0xff]).unwrap();
        assert!(ConfigurationTasks::load(&on, root).is_err());
        assert!(ConfigurationTasks::load(&off, root).unwrap().is_empty());
    }

    #[cfg(unix)]
    #[test]
    fn conduct_rejects_links_outside_the_directory_and_duplicate_languages() {
        use std::os::unix::fs::symlink;
        let base = tempfile::tempdir().unwrap();
        let codes = base.path().join("codeofconduct");
        let real = base.path().join("elsewhere");
        fs::create_dir(&real).unwrap();
        let external = real.join("other.txt");
        fs::write(&external, "ignore").unwrap();
        symlink(&real, &codes).unwrap();
        assert!(read_codes(&codes).is_err());
        fs::remove_file(&codes).unwrap();
        fs::create_dir(&codes).unwrap();
        symlink(&external, codes.join("example.txt")).unwrap();
        assert!(read_codes(&codes).is_err());
        fs::remove_file(codes.join("example.txt")).unwrap();
        fs::write(codes.join("en_us.txt"), "local").unwrap();
        if !codes.join("EN_us.txt").exists() {
            fs::write(codes.join("EN_us.txt"), "duplicate").unwrap();
            assert!(read_codes(&codes).is_err());
        }
    }
}
