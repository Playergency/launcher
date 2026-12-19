use super::*;

/// Deterministic bytes with repeats (deflate has something to find), the same generator as the golden vectors below
/// were computed from with classic zlib 1.4 (Python's `zlib.compressobj(level, DEFLATED, -15, 8)`).
fn sample(n: usize) -> Vec<u8> {
    let words: [&[u8]; 8] = [
        b"minecraft",
        b"forge",
        b"class",
        b"net/minecraft/client/",
        b"Lnet/minecraft;",
        b"\x00\x01",
        b"deflate",
        b"zlib",
    ];
    let mut out = Vec::with_capacity(n + 32);
    let mut x: u32 = 12345;
    while out.len() < n {
        x = x.wrapping_mul(1_103_515_245).wrapping_add(12345);
        if (x >> 16).is_multiple_of(4) {
            out.push((x >> 8) as u8);
        } else {
            out.extend_from_slice(words[((x >> 20) % 8) as usize]);
        }
    }
    out.truncate(n);
    out
}

fn sha1(b: &[u8]) -> String {
    use sha1::{Digest, Sha1};
    hex::encode(Sha1::digest(b))
}

#[test]
fn deflates_as_classic_zlib_does() {
    let d = sample(200_000);
    assert_eq!(sha1(&d), "f2cbe4949387cad0529d1618584d968d0f91c3f2");
    for (level, len, want) in [
        (6, 32461, "5ff84824b33fbb1ecb32d236b8cfa2e43522d755"),
        (9, 30888, "5daffd5a20fb29ae07cc3fcf539ae2b245c915af"),
        (1, 39948, "72c5af3047550e676e6972609aaf59cdc7fd9fd2"),
    ] {
        let o = deflate(&d, level).unwrap();
        assert_eq!((o.len(), sha1(&o).as_str()), (len, want), "level {level}");
        assert_eq!(inflate(&o, d.len()).unwrap(), d);
    }
}

/// How an entry's data is laid out, as the writers we meet do it.
#[derive(Clone, Copy)]
enum Layout {
    /// `java.util.zip.ZipOutputStream`: flag 8, zeros in the local header, a descriptor with its signature.
    Java,
    /// A descriptor without its signature.
    BareDescriptor,
    /// Sizes in the local header, no descriptor.
    Sized,
}

struct Item<'a> {
    name: &'a str,
    data: Vec<u8>,
    deflated: bool,
    extra: &'a [u8],
    comment: &'a [u8],
}

/// A zip written by hand, its deflated entries compressed by `squeeze`.
fn zip_of(items: &[Item], layout: Layout, squeeze: &dyn Fn(&[u8]) -> Vec<u8>) -> Vec<u8> {
    let mut out = Vec::new();
    let mut central = Vec::new();
    for (i, it) in items.iter().enumerate() {
        let crc = crc32fast::hash(&it.data);
        let body = if it.deflated {
            squeeze(&it.data)
        } else {
            it.data.clone()
        };
        let method: u16 = if it.deflated { 8 } else { 0 };
        let flags: u16 = 0x800
            | match layout {
                Layout::Sized => 0,
                _ => 8,
            };
        let time = 0x6000u16 + i as u16;
        let date = 0x5a8cu16;
        let at = out.len() as u32;
        let sizes_here = matches!(layout, Layout::Sized);
        out.extend_from_slice(&LOCAL.to_le_bytes());
        out.extend_from_slice(&20u16.to_le_bytes());
        out.extend_from_slice(&flags.to_le_bytes());
        out.extend_from_slice(&method.to_le_bytes());
        out.extend_from_slice(&time.to_le_bytes());
        out.extend_from_slice(&date.to_le_bytes());
        for v in [crc, body.len() as u32, it.data.len() as u32] {
            out.extend_from_slice(&(if sizes_here { v } else { 0 }).to_le_bytes());
        }
        out.extend_from_slice(&(it.name.len() as u16).to_le_bytes());
        out.extend_from_slice(&(it.extra.len() as u16).to_le_bytes());
        out.extend_from_slice(it.name.as_bytes());
        out.extend_from_slice(it.extra);
        out.extend_from_slice(&body);
        match layout {
            Layout::Java => out.extend_from_slice(&DESCRIPTOR.to_le_bytes()),
            Layout::BareDescriptor | Layout::Sized => {}
        }
        if !sizes_here {
            for v in [crc, body.len() as u32, it.data.len() as u32] {
                out.extend_from_slice(&v.to_le_bytes());
            }
        }
        central.extend_from_slice(&CENTRAL.to_le_bytes());
        central.extend_from_slice(&20u16.to_le_bytes());
        central.extend_from_slice(&20u16.to_le_bytes());
        central.extend_from_slice(&flags.to_le_bytes());
        central.extend_from_slice(&method.to_le_bytes());
        central.extend_from_slice(&time.to_le_bytes());
        central.extend_from_slice(&date.to_le_bytes());
        for v in [crc, body.len() as u32, it.data.len() as u32] {
            central.extend_from_slice(&v.to_le_bytes());
        }
        central.extend_from_slice(&(it.name.len() as u16).to_le_bytes());
        central.extend_from_slice(&(it.extra.len() as u16).to_le_bytes());
        central.extend_from_slice(&(it.comment.len() as u16).to_le_bytes());
        central.extend_from_slice(&[0, 0, 0, 0, 0, 0, 0, 0]);
        central.extend_from_slice(&at.to_le_bytes());
        central.extend_from_slice(it.name.as_bytes());
        central.extend_from_slice(it.extra);
        central.extend_from_slice(it.comment);
    }
    let cd_off = out.len() as u32;
    out.extend_from_slice(&central);
    out.extend_from_slice(&END.to_le_bytes());
    out.extend_from_slice(&[0, 0, 0, 0]);
    out.extend_from_slice(&(items.len() as u16).to_le_bytes());
    out.extend_from_slice(&(items.len() as u16).to_le_bytes());
    out.extend_from_slice(&(central.len() as u32).to_le_bytes());
    out.extend_from_slice(&cd_off.to_le_bytes());
    let comment = b"a jar comment";
    out.extend_from_slice(&(comment.len() as u16).to_le_bytes());
    out.extend_from_slice(comment);
    out
}

