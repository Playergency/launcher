//! What is installed in an instance: the record of what came from Modrinth, and the scan of the content
//! folders that finds everything else.
//!
//! The record `<instance>/pgl-content.json` is the base of the pack format (stage 3, Publish): plain JSON,
//! `format` first. The disk is the truth: a file the record names but that is gone is "missing", a file whose
//! hash no longer matches the record is "local", and `enabled` is whether the file carries the `.disabled`
//! suffix (the vanilla launcher's convention, also used by pad sync).

use super::{Kind, Target};
use crate::{
    error::{Error, Result},
    fsutil::write_atomic,
    pad,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha512};
use std::{fs, io, path::Path};

/// The record's file name, in the instance folder (next to `instance.toml`, outside the game directory).
pub const RECORD_FILE: &str = "pgl-content.json";
/// The record format this launcher writes and reads.
pub const RECORD_FORMAT: u32 = 1;
/// The suffix of a disabled file.
pub const DISABLED: &str = ".disabled";

/// One installed file from Modrinth.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Item {
    pub kind: Kind,
    pub project_id: String,
    pub slug: String,
    pub title: String,
    pub version_id: String,
    pub version_number: String,
    /// The file's name when enabled (without `.disabled`).
    pub file_name: String,
    pub sha512: String,
    pub url: String,
    pub size: u64,
    /// Modrinth's `environment` of the version (`client_only`, `client_and_server`, …), when it says.
    pub side: Option<String>,
    /// The version's `date_published`.
    pub published: String,
    pub enabled: bool,
    /// Installed because another item required it (not chosen by the player).
    pub dependency: bool,
    /// The project ids this version requires.
    #[serde(default)]
    pub requires: Vec<String>,
    /// The project's icon (Modrinth's CDN), for the installed list. Optional: records written before it keep
    /// format 1 and get it filled once ([`super::ops::fill_record`]).
    #[serde(default)]
    pub icon_url: Option<String>,
    /// The game versions this version is listed for; empty in a record from before the field (not known yet).
    #[serde(default)]
    pub game_versions: Vec<String>,
    /// The loaders it is listed for (`fabric`, `iris`, `minecraft`), as `game_versions`.
    #[serde(default)]
    pub loaders: Vec<String>,
    /// Not a release (Modrinth's beta or alpha): chosen only because the project has no release for this game.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub beta: bool,
    /// The item this one replaced in its last update or step back; its file is kept in
    /// `<instance>/.pgl-previous/` (not seen by Fabric or the scan) for „Przywróć poprzednią”.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub previous: Option<Box<Item>>,
}

/// The folder (beside the record) that keeps each item's previous file.
pub const PREVIOUS_DIR: &str = ".pgl-previous";

impl Item {
    /// Whether this version is made for `target`'s game version and loader; `None` while the record does not
    /// say (an item from before [`Item::game_versions`]). The rule of [`super::pick::fits`], on the record.
    pub fn made_for(&self, target: &Target) -> Option<bool> {
        if self.game_versions.is_empty() {
            return None;
        }
        let loader_fits = match target.loaders_for(self.kind) {
            Ok(ours) => {
                self.loaders.is_empty() || self.loaders.iter().any(|l| ours.contains(&l.as_str()))
            }
            Err(_) => false,
        };
        Some(self.game_versions.contains(&target.minecraft) && loader_fits)
    }
}

/// `pgl-content.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Record {
    pub format: u32,
    pub items: Vec<Item>,
}

impl Default for Record {
    fn default() -> Self {
        Self {
            format: RECORD_FORMAT,
            items: Vec::new(),
        }
    }
}

impl Record {
    /// The record of `target`; an empty one when there is none yet. A record of another format is an error,
    /// never overwritten.
    pub fn load(target: &Target) -> Result<Self> {
        let path = target.record_path();
        let bytes = match fs::read(&path) {
            Ok(b) => b,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(source) => return Err(Error::Io { path, source }),
        };
        #[derive(Deserialize)]
        struct Head {
            format: u32,
        }
        let what = || path.display().to_string();
        let head: Head = serde_json::from_slice(&bytes).map_err(|source| Error::Parse {
            what: what(),
            source,
        })?;
        if head.format != RECORD_FORMAT {
            return Err(Error::Unsupported(format!(
                "{}: content record format {} (this launcher knows {RECORD_FORMAT})",
                what(),
                head.format
            )));
        }
        serde_json::from_slice(&bytes).map_err(|source| Error::Parse {
            what: what(),
            source,
        })
    }

    /// Writes the record atomically.
    pub fn save(&self, target: &Target) -> Result<()> {
        fs::create_dir_all(&target.dir).map_err(|source| Error::Io {
            path: target.dir.clone(),
            source,
        })?;
        let mut text = serde_json::to_vec_pretty(self).map_err(|source| Error::Parse {
            what: RECORD_FILE.into(),
            source,
        })?;
        text.push(b'\n');
        write_atomic(&target.record_path(), &text, 0o644)
    }

