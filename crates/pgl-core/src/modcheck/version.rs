//! Fabric Loader's versions and version predicates, as `fabric.mod.json` uses them (Fabric Loader's
//! `SemanticVersionImpl` and `VersionPredicateParser`, read):
//!
//! - a version is semantic when it is `N(.N)*` with an optional `-pre.release` and `+build` (the build is ignored
//!   when comparing, and whatever it holds is allowed); anything else is a plain string, only ever equal to the same string;
//! - a predicate is terms split by spaces, all of which must hold (`*` or nothing: any version); a term is an
//!   operator (`>=`, `<=`, `>`, `<`, `=`, `~` same minor, `^` same major; none means `=`) and a version, where
//!   `1.2.x` (with `=` or no operator) means `~1.2` and `1.x` means `^1`;
//! - a dependency's list of predicates (a JSON array) holds when any of them does.
//!
//! A predicate that does not parse is [`None`] from [`Predicate::parse`]: the caller treats it as unknown and
//! reports nothing (the game would tell, and the launcher reads its log).

use std::cmp::Ordering;

/// A wildcard component (`x`, `X`, `*`) of a predicate's version.
const WILD: i64 = -1;

/// A version of a mod, the game or Java.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Version {
    Semantic(SemVer),
    Plain(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SemVer {
    components: Vec<i64>,
    pre: Option<String>,
}

/// Fabric's `|[-0-9A-Za-z]+(\.[-0-9A-Za-z]+)*`: empty is allowed (`>=26.3-` means "26.3 and its pre-releases").
fn dot_separated_id(s: &str) -> bool {
    s.is_empty()
        || s.split('.')
            .all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-'))
}

impl SemVer {
    /// Fabric's parse; `wild` allows `x` components (predicates only).
    fn parse(s: &str, wild: bool) -> Option<SemVer> {
        // Everything from the first `+` is the build: Fabric cuts it off unread (no check of what it holds, unlike
        // the pre-release), so `0.7.7+fix3+26.3` is the semantic 0.7.7 (Fzzy Config in Adrenaline's 26.3 pack: read
        // as a plain string, `>=0.7.6` failed and the pre-flight stopped a set the game starts).
        let s = s.split_once('+').map_or(s, |(v, _)| v);
        let (s, pre) = match s.split_once('-') {
            Some((v, p)) => (v, Some(p)),
            None => (s, None),
        };
        if pre.is_some_and(|p| !dot_separated_id(p)) {
            return None;
        }
        if s.is_empty() || s.starts_with('.') || s.ends_with('.') {
            return None;
        }
        let mut components = Vec::new();
        for part in s.split('.') {
            if wild && matches!(part, "x" | "X" | "*") {
                if pre.is_some() {
                    return None;
                }
                components.push(WILD);
                continue;
            }
            if components.last() == Some(&WILD) {
                return None;
            }
            if part.is_empty() || !part.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            components.push(
                part.parse::<i64>()
                    .ok()
                    .filter(|n| *n <= i64::from(i32::MAX))?,
            );
        }
        if components == [WILD] {
            return None;
        }
        while components.len() > 1
            && components[components.len() - 1] == WILD
            && components[components.len() - 2] == WILD
        {
            components.pop();
        }
        Some(SemVer {
            components,
            pre: pre.map(str::to_string),
        })
    }

    fn has_wild(&self) -> bool {
        self.components.last() == Some(&WILD)
    }

    fn component(&self, i: usize) -> i64 {
        match self.components.get(i) {
            Some(c) => *c,
            None if self.has_wild() => WILD,
            None => 0,
        }
    }

    fn cmp_fabric(&self, o: &SemVer) -> Ordering {
        for i in 0..self.components.len().max(o.components.len()) {
            let (a, b) = (self.component(i), o.component(i));
            if a == WILD || b == WILD {
                continue;
            }
            match a.cmp(&b) {
                Ordering::Equal => {}
                other => return other,
            }
        }
        match (&self.pre, &o.pre) {
            (None, None) => Ordering::Equal,
            (Some(_), None) => {
                if o.has_wild() {
                    Ordering::Equal
                } else {
                    Ordering::Less
                }
            }
            (None, Some(_)) => {
                if self.has_wild() {
                    Ordering::Equal
                } else {
                    Ordering::Greater
                }
            }
            (Some(a), Some(b)) => {
                let num = |s: &str| !s.is_empty() && s.bytes().all(|c| c.is_ascii_digit());
                let mut bs = b.split('.').filter(|p| !p.is_empty());
                for pa in a.split('.').filter(|p| !p.is_empty()) {
                    let Some(pb) = bs.next() else {
                        return Ordering::Greater;
                    };
                    let c = match (num(pa), num(pb)) {
                        (true, true) => {
                            // Long numbers compare by length first, then as text (no overflow).
                            let (ta, tb) = (pa.trim_start_matches('0'), pb.trim_start_matches('0'));
                            ta.len().cmp(&tb.len()).then_with(|| ta.cmp(tb))
                        }
                        (true, false) => Ordering::Less,
                        (false, true) => Ordering::Greater,
                        (false, false) => pa.cmp(pb),
                    };
                    if c != Ordering::Equal {
                        return c;
                    }
                }
                if bs.next().is_some() {
                    Ordering::Less
                } else {
                    Ordering::Equal
                }
            }
        }
    }
}

impl Version {
    /// A mod's version as Fabric reads it: semantic when it can be, else a plain string. `None` for an empty one.
    pub fn parse(s: &str) -> Option<Version> {
        if s.is_empty() {
            return None;
        }
        Some(match SemVer::parse(s, false) {
            Some(v) => Version::Semantic(v),
            None => Version::Plain(s.to_string()),
        })
    }

    pub fn is_semantic(&self) -> bool {
        matches!(self, Version::Semantic(_))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Op {
    Ge,
    Le,
    Gt,
    Lt,
    Eq,
    /// `~`: at least, same major and minor.
    Minor,
    /// `^`: at least, same major.
    Major,
}

impl Op {
    fn inclusive(self) -> bool {
        !matches!(self, Op::Gt | Op::Lt)
    }

    fn test(self, a: &Version, b: &Version) -> bool {
        match (a, b) {
            (Version::Semantic(a), Version::Semantic(b)) => {
                let c = a.cmp_fabric(b);
                match self {
                    Op::Ge => c != Ordering::Less,
                    Op::Le => c != Ordering::Greater,
                    Op::Gt => c == Ordering::Greater,
                    Op::Lt => c == Ordering::Less,
                    Op::Eq => c == Ordering::Equal,
                    Op::Minor => {
                        c != Ordering::Less
                            && a.component(0) == b.component(0)
                            && a.component(1) == b.component(1)
                    }
                    Op::Major => c != Ordering::Less && a.component(0) == b.component(0),
                }
            }
            // A plain string matches only itself, and only through an operator that includes its bound. A plain
            // provider against a semantic predicate (`custom-build` for `>=1.0`) is therefore a mismatch, not
            // "unknown": Fabric Loader refuses it the same way (`VersionComparisonOperator.test(Version, Version)`:
            // semantic only when both are, else the friendly strings equal under an inclusive operator, else
            // false; checked at the source). Failing open here would let a start Fabric refuses through.
            (a, b) => {
                self.inclusive()
                    && match (a, b) {
                        (Version::Plain(x), Version::Plain(y)) => x == y,
                        _ => false,
                    }
            }
        }
    }
}

/// One predicate string (`">=0.16 <0.18"`, `"0.9.x"`, `"*"`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Predicate {
    terms: Vec<(Op, Version)>,
}

impl Predicate {
    /// `None` when Fabric would refuse it too (or this reading does not know it).
    pub fn parse(s: &str) -> Option<Predicate> {
        let mut terms = Vec::new();
        for term in s.split(' ') {
            let term = term.trim();
            if term.is_empty() || term == "*" {
                continue;
            }
            let ops = [
                (">=", Op::Ge),
                ("<=", Op::Le),
                (">", Op::Gt),
                ("<", Op::Lt),
                ("=", Op::Eq),
                ("~", Op::Minor),
                ("^", Op::Major),
            ];
            let (mut op, rest) = ops
                .iter()
                .find_map(|(p, op)| term.strip_prefix(p).map(|r| (*op, r)))
                .unwrap_or((Op::Eq, term));
            let version = match SemVer::parse(rest, true) {
                Some(mut v) => {
                    if v.has_wild() {
                        if op != Op::Eq {
                            return None;
                        }
                        v.components.pop();
                        op = match v.components.len() {
                            1 => Op::Major,
                            2 => Op::Minor,
                            _ => return None,
                        };
                    }
                    Version::Semantic(v)
                }
                None if rest.is_empty() => return None,
                None => {
                    if !op.inclusive() {
                        return None;
                    }
                    op = Op::Eq;
                    Version::Plain(rest.to_string())
                }
            };
            terms.push((op, version));
        }
        Some(Predicate { terms })
    }

    pub fn test(&self, v: &Version) -> bool {
        self.terms.iter().all(|(op, r)| op.test(v, r))
    }
}

/// A dependency's predicates (any of them holds); `None` when one does not parse.
pub fn parse_any(preds: &[String]) -> Option<Vec<Predicate>> {
    preds.iter().map(|p| Predicate::parse(p)).collect()
}

/// Whether `v` satisfies any of `preds` (an empty list: any version, as Fabric reads `[]`… never written).
pub fn any_holds(preds: &[Predicate], v: &Version) -> bool {
    preds.is_empty() || preds.iter().any(|p| p.test(v))
}

/// Whether `a` is a later semantic version than `b` (anything not semantic is never later).
pub fn is_newer(a: Option<&Version>, b: Option<&Version>) -> bool {
    match (a, b) {
        (Some(Version::Semantic(a)), Some(Version::Semantic(b))) => {
            a.cmp_fabric(b) == Ordering::Greater
        }
        (Some(Version::Semantic(_)), _) => true,
        _ => false,
    }
}

/// Compares two version strings as Fabric does when both are semantic; `None` otherwise.
pub fn compare(a: &str, b: &str) -> Option<Ordering> {
    match (Version::parse(a)?, Version::parse(b)?) {
        (Version::Semantic(a), Version::Semantic(b)) => Some(a.cmp_fabric(&b)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(s: &str) -> Version {
        Version::parse(s).unwrap_or_else(|| panic!("{s}"))
    }

    fn holds(pred: &str, ver: &str) -> bool {
        Predicate::parse(pred)
            .unwrap_or_else(|| panic!("{pred}"))
            .test(&v(ver))
    }

    #[test]
    fn versions_parse_and_compare_as_fabric_does() {
        assert!(v("0.9.3+mc26.3").is_semantic());
        assert!(v("1.11.7+mc26.3").is_semantic());
        assert!(v("3.9.7+26.3-fabric").is_semantic());
        assert!(v("0.9.4-beta.2+mc26.3").is_semantic());
        assert!(!v("1.21-4.5-fabric_x").is_semantic());
        assert!(v("1.21-4.5").is_semantic());
        assert!(!v("v1.0").is_semantic());
        assert!(!v("1..2").is_semantic());
        let cmp = |a: &str, b: &str| match (v(a), v(b)) {
            (Version::Semantic(a), Version::Semantic(b)) => a.cmp_fabric(&b),
            _ => panic!("{a} {b}"),
        };
        assert_eq!(cmp("1.11.7+mc26.3", "1.12.0"), Ordering::Less);
        assert_eq!(cmp("26.3", "26.3.0"), Ordering::Equal);
        assert_eq!(cmp("1.0.0-alpha", "1.0.0"), Ordering::Less);
        assert_eq!(cmp("1.0.0-alpha.1", "1.0.0-alpha.beta"), Ordering::Less);
        assert_eq!(cmp("1.0.0-beta.11", "1.0.0-beta.2"), Ordering::Greater);
        assert_eq!(cmp("1.0.0-rc.1", "1.0.0-beta.11"), Ordering::Greater);
        assert_eq!(cmp("1.0.0-alpha", "1.0.0-alpha.1"), Ordering::Less);
        assert_eq!(cmp("1.0.0+a", "1.0.0+b"), Ordering::Equal);
        assert_eq!(
            cmp("0.9.4-beta.1+mc26.3", "0.9.3+mc26.3"),
            Ordering::Greater
        );
    }

    #[test]
    fn predicates_of_real_mods() {
        // Sodium 0.9.3 against Iris 1.11.7 (the Deck), and 0.9.2's bound.
        assert!(holds("<=1.12.0", "1.11.7+mc26.3"));
        assert!(!holds("<=1.11.2", "1.11.7+mc26.3"));
        // Iris needs Sodium 0.9.x; Sodium needs Minecraft 26.3.x.
        assert!(holds("0.9.x", "0.9.3+mc26.3"));
        assert!(!holds("0.9.x", "0.10.0"));
        assert!(holds("26.3.x", "26.3"));
        assert!(holds("26.3.x", "26.3.1"));
        assert!(!holds("26.3.x", "26.4"));
        assert!(holds(">=0.16.0", "0.20.1"));
        assert!(!holds("<0.145.1", "0.166.2+26.3"));
        assert!(holds("*", "anything"));
        assert!(holds("", "1"));
        assert!(holds(">=21", "25"));
        // The trailing dash: the version and its pre-releases (Cloth Config, Fabric API on 26.3).
        assert!(holds(">=26.3-", "26.3"));
        assert!(holds("~26.3-", "26.3"));
        assert!(holds(">=26.2.0-", "26.3"));
        assert!(!holds(">=26.3-", "26.2"));
        assert!(!holds(">=21", "17"));
        assert!(holds("~1.2.3", "1.2.9"));
        assert!(!holds("~1.2.3", "1.3.0"));
        assert!(holds("^1.2.3", "1.9.0"));
        assert!(!holds("^1.2.3", "2.0.0"));
        assert!(holds("1.x", "1.20.4"));
        assert!(!holds("1.x", "2.0"));
        assert!(holds(">=1.0 <2.0", "1.5"));
        assert!(!holds(">=1.0 <2.0", "2.0"));
        assert!(holds("=1.2.3", "1.2.3+build"));
        // The build is never read: a second `+` or any other sign in it changes nothing (Fabric Loader 0.20.1).
        assert!(holds(">=0.7.6", "0.7.7+fix3+26.3"));
        assert!(!holds(">=0.7.8", "0.7.7+fix3+26.3"));
        assert!(holds("1.2.3", "1.2.3+a_b+c"));
        assert!(holds("1.2.3", "1.2.3"));
        assert!(holds(">1.0.0-beta.1", "1.0.0-beta.2"));
        assert!(!holds(">=1.0.0", "1.0.0-rc.1"));
        assert!(holds("<=1.21-4.5", "1.21-4.5"));
        // Plain strings: only themselves, only with an inclusive operator.
        assert!(holds("custom_build", "custom_build"));
        assert!(!holds("custom_build", "1.0"));
        // A plain provider against a semantic predicate: refused, as Fabric refuses it.
        assert!(!holds(">=1.0", "custom-build"));
        assert!(Predicate::parse("<custom_build").is_none());
        // Wildcards need `=` (or nothing).
        assert!(Predicate::parse(">=1.x").is_none());
        // What is no semantic version even with wildcards is a plain string, as Fabric reads it.
        assert!(!holds("1.x.2", "1.5.2"));
        assert!(holds("x", "x"));
        assert!(Predicate::parse(">=").is_none());
    }

    #[test]
    fn any_of_a_list_holds() {
        let p = parse_any(&["0.8.x".into(), "0.9.x".into()]).unwrap_or_default();
        assert!(any_holds(&p, &v("0.9.2")));
        assert!(!any_holds(&p, &v("0.10.0")));
        assert!(parse_any(&["<bad".into()]).is_none());
    }
}
