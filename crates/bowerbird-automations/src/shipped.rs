/// The Automations a new install starts with: an id and its YAML. A start places each once, and it
/// is then a person's own. Put here in the order they run. A new id would also be placed in an
/// install that has its own already, so `genres` keeps its id though it adds more than genres.
pub const SHIPPED: &[(&str, &str)] = &[
    ("genres", include_str!("../shipped/genres.yaml")),
    ("stand-up", include_str!("../shipped/stand-up.yaml")),
    ("daily", include_str!("../shipped/daily.yaml")),
    ("anime", include_str!("../shipped/anime.yaml")),
];
