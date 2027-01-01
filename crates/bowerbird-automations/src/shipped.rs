use bowerbird_settings::config::ConfigPatch;

/// How `automations.yaml` changed since version 1. To change a shipped Automation, copy its file to
/// `shipped/before/<version>/` and edit the shipped one.
pub const PATCHES: &[ConfigPatch] = &[];

/// The Automations a new install has in `automations.yaml`, in the order they run: an id and its
/// YAML. A new id is added to every install, so `genres` keeps its id though it adds more than
/// genres.
pub const SHIPPED: &[(&str, &str)] = &[
    ("genres", include_str!("../shipped/genres.yaml")),
    ("stand-up", include_str!("../shipped/stand-up.yaml")),
    ("daily", include_str!("../shipped/daily.yaml")),
    ("anime", include_str!("../shipped/anime.yaml")),
];
