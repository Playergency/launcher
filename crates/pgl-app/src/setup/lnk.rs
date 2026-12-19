//! The AppUserModelID in a shortcut file (MS-SHLLINK + MS-PROPSTORE). Windows' own `IShellLink` writes the shortcut
//! (`sys::shortcut`); its property store would take the ID, but winsafe's `PropVariant` has no `VT_LPWSTR`, and our
//! code has no `unsafe`. So the saved file gets a PropertyStoreDataBlock with `System.AppUserModel.ID` here, in plain
//! bytes, before its terminal block. Pure functions: tested on every system, read back by the Windows test machine check.

/// `System.AppUserModel.ID`: format id {9F4C2855-9F79-4B39-A8D0-E1D42DE1D5F3}, property 5.
const AUMID_FMTID: [u8; 16] = guid(
    0x9F4C_2855,
    0x9F79,
    0x4B39,
    [0xA8, 0xD0, 0xE1, 0xD4, 0x2D, 0xE1, 0xD5, 0xF3],
);
const AUMID_PID: u32 = 5;
const PROPERTY_STORE_SIG: u32 = 0xA000_0009;
const SPS_VERSION: u32 = 0x5350_5331; // "1SPS"
const VT_LPWSTR: u16 = 0x001F;
const HEADER_SIZE: usize = 0x4C;

const HAS_ID_LIST: u32 = 0x1;
const HAS_LINK_INFO: u32 = 0x2;
const IS_UNICODE: u32 = 0x80;
/// NAME, RELATIVE_PATH, WORKING_DIR, ARGUMENTS, ICON_LOCATION, in the order they are stored.
const STRING_FLAGS: [u32; 5] = [0x4, 0x8, 0x10, 0x20, 0x40];

const fn guid(d1: u32, d2: u16, d3: u16, d4: [u8; 8]) -> [u8; 16] {
    let a = d1.to_le_bytes();
    let b = d2.to_le_bytes();
    let c = d3.to_le_bytes();
    [
        a[0], a[1], a[2], a[3], b[0], b[1], c[0], c[1], d4[0], d4[1], d4[2], d4[3], d4[4], d4[5],
        d4[6], d4[7],
    ]
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LnkError {
    Short(usize),
    NotALink,
}

impl std::fmt::Display for LnkError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            LnkError::Short(at) => write!(f, "the shortcut ends early (at byte {at})"),
            LnkError::NotALink => write!(f, "not a shortcut file"),
        }
    }
}

fn u16_at(b: &[u8], at: usize) -> Result<u16, LnkError> {
    b.get(at..at + 2)
        .map(|s| u16::from_le_bytes([s[0], s[1]]))
        .ok_or(LnkError::Short(at))
}

