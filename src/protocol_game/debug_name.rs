use std::borrow::Cow;

use crate::random::{LegacyRandomSource, RandomSource};

const FIRST: [&str; 33] = [
    "Slim", "Far", "River", "Silly", "Fat", "Thin", "Fish", "Bat", "Dark", "Oak", "Sly", "Bush",
    "Zen", "Bark", "Cry", "Slack", "Soup", "Grim", "Hook", "Dirt", "Mud", "Sad", "Hard", "Crook",
    "Sneak", "Stink", "Weird", "Fire", "Soot", "Soft", "Rough", "Cling", "Scar",
];

const SECOND: [&str; 30] = [
    "Fox", "Tail", "Jaw", "Whisper", "Twig", "Root", "Finder", "Nose", "Brow", "Blade", "Fry",
    "Seek", "Wart", "Tooth", "Foot", "Leaf", "Stone", "Fall", "Face", "Tongue", "Voice", "Lip",
    "Mouth", "Snail", "Toe", "Ear", "Hair", "Beard", "Shirt", "Fist",
];

pub fn debug_entity_name(uuid: [u8; 16]) -> String {
    let hash = uuid.chunks_exact(4).fold(0, |bits, chunk| {
        bits ^ i32::from_be_bytes([chunk[0], chunk[1], chunk[2], chunk[3]])
    });
    let mut random = LegacyRandomSource::new(i64::from(hash >> 2));
    let first = FIRST[random.next_bounded(FIRST.len() as i32) as usize];
    let second = SECOND[random.next_bounded(SECOND.len() as i32) as usize];
    [first, second].concat()
}

/// Choose the plain player name, the custom entity name, or the UUID-based name.
pub fn debug_entity_display_name<'a>(
    uuid: [u8; 16],
    player_name: Option<&'a str>,
    custom_name: Option<&'a str>,
) -> Cow<'a, str> {
    player_name
        .or(custom_name)
        .map_or_else(|| Cow::Owned(debug_entity_name(uuid)), Cow::Borrowed)
}
