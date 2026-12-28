/// The Automations a new install starts with: an id and its YAML. A start places each once, and it
/// is then a person's own. Put here in the order they run.
pub const SHIPPED: &[(&str, &str)] = &[
    ("genres", include_str!("../shipped/genres.yaml")),
    ("language", include_str!("../shipped/language.yaml")),
    ("decade", include_str!("../shipped/decade.yaml")),
    ("show-type", include_str!("../shipped/show-type.yaml")),
    ("stand-up", include_str!("../shipped/stand-up.yaml")),
    ("documentary", include_str!("../shipped/documentary.yaml")),
    ("animation", include_str!("../shipped/animation.yaml")),
    ("kids", include_str!("../shipped/kids.yaml")),
    ("daily", include_str!("../shipped/daily.yaml")),
    ("anime", include_str!("../shipped/anime.yaml")),
];
