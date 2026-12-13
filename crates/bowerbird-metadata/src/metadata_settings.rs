use bowerbird_core::plugin::MetadataSourceName;
use bowerbird_core::text_enum;
use bowerbird_settings::SettingsSection;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

text_enum! {
    /// Which Metadata source serves films.
    pub enum FilmSource ("film source") {
        Tmdb = "tmdb",
        /// Radarr's metadata service: no key; TMDB's data as Radarr reads it.
        RadarrMetadata = "radarr_metadata",
    }
}

text_enum! {
    /// Which Metadata source serves shows.
    pub enum ShowSource ("show source") {
        Tmdb = "tmdb",
        /// Sonarr's Skyhook: no key; TheTVDB's numbering, which release names follow.
        Skyhook = "skyhook",
    }
}

impl FilmSource {
    pub fn name(self) -> MetadataSourceName {
        match self {
            Self::Tmdb => MetadataSourceName::Tmdb,
            Self::RadarrMetadata => MetadataSourceName::RadarrMetadata,
        }
    }
}

impl ShowSource {
    pub fn name(self) -> MetadataSourceName {
        match self {
            Self::Tmdb => MetadataSourceName::Tmdb,
            Self::Skyhook => MetadataSourceName::Skyhook,
        }
    }
}

/// Which source serves each; by default the two that need no key, so a fresh instance can
/// look Titles up. Switching keeps every Title: a refresh reads its episodes again from the
/// new source by number (docs/architecture/metadata.md).
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct MetadataSettings {
    /// Where Bowerbird looks films up: `tmdb`, which needs `tmdb.api_key`, or `radarr_metadata`,
    /// Radarr's service, which needs no key.
    pub films: FilmSource,
    /// Where Bowerbird looks shows up: `tmdb`, which needs `tmdb.api_key`, or `skyhook`, Sonarr's
    /// service, which needs no key and numbers episodes as TheTVDB does, as release names do.
    pub shows: ShowSource,
}

impl Default for MetadataSettings {
    fn default() -> Self {
        Self {
            films: FilmSource::RadarrMetadata,
            shows: ShowSource::Skyhook,
        }
    }
}

impl SettingsSection for MetadataSettings {
    const KEY: &'static str = "metadata";
}
