//! Span-preserving reader and writer for Steam's binary `shortcuts.vdf`.

use std::ops::Range;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Value {
    Map(Vec<(Vec<u8>, Value)>),
    Str(Vec<u8>),
    I32(u32),
    F32(u32),
    U64(u64),
    I64(u64),
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum VdfError {
    #[error("the file ends in the middle of a value")]
    Truncated,
    #[error("unknown value type 0x{0:02x}")]
    UnknownType(u8),
    #[error("unexpected bytes after the end of the file")]
    Trailing,
    #[error("not a shortcuts file")]
    NotShortcuts,
    #[error("values are nested too deeply")]
    TooDeep,
    #[error("the file is too large")]
    TooLarge,
    /// A key or string holds a NUL byte, which would end it early and corrupt the file.
    #[error("a key or string contains a NUL byte")]
    NulByte,
}

/// Largest input accepted (real files are 0.4-2 KB).
pub const MAX_INPUT: usize = 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    key: Vec<u8>,
    fields: Vec<(Vec<u8>, Value)>,
    span: Option<Range<usize>>,
}

/// Deepest nesting accepted: root, `shortcuts`, an entry, its `tags`, plus room to spare.
const MAX_DEPTH: usize = 16;

fn check_bytes(b: &[u8]) -> Result<(), VdfError> {
    if b.contains(&0) {
        Err(VdfError::NulByte)
    } else {
        Ok(())
    }
}

fn check_fields(fields: &[(Vec<u8>, Value)]) -> Result<(), VdfError> {
    fields.iter().try_for_each(|(k, v)| {
        check_bytes(k)?;
        check_value(v)
    })
}

fn check_value(v: &Value) -> Result<(), VdfError> {
    match v {
        Value::Str(s) => check_bytes(s),
        Value::Map(f) => check_fields(f),
        _ => Ok(()),
    }
}

fn eq_key(a: &[u8], b: &str) -> bool {
    a.eq_ignore_ascii_case(b.as_bytes())
}

impl Entry {
    pub fn key(&self) -> &[u8] {
        &self.key
    }

    pub fn fields(&self) -> &[(Vec<u8>, Value)] {
        &self.fields
    }

    /// Direct access to the fields. The entry is then written out instead of copied from the
    /// input; a NUL byte put in a key or string is refused by `Shortcuts::to_bytes`.
    pub fn fields_mut(&mut self) -> &mut Vec<(Vec<u8>, Value)> {
        self.span = None;
        &mut self.fields
    }

    /// Changes the entry's own key (its index in the file).
    pub fn set_key(&mut self, key: &[u8]) -> Result<(), VdfError> {
        check_bytes(key)?;
        self.span = None;
        self.key = key.to_vec();
        Ok(())
    }

    /// A field by name (ASCII case-insensitive; Steam writes both `AppName` and `appname`).
    pub fn get(&self, key: &str) -> Option<&Value> {
        self.fields
            .iter()
            .find(|(k, _)| eq_key(k, key))
            .map(|(_, v)| v)
    }

    pub fn get_str(&self, key: &str) -> Option<&[u8]> {
        match self.get(key)? {
            Value::Str(s) => Some(s),
            _ => None,
        }
    }

    pub fn get_u32(&self, key: &str) -> Option<u32> {
        match self.get(key)? {
            Value::I32(n) => Some(*n),
            _ => None,
        }
    }

    /// Replaces a field in place (keeping its position and spelling), else appends it before a
    /// trailing `tags` map. A changed entry is then written out instead of copied from the input;
    /// setting a field to the value it already has is a no-op.
    /// Refuses (and changes nothing) when the key or any string in `v` holds a NUL byte.
    pub fn set(&mut self, key: &str, v: Value) -> Result<(), VdfError> {
        check_bytes(key.as_bytes())?;
        check_value(&v)?;
        if let Some(slot) = self.fields.iter_mut().find(|(k, _)| eq_key(k, key)) {
            // An equal value changes nothing, so the entry keeps its original bytes.
            if slot.1 != v {
                slot.1 = v;
                self.span = None;
            }
            return Ok(());
        }
        self.span = None;
        let new = (key.as_bytes().to_vec(), v);
        let tags_last = matches!(
            self.fields.last(),
            Some((k, Value::Map(_))) if eq_key(k, "tags")
        );
        if tags_last {
            self.fields.insert(self.fields.len() - 1, new);
        } else {
            self.fields.push(new);
        }
        Ok(())
    }
}

