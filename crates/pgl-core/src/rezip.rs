//! Re-deflating a zip's entries with classic zlib, every other byte kept.
//!
//! Forge's install profiles give the sha1 of jars its processors wrote with the JVM's `java.util.zip`, which deflates
//! through the system's libz. On a system whose libz is zlib-ng (Fedora 40 on, Bazzite, Nobara) the same entries
//! deflate to other bytes: the same names, CRC-32s, sizes, times, flags, extras and comments, other compressed data
//! and so other compressed sizes and offsets. [`redeflate`] rebuilds such a jar as classic zlib would have written it:
//! each deflated entry is inflated, its CRC-32 and size checked against the recorded ones, and deflated again with the
//! classic zlib compiled into this program (libz-sys's bundled source, raw deflate, window 15, memory level 8, the
//! default strategy: `java.util.zip.Deflater`'s settings); stored entries are copied as they are. Only the fields that
//! follow from the new data change: each entry's compressed size (local header where it is given there, data
//! descriptor, central directory), each local header's offset in the central directory, and the central directory's
//! offset in its end record. The caller checks the result against the profile's sha1; this module promises bytes as
//! classic zlib makes them, not that the reference used the same level.
//!
//! What the rebuild does not handle comes back as an error (the caller then keeps the file as it is): zip64, an
//! encrypted entry, a method other than stored or deflated, a multi-disk archive, bytes before, between or after the
//! entries that belong to none, or any header that disagrees with the central directory.

use flate2::{Compress, Compression, Decompress, FlushCompress, FlushDecompress, Status};

const LOCAL: u32 = 0x0403_4b50;
const CENTRAL: u32 = 0x0201_4b50;
const END: u32 = 0x0605_4b50;
const DESCRIPTOR: u32 = 0x0807_4b50;
const ZIP64_LOCATOR: u32 = 0x0706_4b50;

/// Why a zip could not be rebuilt.
pub type Why = String;

fn u16_at(b: &[u8], i: usize) -> Result<u16, Why> {
    b.get(i..i + 2)
        .map(|s| u16::from_le_bytes([s[0], s[1]]))
        .ok_or_else(|| format!("truncated at byte {i}"))
}

