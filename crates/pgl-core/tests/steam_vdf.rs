//! The public API of `steam::vdf`, used the way the shell will use it.

use pgl_core::steam::vdf::{Shortcuts, Value, VdfError};

const FIX: &[u8] = include_bytes!("fixtures/steam/shortcuts-3.vdf");

#[test]
fn an_edit_through_the_public_api_is_written_out() {
    let mut sc = Shortcuts::parse(FIX).unwrap();
    let e = sc.entry_mut(0).unwrap();
    e.fields_mut()
        .push((b"LaunchOptions".to_vec(), Value::Str(b"--demo".to_vec())));
    e.set("appname", Value::Str(b"edited".to_vec())).unwrap();
    let out = sc.to_bytes().unwrap();
    assert_ne!(out, FIX);
    let re = Shortcuts::parse(&out).unwrap();
    assert_eq!(re.entries()[0].get_str("AppName"), Some(&b"edited"[..]));
    assert_eq!(
        re.entries()[0].get_str("launchoptions"),
        Some(&b"--demo"[..])
    );
    assert_eq!(
        re.entries()[1].fields(),
        Shortcuts::parse(FIX).unwrap().entries()[1].fields()
    );
}

#[test]
fn nul_is_refused_publicly() {
    let mut sc = Shortcuts::empty();
    assert_eq!(
        sc.push(vec![(b"a\0".to_vec(), Value::I32(1))]),
        Err(VdfError::NulByte)
    );
}