fn items() -> Vec<Item<'static>> {
    vec![
        Item {
            name: "META-INF/",
            data: Vec::new(),
            deflated: false,
            extra: &[0xfe, 0xca, 0, 0],
            comment: b"",
        },
        Item {
            name: "META-INF/MANIFEST.MF",
            data: b"Manifest-Version: 1.0\r\n\r\n".to_vec(),
            deflated: true,
            extra: b"",
            comment: b"",
        },
        Item {
            name: "net/minecraft/client/Main.class",
            data: sample(150_000),
            deflated: true,
            extra: &[0x55, 0x54, 5, 0, 1, 1, 2, 3, 4],
            comment: b"kept",
        },
        Item {
            name: "empty.txt",
            data: Vec::new(),
            deflated: true,
            extra: b"",
            comment: b"",
        },
        Item {
            name: "stored.bin",
            data: sample(3000),
            deflated: false,
            extra: b"",
            comment: b"",
        },
        Item {
            name: "pack.png",
            data: sample(70_000).iter().map(|b| b.wrapping_mul(31)).collect(),
            deflated: true,
            extra: b"",
            comment: b"",
        },
    ]
}

fn classic(level: u32) -> impl Fn(&[u8]) -> Vec<u8> {
    move |d| deflate(d, level).unwrap()
}

/// Another deflater (miniz_oxide, not zlib): at the same level its bytes differ, as zlib-ng's do.
fn other(level: u8) -> impl Fn(&[u8]) -> Vec<u8> {
    move |d| miniz_oxide::deflate::compress_to_vec(d, level)
}

#[test]
fn restores_the_classic_bytes_of_a_jar_another_deflater_wrote() {
    for layout in [Layout::Java, Layout::BareDescriptor, Layout::Sized] {
        let want = zip_of(&items(), layout, &classic(6));
        for (made, how) in [
            (zip_of(&items(), layout, &other(6)), "miniz 6"),
            (zip_of(&items(), layout, &other(1)), "miniz 1"),
            (zip_of(&items(), layout, &classic(9)), "zlib 9"),
        ] {
            assert_ne!(made, want, "{how}: the fixture must differ");
            let got = redeflate(&made, 6).unwrap();
            assert_eq!(sha1(&got), sha1(&want), "{how}");
            assert_eq!(got, want, "{how}");
        }
        // A jar already as classic zlib writes it comes back unchanged.
        assert_eq!(redeflate(&want, 6).unwrap(), want);
    }
}

