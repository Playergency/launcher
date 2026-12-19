//! Mojang's allow/disallow rules for libraries and arguments.

use serde::Deserialize;
use std::collections::HashMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Action {
    Allow,
    Disallow,
}

#[derive(Debug, Clone, Deserialize)]
pub struct OsRule {
    pub name: Option<String>,
    pub arch: Option<String>,
    /// The OS version a rule asks for (26.3: `windows` from `10.0.17134` gets ZGC, before it G1).
    #[serde(rename = "versionRange")]
    pub version_range: Option<VersionRange>,
}

/// `min` inclusive, `max` exclusive, dotted numbers (`10.0.17134`).
#[derive(Debug, Clone, Deserialize)]
pub struct VersionRange {
    pub min: Option<String>,
    pub max: Option<String>,
}

fn dotted(v: &str) -> Vec<u64> {
    v.split('.')
        .map(|p| p.trim().parse().unwrap_or(0))
        .collect()
}

impl VersionRange {
    /// Whether `version` (dotted) is inside the range; an unknown version is inside (the rule is judged as before
    /// version ranges existed).
    pub fn contains(&self, version: Option<&str>) -> bool {
        let Some(v) = version.map(dotted) else {
            return true;
        };
        self.min.as_deref().is_none_or(|m| v >= dotted(m))
            && self.max.as_deref().is_none_or(|m| v < dotted(m))
    }
}

