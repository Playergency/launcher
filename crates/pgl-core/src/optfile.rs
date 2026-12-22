//! The game's settings files the launcher edits line by line (`options.txt`, `config/iris.properties`), read and
//! written so that no byte outside the launcher's own lines changes and no failed read is ever taken for an empty
//! file.
//!
//! The files are the game's, not ours: an old version writes them in the system's encoding, a mod may leave any
//! bytes there. So the text here is **bytes as characters** (each byte 0–255 one `char` of the same number): every
//! `&str` editor works on it, the launcher's keys and values are ASCII, and [`write`] turns it back byte for byte.

use std::io;
use std::path::Path;

/// The file's text (each byte one `char`); `None` only when there is no such file. Any other failure is an error:
/// a caller that wrote "its lines over nothing" would wipe the player's settings.
pub(crate) fn read(path: &Path) -> io::Result<Option<String>> {
    match std::fs::read(path) {
        Ok(b) => Ok(Some(b.into_iter().map(char::from).collect())),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

/// Read, change, write: `new` gets the text (empty when there is no file) and gives the new one, or `None` to leave
/// the file alone. Written only when it differs (the folder made when missing). True when it wrote.
pub(crate) fn edit(path: &Path, new: impl FnOnce(&str) -> Option<String>) -> io::Result<bool> {
    let old = read(path)?.unwrap_or_default();
    match new(&old) {
        Some(new) if new != old => write(path, &new).map(|()| true),
        _ => Ok(false),
    }
}

/// Writes a text of [`read`]'s kind back, atomically, its folder made when missing. A character no byte stands for
/// (a launcher value that is not ASCII) is refused before anything is written.
pub(crate) fn write(path: &Path, text: &str) -> io::Result<()> {
    let bytes = text
        .chars()
        .map(u8::try_from)
        .collect::<Result<Vec<u8>, _>>()
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    crate::fsutil::write_players_file(path, &bytes).map_err(io::Error::other)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A player's options.txt kept elsewhere (dotfiles, a synced folder) and linked into the game: every writer keeps
    /// the link and writes the file it names, with that file's mode. A link to nothing or to a folder is an error,
    /// and stays.
    #[cfg(unix)]
    #[test]
    fn a_linked_settings_file_stays_a_link() {
        use std::os::unix::fs::{PermissionsExt as _, symlink};
        let d = tempfile::tempdir().unwrap();
        let (game, own) = (d.path().join("game"), d.path().join("dotfiles/mc.txt"));
        std::fs::create_dir_all(&game).unwrap();
        std::fs::create_dir_all(own.parent().unwrap()).unwrap();
        std::fs::write(&own, "fov:0.5\n").unwrap();
        std::fs::set_permissions(&own, std::fs::Permissions::from_mode(0o600)).unwrap();
        let link = game.join("options.txt");
        symlink("../dotfiles/mc.txt", &link).unwrap();
        crate::gamelang::write(&game, "pl_pl", "26.3").unwrap();
        crate::comfort::write(&game, &[("guiScale", "3".into())]).unwrap();
        let o = crate::split::Overrides {
            shaders_off: true,
            ..crate::split::overrides(crate::split::Device::Ram32, 2)
        };
        std::fs::create_dir_all(game.join("config")).unwrap();
        let iris = d.path().join("dotfiles/iris.properties");
        std::fs::write(&iris, "enableShaders=true\n").unwrap();
        symlink(&iris, game.join("config/iris.properties")).unwrap();
        crate::packopts::set_shader(&game, crate::packopts::ShaderLoader::Iris, None).unwrap();
        crate::split::apply_overrides(&game, &o, 1).unwrap();
        crate::split::restore_overrides(&game).unwrap();
        for l in [&link, &game.join("config/iris.properties")] {
            assert!(std::fs::symlink_metadata(l).unwrap().is_symlink(), "{l:?}");
        }
        let text = std::fs::read_to_string(&own).unwrap();
        for line in ["fov:0.5", "lang:pl_pl", "guiScale:3"] {
            assert!(text.lines().any(|l| l == line), "{line}: {text}");
        }
        let mode = std::fs::metadata(&own).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);

        for (name, to) in [("gone", "nowhere.txt"), ("dir", "../dotfiles")] {
            let game = d.path().join(name);
            std::fs::create_dir_all(&game).unwrap();
            symlink(to, game.join("options.txt")).unwrap();
            assert!(crate::comfort::write(&game, &[("guiScale", "3".into())]).is_err());
            assert!(
                std::fs::symlink_metadata(game.join("options.txt"))
                    .unwrap()
                    .is_symlink()
            );
        }
    }

    /// Every launcher writer of a start on an options.txt that is not UTF-8 (a mod's or an old version's line in the
    /// system's encoding): its own lines go in, every other byte stays.
    #[test]
    fn a_starts_writers_keep_bytes_that_are_not_utf8() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("options.txt");
        let odd: &[u8] = b"resourcePacks:[\"\xb3\xf3d\x9f.zip\"]\n";
        std::fs::write(&p, odd).unwrap();
        crate::gamelang::write(d.path(), "pl_pl", "26.3").unwrap();
        assert!(crate::comfort::uncap_frames(d.path(), false, None).unwrap());
        assert!(crate::comfort::write(d.path(), &[("guiScale", "3".into())]).unwrap());
        assert!(crate::optversion::ensure(d.path(), Some(5023)).unwrap());
        let now = std::fs::read(&p).unwrap();
        assert!(now.windows(odd.len()).any(|w| w == odd));
        let text = read(&p).unwrap().unwrap();
        for line in ["version:5023", "lang:pl_pl", "guiScale:3"] {
            assert!(text.lines().any(|l| l == line), "{line}: {text}");
        }
        assert_eq!(
            crate::gamelang::detect(d.path(), "en_us"),
            None,
            "read back, and unchanged since we wrote it"
        );
    }

    #[test]
    fn every_byte_survives_and_only_a_missing_file_is_none() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("config/options.txt");
        assert_eq!(read(&p).unwrap(), None);
        let all: Vec<u8> = (0..=255).collect();
        write(&p, "").unwrap();
        std::fs::write(&p, &all).unwrap();
        let text = read(&p).unwrap().unwrap();
        write(&p, &text).unwrap();
        assert_eq!(std::fs::read(&p).unwrap(), all);
        // Not a byte: refused, the file as it was. A folder in the file's place is an error, never "empty".
        assert!(write(&p, "lang:\u{2013}").is_err());
        assert_eq!(std::fs::read(&p).unwrap(), all);
        assert!(read(d.path()).is_err());
    }
}
