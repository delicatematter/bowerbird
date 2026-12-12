bowerbird_core::text_enum! {
    /// A service whose monitored films or shows `takeover` reads.
    #[derive(PartialOrd, Ord)]
    pub enum TakeoverSource ("takeover source") {
        Radarr = "radarr",
        Sonarr = "sonarr",
    }
}

impl TakeoverSource {
    /// As people write it.
    pub fn display_name(self) -> &'static str {
        match self {
            Self::Radarr => "Radarr",
            Self::Sonarr => "Sonarr",
        }
    }
}