/// This Windows' version as Mojang's rules write it (`10.0.<build>`), from the registry; `None` elsewhere.
#[cfg(windows)]
pub fn windows_version() -> Option<String> {
    static V: std::sync::OnceLock<Option<String>> = std::sync::OnceLock::new();
    V.get_or_init(|| {
        let k = windows_registry::LOCAL_MACHINE
            .open(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion")
            .ok()?;
        let major = k.get_u32("CurrentMajorVersionNumber").ok()?;
        let minor = k.get_u32("CurrentMinorVersionNumber").ok()?;
        let build = k.get_string("CurrentBuildNumber").ok()?;
        Some(format!("{major}.{minor}.{}", build.trim()))
    })
    .clone()
}

/// This Windows' version as Mojang's rules write it; `None` elsewhere.
#[cfg(not(windows))]
pub fn windows_version() -> Option<String> {
    None
}

#[derive(Debug, Clone, Deserialize)]
pub struct Rule {
    pub action: Action,
    pub os: Option<OsRule>,
    pub features: Option<HashMap<String, bool>>,
}

/// The machine and launch options the rules are judged against.
#[derive(Debug, Clone)]
pub struct Env {
    /// Mojang's OS name, `"linux"` for us.
    pub os: &'static str,
    /// Mojang's arch name, `"x86_64"` for us (`"x86"` is 32-bit and never matches).
    pub arch: &'static str,
    pub features: HashMap<String, bool>,
}

impl Env {
    /// This host: Windows x86_64 on Windows (Mojang's `windows`), else [`Env::linux`].
    pub fn host(features: HashMap<String, bool>) -> Self {
        if cfg!(windows) {
            Self {
                os: "windows",
                arch: "x86_64",
                features,
            }
        } else {
            Self::linux(features)
        }
    }

    /// Linux x86_64 with the given feature flags.
    pub fn linux(features: HashMap<String, bool>) -> Self {
        Self {
            os: "linux",
            arch: crate::arm64::MOJANG_ARCH,
            features,
        }
    }
}

impl Rule {
    fn matches(&self, env: &Env) -> bool {
        if let Some(os) = &self.os {
            if os.name.as_deref().is_some_and(|n| !os_name_matches(n, env)) {
                return false;
            }
            if os.arch.as_deref().is_some_and(|a| a != env.arch) {
                return false;
            }
            // Only Windows rules carry a range today; on another OS a windows rule has failed on its name already.
            if env.os == "windows"
                && let Some(r) = &os.version_range
                && !r.contains(windows_version().as_deref())
            {
                return false;
            }
        }
        if let Some(wanted) = &self.features {
            // A feature that is not set counts as off.
            return wanted
                .iter()
                .all(|(k, v)| env.features.get(k).copied().unwrap_or(false) == *v);
        }
        true
    }
}

/// Mojang's names match as they are. On Linux ARM64 a MultiMC/Prism patch's `linux-arm64` (their name for that
/// platform; Mojang's JSONs never use it) matches too: BTA's LWJGL 3.3.3 patch lists its arm64 natives under it.
fn os_name_matches(name: &str, env: &Env) -> bool {
    name == env.os || (env.os == "linux" && env.arch == "arm64" && name == "linux-arm64")
}

/// No rules (or an empty list) allow. Otherwise start at disallowed; every
/// matching rule sets its action, and the last one wins.
pub fn allowed(rules: Option<&[Rule]>, env: &Env) -> bool {
    match rules {
        None | Some([]) => true,
        Some(rules) => rules
            .iter()
            .rfind(|r| r.matches(env))
            .is_some_and(|r| r.action == Action::Allow),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env() -> Env {
        Env {
            os: "linux",
            arch: "x86_64",
            features: Default::default(),
        }
    }
    fn rules(json: &str) -> Vec<Rule> {
        serde_json::from_str(json).unwrap()
    }

    #[test]
    fn no_rules_allow() {
        assert!(allowed(None, &env()));
        assert!(allowed(Some(&[]), &env()));
    }

    #[test]
    fn rule_os_linux_allows() {
        let r = rules(r#"[{"action":"allow","os":{"name":"linux"}}]"#);
        assert!(allowed(Some(&r), &env()));
        let r = rules(r#"[{"action":"allow","os":{"name":"osx"}}]"#);
        assert!(!allowed(Some(&r), &env()));
    }

    #[test]
    fn rule_disallow_osx_keeps_linux() {
        let r = rules(r#"[{"action":"allow"},{"action":"disallow","os":{"name":"osx"}}]"#);
        assert!(allowed(Some(&r), &env()));
        let mut mac = env();
        mac.os = "osx";
        assert!(!allowed(Some(&r), &mac));
    }

    #[test]
    fn last_matching_rule_wins() {
        let r = rules(r#"[{"action":"disallow"},{"action":"allow","os":{"name":"linux"}}]"#);
        assert!(allowed(Some(&r), &env()));
    }

    #[test]
    fn arch_x86_does_not_match_x86_64() {
        let r = rules(r#"[{"action":"allow","os":{"arch":"x86"}}]"#);
        assert!(!allowed(Some(&r), &env()));
        let r = rules(r#"[{"action":"allow","os":{"arch":"x86_64"}}]"#);
        assert!(allowed(Some(&r), &env()));
    }

    #[test]
    fn rule_feature_off_excludes() {
        let r = rules(r#"[{"action":"allow","features":{"is_demo_user":true}}]"#);
        assert!(!allowed(Some(&r), &env()));
        let mut e = env();
        e.features.insert("is_demo_user".into(), true);
        assert!(allowed(Some(&r), &e));
        e.features.insert("is_demo_user".into(), false);
        assert!(!allowed(Some(&r), &e));
    }

    #[test]
    fn version_range_min_inclusive_max_exclusive() {
        let r = VersionRange {
            min: Some("10.0.17134".into()),
            max: None,
        };
        assert!(r.contains(Some("10.0.17134")));
        assert!(r.contains(Some("10.0.26300")));
        assert!(!r.contains(Some("10.0.17133")));
        let below = VersionRange {
            min: None,
            max: Some("10.0.17134".into()),
        };
        assert!(!below.contains(Some("10.0.17134")));
        assert!(below.contains(Some("6.3.9600")));
        assert!(below.contains(None));
    }

    #[test]
    fn linux_arm64_rules_match_only_on_linux_arm64() {
        let r = rules(r#"[{"action":"allow","os":{"name":"linux-arm64"}}]"#);
        assert!(!allowed(Some(&r), &env()));
        let arm = Env {
            arch: "arm64",
            ..env()
        };
        assert!(allowed(Some(&r), &arm));
        let plain = rules(r#"[{"action":"allow","os":{"name":"linux"}}]"#);
        assert!(
            allowed(Some(&plain), &arm),
            "Mojang's linux rules still match"
        );
        let arm32 = rules(r#"[{"action":"allow","os":{"name":"linux-arm32"}}]"#);
        assert!(!allowed(Some(&arm32), &arm));
    }
}
