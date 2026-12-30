//! Operations about the running binary itself.

use std::collections::BTreeSet;
use std::sync::Arc;

use bowerbird_core::id::{IndexerId, MediaPathId, WarningId};
use bowerbird_core::plugin::ClientState;
use bowerbird_core::plugin::MetadataSourceName;
use bowerbird_core::store::Store;
use bowerbird_core::{
    CallContext, ConfigKind, ErrorKind, Kind, Library, Mode, NoInput, Operation, OperationError,
    Registry, RegistryError, TokenScope, ToolClass, ValidationError, Warning, WarningKind, build,
};
use bowerbird_engine::Indexers;
use bowerbird_library::{LibraryConfig, onboarding};
use bowerbird_settings::config::{Config, Item, KindItems};
use schemars::JsonSchema;
use serde::Serialize;

#[allow(clippy::too_many_arguments, reason = "what `app` built, passed once")]
pub fn register(
    registry: &mut Registry,
    mode: Mode,
    started_at: i64,
    store: &Store,
    library: &LibraryConfig,
    indexers: &Arc<Indexers>,
    config: &Config,
    routing: bowerbird_metadata::Routing,
    install: bowerbird_http::InstallId,
    state: &std::path::Path,
    custom_certificate: crate::custom_certificate::CustomCertificate,
) -> Result<(), RegistryError> {
    registry.register(InstallRotate {
        install: install.clone(),
        state: state.to_owned(),
    })?;
    registry.register(SystemInfo {
        mode,
        started_at,
        install,
        store: store.clone(),
        library: library.clone(),
        indexers: Arc::clone(indexers),
        config: config.clone(),
        routing,
        custom_certificate,
    })?;
    Ok(())
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct SystemInfoOutput {
    pub version: &'static str,
    /// Git commit this binary was built from, or `unknown` when the build was not given
    /// `BOWERBIRD_COMMIT`.
    pub commit: &'static str,
    /// The mode this process started in; a saved change applies at the restart it causes.
    pub mode: Mode,
    /// What the caller may do: a token's scopes. A person's session has all.
    pub scopes: BTreeSet<TokenScope>,
    /// RFC 3339, UTC: when this process started. `version`, `commit` and `mode` stay the
    /// same over a restart; this does not.
    pub started_at: String,
    /// What keeps Bowerbird from its work until a person fixes it; empty when nothing does.
    /// While onboarding is unfinished, only those with a warning or a config file behind them.
    pub hard_errors: Vec<HardError>,
    /// The metadata source films are asked now.
    pub films_source: MetadataSourceName,
    /// The metadata source shows are asked now.
    pub shows_source: MetadataSourceName,
    /// This install's random id, sent to a relay with every call and to nothing else.
    pub install_id: String,
    /// The state of `server.custom_certificate`, as Settings shows it.
    pub certificate: crate::custom_certificate::CertificateState,
    /// The user and group ids this process runs as: `1000:1000`.
    pub runs_as: String,
    /// It runs from Bowerbird's own container image, so a folder on the host needs a mount.
    pub container: bool,
}

bowerbird_core::text_enum! {
    /// What a hard error says is broken.
    pub enum HardErrorKind ("hard error kind") {
        /// The download client is off or unavailable: its `client_unavailable` Warning is open.
        DownloadClient = "download_client",
        /// No Media path is set, or every one is not mounted or read-only.
        MediaPaths = "media_paths",
        /// No Tracker is on, or every one on is Invalid or has an open `indexer_failing` or
        /// `tracker_unavailable` Warning: `trackers` says which.
        Trackers = "trackers",
        /// There are Media paths, and none takes films, or none takes shows: `missing` names which.
        MediaPathDefaults = "media_path_defaults",
        /// A Config file does not load, so nothing in it is used: `config_item` says which and
        /// why. One Hard error for each file.
        ConfigItem = "config_item",
    }
}

bowerbird_core::text_enum! {
    /// Why nothing can be searched.
    pub enum TrackersCause ("trackers cause") {
        /// No Tracker is switched on.
        NoneOn = "none_on",
        /// Trackers are switched on, and each is Invalid, failing or not answering.
        NoneWorking = "none_working",
    }
}

/// A config item the running process leaves out.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct InvalidItem {
    pub kind: String,
    /// Under the config directory: `library/library.yaml`.
    pub file: String,
    /// Never empty.
    pub errors: Vec<ValidationError>,
}

