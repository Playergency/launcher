//! Self-completion: every version makes its own install what it requires, whatever updater put it there.
//!
//! The updater's contract is frozen and minimal (verify the signed manifest, download and verify the program, swap
//! it in at the next start). Anything else a release needs of its install – data files beside the program, an install
//! record that names it, a one-off change of layout – is the new version's own job, done here at its start: an
//! updater released before such a need existed can never know it (the packs' clips were lost that way once, when a
//! launcher older than the manifest's `media` list installed the first version that shipped them).
//!
//! What a version requires is compiled into it ([`Requirements`]); [`missing_media`] checks the files on disk first, so
//! a complete install makes no request at all. Missing or different data files are fetched from the channel's signed
//! manifest ([`plan_fetch`]): only entries whose sha256 and size are exactly the compiled-in ones are taken, so a
//! channel that already names a newer version still serves the files the two share, and one that no longer names a
//! file leaves it missing until a later try. One-off finishing steps ([`Step`]) run once per install and leave a
//! marker in [`Finished`]; each must be idempotent (a reinstall that clears `.update/` runs it again).

use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::fs;
use std::io::{self, Write};

use crate::Version;
use crate::install::{Paths, sha256_file, write_atomic};
use crate::manifest::MediaFile;

/// One data file the running version requires in its media folder: exactly these bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MediaReq {
    /// A plain file name ([`crate::manifest::safe_media_name`]).
    pub file: String,
    pub sha256: [u8; 32],
    pub size: u64,
}

impl MediaReq {
    /// From `media.toml`'s text form (hex sha256); `None` for a name or hash that is not usable.
    pub fn new(file: &str, sha256_hex: &str, size: u64) -> Option<MediaReq> {
        let sha256 = hex::decode(sha256_hex.trim())
            .ok()
            .and_then(|b| <[u8; 32]>::try_from(b).ok())?;
        (crate::manifest::safe_media_name(file) && size > 0).then(|| MediaReq {
            file: file.to_string(),
            sha256,
            size,
        })
    }
}

/// Everything the running version requires of its install.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Requirements {
    /// The data files beside the program (the packs' clips).
    pub media: Vec<MediaReq>,
    /// The install record's `installed` names the running version (scripts/install.sh writes it; a self-update left
    /// the old version's name there).
    pub record_version: bool,
}

/// A one-off finishing step: run once per install by the first version that has it, marked in [`Finished`].
/// Idempotent, and a no-op on an install that never had the old state (a fresh install runs it too).
#[derive(Clone, Copy)]
pub struct Step {
    /// Never reused for another step.
    pub id: &'static str,
    pub run: fn(&Paths) -> io::Result<()>,
}

impl std::fmt::Debug for Step {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.id)
    }
}

/// `bin/.update/finished.json`: what the running version found and finished. Written only when it changes, with no
/// time in it, so a fresh install and an updated one end equal.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Finished {
    /// The version that wrote it.
    #[serde(default)]
    pub version: String,
    /// Every requirement of that version is met.
    #[serde(default)]
    pub complete: bool,
    /// The finishing steps done here, by id (sorted; no version: an install whose step an older version ran ends
    /// byte-equal to a fresh one whose own first start ran it).
    #[serde(default)]
    pub steps: BTreeSet<String>,
}

impl Finished {
    pub fn file(paths: &Paths) -> std::path::PathBuf {
        paths.update_dir().join("finished.json")
    }

    pub fn load(paths: &Paths) -> Finished {
        fs::read(Self::file(paths))
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }

    /// Writes it when it differs from what is there.
    pub fn save(&self, paths: &Paths) -> io::Result<()> {
        if Finished::load(paths) == *self && Self::file(paths).is_file() {
            return Ok(());
        }
        let mut text = serde_json::to_vec_pretty(self).map_err(io::Error::other)?;
        text.push(b'\n');
        write_atomic(&Self::file(paths), &text)
    }
}

/// The required data files that are not in the media folder with their size and sha256.
pub fn missing_media<'a>(paths: &Paths, media: &'a [MediaReq]) -> Vec<&'a MediaReq> {
    media
        .iter()
        .filter(|m| {
            let f = paths.media_file(&m.file);
            !(fs::metadata(&f).is_ok_and(|md| md.is_file() && md.len() == m.size)
                && sha256_file(&f).is_ok_and(|h| h == m.sha256))
        })
        .collect()
}

/// Where each missing file comes from: the signed manifest's entry with exactly its sha256 and size (whatever the
/// entry's own name: the bytes are what is required), saved under the required name. The rest are not served by this
/// manifest (`unavailable`): left missing, tried again later.
pub fn plan_fetch(missing: &[&MediaReq], signed: &[MediaFile]) -> (Vec<MediaFile>, Vec<String>) {
    let mut fetch = Vec::new();
    let mut unavailable = Vec::new();
    for m in missing {
        match signed
            .iter()
            .find(|s| s.sha256 == m.sha256 && s.size == m.size)
        {
            Some(s) => fetch.push(MediaFile {
                file: m.file.clone(),
                url: s.url.clone(),
                sha256: m.sha256,
                size: m.size,
            }),
            None => unavailable.push(m.file.clone()),
        }
    }
    (fetch, unavailable)
}