fn u32_at(b: &[u8], i: usize) -> Result<u32, Why> {
    b.get(i..i + 4)
        .map(|s| u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
        .ok_or_else(|| format!("truncated at byte {i}"))
}

fn put_u32(b: &mut [u8], i: usize, v: u32) {
    b[i..i + 4].copy_from_slice(&v.to_le_bytes());
}

/// One entry as the central directory gives it.
struct Entry {
    /// Where its central directory record starts in the file.
    central: usize,
    flags: u16,
    method: u16,
    crc: u32,
    csize: u32,
    usize: u32,
    name: Vec<u8>,
    local: usize,
}

/// The zip `src` with every deflated entry deflated again by classic zlib at `level` (0-9), every other byte as it
/// was (module doc). An error names why the archive is outside what the rebuild handles; nothing is changed then.
pub fn redeflate(src: &[u8], level: u32) -> Result<Vec<u8>, Why> {
    let end = find_end(src)?;
    if u16_at(src, end + 4)? != 0 || u16_at(src, end + 6)? != 0 {
        return Err("a multi-disk archive".into());
    }
    let on_disk = u16_at(src, end + 8)?;
    let count = u16_at(src, end + 10)?;
    let cd_size = u32_at(src, end + 12)?;
    let cd_off = u32_at(src, end + 16)?;
    if count == 0xFFFF || cd_size == 0xFFFF_FFFF || cd_off == 0xFFFF_FFFF || on_disk != count {
        return Err("zip64 or a split archive".into());
    }
    if end >= 20 && u32_at(src, end - 20)? == ZIP64_LOCATOR {
        return Err("zip64".into());
    }
    let (cd_off, cd_size) = (cd_off as usize, cd_size as usize);
    if cd_off + cd_size != end {
        return Err("bytes between the central directory and its end record".into());
    }
    let mut entries = central_entries(src, cd_off, end, count.into())?;
    entries.sort_by_key(|e| e.local);

    let mut out = Vec::with_capacity(src.len());
    let mut new_local = vec![0u32; entries.len()];
    let mut new_csize = vec![0u32; entries.len()];
    let mut at = 0usize;
    for (k, e) in entries.iter().enumerate() {
        if e.local != at {
            return Err(format!(
                "{}: bytes that belong to no entry before it",
                String::from_utf8_lossy(&e.name)
            ));
        }
        let (rec, next) = rebuild_entry(src, e, level)?;
        new_local[k] = u32::try_from(out.len())
            .ok()
            .filter(|&o| o != 0xFFFF_FFFF)
            .ok_or("the rebuilt archive needs zip64")?;
        new_csize[k] = rec.1;
        out.extend_from_slice(&rec.0);
        at = next;
    }
    if at != cd_off {
        return Err("bytes between the last entry and the central directory".into());
    }

    let new_cd_off = u32::try_from(out.len())
        .ok()
        .filter(|&o| o != 0xFFFF_FFFF)
        .ok_or("the rebuilt archive needs zip64")?;
    let cd_start = out.len();
    out.extend_from_slice(&src[cd_off..]);
    for (k, e) in entries.iter().enumerate() {
        let c = cd_start + (e.central - cd_off);
        put_u32(&mut out, c + 20, new_csize[k]);
        put_u32(&mut out, c + 42, new_local[k]);
    }
    put_u32(&mut out, cd_start + (end - cd_off) + 16, new_cd_off);
    Ok(out)
}

/// The end of central directory record: the last signature whose comment reaches exactly to the end of the file.
fn find_end(src: &[u8]) -> Result<usize, Why> {
    let lowest = src.len().saturating_sub(22 + 0xFFFF);
    (lowest..=src.len().saturating_sub(22))
        .rev()
        .find(|&i| {
            u32_at(src, i).ok() == Some(END)
                && u16_at(src, i + 20).is_ok_and(|c| i + 22 + c as usize == src.len())
        })
        .ok_or_else(|| "no end of central directory".into())
}

fn central_entries(src: &[u8], from: usize, to: usize, count: usize) -> Result<Vec<Entry>, Why> {
    let mut out = Vec::with_capacity(count);
    let mut c = from;
    while c < to {
        if u32_at(src, c)? != CENTRAL {
            return Err(format!("no central directory record at byte {c}"));
        }
        let n = u16_at(src, c + 28)? as usize;
        let x = u16_at(src, c + 30)? as usize;
        let m = u16_at(src, c + 32)? as usize;
        if u16_at(src, c + 34)? != 0 {
            return Err("a multi-disk archive".into());
        }
        let e = Entry {
            central: c,
            flags: u16_at(src, c + 8)?,
            method: u16_at(src, c + 10)?,
            crc: u32_at(src, c + 16)?,
            csize: u32_at(src, c + 20)?,
            usize: u32_at(src, c + 24)?,
            name: src
                .get(c + 46..c + 46 + n)
                .ok_or("a truncated central directory")?
                .to_vec(),
            local: u32_at(src, c + 42)? as usize,
        };
        let name = String::from_utf8_lossy(&e.name);
        if e.csize == 0xFFFF_FFFF || e.usize == 0xFFFF_FFFF || e.local == 0xFFFF_FFFF {
            return Err(format!("{name}: zip64"));
        }
        if e.flags & 1 != 0 {
            return Err(format!("{name}: encrypted"));
        }
        if e.method != 0 && e.method != 8 {
            return Err(format!("{name}: compression method {}", e.method));
        }
        out.push(e);
        c += 46 + n + x + m;
    }
    if c != to || out.len() != count {
        return Err(format!(
            "the central directory holds {} records where its end record says {count}",
            out.len()
        ));
    }
    Ok(out)
}

/// One entry's local record (header, data, data descriptor) rebuilt, with its new compressed size, and where the
/// next record starts in `src`.
fn rebuild_entry(src: &[u8], e: &Entry, level: u32) -> Result<((Vec<u8>, u32), usize), Why> {
    let name = String::from_utf8_lossy(&e.name);
    let l = e.local;
    if u32_at(src, l)? != LOCAL {
        return Err(format!("{name}: no local header"));
    }
    let flags = u16_at(src, l + 6)?;
    let method = u16_at(src, l + 8)?;
    let n = u16_at(src, l + 26)? as usize;
    let x = u16_at(src, l + 28)? as usize;
    if flags != e.flags || method != e.method || src.get(l + 30..l + 30 + n) != Some(&e.name[..]) {
        return Err(format!(
            "{name}: its local header and central record disagree"
        ));
    }
    let local_csize = u32_at(src, l + 18)?;
    let described = flags & 8 != 0;
    // Java writes 0 for the crc and sizes of a described entry; a writer that fills them in has to agree.
    if !(described && local_csize == 0) && local_csize != e.csize {
        return Err(format!("{name}: its local and central sizes disagree"));
    }
    let data_at = l + 30 + n + x;
    let data_end = data_at + e.csize as usize;
    let data = src
        .get(data_at..data_end)
        .ok_or_else(|| format!("{name}: truncated data"))?;

    // The data descriptor: crc, compressed and uncompressed size, with or without its signature.
    let mut desc_len = 0;
    if described {
        let sig = u32_at(src, data_end)? == DESCRIPTOR
            && u32_at(src, data_end + 4)? == e.crc
            && u32_at(src, data_end + 8)? == e.csize
            && u32_at(src, data_end + 12)? == e.usize;
        let bare = u32_at(src, data_end).ok() == Some(e.crc)
            && u32_at(src, data_end + 4).ok() == Some(e.csize)
            && u32_at(src, data_end + 8).ok() == Some(e.usize);
        desc_len = if sig {
            16
        } else if bare {
            12
        } else {
            return Err(format!(
                "{name}: its data descriptor is not its central record"
            ));
        };
    }
    let next = data_end + desc_len;

    let new_data = if e.method == 8 {
        let plain = inflate(data, e.usize as usize).map_err(|w| format!("{name}: {w}"))?;
        if crc32fast::hash(&plain) != e.crc {
            return Err(format!("{name}: its content is not its CRC-32"));
        }
        deflate(&plain, level).map_err(|w| format!("{name}: {w}"))?
    } else {
        data.to_vec()
    };
    let csize = u32::try_from(new_data.len())
        .ok()
        .filter(|&s| s != 0xFFFF_FFFF)
        .ok_or_else(|| format!("{name}: needs zip64 after deflating"))?;

    let mut rec = Vec::with_capacity(30 + n + x + new_data.len() + desc_len);
    rec.extend_from_slice(&src[l..data_at]);
    if local_csize != 0 || !described {
        put_u32(&mut rec, 18, csize);
    }
    rec.extend_from_slice(&new_data);
    if described {
        let d = rec.len();
        rec.extend_from_slice(&src[data_end..next]);
        let size_at = d + if desc_len == 16 { 8 } else { 4 };
        put_u32(&mut rec, size_at, csize);
    }
    Ok(((rec, csize), next))
}

/// A raw deflate stream inflated in full; it must end exactly at the end of `data` and give `size` bytes.
fn inflate(data: &[u8], size: usize) -> Result<Vec<u8>, Why> {
    let mut d = Decompress::new(false);
    let mut out = Vec::with_capacity(size + 1);
    loop {
        if out.len() == out.capacity() {
            out.reserve(64 << 10);
        }
        let read = d.total_in() as usize;
        let st = d
            .decompress_vec(&data[read..], &mut out, FlushDecompress::Finish)
            .map_err(|e| format!("not a deflate stream ({e})"))?;
        match st {
            Status::StreamEnd => break,
            Status::Ok => {}
            Status::BufError if out.len() < out.capacity() => {
                return Err("a truncated deflate stream".into());
            }
            Status::BufError => {}
        }
        if out.len() > size {
            return Err("more data than its recorded size".into());
        }
    }
    if d.total_in() as usize != data.len() || out.len() != size {
        return Err("its deflate stream is not its recorded sizes".into());
    }
    Ok(out)
}

/// `plain` deflated raw by classic zlib at `level`, as `java.util.zip.Deflater` asks for it.
fn deflate(plain: &[u8], level: u32) -> Result<Vec<u8>, Why> {
    let mut c = Compress::new(Compression::new(level), false);
    let mut out = Vec::with_capacity(plain.len() / 2 + 64);
    loop {
        if out.len() == out.capacity() {
            out.reserve(64 << 10);
        }
        let read = c.total_in() as usize;
        match c
            .compress_vec(&plain[read..], &mut out, FlushCompress::Finish)
            .map_err(|e| format!("deflate failed ({e})"))?
        {
            Status::StreamEnd => return Ok(out),
            Status::Ok | Status::BufError => {}
        }
    }
}

#[cfg(test)]
mod tests;