struct Reader<'a> {
    b: &'a [u8],
    pos: usize,
}

impl Reader<'_> {
    fn byte(&mut self) -> Result<u8, VdfError> {
        let v = *self.b.get(self.pos).ok_or(VdfError::Truncated)?;
        self.pos += 1;
        Ok(v)
    }

    fn take<const N: usize>(&mut self) -> Result<[u8; N], VdfError> {
        let end = self.pos.checked_add(N).ok_or(VdfError::Truncated)?;
        let s = self.b.get(self.pos..end).ok_or(VdfError::Truncated)?;
        self.pos = end;
        s.try_into().map_err(|_| VdfError::Truncated)
    }

    /// NUL-terminated bytes (not assumed UTF-8).
    fn cstr(&mut self) -> Result<Vec<u8>, VdfError> {
        let rest = self.b.get(self.pos..).ok_or(VdfError::Truncated)?;
        let n = rest
            .iter()
            .position(|&c| c == 0)
            .ok_or(VdfError::Truncated)?;
        let s = rest.get(..n).ok_or(VdfError::Truncated)?.to_vec();
        self.pos += n + 1;
        Ok(s)
    }

    /// A scalar or string value of type `t` (not a map).
    fn scalar(&mut self, t: u8) -> Result<Value, VdfError> {
        Ok(match t {
            1 => Value::Str(self.cstr()?),
            2 => Value::I32(u32::from_le_bytes(self.take()?)),
            3 => Value::F32(u32::from_le_bytes(self.take()?)),
            7 => Value::U64(u64::from_le_bytes(self.take()?)),
            10 => Value::I64(u64::from_le_bytes(self.take()?)),
            other => return Err(VdfError::UnknownType(other)),
        })
    }

    /// Fields up to and including the `0x08` that ends the map.
    fn fields(&mut self, depth: usize) -> Result<Vec<(Vec<u8>, Value)>, VdfError> {
        if depth > MAX_DEPTH {
            return Err(VdfError::TooDeep);
        }
        let mut out = Vec::new();
        loop {
            let t = self.byte()?;
            if t == 8 {
                return Ok(out);
            }
            let key = self.cstr()?;
            let v = if t == 0 {
                Value::Map(self.fields(depth + 1)?)
            } else {
                self.scalar(t)?
            };
            out.push((key, v));
        }
    }
}

fn write_fields(out: &mut Vec<u8>, fields: &[(Vec<u8>, Value)]) {
    for (k, v) in fields {
        write_value(out, k, v);
    }
    out.push(8);
}

fn write_value(out: &mut Vec<u8>, key: &[u8], v: &Value) {
    let (t, tail): (u8, Vec<u8>) = match v {
        Value::Map(_) => (0, Vec::new()),
        Value::Str(s) => {
            let mut b = s.clone();
            b.push(0);
            (1, b)
        }
        Value::I32(n) => (2, n.to_le_bytes().to_vec()),
        Value::F32(n) => (3, n.to_le_bytes().to_vec()),
        Value::U64(n) => (7, n.to_le_bytes().to_vec()),
        Value::I64(n) => (10, n.to_le_bytes().to_vec()),
    };
    out.push(t);
    out.extend_from_slice(key);
    out.push(0);
    match v {
        Value::Map(f) => write_fields(out, f),
        _ => out.extend_from_slice(&tail),
    }
}

const HEADER: &[u8] = b"\0shortcuts\0";
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shortcuts {
    raw: Vec<u8>,
    /// The root header as read (`\0shortcuts\0`, in whatever case the file had it).
    header: Vec<u8>,
    entries: Vec<Entry>,
}