    pub fn find(&self, project_id: &str) -> Option<&Item> {
        self.items.iter().find(|i| i.project_id == project_id)
    }
}

/// One file in a content folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub kind: Kind,
    /// The name when enabled (without `.disabled`).
    pub file_name: String,
    pub enabled: bool,
    pub sha512: String,
    pub size: u64,
    /// What Modrinth item it is; `None` for a local file (placed by hand, or changed since).
    pub item: Option<Item>,
}

impl Entry {
    pub fn is_local(&self) -> bool {
        self.item.is_none()
    }

    /// The name on disk.
    pub fn disk_name(&self) -> String {
        disk_name(&self.file_name, self.enabled)
    }

    /// True when `key` names this entry: its project id or slug, or its file name (with or without
    /// `.disabled`).
    pub fn matches(&self, key: &str) -> bool {
        self.item
            .as_ref()
            .is_some_and(|i| i.project_id == key || i.slug == key)
            || self.file_name == key
            || self.disk_name() == key
    }
}

pub(crate) fn disk_name(file_name: &str, enabled: bool) -> String {
    if enabled {
        file_name.to_string()
    } else {
        format!("{file_name}{DISABLED}")
    }
}

/// What the folders hold, against the record.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Scan {
    pub entries: Vec<Entry>,
    /// Record items whose file is gone.
    pub missing: Vec<Item>,
}

impl Scan {
    /// The record as the disk has it: present items only, `enabled` from the file name.
    pub fn record(&self) -> Record {
        Record {
            format: RECORD_FORMAT,
            items: self.entries.iter().filter_map(|e| e.item.clone()).collect(),
        }
    }

    pub fn find(&self, key: &str) -> Vec<&Entry> {
        self.entries.iter().filter(|e| e.matches(key)).collect()
    }
}

/// The sha512 of a file, as lower-case hex.
pub(crate) fn sha512_file(path: &Path) -> Result<String> {
    use std::io::Read;
    let io_err = |source| Error::Io {
        path: path.to_path_buf(),
        source,
    };
    let mut f = fs::File::open(path).map_err(io_err)?;
    let mut h = Sha512::new();
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        let n = f.read(&mut buf).map_err(io_err)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Ok(hex::encode(h.finalize()))
}

/// Names a scan leaves out: hidden files, the downloader's `.part` files, and the launcher's own pad jar.
fn skipped(kind: Kind, name: &str) -> bool {
    name.starts_with('.')
        || name.ends_with(".part")
        || (kind == Kind::Mod && name.starts_with(pad::PREFIX))
}

/// Scans the three content folders (regular files and links to them; folders, such as an unpacked resource
/// pack, are left out) and matches each file with the record by kind, name and sha512.
pub fn scan(target: &Target) -> Result<Scan> {
    let record = Record::load(target)?;
    scan_with(target, &record)
}

fn scan_with(target: &Target, record: &Record) -> Result<Scan> {
    let mut entries = Vec::new();
    for kind in Kind::ALL {
        let dir = target.folder(kind);
        let rd = match fs::read_dir(&dir) {
            Ok(rd) => rd,
            Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
            Err(source) => return Err(Error::Io { path: dir, source }),
        };
        let mut names = Vec::new();
        for de in rd {
            let de = de.map_err(|source| Error::Io {
                path: dir.clone(),
                source,
            })?;
            let Ok(name) = de.file_name().into_string() else {
                continue;
            };
            if skipped(kind, &name) {
                continue;
            }
            // Follows a link: a link to a file counts, a dangling link or a folder does not.
            match fs::metadata(de.path()) {
                Ok(m) if m.is_file() => names.push((name, m.len())),
                _ => {}
            }
        }
        names.sort();
        for (name, size) in names {
            let (file_name, enabled) = match name.strip_suffix(DISABLED) {
                Some(base) if !base.is_empty() => (base.to_string(), false),
                _ => (name.clone(), true),
            };
            let sha512 = sha512_file(&dir.join(&name))?;
            let item = record
                .items
                .iter()
                .find(|i| i.kind == kind && i.file_name == file_name && i.sha512 == sha512)
                .map(|i| Item {
                    enabled,
                    ..i.clone()
                });
            entries.push(Entry {
                kind,
                file_name,
                enabled,
                sha512,
                size,
                item,
            });
        }
    }
    let missing = record
        .items
        .iter()
        .filter(|i| {
            !entries.iter().any(|e| {
                e.item
                    .as_ref()
                    .is_some_and(|x| x.kind == i.kind && x.project_id == i.project_id)
            })
        })
        .cloned()
        .collect();
    Ok(Scan { entries, missing })
}
