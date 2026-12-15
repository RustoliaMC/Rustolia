//! Translation aliases are applied in resource order.
use std::{collections::HashMap, io::Read};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DeprecatedTranslationsInfo {
    pub removed: Vec<String>,
    pub renamed: Vec<(String, String)>,
}
impl DeprecatedTranslationsInfo {
    pub const EMPTY: Self = Self {
        removed: Vec::new(),
        renamed: Vec::new(),
    };
    pub const DEFAULT_RESOURCE: &'static str = "/assets/minecraft/lang/deprecated.json";

    pub fn load_from_json(source: impl Read) -> Result<Self, serde_json::Error> {
        use serde::de::Error as _;
        use serde_json::Value;
        let mut value: serde_json::Map<String, Value> = serde_json::from_reader(source)?;
        let removed = serde_json::from_value(value.remove("removed").unwrap_or(Value::Null))?;
        let renamed = match value.remove("renamed") {
            Some(Value::Object(aliases)) => aliases
                .into_iter()
                .map(|(from, to)| Ok((from, serde_json::from_value(to)?)))
                .collect::<Result<_, serde_json::Error>>()?,
            _ => return Err(serde_json::Error::custom("renamed must be an object")),
        };
        Ok(Self { removed, renamed })
    }
    pub fn to_json(&self) -> serde_json::Value {
        let renamed: serde_json::Map<_, _> = self
            .renamed
            .iter()
            .map(|(from, to)| (from.clone(), to.clone().into()))
            .collect();
        serde_json::json!({ "removed": self.removed, "renamed": renamed })
    }
    pub fn load_from_resource(
        path: &str,
        open: impl FnOnce(&str) -> std::io::Result<Option<Box<dyn Read>>>,
        report: impl FnOnce(&str, &dyn std::error::Error),
    ) -> Self {
        match open(path) {
            Ok(Some(source)) => match Self::load_from_json(source) {
                Ok(info) => info,
                Err(error) => {
                    report(path, &error);
                    Self::EMPTY
                }
            },
            Ok(None) => Self::EMPTY,
            Err(error) => {
                report(path, &error);
                Self::EMPTY
            }
        }
    }
    pub fn load_from_default_resource(
        open: impl FnOnce(&str) -> std::io::Result<Option<Box<dyn Read>>>,
        report: impl FnOnce(&str, &dyn std::error::Error),
    ) -> Self {
        Self::load_from_resource(Self::DEFAULT_RESOURCE, open, report)
    }
    pub fn apply_to_map(
        &self,
        translations: &mut HashMap<String, String>,
        mut missing: impl FnMut(&str),
    ) {
        for key in &self.removed {
            translations.remove(key);
        }
        for (from, to) in &self.renamed {
            if let Some(value) = translations.remove(from) {
                translations.insert(to.clone(), value);
            } else {
                missing(from);
                translations.remove(to);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn alias_application_is_ordered_and_clears_destinations_for_missing_sources() {
        let json = br#"{"removed":["old"],"renamed":{"b":"a","a":"c","missing":"d"}}"#;
        let info = DeprecatedTranslationsInfo::load_from_json(json.as_slice()).unwrap();
        let mut translations = HashMap::from([
            ("old".into(), "obsolete".into()),
            ("b".into(), "kept".into()),
            ("d".into(), "removed".into()),
        ]);
        let mut missing = Vec::new();
        info.apply_to_map(&mut translations, |key| missing.push(key.to_owned()));
        assert_eq!(translations, HashMap::from([("c".into(), "kept".into())]));
        assert_eq!(missing, ["missing"]);
    }
}
