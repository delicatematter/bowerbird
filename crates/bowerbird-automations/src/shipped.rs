/// The Automations a new install starts with: an id and its YAML. A start places each once, and it
/// is then a person's own. Put here in the order they run.
pub const SHIPPED: &[(&str, &str)] = &[
    ("stand-up", include_str!("../shipped/stand-up.yaml")),
    ("daily", include_str!("../shipped/daily.yaml")),
    ("anime", include_str!("../shipped/anime.yaml")),
];
