//! Declarative EXIF display rules. Filesystem access belongs to the application.
use serde::Deserialize;
use std::{collections::BTreeMap, sync::OnceLock};

const BUILTIN: &str = include_str!("../../../data/exif_rules.json");

#[derive(Clone, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Rules {
    empty_placeholders: Vec<String>,
    make_aliases: BTreeMap<String, String>,
    camera_overrides: Vec<Camera>,
    lens_overrides: Vec<Lens>,
}
#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct Camera {
    make: Option<String>,
    model: String,
    display: String,
}
#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct Lens {
    make: Option<String>,
    camera: Option<String>,
    raw: String,
    display: String,
}

fn matches(selector: &Option<String>, choices: &[&str]) -> bool {
    selector
        .as_ref()
        .is_none_or(|s| choices.iter().any(|c| s.trim().eq_ignore_ascii_case(c)))
}

impl Rules {
    pub fn builtin() -> &'static Self {
        static RULES: OnceLock<Rules> = OnceLock::new();
        RULES.get_or_init(|| serde_json::from_str(BUILTIN).expect("invalid embedded EXIF rules"))
    }
    /// User entries match first, in file order. Missing sections inherit defaults.
    pub fn with_overrides(&self, json: &str) -> Result<Self, serde_json::Error> {
        let mut user: Self = serde_json::from_str(json)?;
        user.empty_placeholders
            .extend(self.empty_placeholders.iter().cloned());
        user.make_aliases
            .retain(|k, v| !k.trim().is_empty() && !v.trim().is_empty());
        for (k, v) in &self.make_aliases {
            if !user
                .make_aliases
                .keys()
                .any(|key| key.trim().eq_ignore_ascii_case(k))
            {
                user.make_aliases.insert(k.clone(), v.clone());
            }
        }
        user.camera_overrides
            .retain(|r| !r.model.trim().is_empty() && !r.display.trim().is_empty());
        user.lens_overrides
            .retain(|r| !r.raw.trim().is_empty() && !r.display.trim().is_empty());
        user.camera_overrides
            .extend(self.camera_overrides.iter().cloned());
        user.lens_overrides
            .extend(self.lens_overrides.iter().cloned());
        Ok(user)
    }
    pub fn is_empty(&self, text: &str) -> bool {
        let text = text.trim();
        text.is_empty()
            || self
                .empty_placeholders
                .iter()
                .any(|s| s.trim().eq_ignore_ascii_case(text))
    }
    fn make<'a>(&'a self, raw: &'a str) -> &'a str {
        self.make_aliases
            .iter()
            .find(|(k, _)| k.trim().eq_ignore_ascii_case(raw))
            .map_or(raw, |(_, v)| v.trim())
    }
    pub fn camera(&self, make: &str, model: &str) -> String {
        let alias = self.make(make);
        if let Some(r) = self.camera_overrides.iter().find(|r| {
            matches(&r.make, &[make, alias]) && r.model.trim().eq_ignore_ascii_case(model)
        }) {
            return r.display.trim().to_owned();
        }
        if [make, alias].iter().any(|prefix| {
            !prefix.is_empty()
                && model
                    .get(..prefix.len())
                    .is_some_and(|s| s.eq_ignore_ascii_case(prefix))
        }) {
            return model.to_owned();
        }
        format!("{alias} {model}").trim().to_owned()
    }
    pub fn lens(&self, make: &str, model: &str, camera: &str, raw: &str) -> String {
        self.lens_overrides
            .iter()
            .find(|r| {
                r.raw.trim().eq_ignore_ascii_case(raw)
                    && matches(&r.make, &[make, self.make(make)])
                    && matches(&r.camera, &[model, camera])
            })
            .map_or(raw, |r| r.display.trim())
            .to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn valid_builtin_rules() {
        let r = Rules::builtin();
        let unique = |items: Vec<String>| {
            let mut seen = std::collections::HashSet::new();
            for item in items {
                assert!(
                    !item.trim().is_empty() && seen.insert(item.trim().to_ascii_lowercase()),
                    "{item}"
                );
            }
        };
        unique(r.empty_placeholders.clone());
        unique(r.make_aliases.keys().cloned().collect());
        assert!(r.make_aliases.values().all(|s| !s.trim().is_empty()));
        unique(
            r.camera_overrides
                .iter()
                .map(|v| {
                    assert!(!v.model.trim().is_empty() && !v.display.trim().is_empty());
                    format!("{:?}/{}", v.make, v.model)
                })
                .collect(),
        );
        unique(
            r.lens_overrides
                .iter()
                .map(|v| {
                    assert!(!v.raw.trim().is_empty() && !v.display.trim().is_empty());
                    format!("{:?}/{:?}/{}", v.make, v.camera, v.raw)
                })
                .collect(),
        );
        for s in [" n/a ", "UNKNOWN", "none", "--", "  "] {
            assert!(r.is_empty(s));
        }
        assert_eq!(r.camera("Canon", "Canon EOS R5"), "Canon EOS R5");
        assert_eq!(r.camera("NIKON CORPORATION", "NIKON Z 6"), "NIKON Z 6");
        assert_eq!(r.camera("", "X-T3"), "X-T3");
    }
    #[test]
    fn local_rules_precede_defaults() {
        let base = Rules::builtin();
        assert!(base.with_overrides("{").is_err());
        let r=base.with_overrides(r#"{
            "make_aliases":{"sony":"Alpha"},
            "empty_placeholders":["unset"],
            "camera_overrides":[{"make":"alpha","model":"model A","display":"Body"}],
            "lens_overrides":[{"make":"SONY","camera":"body","raw":"Kit","display":"Prime"},{"raw":"kit","display":"Standard"}]
        }"#).unwrap();
        assert!(r.is_empty("UNSET") && r.is_empty("----"));
        assert_eq!(r.camera("SONY", "B"), "Alpha B");
        assert_eq!(r.camera("FUJIFILM", "X-T3"), "Fujifilm X-T3");
        assert_eq!(r.camera("SONY", "MODEL A"), "Body");
        assert_eq!(r.lens("sony", "Model A", "Body", "KIT"), "Prime");
        assert_eq!(r.lens("Other", "Model A", "Body", "KIT"), "Standard");
        assert_eq!(base.camera("SONY", "B"), "Sony B");
    }
}