fn u32_at(b: &[u8], at: usize) -> Result<u32, LnkError> {
    b.get(at..at + 4)
        .map(|s| u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
        .ok_or(LnkError::Short(at))
}

/// Where the ExtraData section starts.
fn extra_start(b: &[u8]) -> Result<usize, LnkError> {
    if u32_at(b, 0)? as usize != HEADER_SIZE || b.len() < HEADER_SIZE {
        return Err(LnkError::NotALink);
    }
    let flags = u32_at(b, 20)?;
    let mut at = HEADER_SIZE;
    if flags & HAS_ID_LIST != 0 {
        at += 2 + usize::from(u16_at(b, at)?);
    }
    if flags & HAS_LINK_INFO != 0 {
        at += u32_at(b, at)? as usize;
    }
    let unit = if flags & IS_UNICODE != 0 { 2 } else { 1 };
    for f in STRING_FLAGS {
        if flags & f != 0 {
            at += 2 + usize::from(u16_at(b, at)?) * unit;
        }
    }
    if at > b.len() {
        return Err(LnkError::Short(at));
    }
    Ok(at)
}

/// An ExtraData block: (start, size, signature).
type Block = (usize, usize, u32);

/// The ExtraData blocks, and where the terminal block starts.
fn blocks(b: &[u8]) -> Result<(Vec<Block>, usize), LnkError> {
    let mut at = extra_start(b)?;
    let mut out = Vec::new();
    loop {
        // A file that ends without its terminal block is read as if it had one.
        if at + 4 > b.len() {
            return Ok((out, at));
        }
        let size = u32_at(b, at)? as usize;
        if size < 4 {
            return Ok((out, at));
        }
        if at + size > b.len() || size < 8 {
            return Err(LnkError::Short(at));
        }
        out.push((at, size, u32_at(b, at + 4)?));
        at += size;
    }
}

/// One serialized property storage holding only `System.AppUserModel.ID = id`.
fn aumid_storage(id: &str) -> Vec<u8> {
    let mut chars: Vec<u8> = id
        .encode_utf16()
        .chain([0])
        .flat_map(u16::to_le_bytes)
        .collect();
    let count = (chars.len() / 2) as u32;
    while !chars.len().is_multiple_of(4) {
        chars.push(0);
    }
    let mut typed = Vec::new();
    typed.extend(VT_LPWSTR.to_le_bytes());
    typed.extend(0u16.to_le_bytes());
    typed.extend(count.to_le_bytes());
    typed.extend(chars);
    let mut value = Vec::new();
    let value_size = (4 + 4 + 1 + typed.len()) as u32;
    value.extend(value_size.to_le_bytes());
    value.extend(AUMID_PID.to_le_bytes());
    value.push(0);
    value.extend(typed);
    let mut storage = Vec::new();
    let storage_size = (4 + 4 + 16 + value.len() + 4) as u32;
    storage.extend(storage_size.to_le_bytes());
    storage.extend(SPS_VERSION.to_le_bytes());
    storage.extend(AUMID_FMTID);
    storage.extend(value);
    storage.extend(0u32.to_le_bytes());
    storage
}

/// The storages of a PropertyStoreDataBlock's store: (start, size, format id), relative to the store.
fn storages(store: &[u8]) -> Result<Vec<(usize, usize, [u8; 16])>, LnkError> {
    let mut at = 0;
    let mut out = Vec::new();
    loop {
        let size = u32_at(store, at)? as usize;
        if size == 0 {
            return Ok(out);
        }
        if size < 24 || at + size > store.len() {
            return Err(LnkError::Short(at));
        }
        let mut fmt = [0u8; 16];
        fmt.copy_from_slice(&store[at + 8..at + 24]);
        out.push((at, size, fmt));
        at += size;
    }
}

/// The shortcut with `System.AppUserModel.ID` set to `id`: a property store block of its own is added before the
/// terminal block, or, when the file has one, our storage replaces any AppUserModel storage in it.
pub fn with_app_id(lnk: &[u8], id: &str) -> Result<Vec<u8>, LnkError> {
    let (list, end) = blocks(lnk)?;
    let ours = aumid_storage(id);
    let mut out = Vec::with_capacity(lnk.len() + ours.len() + 16);
    match list.iter().find(|(_, _, sig)| *sig == PROPERTY_STORE_SIG) {
        Some(&(start, size, _)) => {
            let store = &lnk[start + 8..start + size];
            let mut kept = Vec::new();
            for (at, len, fmt) in storages(store)? {
                if fmt != AUMID_FMTID {
                    kept.extend_from_slice(&store[at..at + len]);
                }
            }
            let mut block = Vec::new();
            let block_size = (8 + ours.len() + kept.len() + 4) as u32;
            block.extend(block_size.to_le_bytes());
            block.extend(PROPERTY_STORE_SIG.to_le_bytes());
            block.extend(&ours);
            block.extend(kept);
            block.extend(0u32.to_le_bytes());
            out.extend_from_slice(&lnk[..start]);
            out.extend(block);
            out.extend_from_slice(&lnk[start + size..]);
        }
        None => {
            out.extend_from_slice(&lnk[..end]);
            let block_size = (8 + ours.len() + 4) as u32;
            out.extend(block_size.to_le_bytes());
            out.extend(PROPERTY_STORE_SIG.to_le_bytes());
            out.extend(&ours);
            out.extend(0u32.to_le_bytes());
            out.extend(0u32.to_le_bytes()); // the terminal block
        }
    }
    Ok(out)
}

/// The AppUserModelID a shortcut carries, if any (the check reads it back).
pub fn app_id(lnk: &[u8]) -> Option<String> {
    let (list, _) = blocks(lnk).ok()?;
    let &(start, size, _) = list.iter().find(|(_, _, sig)| *sig == PROPERTY_STORE_SIG)?;
    let store = &lnk[start + 8..start + size];
    for (at, len, fmt) in storages(store).ok()? {
        if fmt != AUMID_FMTID {
            continue;
        }
        let s = &store[at..at + len];
        let mut v = 24;
        loop {
            let vsize = u32_at(s, v).ok()? as usize;
            if vsize == 0 {
                break;
            }
            let pid = u32_at(s, v + 4).ok()?;
            let ty = u16_at(s, v + 9).ok()?;
            if pid == AUMID_PID && ty == VT_LPWSTR {
                let count = u32_at(s, v + 13).ok()? as usize;
                let units: Vec<u16> = (0..count.saturating_sub(1))
                    .map(|i| u16_at(s, v + 17 + 2 * i))
                    .collect::<Result<_, _>>()
                    .ok()?;
                return String::from_utf16(&units).ok();
            }
            v += vsize;
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A minimal shortcut as IShellLink saves one: header, an ID list, a working dir and an icon location (Unicode),
    /// one ExtraData block (a SpecialFolderDataBlock-sized stand-in), the terminal block.
    fn sample(with_store: Option<Vec<u8>>) -> Vec<u8> {
        let flags = HAS_ID_LIST | IS_UNICODE | 0x10 | 0x40;
        let mut b = vec![0u8; HEADER_SIZE];
        b[0..4].copy_from_slice(&(HEADER_SIZE as u32).to_le_bytes());
        b[20..24].copy_from_slice(&flags.to_le_bytes());
        b.extend(6u16.to_le_bytes());
        b.extend([1, 2, 3, 4, 0, 0]);
        for s in [r"C:\P", r"C:\P\x.exe"] {
            let u: Vec<u16> = s.encode_utf16().collect();
            b.extend((u.len() as u16).to_le_bytes());
            b.extend(u.iter().flat_map(|c| c.to_le_bytes()));
        }
        b.extend(16u32.to_le_bytes());
        b.extend(0xA000_0005u32.to_le_bytes());
        b.extend([9u8; 8]);
        if let Some(store) = with_store {
            b.extend(((8 + store.len()) as u32).to_le_bytes());
            b.extend(PROPERTY_STORE_SIG.to_le_bytes());
            b.extend(store);
        }
        b.extend(0u32.to_le_bytes());
        b
    }

    #[test]
    fn the_id_is_added_and_read_back() {
        let lnk = sample(None);
        assert_eq!(app_id(&lnk), None);
        let out = with_app_id(&lnk, "bwitek.dev.PlayergencyLauncher").unwrap();
        assert_eq!(
            app_id(&out).as_deref(),
            Some("bwitek.dev.PlayergencyLauncher")
        );
        // Everything before the ExtraData's end is as it was, and the file still ends with a terminal block.
        let (list, _) = blocks(&out).unwrap();
        assert_eq!(list.len(), 2);
        assert_eq!(&out[out.len() - 4..], &[0, 0, 0, 0]);
        assert_eq!(&out[..lnk.len() - 4], &lnk[..lnk.len() - 4]);
        // Setting it again replaces it instead of adding a second one.
        let again = with_app_id(&out, "Other.Id").unwrap();
        assert_eq!(app_id(&again).as_deref(), Some("Other.Id"));
        assert_eq!(blocks(&again).unwrap().0.len(), 2);
    }

    #[test]
    fn another_storage_in_the_block_is_kept() {
        // A storage of another format id (System.Link.TargetParsingPath's, say), empty but well formed.
        let mut other = Vec::new();
        other.extend(28u32.to_le_bytes());
        other.extend(SPS_VERSION.to_le_bytes());
        other.extend([7u8; 16]);
        other.extend(0u32.to_le_bytes());
        let mut store = other.clone();
        store.extend(0u32.to_le_bytes());
        let lnk = sample(Some(store));
        let out = with_app_id(&lnk, "A.B").unwrap();
        assert_eq!(app_id(&out).as_deref(), Some("A.B"));
        let (list, _) = blocks(&out).unwrap();
        let &(start, size, _) = list.iter().find(|b| b.2 == PROPERTY_STORE_SIG).unwrap();
        let st = storages(&out[start + 8..start + size]).unwrap();
        assert_eq!(st.len(), 2);
        assert_eq!(st[1].2, [7u8; 16]);
    }

    #[test]
    fn a_file_that_is_no_shortcut_is_refused() {
        assert_eq!(with_app_id(b"MZ\x90\x00", "x"), Err(LnkError::NotALink));
        assert_eq!(with_app_id(b"MZ", "x"), Err(LnkError::Short(0)));
        let mut bad = sample(None);
        bad[0] = 0x10;
        assert_eq!(with_app_id(&bad, "x"), Err(LnkError::NotALink));
    }

    #[test]
    fn odd_lengths_are_padded_to_four() {
        // "A" + NUL = 4 bytes of characters; "AB" + NUL = 6, padded to 8: the storage grows by 4.
        let (a, ab) = (aumid_storage("A"), aumid_storage("AB"));
        assert_eq!(ab.len() - a.len(), 4);
        for s in [a, ab] {
            assert_eq!(u32_at(&s, 0).unwrap() as usize, s.len());
        }
    }
}
