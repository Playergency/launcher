//! The packs' clips carried by the Windows installer (the clips ship as data files in the install
//! folder, never compiled into the program). `scripts/windows-payload.py` appends them to the setup's copy of the
//! program, the way NSIS-style installers carry their files:
//!
//! ```text
//! [stub][file 1]…[file n][program's signature][index JSON][index length: u64 LE][files' length: u64 LE]["PGLMEDIA"]
//! [Authenticode certificate table, when the setup is signed]
//! ```
//!
//! Windows ignores data after the PE image, and a signature over the whole setup covers the payload too. The
//! updater's exe and the portable zip's are the program alone (the zip carries a `media` folder instead). The signed
//! layout: the stub is the program with its own signature removed (cut before its
//! certificate table, the PE checksum and security directory zeroed), and the index's `program` entry carries what
//! puts it back – the table (a blob after the clips), the checksum, the length and the signed program's sha256. An
//! install writes the stub, restores those fields, appends the table and checks the sha256 (`finish_program`), so the
//! installed program is the signed exe the updater downloads, byte for byte, while the setup's own header carries
//! the setup's signature. An unsigned program has a `program` entry without a table (only its checksum to put back);
//! a setup without the entry installs its first bytes as they are. Each file goes into
//! `<install>\media`, checked against both the index and the program's own `media.toml` (sha256 and size); a repair
//! from the installed program (no payload) keeps the folder as it is.

use std::fs;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::Path;

use serde::Deserialize;
use sha2::{Digest, Sha256};

pub const MAGIC: &[u8; 8] = b"PGLMEDIA";
/// The install folder's clips folder (`pgl_app::video::MEDIA_DIR`, `pgl_update::install::Paths::media_dir`).
pub const MEDIA_DIR: &str = crate::video::MEDIA_DIR;
const TRAILER: u64 = 24;
const MAX_INDEX: u64 = 1 << 20;
/// An Authenticode table is a few kB; anything near this is not one.
const MAX_SIGNATURE: u64 = 1 << 20;

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Entry {
    pub file: String,
    /// From the first file's start.
    pub offset: u64,
    pub size: u64,
    pub sha256: String,
}

/// What turns the stub back into the program (`scripts/windows-payload.py`'s `program` entry).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Program {
    /// The program's certificate table, from the first file's start (`size` 0: the program is unsigned).
    pub offset: u64,
    pub size: u64,
    /// The program's own sha256 and length, as the updater downloads it.
    pub sha256: String,
    pub length: u64,
    /// Its PE checksum (the stub has it zeroed).
    pub checksum: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Payload {
    /// Where the stub ends (the first file starts).
    pub program_len: u64,
    pub entries: Vec<Entry>,
    /// `None`: a setup whose first `program_len` bytes are the program as they are.
    pub program: Option<Program>,
}

#[derive(Deserialize)]
struct Index {
    files: Vec<Entry>,
    #[serde(default)]
    program: Option<Program>,
}

fn u16_at(b: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(b.get(at..at + 2)?.try_into().ok()?))
}
fn u32_at(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(at..at + 4)?.try_into().ok()?))
}

/// The file offsets of a PE file's checksum and security directory (data directory 4), the two fields a signer
/// writes; `None` when `head` is not a PE32/PE32+ header.
pub fn pe_fields(head: &[u8]) -> Option<(usize, usize)> {
    if head.get(0..2)? != b"MZ" {
        return None;
    }
    let pe = u32_at(head, 0x3c)? as usize;
    if head.get(pe..pe + 4)? != b"PE\0\0" {
        return None;
    }
    let opt = pe + 24;
    // The checksum at 64 of the optional header; the security directory at 144 (PE32+) or 128 (PE32).
    let dir = match u16_at(head, opt)? {
        0x20b => opt + 144,
        0x10b => opt + 128,
        _ => return None,
    };
    u32_at(head, dir + 4)?;
    Some((opt + 64, dir))
}