/// A state in which Bowerbird cannot do its work until a person fixes something.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct HardError {
    pub kind: HardErrorKind,
    /// The open warnings that say why, dismissed ones too; empty when nothing is set or every
    /// tracker on is Invalid.
    pub warning_ids: Vec<WarningId>,
    /// A person dismissed every one of `warning_ids`, so no list of warnings shows them.
    pub dismissed: bool,
    /// The kinds with no default media path; empty unless `kind` is `media_path_defaults`.
    pub missing: Vec<Kind>,
    /// The download client's state, as `download_list` reads it; only for `download_client`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub client: Option<ClientState>,
    /// Only for `trackers`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub trackers: Option<TrackersCause>,
    /// Only for `config_item`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub config_item: Option<InvalidItem>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct InstallRotateOutput {
    /// The new install id.
    pub install_id: String,
}

/// A new random Install ID.
pub struct InstallRotate {
    install: bowerbird_http::InstallId,
    state: std::path::PathBuf,
}

impl Operation for InstallRotate {
    const NAME: &'static str = "install_rotate";
    const DESCRIPTION: &'static str = "Gives this install a new random install id, which a relay \
        counts as a new install.";
    const CLASS: ToolClass = ToolClass::Settings;
    const DESTRUCTIVE: bool = true;
    type Input = NoInput;
    type Output = InstallRotateOutput;

    async fn call(
        &self,
        _: CallContext,
        _: NoInput,
    ) -> Result<InstallRotateOutput, OperationError> {
        let (state, install) = (self.state.clone(), self.install.clone());
        bowerbird_core::blocking(move || crate::install_id::rotate(&state, &install))
            .await?
            .map_err(|error| OperationError::new(ErrorKind::Internal, format!("{error:#}")))?;
        Ok(InstallRotateOutput {
            install_id: self.install.get(),
        })
    }
}

pub struct SystemInfo {
    mode: Mode,
    started_at: i64,
    install: bowerbird_http::InstallId,
    store: Store,
    library: LibraryConfig,
    indexers: Arc<Indexers>,
    config: Config,
    routing: bowerbird_metadata::Routing,
    custom_certificate: crate::custom_certificate::CustomCertificate,
}

impl Operation for SystemInfo {
    const NAME: &'static str = "system_info";
    const DESCRIPTION: &'static str = "Version, build commit and mode of this Bowerbird, and \
        `started_at`, which changes at every start: after a save that restarts `serve`, retry \
        until it differs. `films_source` and `shows_source` are the metadata sources asked now. \
        `hard_errors` says what keeps it from its work until a person fixes it, each with the \
        open warnings behind it; the rest is in warning_list. `certificate` is the state \
        of `server.custom_certificate`. `runs_as` is its user and group id, and `container` says \
        whether it runs from the container image.";
    const READ_ONLY: bool = true;
    type Input = NoInput;
    type Output = SystemInfoOutput;

    async fn call(
        &self,
        context: CallContext,
        _: NoInput,
    ) -> Result<SystemInfoOutput, OperationError> {
        let library_config = self.library.clone();
        let trackers: Vec<IndexerId> = (self.indexers)().into_keys().collect();
        let files = self.config_files().await?;
        // Files that cannot be read do not say that every Tracker is off.
        let switched_on = !trackers.is_empty() || files.as_deref().is_none_or(any_switched_on);
        let invalid: Vec<HardError> = invalid_items(&files.unwrap_or_default()).collect();
        let hard_errors = self
            .store
            .read(move |connection| {
                let open = bowerbird_wants::warning::open_of_kinds(connection, &HARD_ERROR_KINDS)?;
                let library = library_config.library();
                let (media_paths, absent) = match &library {
                    Some(library) => (
                        library.media_paths.iter().map(|m| m.id.clone()).collect(),
                        bowerbird_library::absent_by_refusal(connection, library)?,
                    ),
                    None => (Vec::new(), BTreeSet::new()),
                };
                let mut errors = invalid;
                let library_invalid = errors.iter().any(|e| {
                    let file = e.config_item.as_ref();
                    file.is_some_and(|f| f.kind == <Library as ConfigKind>::KEY)
                });
                let states = hard_errors(&open, &media_paths, &absent, &trackers, switched_on);
                // With no Library loaded, nobody knows that no Media path is set.
                errors.extend(states.into_iter().filter(|e| {
                    !(library.is_none() && library_invalid && e.kind == HardErrorKind::MediaPaths)
                }));
                errors.extend(library.as_ref().and_then(defaults_missing));
                if onboarding::unfinished(connection, library_config.media_paths())? {
                    errors.retain(|e| !e.warning_ids.is_empty() || e.config_item.is_some());
                }
                Ok(errors)
            })
            .await?;
        Ok(SystemInfoOutput {
            version: build::version(),
            commit: build::commit(),
            mode: self.mode,
            scopes: context.caller.scopes(),
            started_at: bowerbird_core::date::timestamp(self.started_at),
            hard_errors,
            films_source: self.routing.films(),
            shows_source: self.routing.shows(),
            install_id: self.install.get(),
            certificate: self.custom_certificate.state().await?,
            runs_as: bowerbird_files::owner::runs_as(),
            container: std::env::current_exe().is_ok_and(|program| from_the_image(&program)),
        })
    }
}

