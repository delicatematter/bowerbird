use std::path::{Path, PathBuf};

use bowerbird_core::plugin::PlacementMethod;
use bowerbird_core::{Storage, ValidationError};
use bowerbird_settings::SettingsSection;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::schedule::{Backoff, CallBudget, Pacer, RefreshIntervals};

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct EngineSettings {
    /// Shadow mode: Search and Decide run and the decision is recorded, nothing is
    /// grabbed. Read when a Job starts.
    pub shadow: bool,
    /// How often the worker looks at unfinished Jobs: Downloads in progress, and Jobs
    /// another process started.
    pub poll_interval_seconds: u64,
    /// Where Workspaces are made, one directory per Job. Relative to paths.data_dir.
    /// Must be on the Download's filesystem for block sharing to work.
    pub workspace_dir: PathBuf,
    /// How `workspace_dir` behaves, as a Library's `storage` does, except that a Workspace
    /// never hardlinks.
    pub workspace_storage: Storage,
    /// How long after a failed try the worker matches a pending Want again; doubles with
    /// every try.
    pub match_interval_minutes: u64,
    /// The most that wait grows to.
    pub match_max_interval_minutes: u64,
    /// At least this long between two searches the worker starts for Parts never searched
    /// or for an Indexer without a Feed, and between two matches, so hundreds of Wants
    /// never burst at an Indexer or the metadata source. The comb has its own rate.
    pub start_spacing_seconds: u64,
    /// How often the worker asks the metadata source again about each matched show, for
    /// newly announced episodes and changed air dates. Paced with matches.
    pub refresh_interval_hours: u64,
    /// The same for a show the metadata source says has ended: it rarely changes.
    pub ended_refresh_interval_hours: u64,
    /// Metadata source calls a minute for matching Titles a scan adopted, apart from the
    /// spacing above so a large library fills in within minutes. `main` caps it at the
    /// source's rate limit; the default leaves Wants and show refreshes room.
    pub adopted_calls_per_minute: u32,
    /// After this many Releases refused in a row for a Part, it goes `needs_help` and is
    /// not searched until its Refusals are cleared.
    pub max_failures: u32,
    /// Whether `title_remove` deletes the Title's files from disk. Off, they stay and a
    /// scan leaves them alone.
    pub delete_removed_files: bool,
    /// Whether to place a video whose container Bowerbird does not read: a disc image or
    /// folder (ISO, `VIDEO_TS`, `BDMV`), WMV, FLV and the like. Only its size is checked,
    /// against the Profile, and the media file says so. Off, such a Release is refused.
    pub place_unchecked: bool,
}

impl Default for EngineSettings {
    fn default() -> Self {
        Self {
            shadow: true,
            poll_interval_seconds: 30,
            workspace_dir: PathBuf::from("workspaces"),
            workspace_storage: Storage::default(),
            match_interval_minutes: 60,
            match_max_interval_minutes: 24 * 60,
            start_spacing_seconds: 60,
            refresh_interval_hours: 24,
            ended_refresh_interval_hours: 7 * 24,
            adopted_calls_per_minute: 100,
            max_failures: 3,
            delete_removed_files: false,
            place_unchecked: false,
        }
    }
}

impl EngineSettings {
    pub(crate) fn match_backoff(&self) -> Backoff {
        backoff(self.match_interval_minutes, self.match_max_interval_minutes)
    }

    pub(crate) fn refresh_intervals(&self) -> RefreshIntervals {
        let hours = |h: u64| seconds(h.saturating_mul(3600)).max(1);
        RefreshIntervals {
            continuing: hours(self.refresh_interval_hours),
            ended: hours(self.ended_refresh_interval_hours),
        }
    }

    /// Spaced starts, as many per poll as the spacing allows.
    pub(crate) fn pacer(&self) -> Pacer {
        let spacing = self.start_spacing_seconds.max(1);
        let per_tick = self.poll_interval_seconds.max(1).div_ceil(spacing);
        Pacer::new(
            seconds(spacing),
            usize::try_from(per_tick).unwrap_or(usize::MAX),
        )
    }

    /// A few calls at once at most: the source's own burst is for Wants.
    pub(crate) fn adopted_budget(&self) -> CallBudget {
        CallBudget::new(self.adopted_calls_per_minute, 10)
    }

    /// A hardlinked Workspace file is the seeding file: a Processor changing it would
    /// change the Download.
    pub fn workspace_methods(&self) -> Vec<PlacementMethod> {
        let methods = self.workspace_storage.methods().iter().copied();
        methods
            .filter(|m| *m != PlacementMethod::Hardlink)
            .collect()
    }

    /// Settings sections have no validate hook, so `main.rs` calls this at startup.
    pub fn validate(&self) -> Vec<ValidationError> {
        const KEY: &str = "engine.workspace_storage";
        let mut errors = self.workspace_storage.validate(KEY);
        let explicit = self.workspace_storage.placement_methods.as_deref();
        if explicit.is_some_and(|methods| methods.contains(&PlacementMethod::Hardlink)) {
            errors.push(ValidationError::new(
                format!("{KEY}.placement_methods"),
                "a Workspace never hardlinks: a Processor would change the seeding file",
            ));
        }
        errors
    }
}

fn seconds(value: u64) -> i64 {
    i64::try_from(value).unwrap_or(i64::MAX)
}

fn backoff(first_minutes: u64, max_minutes: u64) -> Backoff {
    Backoff {
        first: seconds(first_minutes.saturating_mul(60)).max(1),
        max: seconds(max_minutes.saturating_mul(60)),
    }
}

impl SettingsSection for EngineSettings {
    const KEY: &'static str = "engine";

    fn resolve_paths(&mut self, data_dir: &Path) {
        self.workspace_dir = data_dir.join(&self.workspace_dir);
    }
}

#[cfg(test)]
mod tests {
    use bowerbird_core::FilesystemPreset;
    use bowerbird_core::plugin::PlacementMethod::{BlockShare, Copy, Hardlink};

    use super::*;

    fn settings(
        filesystem: FilesystemPreset,
        explicit: Option<Vec<PlacementMethod>>,
    ) -> EngineSettings {
        EngineSettings {
            workspace_storage: Storage {
                filesystem: Some(filesystem),
                placement_methods: explicit,
            },
            ..EngineSettings::default()
        }
    }

    #[test]
    fn a_workspace_never_hardlinks() {
        assert_eq!(
            settings(FilesystemPreset::Plain, None).workspace_methods(),
            [Copy]
        );
        assert_eq!(
            settings(FilesystemPreset::Zfs, None).workspace_methods(),
            [BlockShare, Copy]
        );
        let explicit = settings(FilesystemPreset::Zfs, Some(vec![Hardlink, Copy])).validate();
        let fields: Vec<&str> = explicit.iter().map(|e| e.field.as_str()).collect();
        assert_eq!(fields, ["engine.workspace_storage.placement_methods"]);
    }
}