/// Makes the install record's `installed` name `current` (only when the record has that key: scripts/install.sh's
/// Linux record; the Windows setup's record names the setup that wrote it, which stays true). The rest of the file is
/// kept as it is. Returns whether it changed.
pub fn fix_record(paths: &Paths, current: &Version) -> io::Result<bool> {
    let Ok(text) = fs::read_to_string(paths.record()) else {
        return Ok(false);
    };
    let want = format!("installed = \"{current}\"");
    let mut changed = false;
    let lines: Vec<String> = text
        .lines()
        .map(|l| {
            let key = l.split('=').next().unwrap_or("").trim();
            if key == "installed" && l.trim() != want {
                changed = true;
                want.clone()
            } else {
                l.to_string()
            }
        })
        .collect();
    if !changed {
        return Ok(false);
    }
    let mut out = lines.join("\n");
    if text.ends_with('\n') {
        out.push('\n');
    }
    // The record is not private (install.sh writes it 0644): a plain temp file and a rename.
    // A failed write (a full disk) leaves no temp file behind.
    let tmp = paths.record().with_extension("toml.tmp");
    let written = (|| {
        let mut f = fs::File::create(&tmp)?;
        f.write_all(out.as_bytes())?;
        f.sync_all()?;
        fs::rename(&tmp, paths.record())
    })();
    if let Err(e) = written {
        let _ = fs::remove_file(&tmp);
        return Err(e);
    }
    Ok(true)
}

/// Runs the steps not yet marked, in order, marking each that succeeds. A failed step is not marked (tried again at
/// the next start) and the ones after it still run. Returns the ids that failed with their errors.
pub fn run_steps(
    paths: &Paths,
    finished: &mut Finished,
    steps: &[Step],
) -> Vec<(&'static str, io::Error)> {
    let mut failed = Vec::new();
    for s in steps {
        if finished.steps.contains(s.id) {
            continue;
        }
        match (s.run)(paths) {
            Ok(()) => {
                finished.steps.insert(s.id.to_string());
            }
            Err(e) => failed.push((s.id, e)),
        }
    }
    failed
}

/// What one round of self-completion did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Completion {
    /// Data files fetched and placed.
    pub fetched: Vec<String>,
    /// Still missing after this round: not in the signed manifest, or their download failed.
    pub missing: Vec<String>,
    /// Why a download failed (`file: error`), for the log.
    pub errors: Vec<String>,
}

