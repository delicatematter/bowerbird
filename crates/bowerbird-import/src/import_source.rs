bowerbird_core::text_enum! {
    /// A service an Import reads.
    #[derive(PartialOrd, Ord)]
    pub enum ImportSource ("import source") {
        Radarr = "radarr",
        Sonarr = "sonarr",
    }
}

impl ImportSource {
    /// As people write it.
    pub fn display_name(self) -> &'static str {
        match self {
            Self::Radarr => "Radarr",
            Self::Sonarr => "Sonarr",
        }
    }

    /// The source that lists films or shows of this kind.
    pub fn for_kind(kind: bowerbird_core::Kind) -> Self {
        if kind.is_show() {
            Self::Sonarr
        } else {
            Self::Radarr
        }
    }
}
