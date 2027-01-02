use std::path::{Path, PathBuf};

use bowerbird_core::id::PlexServerId;
use bowerbird_core::{ConfigKind, MediaPath, ValidationError, url_field};
use bowerbird_secrets::SecretName;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::events::media_server::{self, SERVER_PATH_EXAMPLE};

/// Tells a Plex server what changed in the library, defined in
/// `config/plex_servers.yaml`. A new id starts at the newest event.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(extend("x-order" = ["url", "token", "sync_watch_data", "path_mappings"]))]
pub struct PlexServer {
    /// Plex's address, like `http://plex:32400`.
    ///
    /// Plex is told which folders changed whenever files are placed, replaced or deleted, so it
    /// rescans only those.
    #[schemars(example = "http://plex:32400")]
    pub url: String,
    /// The `X-Plex-Token` of the server's owner.
    ///
    /// With another account's token, `sync_watch_data` reads that account's plays alone.
    pub token: SecretName,
    /// Reads what was watched in Plex.
    ///
    /// The `watch_sync` schedule reads the plays of every account.
    #[serde(default)]
    pub sync_watch_data: bool,
    /// Bowerbird tells Plex which folders changed, by Bowerbird's paths. If Plex runs in its own
    /// container, it can know those folders by other paths. Each entry says: this path in
    /// Bowerbird is this path in Plex. Leave it empty when both see the same paths.
    ///
    /// The first entry that matches turns Bowerbird's path into Plex's. A path no entry matches
    /// is sent as Bowerbird sees it. A folder in none of Plex's libraries is not sent. While an
    /// entry's `path_in_plex` is in none of them, `plex_test` answers `wrong_path`, and a change
    /// under that entry waits until it is corrected.
    #[serde(default)]
    pub path_mappings: Vec<PlexPathMapping>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(extend("x-order" = ["path_in_bowerbird", "path_in_plex"]))]
pub struct PlexPathMapping {
    /// A path as Bowerbird sees it, like a media path's.
    #[schemars(example = MediaPath::EXAMPLE)]
    pub path_in_bowerbird: PathBuf,
    /// That path as Plex sees it.
    #[schemars(example = SERVER_PATH_EXAMPLE)]
    pub path_in_plex: PathBuf,
}

impl PlexServer {
    pub(super) fn mappings(&self) -> impl Iterator<Item = (&Path, &Path)> {
        (self.path_mappings.iter())
            .map(|one| (one.path_in_bowerbird.as_path(), one.path_in_plex.as_path()))
    }
}

impl ConfigKind for PlexServer {
    const KEY: &'static str = "plex_server";
    const FILE: &'static str = "plex_servers";
    type Id = PlexServerId;

    fn validate(&self) -> Vec<ValidationError> {
        let mut errors = Vec::new();
        errors.extend(url_field::check("url", &self.url, Some("token")));
        errors.extend(media_server::check_mappings(
            self.mappings(),
            "path_in_plex",
        ));
        errors
    }
}
