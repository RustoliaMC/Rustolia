//! Read and write the dedicated server's Java properties EULA file.

use super::core::unix_millis;
use super::players::CivilTime;
use std::{
    fs, io,
    path::{Path, PathBuf},
    time::SystemTime,
};

const COMMENT: &str = "#By changing the setting below to TRUE you are indicating your agreement to our EULA (https://aka.ms/MinecraftEULA).";

pub struct Eula {
    file: PathBuf,
    agreed: bool,
}

impl Eula {
    pub fn load(
        file: impl Into<PathBuf>,
        running_in_ide: bool,
        mut warn: impl FnMut(&Path, &io::Error),
    ) -> Self {
        let file = file.into();
        let agreed = running_in_ide
            || match fs::read(&file).and_then(|data| Self::parse(&data)) {
                Ok(agreed) => agreed,
                Err(error) => {
                    warn(&file, &error);
                    if let Err(error) = Self::save_defaults(&file, SystemTime::now()) {
                        warn(&file, &error);
                    }
                    false
                }
            };
        Self { file, agreed }
    }
    pub fn path(&self) -> &Path {
        &self.file
    }
    pub fn has_agreed(&self) -> bool {
        self.agreed
    }

    pub fn save_defaults(file: &Path, now: SystemTime) -> io::Result<()> {
        let seconds = unix_millis(now).div_euclid(1000) as i64;
        let time = CivilTime::from_seconds(seconds, 0);
        fs::write(
            file,
            format!("{COMMENT}\n#{}\neula=false\n", time.java_date(seconds)),
        )
    }

    pub fn parse(bytes: &[u8]) -> io::Result<bool> {
        const WHITESPACE: [char; 3] = [' ', '\t', '\x0c'];
        let contents: String = bytes.iter().copied().map(char::from).collect();
        let contents = contents.replace("\r\n", "\n");
        let mut logical = String::new();
        let mut continuing = false;
        let mut agreed = false;
        for line in contents.split_terminator(['\r', '\n']) {
            let line = line.trim_start_matches(WHITESPACE);
            if !continuing && (line.is_empty() || line.starts_with(['#', '!'])) {
                continue;
            }
            logical.push_str(line);
            continuing = line.bytes().rev().take_while(|&c| c == b'\\').count() % 2 == 1;
            if continuing {
                logical.pop();
            } else {
                parse_property(&logical, &mut agreed)?;
                logical.clear();
            }
        }
        if continuing {
            parse_property(&logical, &mut agreed)?;
        }
        Ok(agreed)
    }
}

fn parse_property(line: &str, agreed: &mut bool) -> io::Result<()> {
    const WHITESPACE: [char; 3] = [' ', '\t', '\x0c'];
    let mut escaped = false;
    let end = line
        .char_indices()
        .find_map(|(i, ch)| {
            if !escaped && (matches!(ch, '=' | ':') || WHITESPACE.contains(&ch)) {
                return Some(i);
            }
            escaped = !escaped && ch == '\\';
            None
        })
        .unwrap_or(line.len());
    let rest = line[end..].trim_start_matches(WHITESPACE);
    let value = rest
        .strip_prefix(['=', ':'])
        .unwrap_or(rest)
        .trim_start_matches(WHITESPACE);
    let key = decode(&line[..end])?;
    let value = decode(value)?;
    if key == "eula" {
        *agreed = value.eq_ignore_ascii_case("true");
    }
    Ok(())
}

fn decode(text: &str) -> io::Result<String> {
    let mut chars = text.chars();
    let mut units = Vec::with_capacity(text.len());
    while let Some(ch) = chars.next() {
        let unit = if ch == '\\' {
            match chars.next() {
                Some('u') => {
                    let mut unit = 0;
                    for _ in 0..4 {
                        let digit =
                            chars.next().and_then(|ch| ch.to_digit(16)).ok_or_else(|| {
                                io::Error::new(
                                    io::ErrorKind::InvalidData,
                                    "malformed Unicode escape",
                                )
                            })?;
                        unit = unit * 16 + digit as u16;
                    }
                    unit
                }
                Some('n') => 10,
                Some('r') => 13,
                Some('t') => 9,
                Some('f') => 12,
                Some(ch) => ch as u16,
                None => break,
            }
        } else {
            ch as u16
        };
        units.push(unit);
    }
    Ok(String::from_utf16_lossy(&units))
}