impl Shortcuts {
    /// Parses a whole file. Total: any input gives `Ok` or an error, never a panic; nesting
    /// and size are bounded. Every entry remembers its byte range so untouched ones can be
    /// written back verbatim.
    pub fn parse(bytes: &[u8]) -> Result<Shortcuts, VdfError> {
        if bytes.len() > MAX_INPUT {
            return Err(VdfError::TooLarge);
        }
        let mut r = Reader { b: bytes, pos: 0 };
        if r.byte()? != 0 {
            return Err(VdfError::NotShortcuts);
        }
        if !r.cstr()?.eq_ignore_ascii_case(b"shortcuts") {
            return Err(VdfError::NotShortcuts);
        }
        let header = bytes.get(..r.pos).ok_or(VdfError::Truncated)?.to_vec();
        let mut entries = Vec::new();
        loop {
            let start = r.pos;
            let t = r.byte()?;
            if t == 8 {
                break;
            }
            match t {
                0 => {
                    let key = r.cstr()?;
                    let fields = r.fields(2)?;
                    entries.push(Entry {
                        key,
                        fields,
                        span: Some(start..r.pos),
                    });
                }
                1 | 2 | 3 | 7 | 10 => return Err(VdfError::NotShortcuts),
                other => return Err(VdfError::UnknownType(other)),
            }
        }
        if r.byte()? != 8 {
            return Err(VdfError::NotShortcuts);
        }
        if r.pos != bytes.len() {
            return Err(VdfError::Trailing);
        }
        Ok(Shortcuts {
            raw: bytes.to_vec(),
            header,
            entries,
        })
    }

    pub fn empty() -> Shortcuts {
        Shortcuts {
            raw: Vec::new(),
            header: HEADER.to_vec(),
            entries: Vec::new(),
        }
    }

    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    /// `None` when `i` is out of range.
    pub fn entry_mut(&mut self, i: usize) -> Option<&mut Entry> {
        self.entries.get_mut(i)
    }

    /// Removes the entry at `i` (out of range: nothing); the entries after it are renumbered (`"0"`, `"1"`, … as Steam
    /// writes them) when every key is a decimal index, so the file stays as Steam would have it.
    pub fn remove(&mut self, i: usize) -> Result<(), VdfError> {
        if i >= self.entries.len() {
            return Ok(());
        }
        let numbered = self
            .entries
            .iter()
            .enumerate()
            .all(|(n, e)| e.key == n.to_string().as_bytes());
        self.entries.remove(i);
        if numbered {
            for (n, e) in self.entries.iter_mut().enumerate().skip(i) {
                e.set_key(n.to_string().as_bytes())?;
            }
        }
        Ok(())
    }

    /// Appends an entry keyed with the next decimal index; returns its position.
    pub fn push(&mut self, fields: Vec<(Vec<u8>, Value)>) -> Result<usize, VdfError> {
        check_fields(&fields)?;
        let next = self
            .entries
            .iter()
            .filter_map(|e| std::str::from_utf8(&e.key).ok()?.parse::<u64>().ok())
            .max()
            .map_or(self.entries.len() as u64, |m| m.saturating_add(1));
        self.entries.push(Entry {
            key: next.to_string().into_bytes(),
            fields,
            span: None,
        });
        Ok(self.entries.len() - 1)
    }

