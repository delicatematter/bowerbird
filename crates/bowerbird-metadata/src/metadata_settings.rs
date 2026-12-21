use bowerbird_core::{ValidationError, text_enum, url_field};
use bowerbird_settings::SettingsSection;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

text_enum! {
    /// Which Metadata source serves films.
    pub enum FilmSource ("film source") {
        Tmdb = "tmdb",
        /// TMDB through `metadata.relay_url`, with no key. `radarr_metadata`, a source that is
        /// gone, reads as this.
        Relay = "relay" (was "radarr_metadata"),
    }
}

text_enum! {
    /// Which Metadata source serves shows.
    pub enum ShowSource ("show source") {
        Tmdb = "tmdb",
        /// TheTVDB with `tvdb.api_key`: its numbering is the one release names follow.
        Tvdb = "tvdb",
        /// TheTVDB through `metadata.relay_url`, with no key. `skyhook`, a source that is gone,
        /// reads as this.
        Relay = "relay" (was "skyhook"),
    }
}

/// Which source serves each; by default the project's relay, which needs no key, so a fresh
/// instance can look Titles up. Switching keeps every Title: a refresh reads its episodes
/// again from the new source by number (docs/architecture/metadata.md).
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
#[schemars(extend("x-order" = ["films", "shows", "relay_url"]))]
pub struct MetadataSettings {
    /// Where to look up films.
    ///
    /// `relay` needs no key and falls back to `tmdb.api_key` while no relay answers. TMDB
    /// needs `tmdb.api_key`.
    pub films: FilmSource,
    /// Where to look up shows.
    ///
    /// `relay` needs no key and falls back to `tvdb.api_key` while no relay answers. TMDB
    /// needs `tmdb.api_key`, TheTVDB `tvdb.api_key`.
    pub shows: ShowSource,
    /// Where to ask when a source is set to `relay`.
    ///
    /// The project's relay by default; your own relay's works the same. Empty, `relay` cannot
    /// be used.
    #[schemars(example = "https://relay.example.org")]
    pub relay_url: String,
}

impl Default for MetadataSettings {
    fn default() -> Self {
        Self {
            films: FilmSource::Relay,
            shows: ShowSource::Relay,
            relay_url: PROJECT_RELAY.to_owned(),
        }
    }
}

impl SettingsSection for MetadataSettings {
    const KEY: &'static str = "metadata";

    fn validate(&self) -> Vec<ValidationError> {
        if self.relay_url.is_empty() {
            return Vec::new();
        }
        url_field::check("metadata.relay_url", &self.relay_url, None)
            .into_iter()
            .collect()
    }
}

/// The project's relay: `metadata.relay_url` by default, and where Reset puts it back. The one
/// place the address is spelled.
pub const PROJECT_RELAY: &str = "https://relay.bowerbird.sh";