/// Only the image holds the program at the root (.github/workflows/image.yml); a package installs
/// it under `/usr/bin`. No container runtime leaves a mark that all of them share.
fn from_the_image(program: &std::path::Path) -> bool {
    program == std::path::Path::new("/bowerbird")
}

impl SystemInfo {
    /// Every Config file as on disk; `None` when they cannot be read.
    async fn config_files(&self) -> Result<Option<Vec<KindItems>>, OperationError> {
        let config = self.config.clone();
        let files = bowerbird_core::blocking(move || config.list(None)).await?;
        Ok(files
            .inspect_err(|error| tracing::warn!(%error, "config files unreadable"))
            .ok())
    }
}

/// Whether a Tracker's file switches it on, Invalid or not: the running Trackers leave the
/// Invalid ones out.
fn any_switched_on(files: &[KindItems]) -> bool {
    files
        .iter()
        .filter(|kind| kind.kind == <bowerbird_indexers::Tracker as ConfigKind>::KEY)
        .flat_map(|kind| &kind.items)
        .any(switched_on)
}

/// One for each file that does not load. A switched-off Tracker's keeps nothing from working.
fn invalid_items(files: &[KindItems]) -> impl Iterator<Item = HardError> {
    files.iter().flat_map(|kind| {
        kind.items.iter().filter_map(|item| {
            let errors: Vec<ValidationError> = item.refusals().cloned().collect();
            (switched_on(item) && !errors.is_empty()).then(|| HardError {
                kind: HardErrorKind::ConfigItem,
                warning_ids: Vec::new(),
                dismissed: false,
                missing: Vec::new(),
                client: None,
                trackers: None,
                config_item: Some(InvalidItem {
                    kind: kind.kind.clone(),
                    file: format!("{}/{}.yaml", kind.folder, item.id),
                    errors,
                }),
            })
        })
    })
}

/// As the Trackers page's `switchedOn` reads it: absent is on.
fn switched_on(item: &Item) -> bool {
    let on = item.item.as_ref().and_then(|item| item.get("enabled"));
    on.and_then(serde_json::Value::as_bool) != Some(false)
}

/// Read off Config alone: the other Kind is placed as ever, so no Warning
/// stands behind it.
fn defaults_missing(library: &Library) -> Option<HardError> {
    let missing = library.missing_defaults();
    (!library.media_paths.is_empty() && !missing.is_empty()).then(|| HardError {
        kind: HardErrorKind::MediaPathDefaults,
        warning_ids: Vec::new(),
        dismissed: false,
        missing,
        client: None,
        trackers: None,
        config_item: None,
    })
}

/// Every kind [`hard_errors`] reads: a Library's thousands of open `file_incomplete` made
/// reading all of them slow.
const HARD_ERROR_KINDS: [WarningKind; 5] = [
    WarningKind::ClientUnavailable,
    WarningKind::ReadOnly,
    WarningKind::ScanRefused,
    WarningKind::IndexerFailing,
    WarningKind::TrackerUnavailable,
];

