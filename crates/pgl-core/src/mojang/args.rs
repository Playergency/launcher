//! Launch arguments: rule filtering and `${placeholder}` expansion.

use crate::{
    error::{Error, Result},
    mojang::rules::{Env, Rule, allowed},
};
use serde::Deserialize;
use std::collections::HashMap;

/// A plain string, or a value (one string or several) guarded by rules.
#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
pub enum ArgEntry {
    Plain(String),
    Ruled {
        #[serde(default)]
        rules: Option<Vec<Rule>>,
        value: ArgValue,
    },
}

#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
pub enum ArgValue {
    One(String),
    Many(Vec<String>),
}

/// The templates of every entry whose rules allow it, in order.
pub fn resolve(entries: &[ArgEntry], env: &Env) -> Vec<String> {
    let mut out = Vec::new();
    for e in entries {
        match e {
            ArgEntry::Plain(s) => out.push(s.clone()),
            ArgEntry::Ruled { rules, value } => {
                if allowed(rules.as_deref(), env) {
                    match value {
                        ArgValue::One(s) => out.push(s.clone()),
                        ArgValue::Many(v) => out.extend(v.iter().cloned()),
                    }
                }
            }
        }
    }
    out
}

/// Replace every `${name}` with its value; an unknown name is an error.
pub fn expand(templates: &[String], vars: &HashMap<&str, String>) -> Result<Vec<String>> {
    templates.iter().map(|t| expand_one(t, vars)).collect()
}

fn expand_one(t: &str, vars: &HashMap<&str, String>) -> Result<String> {
    let mut out = String::with_capacity(t.len());
    let mut rest = t;
    while let Some(start) = rest.find("${") {
        out.push_str(&rest[..start]);
        let after = &rest[start + 2..];
        let Some(end) = after.find('}') else {
            // No closing brace: not a placeholder, keep the text.
            out.push_str(&rest[start..]);
            return Ok(out);
        };
        let name = &after[..end];
        let value = vars
            .get(name)
            .ok_or_else(|| Error::BadData(format!("unknown placeholder ${{{name}}}")))?;
        out.push_str(value);
        rest = &after[end + 1..];
    }
    out.push_str(rest);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        error::Error,
        mojang::{rules::Env, version::VersionJson},
    };
    use std::collections::HashMap;

    #[test]
    fn expand_replaces_and_rejects_unknown() {
        let vars = HashMap::from([("name", "Steve".to_string()), ("v", "26.3".to_string())]);
        let t = vec![
            "--user=${name}".to_string(),
            "${v}-${name}".to_string(),
            "plain".into(),
        ];
        assert_eq!(
            expand(&t, &vars).unwrap(),
            vec!["--user=Steve", "26.3-Steve", "plain"]
        );
        let err = expand(&["${nope}".to_string()], &vars).unwrap_err();
        match err {
            Error::BadData(m) => assert_eq!(m, "unknown placeholder ${nope}"),
            e => panic!("{e:?}"),
        }
    }

    fn fixture_args() -> crate::mojang::version::Arguments {
        let v: VersionJson =
            serde_json::from_slice(include_bytes!("../../tests/fixtures/26.3.json")).unwrap();
        v.arguments.unwrap()
    }

    #[test]
    fn resolve_excludes_disabled_features() {
        let a = fixture_args();
        let env = Env {
            os: "linux",
            arch: "x86_64",
            features: HashMap::from([
                ("is_demo_user".to_string(), false),
                ("has_quick_plays_support".to_string(), false),
            ]),
        };
        let game = resolve(&a.game, &env);
        assert!(game.contains(&"--username".to_string()));
        assert!(!game.contains(&"--demo".to_string()));
        assert!(!game.contains(&"--quickPlayPath".to_string()));
        assert!(!game.contains(&"--width".to_string()));
        let jvm = resolve(&a.jvm, &env);
        assert!(jvm.contains(&"-cp".to_string()));
        assert!(!jvm.contains(&"-XstartOnFirstThread".to_string()));
        assert!(!jvm.contains(&"-Xss1M".to_string()));

        let mut on = env;
        on.features.insert("is_demo_user".into(), true);
        assert!(resolve(&a.game, &on).contains(&"--demo".to_string()));
    }
}
