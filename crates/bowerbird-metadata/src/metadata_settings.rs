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
        /// TMDB through `relay.addresses`, with no key.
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
        /// TheTVDB through `relay.addresses`, with no key.
        Relay = "relay",
    }
}

/// Which source serves each; by default the two that need no key, so a fresh instance can
/// look Titles up. Switching keeps every Title: a refresh reads its episodes again from the
/// new source by number (docs/architecture/metadata.md).
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
#[schemars(extend("x-order" = ["films", "shows"]))]
pub struct MetadataSettings {
    /// Where to look up films.
    ///
    /// TMDB needs `tmdb.api_key`. Radarr's metadata service needs no key. `relay` falls
    /// back to `tmdb.api_key` while no relay answers.
    pub films: FilmSource,
    /// Where to look up shows.
    ///
    /// TMDB needs `tmdb.api_key`. `skyhook` numbers episodes as TheTVDB does, as release names
    /// do: it reads TheTVDB with `tvdb.api_key`, else Sonarr's Skyhook, which needs no key.
    /// `relay` falls back to `tvdb.api_key` while no relay answers.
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

/// Where `metadata.films` and `metadata.shows` set to `relay` are read.
#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct RelaySettings {
    /// Relay addresses, tried in order.
    ///
    /// Like `https://relay.example.org`. The next is asked when one refuses or does not
    /// answer. With none, `relay` cannot be used.
    #[schemars(example = ["https://relay.example.org"])]
    pub addresses: Vec<String>,
}

impl SettingsSection for RelaySettings {
    const KEY: &'static str = "relay";

    fn validate(&self) -> Vec<ValidationError> {
        (self.addresses.iter())
            .filter_map(|address| url_field::check("relay.addresses", address, None))
            .collect()
    }
}