impl Completion {
    pub fn complete(&self) -> bool {
        self.missing.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sha2::{Digest, Sha256};

    fn req(file: &str, body: &[u8]) -> MediaReq {
        MediaReq {
            file: file.into(),
            sha256: Sha256::digest(body).into(),
            size: body.len() as u64,
        }
    }

    fn paths(dir: &std::path::Path) -> Paths {
        Paths::new(dir.join("bin"), "playergency-launcher")
    }

    #[test]
    fn a_requirement_reads_only_usable_names_and_hashes() {
        let sha = "ab".repeat(32);
        assert!(MediaReq::new("a-tile-1.webm", &sha, 3).is_some());
        assert!(MediaReq::new("../a", &sha, 3).is_none());
        assert!(MediaReq::new("a", "ab", 3).is_none());
        assert!(MediaReq::new("a", &sha, 0).is_none());
    }

    #[test]
    fn missing_means_absent_or_other_bytes() {
        let dir = tempfile::tempdir().unwrap();
        let p = paths(dir.path());
        let reqs = [
            req("a.png", b"aaa"),
            req("b.webm", b"bbb"),
            req("c.webm", b"ccc"),
        ];
        fs::create_dir_all(p.media_dir()).unwrap();
        fs::write(p.media_file("a.png"), b"aaa").unwrap();
        fs::write(p.media_file("b.webm"), b"bbX").unwrap(); // same size, other bytes
        let names: Vec<&str> = missing_media(&p, &reqs)
            .iter()
            .map(|m| m.file.as_str())
            .collect();
        assert_eq!(names, ["b.webm", "c.webm"]);
    }

    #[test]
    fn only_entries_with_the_required_bytes_are_taken() {
        let a = req("a.png", b"aaa");
        let b = req("b.webm", b"bbb");
        let signed = [
            // the channel moved on and renamed nothing it shares: same bytes, any name
            MediaFile {
                file: "other-name.png".into(),
                url: "https://u.example/p/1/a".into(),
                sha256: a.sha256,
                size: a.size,
            },
            // a new release's file with b's name but other bytes is never taken for b
            MediaFile {
                file: "b.webm".into(),
                url: "https://u.example/p/2/b".into(),
                sha256: [7; 32],
                size: b.size,
            },
        ];
        let (fetch, unavailable) = plan_fetch(&[&a, &b], &signed);
        assert_eq!(fetch.len(), 1);
        assert_eq!(fetch[0].file, "a.png", "saved under the required name");
        assert_eq!(fetch[0].url, "https://u.example/p/1/a");
        assert_eq!(unavailable, ["b.webm"]);
    }

    #[test]
    fn the_record_names_the_running_version_and_keeps_the_rest() {
        let dir = tempfile::tempdir().unwrap();
        let p = paths(dir.path());
        fs::create_dir_all(dir.path().join("bin")).unwrap();
        let old = "# Written by scripts/install.sh\nkind = \"own\"\nchannel = \"test\"\ninstalled = \"0.1.1-test.29\"\n";
        fs::write(p.record(), old).unwrap();
        let v: Version = "1.0.0-test.5".parse().unwrap();
        assert!(fix_record(&p, &v).unwrap());
        assert_eq!(
            fs::read_to_string(p.record()).unwrap(),
            old.replace("0.1.1-test.29", "1.0.0-test.5")
        );
        assert!(!fix_record(&p, &v).unwrap(), "idempotent");
        // The Windows setup's record has no `installed`: untouched.
        let win = "kind = \"own\"\nchannel = \"stable\"\ninstalled_by = \"setup 1.0.0\"\n";
        fs::write(p.record(), win).unwrap();
        assert!(!fix_record(&p, &v).unwrap());
        assert_eq!(fs::read_to_string(p.record()).unwrap(), win);
        // No record (not an own install): nothing.
        fs::remove_file(p.record()).unwrap();
        assert!(!fix_record(&p, &v).unwrap());
    }

    #[test]
    fn steps_run_once_and_a_failed_one_runs_again() {
        let dir = tempfile::tempdir().unwrap();
        let p = paths(dir.path());
        fn touch(p: &Paths) -> io::Result<()> {
            fs::create_dir_all(p.media_dir())?;
            let f = p.media_dir().join("count");
            let n = fs::read_to_string(&f).map_or(0, |t| t.len());
            fs::write(f, "x".repeat(n + 1))
        }
        fn fail(_: &Paths) -> io::Result<()> {
            Err(io::Error::other("not yet"))
        }
        let steps = [
            Step {
                id: "fails",
                run: fail,
            },
            Step {
                id: "touch",
                run: touch,
            },
        ];
        let mut f = Finished::load(&p);
        let failed = run_steps(&p, &mut f, &steps);
        assert_eq!(failed.len(), 1);
        assert_eq!(failed[0].0, "fails");
        assert!(f.steps.contains("touch"));
        f.save(&p).unwrap();
        let mut again = Finished::load(&p);
        assert_eq!(again, f, "the marker survives a restart");
        assert_eq!(run_steps(&p, &mut again, &steps).len(), 1);
        assert_eq!(
            fs::read_to_string(p.media_dir().join("count")).unwrap(),
            "x",
            "a marked step never runs again"
        );
    }

    /// A step an older version ran (then the update) and the same step a fresh install's first start ran: the
    /// markers the running version writes are byte-equal (release-test's update-from-oldest compares them).
    #[test]
    fn a_step_run_by_another_version_leaves_the_same_marker() {
        fn noop(_: &Paths) -> io::Result<()> {
            Ok(())
        }
        let steps = [Step { id: "s", run: noop }];
        let (old, fresh) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let (po, pf) = (paths(old.path()), paths(fresh.path()));
        // The older version's start ran it and wrote its marker.
        let mut f = Finished {
            version: "1.0.0".into(),
            ..Default::default()
        };
        assert!(run_steps(&po, &mut f, &steps).is_empty());
        f.save(&po).unwrap();
        // The new version: its own marker on both installs.
        for p in [&po, &pf] {
            let mut f = Finished::load(p);
            f.version = "1.0.1".into();
            f.complete = true;
            assert!(run_steps(p, &mut f, &steps).is_empty());
            f.save(p).unwrap();
        }
        assert_eq!(
            fs::read(Finished::file(&po)).unwrap(),
            fs::read(Finished::file(&pf)).unwrap()
        );
    }

    #[test]
    fn the_marker_file_is_the_same_for_the_same_state() {
        let a = tempfile::tempdir().unwrap();
        let b = tempfile::tempdir().unwrap();
        let f = Finished {
            version: "1.0.0".into(),
            complete: true,
            steps: BTreeSet::from(["x".to_string()]),
        };
        f.save(&paths(a.path())).unwrap();
        f.save(&paths(b.path())).unwrap();
        assert_eq!(
            fs::read(Finished::file(&paths(a.path()))).unwrap(),
            fs::read(Finished::file(&paths(b.path()))).unwrap()
        );
    }
}
