//! A small NBT reader and writer (Minecraft's Named Binary Tag, big-endian, Java edition) for
//! `servers.dat` (uncompressed) and `level.dat` (gzip, unpacked by the caller).
//!
//! Lossless by design: every tag type is kept, compounds keep their order, and strings stay the raw
//! bytes the game wrote (Java's modified UTF-8), so a name with an emoji or a `§` colour code that
//! is not touched is written back byte for byte. Limits keep a damaged or hostile file from taking
//! the launcher down: nesting depth, and every length checked against the bytes that are left
//! before anything is allocated.

/// Deepest nesting read (the game's own limit is 512).
pub const MAX_DEPTH: usize = 512;
/// The most tags one file may hold. A tag in memory takes about 32 bytes while a scalar list element takes one
/// byte on disk, so a small gzip file could otherwise swell to gigabytes; the game's own `level.dat` and
/// `servers.dat` hold a few thousand.
pub const MAX_TAGS: usize = 1 << 20;

/// One tag's value.
#[derive(Debug, Clone, PartialEq)]
pub enum Tag {
    Byte(i8),
    Short(i16),
    Int(i32),
    Long(i64),
    Float(f32),
    Double(f64),
    ByteArray(Vec<i8>),
    /// Modified UTF-8, as written.
    String(Vec<u8>),
    /// The element type (0 for an empty list of nothing) and the elements.
    List(u8, Vec<Tag>),
    /// Named tags in file order.
    Compound(Vec<(Vec<u8>, Tag)>),
    IntArray(Vec<i32>),
    LongArray(Vec<i64>),
}

impl Tag {
    pub fn id(&self) -> u8 {
        match self {
            Tag::Byte(_) => 1,
            Tag::Short(_) => 2,
            Tag::Int(_) => 3,
            Tag::Long(_) => 4,
            Tag::Float(_) => 5,
            Tag::Double(_) => 6,
            Tag::ByteArray(_) => 7,
            Tag::String(_) => 8,
            Tag::List(..) => 9,
            Tag::Compound(_) => 10,
            Tag::IntArray(_) => 11,
            Tag::LongArray(_) => 12,
        }
    }

    /// A string tag from Rust text.
    pub fn text(s: &str) -> Tag {
        Tag::String(encode_mutf8(s))
    }

    /// The child `key` of a compound.
    pub fn get(&self, key: &str) -> Option<&Tag> {
        match self {
            Tag::Compound(items) => (items.iter())
                .find(|(k, _)| k == key.as_bytes())
                .map(|(_, v)| v),
            _ => None,
        }
    }

    /// Sets (or adds, at the end) the child `key` of a compound.
    pub fn set(&mut self, key: &str, value: Tag) {
        if let Tag::Compound(items) = self {
            match items.iter_mut().find(|(k, _)| k == key.as_bytes()) {
                Some((_, v)) => *v = value,
                None => items.push((key.as_bytes().to_vec(), value)),
            }
        }
    }

    /// The text of a string tag (modified UTF-8 decoded; what cannot be decoded is replaced).
    pub fn as_str(&self) -> Option<String> {
        match self {
            Tag::String(b) => Some(decode_mutf8(b)),
            _ => None,
        }
    }

    /// Any whole number tag, widened.
    pub fn as_i64(&self) -> Option<i64> {
        match self {
            Tag::Byte(v) => Some(i64::from(*v)),
            Tag::Short(v) => Some(i64::from(*v)),
            Tag::Int(v) => Some(i64::from(*v)),
            Tag::Long(v) => Some(*v),
            _ => None,
        }
    }
}

/// Reads a whole NBT file: the root's name and its compound.
pub fn read(bytes: &[u8]) -> Result<(Vec<u8>, Tag), String> {
    let mut r = Reader {
        b: bytes,
        at: 0,
        tags: 0,
    };
    let kind = r.u8()?;
    if kind != 10 {
        return Err(format!("the root is tag {kind}, not a compound"));
    }
    let name = r.string()?;
    let root = r.value(10, 0)?;
    Ok((name, root))
}

/// Writes a whole NBT file with `root` (a compound) under `name`.
pub fn write(name: &[u8], root: &Tag) -> Vec<u8> {
    let mut out = Vec::new();
    out.push(root.id());
    put_string(&mut out, name);
    put_value(&mut out, root);
    out
}

struct Reader<'a> {
    b: &'a [u8],
    at: usize,
    /// Tags read so far, against [`MAX_TAGS`].
    tags: usize,
}

