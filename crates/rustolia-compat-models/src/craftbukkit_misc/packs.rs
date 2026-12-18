use super::{Uuid, profile::format_uuid};
use std::fmt;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CraftResourcePack {
    pub id: Uuid,
    pub url: String,
    pub hash: String,
    pub legacy_prompt: Option<String>,
    pub required: bool,
}

impl CraftResourcePack {
    pub fn prompt(&self) -> &str {
        self.legacy_prompt.as_deref().unwrap_or("")
    }
}

impl fmt::Display for CraftResourcePack {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "CraftResourcePack{{id={},url={},hash={},prompt={},required={}}}",
            format_uuid(self.id),
            self.url,
            self.hash,
            self.prompt(),
            self.required
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn absent_prompt_becomes_empty() {
        let pack = CraftResourcePack {
            id: 0,
            url: "https://example.org/pack.zip".into(),
            hash: "abc".into(),
            legacy_prompt: None,
            required: true,
        };
        assert_eq!(pack.prompt(), "");
        assert_eq!(
            pack.to_string(),
            "CraftResourcePack{id=00000000-0000-0000-0000-000000000000,url=https://example.org/pack.zip,hash=abc,prompt=,required=true}"
        );
    }
}
