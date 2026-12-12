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
}