impl Reader<'_> {
    fn take(&mut self, n: usize) -> Result<&[u8], String> {
        let end = (self.at.checked_add(n))
            .filter(|e| *e <= self.b.len())
            .ok_or("the file ends inside a tag")?;
        let s = &self.b[self.at..end];
        self.at = end;
        Ok(s)
    }
    fn u8(&mut self) -> Result<u8, String> {
        Ok(self.take(1)?[0])
    }
    fn fixed<const N: usize>(&mut self) -> Result<[u8; N], String> {
        let mut a = [0; N];
        a.copy_from_slice(self.take(N)?);
        Ok(a)
    }
    fn string(&mut self) -> Result<Vec<u8>, String> {
        let n = usize::from(u16::from_be_bytes(self.fixed()?));
        Ok(self.take(n)?.to_vec())
    }
    /// A length that must fit the bytes left at `each` bytes per element.
    fn len(&mut self, each: usize) -> Result<usize, String> {
        let n = i32::from_be_bytes(self.fixed()?);
        let n = usize::try_from(n.max(0)).map_err(|_| "bad length")?;
        let left = self.b.len() - self.at;
        if n.saturating_mul(each.max(1)) > left {
            return Err("a length runs past the end of the file".into());
        }
        Ok(n)
    }
    fn value(&mut self, kind: u8, depth: usize) -> Result<Tag, String> {
        if depth > MAX_DEPTH {
            return Err("tags nested too deep".into());
        }
        self.tags += 1;
        if self.tags > MAX_TAGS {
            return Err("too many tags".into());
        }
        Ok(match kind {
            1 => Tag::Byte(i8::from_be_bytes(self.fixed()?)),
            2 => Tag::Short(i16::from_be_bytes(self.fixed()?)),
            3 => Tag::Int(i32::from_be_bytes(self.fixed()?)),
            4 => Tag::Long(i64::from_be_bytes(self.fixed()?)),
            5 => Tag::Float(f32::from_be_bytes(self.fixed()?)),
            6 => Tag::Double(f64::from_be_bytes(self.fixed()?)),
            7 => {
                let n = self.len(1)?;
                Tag::ByteArray(self.take(n)?.iter().map(|b| *b as i8).collect())
            }
            8 => Tag::String(self.string()?),
            9 => {
                let elem = self.u8()?;
                // An element takes at least one byte, except a list of nothing (type 0), which
                // must then be empty.
                let n = self.len(1)?;
                if elem == 0 && n > 0 {
                    return Err("a list of end tags".into());
                }
                let mut items = Vec::with_capacity(n.min(4096));
                for _ in 0..n {
                    items.push(self.value(elem, depth + 1)?);
                }
                Tag::List(elem, items)
            }
            10 => {
                let mut items = Vec::new();
                loop {
                    let kind = self.u8()?;
                    if kind == 0 {
                        break;
                    }
                    let name = self.string()?;
                    items.push((name, self.value(kind, depth + 1)?));
                }
                Tag::Compound(items)
            }
            11 => {
                let n = self.len(4)?;
                let mut v = Vec::with_capacity(n);
                for _ in 0..n {
                    v.push(i32::from_be_bytes(self.fixed()?));
                }
                Tag::IntArray(v)
            }
            12 => {
                let n = self.len(8)?;
                let mut v = Vec::with_capacity(n);
                for _ in 0..n {
                    v.push(i64::from_be_bytes(self.fixed()?));
                }
                Tag::LongArray(v)
            }
            other => return Err(format!("unknown tag type {other}")),
        })
    }
}

fn put_string(out: &mut Vec<u8>, s: &[u8]) {
    // The format's limit; the game never writes more, and a longer text of ours is cut.
    let s = &s[..s.len().min(usize::from(u16::MAX))];
    out.extend_from_slice(&(s.len() as u16).to_be_bytes());
    out.extend_from_slice(s);
}

fn put_len(out: &mut Vec<u8>, n: usize) {
    out.extend_from_slice(&i32::try_from(n).unwrap_or(i32::MAX).to_be_bytes());
}