/// Read off the open Warnings and what is set: a Hard error is never stored. `trackers` are
/// the ones running; `switched_on` counts an Invalid one too.
fn hard_errors(
    open: &[Warning],
    media_paths: &[MediaPathId],
    absent: &BTreeSet<MediaPathId>,
    trackers: &[IndexerId],
    switched_on: bool,
) -> Vec<HardError> {
    let ids = |keep: &dyn Fn(&Warning) -> bool| -> Vec<WarningId> {
        open.iter()
            .filter(|w| keep(w))
            .map(|w| w.id.clone())
            .collect()
    };
    let mut errors = Vec::new();
    if let Some(down) = open.iter().find(|w| w.client_down()) {
        errors.push(HardError {
            kind: HardErrorKind::DownloadClient,
            warning_ids: ids(&Warning::client_down),
            dismissed: false,
            missing: Vec::new(),
            client: down.client,
            trackers: None,
            config_item: None,
        });
    }
    let read_only = |id: &MediaPathId| {
        open.iter()
            .any(|w| w.kind == WarningKind::ReadOnly && w.media_path_id.as_ref() == Some(id))
    };
    if media_paths
        .iter()
        .all(|id| absent.contains(id) || read_only(id))
    {
        // A refusal for an overlap or a failed scan is not why: that path is mounted.
        errors.push(HardError {
            kind: HardErrorKind::MediaPaths,
            warning_ids: ids(&|w| {
                w.media_path_id.as_ref().is_some_and(|id| match w.kind {
                    WarningKind::ScanRefused => absent.contains(id),
                    WarningKind::ReadOnly => media_paths.contains(id),
                    _ => false,
                })
            }),
            dismissed: false,
            missing: Vec::new(),
            client: None,
            trackers: None,
            config_item: None,
        });
    }
    let failing = |w: &Warning| {
        matches!(
            w.kind,
            WarningKind::IndexerFailing | WarningKind::TrackerUnavailable
        )
    };
    if trackers.iter().all(|id| {
        open.iter()
            .any(|w| failing(w) && w.indexer_id.as_ref() == Some(id))
    }) {
        errors.push(HardError {
            kind: HardErrorKind::Trackers,
            warning_ids: ids(&|w| {
                failing(w)
                    && w.indexer_id
                        .as_ref()
                        .is_some_and(|id| trackers.contains(id))
            }),
            dismissed: false,
            missing: Vec::new(),
            client: None,
            trackers: Some(if switched_on {
                TrackersCause::NoneWorking
            } else {
                TrackersCause::NoneOn
            }),
            config_item: None,
        });
    }
    for error in &mut errors {
        let mut behind = open.iter().filter(|w| error.warning_ids.contains(&w.id));
        error.dismissed = !error.warning_ids.is_empty() && behind.all(|w| w.dismissed.is_some());
    }
    errors
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `wid("a")` is `warning_aaaaaaaaaaaaaaaaa`.
    fn wid(letter: &str) -> WarningId {
        format!("warning_{}", letter.repeat(17)).parse().unwrap()
    }

    fn warning(id: &str, kind: WarningKind) -> Warning {
        Warning {
            id: wid(id),
            kind,
            title: None,
            media_path_id: None,
            metadata_source: None,
            indexer_id: None,
            client: None,
            want_id: None,
            parts: Vec::new(),
            paths: Vec::new(),
            reason: None,
            release_id: None,
            release_name: None,
            raised_at: String::new(),
            message: String::new(),
            dismissed: None,
            answers: Vec::new(),
            titles: Vec::new(),
            kept_apart: None,
        }
    }

    fn about_media_path(id: &str, kind: WarningKind, media_path: &str) -> Warning {
        Warning {
            media_path_id: Some(MediaPathId::new(media_path)),
            ..warning(id, kind)
        }
    }

    fn about_tracker(id: &str, kind: WarningKind, tracker: &str) -> Warning {
        Warning {
            indexer_id: Some(IndexerId::new(tracker)),
            ..warning(id, kind)
        }
    }

    fn kinds(errors: &[HardError]) -> Vec<HardErrorKind> {
        errors.iter().map(|e| e.kind).collect()
    }

    fn paths(ids: &[&str]) -> Vec<MediaPathId> {
        ids.iter().map(|id| MediaPathId::new(*id)).collect()
    }

    fn trackers(ids: &[&str]) -> Vec<IndexerId> {
        ids.iter().map(|id| IndexerId::new(*id)).collect()
    }

    #[test]
    fn a_working_instance_has_none_whatever_its_warnings() {
        let open = [
            warning("a", WarningKind::FileGone),
            warning("b", WarningKind::MetadataUnavailable),
            about_media_path("c", WarningKind::ScanRefused, "films"),
            about_tracker("d", WarningKind::IndexerFailing, "harbor"),
        ];
        let absent = BTreeSet::from([MediaPathId::new("films")]);
        let errors = hard_errors(
            &open,
            &paths(&["films", "shows"]),
            &absent,
            &trackers(&["harbor", "lantern"]),
            true,
        );
        assert_eq!(errors, []);
    }

    #[test]
    fn nothing_set_is_a_hard_error_with_no_warning() {
        let errors = hard_errors(&[], &[], &BTreeSet::new(), &[], false);
        assert_eq!(
            kinds(&errors),
            [HardErrorKind::MediaPaths, HardErrorKind::Trackers]
        );
        assert!(errors.iter().all(|e| e.warning_ids.is_empty()));
    }

    #[test]
    fn the_client_unavailable_is_a_hard_error_naming_its_warning() {
        let open = [warning("a", WarningKind::ClientUnavailable)];
        let errors = hard_errors(
            &open,
            &paths(&["films"]),
            &BTreeSet::new(),
            &trackers(&["harbor"]),
            true,
        );
        assert_eq!(
            errors,
            [HardError {
                kind: HardErrorKind::DownloadClient,
                warning_ids: vec![wid("a")],
                dismissed: false,
                missing: Vec::new(),
                client: None,
                trackers: None,
                config_item: None,
            }]
        );
    }

    #[test]
    fn a_hard_error_stands_and_says_so_once_its_warnings_are_dismissed() {
        let open = |dismissed| {
            [Warning {
                dismissed,
                ..warning("a", WarningKind::ClientUnavailable)
            }]
        };
        let said = |open: &[Warning]| {
            hard_errors(
                open,
                &paths(&["films"]),
                &BTreeSet::new(),
                &trackers(&["harbor"]),
                true,
            )
            .iter()
            .map(|error| (error.kind, error.dismissed))
            .collect::<Vec<_>>()
        };
        assert_eq!(said(&open(None)), [(HardErrorKind::DownloadClient, false)]);
        let dismissed = Some(bowerbird_core::warning::Dismissal {
            by: String::new(),
            at: String::new(),
        });
        assert_eq!(
            said(&open(dismissed)),
            [(HardErrorKind::DownloadClient, true)]
        );
    }

    /// The Library's banner reads the client's state as Downloads does.
    #[test]
    fn the_client_hard_error_carries_its_warnings_client_state() {
        let open = [Warning {
            client: Some(ClientState::Off),
            ..warning("a", WarningKind::ClientUnavailable)
        }];
        let errors = hard_errors(
            &open,
            &paths(&["films"]),
            &BTreeSet::new(),
            &trackers(&["harbor"]),
            true,
        );
        assert_eq!(
            errors.iter().map(|e| e.client).collect::<Vec<_>>(),
            [Some(ClientState::Off)]
        );
    }

    #[test]
    fn a_client_that_answers_but_stopped_a_download_is_no_hard_error() {
        let open = [Warning {
            client: Some(ClientState::Error),
            ..warning("a", WarningKind::ClientUnavailable)
        }];
        let errors = hard_errors(
            &open,
            &paths(&["films"]),
            &BTreeSet::new(),
            &trackers(&["harbor"]),
            true,
        );
        assert_eq!(errors, []);
    }

    #[test]
    fn every_media_path_absent_or_read_only_is_a_hard_error() {
        let open = [
            about_media_path("a", WarningKind::ScanRefused, "films"),
            about_media_path("b", WarningKind::ReadOnly, "shows"),
        ];
        let absent = BTreeSet::from([MediaPathId::new("films")]);
        let errors = hard_errors(
            &open,
            &paths(&["films", "shows"]),
            &absent,
            &trackers(&["harbor"]),
            true,
        );
        assert_eq!(kinds(&errors), [HardErrorKind::MediaPaths]);
        assert_eq!(errors[0].warning_ids, [wid("a"), wid("b")]);
        // A refusal for an overlap or a failed scan leaves the Media path mounted.
        let errors = hard_errors(
            &open,
            &paths(&["films", "shows"]),
            &BTreeSet::new(),
            &trackers(&["harbor"]),
            true,
        );
        assert_eq!(errors, []);
    }

    #[test]
    fn every_tracker_on_failing_is_a_hard_error() {
        let open = [
            about_tracker("a", WarningKind::IndexerFailing, "harbor"),
            about_tracker("b", WarningKind::TrackerUnavailable, "lantern"),
            about_tracker("c", WarningKind::IndexerFailing, "switched-off"),
        ];
        let errors = hard_errors(
            &open,
            &paths(&["films"]),
            &BTreeSet::new(),
            &trackers(&["harbor", "lantern"]),
            true,
        );
        assert_eq!(
            errors,
            [HardError {
                kind: HardErrorKind::Trackers,
                warning_ids: vec![wid("a"), wid("b")],
                dismissed: false,
                missing: Vec::new(),
                client: None,
                trackers: Some(TrackersCause::NoneWorking),
                config_item: None,
            }]
        );
    }

    #[test]
    fn no_tracker_on_and_every_tracker_invalid_are_different_errors() {
        for (any_on, cause) in [
            (false, TrackersCause::NoneOn),
            (true, TrackersCause::NoneWorking),
        ] {
            let errors = hard_errors(&[], &paths(&["films"]), &BTreeSet::new(), &[], any_on);
            assert_eq!(kinds(&errors), [HardErrorKind::Trackers]);
            assert_eq!(errors[0].trackers, Some(cause));
        }
    }
}
