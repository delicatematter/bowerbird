use bowerbird_core::{ValidationError, text_enum, url_field};
use bowerbird_settings::SettingsSection;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

text_enum! {
    /// Which Metadata source serves films.
    pub enum FilmSource ("film source") {
        Tmdb = "tmdb",
        /// Radarr's metadata service: no key; TMDB's data as Radarr reads it.
        RadarrMetadata = "radarr_metadata",
        /// TMDB through `relay.address`, with no key.
        Relay = "relay",
    }
}

text_enum! {
    /// Which Metadata source serves shows.
    pub enum ShowSource ("show source") {
        Tmdb = "tmdb",
        /// TheTVDB's data and numbering, which release names follow: from TheTVDB itself
        /// with `tvdb.api_key`, else from Sonarr's Skyhook, which needs no key.
        Skyhook = "skyhook",
        /// TheTVDB through `relay.address`, with no key.
        Relay = "relay",
    }
}

/// Which source serves each; by default the project's relay, which needs no key, so a fresh
/// instance can look Titles up. Switching keeps every Title: a refresh reads its episodes
/// again from the new source by number (docs/architecture/metadata.md).
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
#[schemars(extend("x-order" = ["films", "shows"]))]
pub struct MetadataSettings {
    /// Where to look up films.
    ///
    /// `relay` needs no key and falls back to `tmdb.api_key` while no relay answers. TMDB
    /// needs `tmdb.api_key`. Radarr's metadata service needs no key.
    pub films: FilmSource,
    /// Where to look up shows.
    ///
    /// `relay` needs no key and falls back to `tvdb.api_key` while no relay answers. TMDB
    /// needs `tmdb.api_key`. `skyhook` numbers episodes as TheTVDB does, as release names do:
    /// it reads TheTVDB with `tvdb.api_key`, else Sonarr's Skyhook, which needs no key.
    pub shows: ShowSource,
}

impl Default for MetadataSettings {
    fn default() -> Self {
        Self {
            films: FilmSource::Relay,
            shows: ShowSource::Relay,
        }
    }
}

impl SettingsSection for MetadataSettings {
    const KEY: &'static str = "metadata";
}

/// The project's relay: `relay.address` by default, and where Reset puts it back. The one place
/// the address is spelled.
pub const PROJECT_RELAY: &str = "https://relay.bowerbird.sh";

/// Where `metadata.films` and `metadata.shows` set to `relay` are read.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct RelaySettings {
    /// Where to ask when a source is set to `relay`.
    ///
    /// The project's relay by default; your own relay's works the same. Empty, `relay` cannot
    /// be used.
    #[schemars(example = "https://relay.example.org")]
    pub address: String,
}

impl Default for RelaySettings {
    fn default() -> Self {
        Self {
            address: PROJECT_RELAY.to_owned(),
        }
    }
}

impl SettingsSection for RelaySettings {
    const KEY: &'static str = "relay";

    fn validate(&self) -> Vec<ValidationError> {
        if self.address.is_empty() {
            return Vec::new();
        }
        url_field::check("relay.address", &self.address, None)
            .into_iter()
            .collect()
    }
}