fn put_value(out: &mut Vec<u8>, tag: &Tag) {
    match tag {
        Tag::Byte(v) => out.extend_from_slice(&v.to_be_bytes()),
        Tag::Short(v) => out.extend_from_slice(&v.to_be_bytes()),
        Tag::Int(v) => out.extend_from_slice(&v.to_be_bytes()),
        Tag::Long(v) => out.extend_from_slice(&v.to_be_bytes()),
        Tag::Float(v) => out.extend_from_slice(&v.to_be_bytes()),
        Tag::Double(v) => out.extend_from_slice(&v.to_be_bytes()),
        Tag::ByteArray(v) => {
            put_len(out, v.len());
            out.extend(v.iter().map(|b| *b as u8));
        }
        Tag::String(s) => put_string(out, s),
        Tag::List(elem, items) => {
            out.push(*elem);
            put_len(out, items.len());
            for item in items {
                put_value(out, item);
            }
        }
        Tag::Compound(items) => {
            for (name, value) in items {
                out.push(value.id());
                put_string(out, name);
                put_value(out, value);
            }
            out.push(0);
        }
        Tag::IntArray(v) => {
            put_len(out, v.len());
            for x in v {
                out.extend_from_slice(&x.to_be_bytes());
            }
        }
        Tag::LongArray(v) => {
            put_len(out, v.len());
            for x in v {
                out.extend_from_slice(&x.to_be_bytes());
            }
        }
    }
}

/// Java's modified UTF-8: NUL as `C0 80`, characters past the BMP as two encoded surrogates.
pub fn encode_mutf8(s: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(s.len());
    let mut units = [0u16; 2];
    for c in s.chars() {
        if c == '\0' {
            out.extend_from_slice(&[0xc0, 0x80]);
            continue;
        }
        if (c as u32) < 0x10000 {
            let mut buf = [0u8; 4];
            out.extend_from_slice(c.encode_utf8(&mut buf).as_bytes());
            continue;
        }
        for u in c.encode_utf16(&mut units) {
            let u = u32::from(*u);
            out.extend_from_slice(&[
                (0xe0 | (u >> 12)) as u8,
                (0x80 | ((u >> 6) & 0x3f)) as u8,
                (0x80 | (u & 0x3f)) as u8,
            ]);
        }
    }
    out
}