/// Where the data before an Authenticode certificate table ends: the security directory's file offset when it ends
/// the file, else the file's length (an unsigned file, or not a PE file at all).
pub fn end_before_signature(head: &[u8], file_len: u64) -> u64 {
    let parsed = (|| {
        let (_, dir) = pe_fields(head)?;
        let (at, size) = (u32_at(head, dir)? as u64, u32_at(head, dir + 4)? as u64);
        (size > 0 && at + size == file_len).then_some(at)
    })();
    parsed.unwrap_or(file_len)
}

/// The payload of `file`, if it carries one (`None`: the program alone, e.g. the installed copy).
pub fn read(file: &mut fs::File) -> io::Result<Option<Payload>> {
    let len = file.metadata()?.len();
    let mut head = vec![0u8; len.min(4096) as usize];
    file.seek(SeekFrom::Start(0))?;
    file.read_exact(&mut head)?;
    let end = end_before_signature(&head, len);
    // A signature table is 8-byte aligned: the signer may pad before it.
    for pad in 0..8u64 {
        let Some(at) = end.checked_sub(TRAILER + pad) else {
            break;
        };
        let mut t = [0u8; TRAILER as usize];
        file.seek(SeekFrom::Start(at))?;
        file.read_exact(&mut t)?;
        if &t[16..] != MAGIC {
            continue;
        }
        let index_len = u64::from_le_bytes(t[0..8].try_into().unwrap_or_default());
        let files_len = u64::from_le_bytes(t[8..16].try_into().unwrap_or_default());
        let bad = || {
            io::Error::new(
                io::ErrorKind::InvalidData,
                "the setup's media index is damaged",
            )
        };
        if index_len > MAX_INDEX {
            return Err(bad());
        }
        let index_at = at.checked_sub(index_len).ok_or_else(bad)?;
        let program_len = index_at.checked_sub(files_len).ok_or_else(bad)?;
        let mut text = vec![0u8; index_len as usize];
        file.seek(SeekFrom::Start(index_at))?;
        file.read_exact(&mut text)?;
        let index: Index = serde_json::from_slice(&text).map_err(|_| bad())?;
        if index
            .files
            .iter()
            .any(|e| e.offset.checked_add(e.size).is_none_or(|x| x > files_len))
        {
            return Err(bad());
        }
        if let Some(p) = &index.program
            && (p.size > MAX_SIGNATURE
                || p.offset.checked_add(p.size).is_none_or(|x| x > files_len)
                || p.length != program_len + p.size)
        {
            return Err(bad());
        }
        return Ok(Some(Payload {
            program_len,
            entries: index.files,
            program: index.program,
        }));
    }
    Ok(None)
}

/// Writes the payload's files into `<dir>\media`: each one must be named by `shipped` (file, sha256 hex, size: the
/// program's own `media.toml`) and match it and the index; a file already there with those bytes is kept, files no
/// longer shipped go. A mismatch fails the install (the setup is damaged) before anything is replaced.
pub fn extract(
    source: &Path,
    payload: &Payload,
    dir: &Path,
    shipped: &[(String, String, u64)],
) -> Result<usize, String> {
    let media = dir.join(MEDIA_DIR);
    let fail = |what: &str, e: &dyn std::fmt::Display| format!("{what}: {e}");
    fs::create_dir_all(&media).map_err(|e| fail("create the media folder", &e))?;
    let mut src = fs::File::open(source).map_err(|e| fail("open the setup", &e))?;
    let mut written = 0;
    let mut keep: Vec<&str> = Vec::new();
    for e in &payload.entries {
        let Some((name, sha, size)) = shipped.iter().find(|(f, _, _)| *f == e.file) else {
            return Err(format!(
                "the setup carries {:?}, which this version does not ship",
                e.file
            ));
        };
        if !e.sha256.eq_ignore_ascii_case(sha) || e.size != *size {
            return Err(format!("the setup's {} differs from media.toml", e.file));
        }
        keep.push(name);
        let target = media.join(name);
        if fs::read(&target)
            .is_ok_and(|b| b.len() as u64 == *size && hex::encode(Sha256::digest(&b)) == *sha)
        {
            continue;
        }
        let mut bytes = vec![0u8; e.size as usize];
        src.seek(SeekFrom::Start(payload.program_len + e.offset))
            .and_then(|_| src.read_exact(&mut bytes))
            .map_err(|err| fail("read the setup", &err))?;
        if hex::encode(Sha256::digest(&bytes)) != *sha {
            return Err(format!("the setup's {} is damaged (sha256)", e.file));
        }
        let part = media.join(format!(".{name}.part"));
        fs::write(&part, &bytes).map_err(|err| fail("write", &err))?;
        fs::rename(&part, &target).map_err(|err| fail("rename", &err))?;
        written += 1;
    }
    if let Ok(d) = fs::read_dir(&media) {
        for f in d.flatten() {
            let n = f.file_name();
            if !n.to_str().is_some_and(|n| keep.contains(&n))
                && f.file_type().is_ok_and(|t| t.is_file())
            {
                let _ = fs::remove_file(f.path());
            }
        }
    }
    Ok(written)
}