#[test]
fn the_rebuilt_jar_reads_back_entry_for_entry() {
    let made = zip_of(&items(), Layout::Java, &other(3));
    let got = redeflate(&made, 6).unwrap();
    let dir = tempfile_dir();
    let (a, b) = (dir.join("a.jar"), dir.join("b.jar"));
    std::fs::write(&a, &made).unwrap();
    std::fs::write(&b, &got).unwrap();
    let ca = crate::neoforge::zip_content(&a).unwrap();
    assert_eq!(ca.len(), items().len());
    assert_eq!(ca, crate::neoforge::zip_content(&b).unwrap());
    std::fs::remove_dir_all(dir).unwrap();
}

fn tempfile_dir() -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!(
        "pgl-rezip-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// Offsets of the first entry's fields in a [`Layout::Java`] zip of [`items`].
fn first_central(z: &[u8]) -> usize {
    let end = find_end(z).unwrap();
    u32_at(z, end + 16).unwrap() as usize
}

#[test]
fn refuses_what_it_does_not_handle() {
    let good = zip_of(&items(), Layout::Java, &other(6));
    let err = |z: &[u8]| redeflate(z, 6).unwrap_err();

    assert!(err(b"not a zip at all").contains("no end of central"));

    // An encrypted entry.
    let mut z = good.clone();
    let c = first_central(&z);
    z[c + 8] |= 1;
    assert!(err(&z).contains("encrypted"), "{}", err(&z));

    // Another method (bzip2) in both headers.
    let mut z = good.clone();
    z[c + 10] = 12;
    assert!(err(&z).contains("method 12"), "{}", err(&z));

    // The local header disagrees with the central record.
    let mut z = good.clone();
    z[8] = 8;
    assert!(err(&z).contains("disagree"), "{}", err(&z));

    // A deflated entry whose content is not its CRC-32.
    let mut z = good.clone();
    let c2 = c + 46 + "META-INF/".len() + 4;
    z[c2 + 16] ^= 0xff;
    assert!(!err(&z).is_empty());

    // Bytes before the first entry (a self-extracting stub).
    let mut z = vec![0u8; 7];
    z.extend_from_slice(&good);
    assert!(!err(&z).is_empty());

    // A zip64 end: the classic count full.
    let mut z = good.clone();
    let end = find_end(&z).unwrap();
    z[end + 8..end + 12].copy_from_slice(&[0xff, 0xff, 0xff, 0xff]);
    assert!(err(&z).contains("zip64"), "{}", err(&z));

    // A truncated deflate stream.
    let small = zip_of(
        &[Item {
            name: "a",
            data: sample(5000),
            deflated: true,
            extra: b"",
            comment: b"",
        }],
        Layout::Sized,
        &|d| {
            let mut v = other(6)(d);
            v.truncate(v.len() / 2);
            v
        },
    );
    assert!(!err(&small).is_empty());
}

/// The real proof on Forge's jars: a processor output written on a zlib-ng system, rebuilt here, gives the sha1 the
/// install profile names. `PGL_REZIP_JAR=<jar> PGL_REZIP_SHA1=<the profile's sha1> cargo test -p pgl-core
/// rezip::tests::real_jar -- --ignored`.
#[test]
#[ignore = "needs PGL_REZIP_JAR and PGL_REZIP_SHA1"]
fn real_jar() {
    let jar = std::env::var("PGL_REZIP_JAR").expect("PGL_REZIP_JAR");
    let want = std::env::var("PGL_REZIP_SHA1").expect("PGL_REZIP_SHA1");
    let src = std::fs::read(&jar).unwrap();
    let t = std::time::Instant::now();
    let got = redeflate(&src, 6).unwrap();
    eprintln!(
        "{jar}: {} -> {} in {:.2} s",
        sha1(&src),
        sha1(&got),
        t.elapsed().as_secs_f64()
    );
    assert_eq!(sha1(&got), want);
    // The same content entry for entry, and how long reading every entry takes with this build's inflater.
    let dir = tempfile_dir();
    let out = dir.join("rebuilt.jar");
    std::fs::write(&out, &got).unwrap();
    let t = std::time::Instant::now();
    let a = crate::neoforge::zip_content(std::path::Path::new(&jar)).unwrap();
    eprintln!(
        "zip_content: {} entries in {:.2} s",
        a.len(),
        t.elapsed().as_secs_f64()
    );
    assert_eq!(a, crate::neoforge::zip_content(&out).unwrap());
    std::fs::remove_dir_all(dir).unwrap();
}
