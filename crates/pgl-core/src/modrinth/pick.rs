//! Which version of a project fits an instance.

use super::{Kind, Target, Version, VersionType};

fn rank(t: VersionType) -> u8 {
    match t {
        VersionType::Release => 0,
        VersionType::Beta => 1,
        VersionType::Alpha => 2,
    }
}

/// True when `v` lists the target's game version and the loader `kind` needs there, and has a file.
pub fn fits(v: &Version, kind: Kind, target: &Target) -> bool {
    let Ok(loaders) = target.loaders_for(kind) else {
        return false;
    };
    v.game_versions.contains(&target.minecraft)
        && v.loaders.iter().any(|l| loaders.contains(&l.as_str()))
        && v.primary_file().is_some()
}

/// The version to install: of those that fit, the newest release; without a release the newest beta, then the
/// newest alpha ("newest" by `date_published`, RFC 3339 in UTC as Modrinth serves it).
pub fn pick_version<'a>(
    versions: &'a [Version],
    kind: Kind,
    target: &Target,
) -> Option<&'a Version> {
    versions
        .iter()
        .filter(|v| fits(v, kind, target))
        .min_by(|a, b| {
            rank(a.version_type)
                .cmp(&rank(b.version_type))
                .then_with(|| b.date_published.cmp(&a.date_published))
        })
}