/// The program's shipped clips as (file, sha256, size), from its own `media.toml`.
pub fn shipped() -> Vec<(String, String, u64)> {
    crate::library::packs::shipped_media_files()
}

/// Turns `part` (the stub, copied from `source`) into the program: the checksum and the security directory put
/// back, the program's certificate table appended, and the result checked against the program's sha256 and length.
/// A setup without a `program` entry leaves `part` as it is.
pub fn finish_program(source: &Path, payload: &Payload, part: &Path) -> Result<(), String> {
    let Some(p) = &payload.program else {
        return Ok(());
    };
    let fail = |what: &str, e: &dyn std::fmt::Display| format!("{what}: {e}");
    let mut out = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(part)
        .map_err(|e| fail("open the program", &e))?;
    let mut head = vec![0u8; payload.program_len.min(4096) as usize];
    out.read_exact(&mut head)
        .map_err(|e| fail("read the program", &e))?;
    let (checksum_at, dir_at) =
        pe_fields(&head).ok_or_else(|| "the setup's program is not a PE file".to_string())?;
    let cert_at = if p.size > 0 { payload.program_len } else { 0 };
    let mut dir = [0u8; 8];
    dir[..4].copy_from_slice(&(cert_at as u32).to_le_bytes());
    dir[4..].copy_from_slice(&(p.size as u32).to_le_bytes());
    let mut table = vec![0u8; p.size as usize];
    let mut src = fs::File::open(source).map_err(|e| fail("open the setup", &e))?;
    src.seek(SeekFrom::Start(payload.program_len + p.offset))
        .and_then(|_| src.read_exact(&mut table))
        .map_err(|e| fail("read the setup", &e))?;
    let write = |out: &mut fs::File, at: u64, b: &[u8]| {
        out.seek(SeekFrom::Start(at))
            .and_then(|_| std::io::Write::write_all(out, b))
            .map_err(|e| fail("write the program", &e))
    };
    write(&mut out, checksum_at as u64, &p.checksum.to_le_bytes())?;
    write(&mut out, dir_at as u64, &dir)?;
    write(&mut out, payload.program_len, &table)?;
    out.set_len(p.length)
        .and_then(|_| out.sync_all())
        .map_err(|e| fail("write the program", &e))?;
    drop(out);
    let mut hasher = Sha256::new();
    let mut f = fs::File::open(part).map_err(|e| fail("open the program", &e))?;
    let mut buf = vec![0u8; 1 << 20];
    loop {
        let n = f.read(&mut buf).map_err(|e| fail("read the program", &e))?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    if f.metadata().map(|m| m.len()).ok() != Some(p.length)
        || !hex::encode(hasher.finalize()).eq_ignore_ascii_case(&p.sha256)
    {
        return Err("the setup's program is damaged (sha256)".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What scripts/windows-payload.py writes for `program` (signed or not: the stub, the `program` entry),
    /// optionally signed itself afterwards (a fake certificate table, as `sign` below).
    fn setup(program: &[u8], files: &[(&str, &[u8])], signed: bool) -> Vec<u8> {
        let (checksum_at, dir_at) = pe_fields(program).unwrap();
        let len = program.len() as u64;
        let cert_at = end_before_signature(program, len);
        let mut out = program[..cert_at as usize].to_vec();
        let checksum = u32_at(program, checksum_at).unwrap();
        out[checksum_at..checksum_at + 4].fill(0);
        out[dir_at..dir_at + 8].fill(0);
        let mut index = Vec::new();
        let mut off = 0u64;
        for (name, bytes) in files {
            out.extend_from_slice(bytes);
            index.push(
                serde_json::json!({"file": name, "offset": off, "size": bytes.len(),
                "sha256": hex::encode(Sha256::digest(bytes))}),
            );
            off += bytes.len() as u64;
        }
        let table = &program[cert_at as usize..];
        let entry = serde_json::json!({"offset": off, "size": table.len(), "sha256": sha(program),
            "length": len, "checksum": checksum});
        out.extend_from_slice(table);
        off += table.len() as u64;
        let text =
            serde_json::to_vec(&serde_json::json!({ "files": index, "program": entry })).unwrap();
        out.extend_from_slice(&text);
        out.extend_from_slice(&(text.len() as u64).to_le_bytes());
        out.extend_from_slice(&off.to_le_bytes());
        out.extend_from_slice(MAGIC);
        if signed { sign(out, 40) } else { out }
    }

    /// `b` as a signer leaves it: padded to 8, a table named by the security directory, the checksum set.
    fn sign(mut b: Vec<u8>, n: usize) -> Vec<u8> {
        let (checksum_at, dir_at) = pe_fields(&b).unwrap();
        while !b.len().is_multiple_of(8) {
            b.push(0);
        }
        let at = b.len() as u32;
        b.extend(std::iter::repeat_n(0xCE ^ n as u8, n));
        b[dir_at..dir_at + 4].copy_from_slice(&at.to_le_bytes());
        b[dir_at + 4..dir_at + 8].copy_from_slice(&(n as u32).to_le_bytes());
        b[checksum_at..checksum_at + 4].copy_from_slice(&(0x1234 + n as u32).to_le_bytes());
        b
    }

    /// The installer's two steps: the stub copied, then turned back into the program.
    fn install_program(path: &Path, p: &Payload, exe: &Path) -> Result<(), String> {
        let mut src = fs::File::open(path).unwrap();
        let mut dst = fs::File::create(exe).unwrap();
        io::copy(&mut (&mut src).take(p.program_len), &mut dst).unwrap();
        drop(dst);
        finish_program(path, p, exe)
    }

    /// A program with a minimal PE32+ header (enough for the security directory).
    fn program() -> Vec<u8> {
        let mut p = vec![0u8; 1001];
        p[0..2].copy_from_slice(b"MZ");
        p[0x3c..0x40].copy_from_slice(&0x80u32.to_le_bytes());
        p[0x80..0x84].copy_from_slice(b"PE\0\0");
        p[0x80 + 24..0x80 + 26].copy_from_slice(&0x20bu16.to_le_bytes());
        p
    }

    fn sha(b: &[u8]) -> String {
        hex::encode(Sha256::digest(b))
    }

    #[test]
    fn a_setup_carries_its_clips_signed_or_not_and_the_program_alone_carries_none() {
        let d = tempfile::tempdir().unwrap();
        let files: [(&str, &[u8]); 2] = [("a-tile.webm", b"tile bytes"), ("a-still.png", b"png")];
        let shipped: Vec<_> = files
            .iter()
            .map(|(n, b)| (n.to_string(), sha(b), b.len() as u64))
            .collect();
        // Program unsigned or signed, setup unsigned or signed: the installed program is the program, byte for byte.
        for (program_signed, signed) in [(false, false), (false, true), (true, false), (true, true)]
        {
            let prog = if program_signed {
                sign(program(), 1000)
            } else {
                program()
            };
            let path = d
                .path()
                .join(format!("setup-{program_signed}-{signed}.exe"));
            fs::write(&path, setup(&prog, &files, signed)).unwrap();
            let p = read(&mut fs::File::open(&path).unwrap())
                .unwrap()
                .expect("a payload");
            assert_eq!(p.program_len, if program_signed { 1008 } else { 1001 });
            assert_eq!(p.entries.len(), 2);
            let dir = d.path().join(format!("install-{program_signed}-{signed}"));
            fs::create_dir_all(dir.join(MEDIA_DIR)).unwrap();
            fs::write(dir.join(MEDIA_DIR).join("old.webm"), b"x").unwrap();
            assert_eq!(extract(&path, &p, &dir, &shipped).unwrap(), 2);
            assert_eq!(
                fs::read(dir.join(MEDIA_DIR).join("a-tile.webm")).unwrap(),
                b"tile bytes"
            );
            assert!(
                !dir.join(MEDIA_DIR).join("old.webm").exists(),
                "no longer shipped"
            );
            assert_eq!(
                extract(&path, &p, &dir, &shipped).unwrap(),
                0,
                "kept when equal"
            );
            let exe = dir.join("playergency-launcher.exe");
            install_program(&path, &p, &exe).unwrap();
            assert_eq!(
                fs::read(&exe).unwrap(),
                prog,
                "the program, signature and all"
            );
            // The installed program has no payload: a repair keeps the folder.
            assert_eq!(read(&mut fs::File::open(&exe).unwrap()).unwrap(), None);
        }
    }

    #[test]
    fn a_damaged_or_foreign_payload_fails_before_anything_is_replaced() {
        let d = tempfile::tempdir().unwrap();
        let files: [(&str, &[u8]); 1] = [("a-tile.webm", b"tile bytes")];
        let good = vec![("a-tile.webm".to_string(), sha(b"tile bytes"), 10)];
        let path = d.path().join("setup.exe");
        let mut bytes = setup(&program(), &files, false);
        bytes[1003] ^= 1; // inside the file, after the program
        fs::write(&path, &bytes).unwrap();
        let p = read(&mut fs::File::open(&path).unwrap()).unwrap().unwrap();
        let dir = d.path().join("install");
        assert!(
            extract(&path, &p, &dir, &good)
                .unwrap_err()
                .contains("damaged")
        );
        assert!(!dir.join(MEDIA_DIR).join("a-tile.webm").exists());
        // A file this version does not ship, or one that differs from media.toml.
        fs::write(&path, setup(&program(), &files, false)).unwrap();
        let p = read(&mut fs::File::open(&path).unwrap()).unwrap().unwrap();
        assert!(
            extract(&path, &p, &dir, &[])
                .unwrap_err()
                .contains("does not ship")
        );
        let other = vec![("a-tile.webm".to_string(), sha(b"other"), 10)];
        assert!(
            extract(&path, &p, &dir, &other)
                .unwrap_err()
                .contains("differs")
        );
        // A damaged signature table of a signed program: the rebuilt program fails its sha256.
        let signed = sign(program(), 1000);
        let mut bytes = setup(&signed, &files, true);
        bytes[1008 + 10 + 5] ^= 1;
        fs::write(&path, &bytes).unwrap();
        let p = read(&mut fs::File::open(&path).unwrap()).unwrap().unwrap();
        let exe = d.path().join("program.exe");
        assert!(
            install_program(&path, &p, &exe)
                .unwrap_err()
                .contains("damaged")
        );
        // A `program` entry that does not add up (its table past the files) is a damaged index.
        let mut bytes = setup(&signed, &files, false);
        let needle = b"\"length\":2008";
        let at = bytes
            .windows(needle.len())
            .position(|w| w == needle)
            .unwrap();
        bytes[at + 10] = b'9';
        fs::write(&path, &bytes).unwrap();
        assert!(read(&mut fs::File::open(&path).unwrap()).is_err());
        // A garbled index.
        let mut bytes = setup(&program(), &files, false);
        let n = bytes.len();
        bytes[n - 25] = b'!'; // the index's closing brace
        fs::write(&path, &bytes).unwrap();
        assert!(read(&mut fs::File::open(&path).unwrap()).is_err());
    }
}