    pub fn to_bytes(&self) -> Result<Vec<u8>, VdfError> {
        let mut out = self.header.clone();
        for e in &self.entries {
            match e.span.as_ref().and_then(|s| self.raw.get(s.clone())) {
                Some(verbatim) => out.extend_from_slice(verbatim),
                None => {
                    check_bytes(&e.key)?;
                    check_fields(&e.fields)?;
                    out.push(0);
                    out.extend_from_slice(&e.key);
                    out.push(0);
                    write_fields(&mut out, &e.fields);
                }
            }
        }
        out.extend_from_slice(&[8, 8]);
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FIX: &[u8] = include_bytes!("../../tests/fixtures/steam/shortcuts-3.vdf");

    fn s(v: &str) -> Value {
        Value::Str(v.as_bytes().to_vec())
    }

    #[test]
    fn empty_is_13_bytes() {
        let e = Shortcuts::empty();
        assert_eq!(e.to_bytes().unwrap(), b"\0shortcuts\0\x08\x08");
        assert_eq!(e.to_bytes().unwrap().len(), 13);
        let back = Shortcuts::parse(&e.to_bytes().unwrap()).unwrap();
        assert_eq!(back.entries().len(), 0);
    }

    #[test]
    fn fixture_parses_with_expected_fields() {
        let sc = Shortcuts::parse(FIX).unwrap();
        assert_eq!(sc.entries().len(), 3);
        let e0 = &sc.entries()[0];
        assert_eq!(e0.key(), b"0");
        assert_eq!(e0.get_u32("APPID"), Some(3982058717));
        assert_eq!(e0.get_str("appname"), Some(&b"synthetic one"[..]));
        assert_eq!(e0.get_str("StartDir"), Some(&b"\"/home/deck/caf\xe9\""[..]));
        let e1 = &sc.entries()[1];
        assert_eq!(e1.get_str("appname"), Some(&b"Synthetic Two"[..]));
        let Some(Value::Map(tags)) = e1.get("tags") else {
            panic!("no tags")
        };
        assert_eq!(tags.len(), 2);
        let e2 = &sc.entries()[2];
        assert_eq!(e2.get("ratio"), Some(&Value::F32(0x3FC00000)));
        assert_eq!(e2.get("stamp"), Some(&Value::I64(0x0123456789ABCDEF)));
        assert_eq!(e2.get_u32("stamp"), None);
    }

    #[test]
    fn roundtrip_is_byte_identical() {
        let sc = Shortcuts::parse(FIX).unwrap();
        assert_eq!(sc.to_bytes().unwrap(), FIX);
    }

    #[test]
    fn untouched_entries_keep_their_bytes() {
        let a = Shortcuts::parse(FIX).unwrap();
        let mut b = Shortcuts::parse(FIX).unwrap();
        b.entry_mut(1)
            .unwrap()
            .set("AppName", s("Renamed, and longer"))
            .unwrap();
        b.entry_mut(1)
            .unwrap()
            .set("LaunchOptions", s("--x"))
            .unwrap();
        let out = b.to_bytes().unwrap();
        assert_ne!(out, FIX);
        let re = Shortcuts::parse(&out).unwrap();
        assert_eq!(re.entries().len(), 3);
        let bytes_of = |sc: &Shortcuts, raw: &[u8], i: usize| -> Vec<u8> {
            let r = sc.entries()[i].span.clone().unwrap();
            raw[r].to_vec()
        };
        for i in [0, 2] {
            assert_eq!(bytes_of(&a, FIX, i), bytes_of(&re, &out, i));
        }
        let e1 = &re.entries()[1];
        assert_eq!(e1.get_str("appname"), Some(&b"Renamed, and longer"[..]));
        assert_eq!(e1.get_str("launchoptions"), Some(&b"--x"[..]));
        assert_eq!(e1.get_str("FlatpakAppID"), Some(&b"org.example.Two"[..]));
        // a new field lands before the trailing tags map
        let last = e1.fields().last().unwrap();
        assert_eq!(last.0, b"tags");
    }

    #[test]
    fn set_replaces_in_place_case_insensitively() {
        let mut sc = Shortcuts::parse(FIX).unwrap();
        let e = sc.entry_mut(0).unwrap();
        let before: Vec<Vec<u8>> = e.fields().iter().map(|f| f.0.clone()).collect();
        e.set("APPNAME", s("x")).unwrap();
        let after: Vec<Vec<u8>> = e.fields().iter().map(|f| f.0.clone()).collect();
        assert_eq!(before, after);
        assert_eq!(e.get_str("appname"), Some(&b"x"[..]));
        assert!(e.span.is_none());
    }

    #[test]
    fn set_with_an_equal_value_keeps_the_span() {
        let mut sc = Shortcuts::parse(FIX).unwrap();
        let e = sc.entry_mut(0).unwrap();
        e.set("APPNAME", s("synthetic one")).unwrap();
        e.set("appid", Value::I32(3982058717)).unwrap();
        assert!(e.span.is_some());
        assert_eq!(sc.to_bytes().unwrap(), FIX);
    }

    #[test]
    fn set_without_tags_appends() {
        let mut sc = Shortcuts::empty();
        let i = sc.push(vec![(b"AppName".to_vec(), s("a"))]).unwrap();
        let e = sc.entry_mut(i).unwrap();
        e.set("Exe", s("b")).unwrap();
        assert_eq!(e.fields().last().unwrap().0, b"Exe");
    }

    #[test]
    fn push_uses_next_index() {
        let mut sc = Shortcuts::parse(FIX).unwrap();
        let i = sc.push(vec![
            (b"AppName".to_vec(), s("New")),
            (b"appid".to_vec(), Value::I32(7)),
        ]);
        assert_eq!(i.unwrap(), 3);
        assert_eq!(sc.entries()[3].key(), b"3");
        let re = Shortcuts::parse(&sc.to_bytes().unwrap()).unwrap();
        assert_eq!(re.entries().len(), 4);
        assert_eq!(re.entries()[3].get_u32("appid"), Some(7));
        // an untouched original still round-trips inside the bigger file
        assert_eq!(
            re.entries()[0].fields(),
            Shortcuts::parse(FIX).unwrap().entries()[0].fields()
        );
    }

    #[test]
    fn edits_through_fields_mut_and_set_key_are_written() {
        let mut sc = Shortcuts::parse(FIX).unwrap();
        let e = sc.entry_mut(2).unwrap();
        e.fields_mut().push((b"Extra".to_vec(), Value::I32(5)));
        e.set_key(b"9").unwrap();
        let re = Shortcuts::parse(&sc.to_bytes().unwrap()).unwrap();
        assert_eq!(re.entries()[2].key(), b"9");
        assert_eq!(re.entries()[2].get_u32("extra"), Some(5));
    }

    #[test]
    fn nul_bytes_are_refused() {
        let mut sc = Shortcuts::parse(FIX).unwrap();
        let e = sc.entry_mut(1).unwrap();
        assert_eq!(
            e.set("AppName", Value::Str(b"a\0b".to_vec())),
            Err(VdfError::NulByte)
        );
        assert_eq!(e.set("Bad\0Key", s("x")), Err(VdfError::NulByte));
        let nested = Value::Map(vec![(b"0".to_vec(), Value::Str(b"\0".to_vec()))]);
        assert_eq!(e.set("tags", nested), Err(VdfError::NulByte));
        assert_eq!(e.set_key(b"1\0"), Err(VdfError::NulByte));
        // a refused set changes nothing, the entry is still copied verbatim
        assert_eq!(sc.to_bytes().unwrap(), FIX);
        assert_eq!(
            sc.push(vec![(b"k\0".to_vec(), s("v"))]),
            Err(VdfError::NulByte)
        );
        assert_eq!(sc.entries().len(), 3);
        // fields_mut can bypass the setters, so the writer refuses too
        let e = sc.entry_mut(0).unwrap();
        e.fields_mut()
            .push((b"x".to_vec(), Value::Str(b"a\0b".to_vec())));
        assert_eq!(sc.to_bytes(), Err(VdfError::NulByte));
    }

    #[test]
    fn root_header_bytes_are_kept() {
        let mut v = FIX.to_vec();
        v[1..10].copy_from_slice(b"SHORTCUTS");
        let sc = Shortcuts::parse(&v).unwrap();
        assert_eq!(sc.to_bytes().unwrap(), v);
        let mut sc = sc;
        sc.push(vec![]).unwrap();
        assert!(sc.to_bytes().unwrap().starts_with(b"\0SHORTCUTS\0"));
    }

    #[test]
    fn push_into_empty_is_zero() {
        let mut sc = Shortcuts::empty();
        sc.push(vec![]).unwrap();
        assert_eq!(sc.entries()[0].key(), b"0");
        assert!(Shortcuts::parse(&sc.to_bytes().unwrap()).is_ok());
    }

    #[test]
    fn serialiser_matches_steam_bytes_for_every_value_type() {
        // Fully serialised (no spans) output equals the fixture, so the writer is checked
        // against real layout, not only the verbatim-copy path.
        let mut sc = Shortcuts::parse(FIX).unwrap();
        for i in 0..3 {
            let e = sc.entry_mut(i).unwrap();
            let _ = e.fields_mut();
        }
        assert_eq!(sc.to_bytes().unwrap(), FIX);
    }

    #[test]
    fn every_prefix_is_rejected_without_panic() {
        for n in 0..FIX.len() {
            assert!(Shortcuts::parse(&FIX[..n]).is_err(), "prefix {n}");
        }
    }

    #[test]
    fn rejects_unknown_type() {
        let mut v = b"\0shortcuts\0".to_vec();
        v.extend_from_slice(b"\x05x\0");
        assert_eq!(Shortcuts::parse(&v), Err(VdfError::UnknownType(5)));
        let mut v = b"\0shortcuts\0\0".to_vec();
        v.extend_from_slice(b"0\0\x09k\0\x08\x08\x08");
        assert_eq!(Shortcuts::parse(&v), Err(VdfError::UnknownType(9)));
    }

    #[test]
    fn rejects_trailing_bytes() {
        let mut v = FIX.to_vec();
        v.push(0);
        assert_eq!(Shortcuts::parse(&v), Err(VdfError::Trailing));
    }

    #[test]
    fn rejects_other_files() {
        assert_eq!(
            Shortcuts::parse(b"\0other\0\x08\x08"),
            Err(VdfError::NotShortcuts)
        );
        assert_eq!(
            Shortcuts::parse(b"\x01shortcuts\0\0\x08\x08"),
            Err(VdfError::NotShortcuts)
        );
        assert_eq!(
            Shortcuts::parse(b"\0shortcuts\0\x01a\0b\0\x08\x08"),
            Err(VdfError::NotShortcuts)
        );
    }

    #[test]
    fn deep_nesting_is_refused_not_overflowed() {
        let mut v = b"\0shortcuts\0\0".to_vec();
        v.extend_from_slice(b"0\0");
        for _ in 0..100_000 {
            v.extend_from_slice(b"\0a\0");
        }
        assert_eq!(Shortcuts::parse(&v), Err(VdfError::TooDeep));
    }

    #[test]
    fn oversized_input_is_refused() {
        let v = vec![0u8; MAX_INPUT + 1];
        assert_eq!(Shortcuts::parse(&v), Err(VdfError::TooLarge));
    }

    #[test]
    fn garbage_never_panics() {
        // deterministic xorshift noise, plain and with a valid header
        let mut x: u64 = 0x9E3779B97F4A7C15;
        let mut next = || {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            x
        };
        for round in 0..2000 {
            let len = (next() % 200) as usize;
            let mut v: Vec<u8> = (0..len).map(|_| (next() % 12) as u8).collect();
            if round % 2 == 0 {
                let mut h = b"\0shortcuts\0".to_vec();
                h.append(&mut v);
                v = h;
            }
            let _ = Shortcuts::parse(&v);
        }
        // single-byte mutations of the fixture
        for i in 0..FIX.len() {
            for b in [0u8, 1, 2, 3, 7, 8, 10, 0xff] {
                let mut v = FIX.to_vec();
                v[i] = b;
                if let Ok(sc) = Shortcuts::parse(&v) {
                    let _ = sc.to_bytes().unwrap();
                }
            }
        }
    }

    #[test]
    #[ignore = "reads the real Steam folders of this machine"]
    fn machine_files_roundtrip() {
        let home = std::env::var("HOME").unwrap();
        let root = std::path::Path::new(&home).join(".local/share/Steam/userdata");
        let mut n = 0;
        for d in std::fs::read_dir(&root).unwrap() {
            let p = d.unwrap().path().join("config/shortcuts.vdf");
            if let Ok(bytes) = std::fs::read(&p) {
                let sc = Shortcuts::parse(&bytes).unwrap();
                assert_eq!(sc.to_bytes().unwrap(), bytes, "{}", p.display());
                n += 1;
            }
        }
        eprintln!("{n} files round-tripped");
    }
}