/// Decodes modified UTF-8 (plain UTF-8 too); a broken sequence becomes U+FFFD.
pub fn decode_mutf8(b: &[u8]) -> String {
    let mut units: Vec<u16> = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        let cont = |k: usize| b.get(i + k).copied().filter(|x| x & 0xc0 == 0x80);
        if c < 0x80 {
            units.push(u16::from(c));
            i += 1;
        } else if c & 0xe0 == 0xc0
            && let Some(c2) = cont(1)
        {
            units.push((u16::from(c & 0x1f) << 6) | u16::from(c2 & 0x3f));
            i += 2;
        } else if c & 0xf0 == 0xe0
            && let (Some(c2), Some(c3)) = (cont(1), cont(2))
        {
            units.push(
                (u16::from(c & 0x0f) << 12) | (u16::from(c2 & 0x3f) << 6) | u16::from(c3 & 0x3f),
            );
            i += 3;
        } else if c & 0xf8 == 0xf0
            && let (Some(c2), Some(c3), Some(c4)) = (cont(1), cont(2), cont(3))
        {
            // Plain UTF-8's four bytes (not what Java writes, but read kindly).
            let cp = (u32::from(c & 0x07) << 18)
                | (u32::from(c2 & 0x3f) << 12)
                | (u32::from(c3 & 0x3f) << 6)
                | u32::from(c4 & 0x3f);
            let mut buf = [0u16; 2];
            match char::from_u32(cp) {
                Some(ch) => units.extend_from_slice(ch.encode_utf16(&mut buf)),
                None => units.push(0xfffd),
            }
            i += 4;
        } else {
            units.push(0xfffd);
            i += 1;
        }
    }
    String::from_utf16_lossy(&units)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn every_kind() -> Tag {
        Tag::Compound(vec![
            (b"b".to_vec(), Tag::Byte(-3)),
            (b"s".to_vec(), Tag::Short(-300)),
            (b"i".to_vec(), Tag::Int(70_000)),
            (b"l".to_vec(), Tag::Long(1_795_704_729_288)),
            (b"f".to_vec(), Tag::Float(1.5)),
            (b"d".to_vec(), Tag::Double(-2.25)),
            (b"ba".to_vec(), Tag::ByteArray(vec![1, -1, 0])),
            (b"str".to_vec(), Tag::text("Zażółć §6gęślą 🎮\0koniec")),
            (b"empty".to_vec(), Tag::List(0, vec![])),
            (
                b"list".to_vec(),
                Tag::List(10, vec![Tag::Compound(vec![(b"x".to_vec(), Tag::Int(1))])]),
            ),
            (b"ia".to_vec(), Tag::IntArray(vec![1, -2, 3])),
            (b"la".to_vec(), Tag::LongArray(vec![i64::MIN, 0, i64::MAX])),
        ])
    }

    #[test]
    fn every_tag_type_survives_a_round_trip_byte_for_byte() {
        let root = every_kind();
        let bytes = write(b"", &root);
        let (name, back) = read(&bytes).unwrap();
        assert!(name.is_empty());
        assert_eq!(back, root);
        assert_eq!(write(b"", &back), bytes);
    }

    #[test]
    fn strings_are_java_modified_utf8() {
        let s = "a\0🎮ż";
        let enc = encode_mutf8(s);
        // NUL as C0 80, the emoji as two three-byte surrogates (Java's DataOutput).
        assert_eq!(&enc[..3], &[b'a', 0xc0, 0x80]);
        assert_eq!(&enc[3..9], &[0xed, 0xa0, 0xbc, 0xed, 0xbe, 0xae]);
        assert_eq!(decode_mutf8(&enc), s);
        // Plain UTF-8 reads too; broken bytes do not panic.
        assert_eq!(decode_mutf8("🎮".as_bytes()), "🎮");
        assert_eq!(decode_mutf8(&[0xff, b'x']), "\u{fffd}x");
    }

    #[test]
    fn damaged_files_are_refused_without_a_panic() {
        let bytes = write(b"", &every_kind());
        for cut in 0..bytes.len() {
            assert!(read(&bytes[..cut]).is_err(), "cut at {cut}");
        }
        // A list that claims more elements than there are bytes.
        let mut huge = vec![10, 0, 0, 9, 0, 1, b'l', 3];
        huge.extend_from_slice(&i32::MAX.to_be_bytes());
        assert!(read(&huge).is_err());
        // A list of end tags with elements.
        let mut ends = vec![10, 0, 0, 9, 0, 1, b'l', 0];
        ends.extend_from_slice(&5i32.to_be_bytes());
        assert!(read(&ends).is_err());
        // Too deep.
        let mut deep = vec![10, 0, 0];
        for _ in 0..600 {
            deep.extend_from_slice(&[10, 0, 1, b'x']);
        }
        assert!(read(&deep).is_err());
        assert!(
            read(&[8, 0, 0, 0, 0]).is_err(),
            "a root that is no compound"
        );
    }

    #[test]
    fn a_file_of_too_many_small_tags_is_refused_before_it_swells() {
        // A list of bytes: one byte per tag on disk, about 32 in memory.
        let n = MAX_TAGS + 1;
        let mut bomb = vec![10, 0, 0, 9, 0, 1, b'l', 1];
        bomb.extend_from_slice(&(n as i32).to_be_bytes());
        bomb.resize(bomb.len() + n, 7);
        bomb.push(0);
        assert_eq!(read(&bomb).unwrap_err(), "too many tags");
        // Just under the budget it reads.
        let n = MAX_TAGS - 2;
        let mut fine = vec![10, 0, 0, 9, 0, 1, b'l', 1];
        fine.extend_from_slice(&(n as i32).to_be_bytes());
        fine.resize(fine.len() + n, 7);
        fine.push(0);
        assert!(read(&fine).is_ok());
    }

    #[test]
    fn a_negative_list_length_reads_as_an_empty_list() {
        // Older game versions wrote -1 for some empty lists.
        let mut odd = vec![10, 0, 0, 9, 0, 1, b'l', 10];
        odd.extend_from_slice(&(-1i32).to_be_bytes());
        odd.push(0);
        let (_, root) = read(&odd).unwrap();
        assert_eq!(root.get("l"), Some(&Tag::List(10, Vec::new())));
    }

    #[test]
    fn set_replaces_in_place_and_adds_at_the_end() {
        let mut c = Tag::Compound(vec![
            (b"a".to_vec(), Tag::Int(1)),
            (b"b".to_vec(), Tag::Int(2)),
        ]);
        c.set("a", Tag::text("x"));
        c.set("c", Tag::Byte(1));
        let keys: Vec<_> = match &c {
            Tag::Compound(items) => items.iter().map(|(k, _)| k.clone()).collect(),
            _ => unreachable!(),
        };
        assert_eq!(keys, [b"a".to_vec(), b"b".to_vec(), b"c".to_vec()]);
        assert_eq!(c.get("a").and_then(Tag::as_str).as_deref(), Some("x"));
        assert_eq!(c.get("b").and_then(Tag::as_i64), Some(2));
    }
}
