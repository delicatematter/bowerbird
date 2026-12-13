use std::path::{Path, PathBuf};

use bowerbird_core::plugin::PlacementMethod;
use bowerbird_core::{Storage, ValidationError};
use bowerbird_settings::SettingsSection;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::pacing::{Backoff, CallBudget, Pacer};

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct EngineSettings {
    /// How often Bowerbird looks at unfinished Jobs: Downloads in progress, and Jobs another
    /// process started.
    pub poll_interval_seconds: u64,
    /// Where a Job makes its Workspace, a copy of the Download that unpacking and other Processors
    /// change while the original keeps seeding; one folder per Job. A relative path starts at
    /// `paths.data_dir`. On the Download's filesystem the copy shares blocks instead of taking
    /// space.
    pub workspace_dir: PathBuf,
    /// How files are copied into a Workspace. Never by hardlink: a Processor would change the
    /// seeding file.
    pub workspace_storage: Storage,
    /// How long Bowerbird waits after a Want or an adopted Title failed to match at the metadata
    /// source before it tries again; the wait doubles with every failed try.
    pub match_interval_minutes: u64,
    /// The longest the wait between two tries to match grows to.
    pub match_max_interval_minutes: u64,
    /// The least time between two searches Bowerbird starts for missing Parts, and between two
    /// matches of new Wants, so many Wants never burst at the Indexers or the metadata source. The
    /// comb has its own pace.
    pub start_spacing_seconds: u64,
    /// Metadata source calls a minute Bowerbird spends matching Titles a Library scan adopted,
    /// apart from Wants, so a large library fills in without holding them up. Never more than the
    /// source's Rate limit.
    pub adopted_calls_per_minute: u32,
    /// After this many Releases in a row are refused for a Part, Bowerbird stops searching for it
    /// and marks it needs help until its Refusals are cleared.
    pub max_failures: u32,
    /// Whether removing a Title from the Library also deletes its media files from disk; subtitles,
    /// artwork and folders stay. Off: its files stay on disk.
    pub delete_removed_files: bool,
    /// Whether to place a video whose container Bowerbird cannot read, such as a disc image or
    /// folder (ISO, `VIDEO_TS`, `BDMV`), WMV or FLV, checking only its size against the Profile.
    /// Off: such a Release is refused.
    pub place_unchecked: bool,
}

impl Default for EngineSettings {
    fn default() -> Self {
        Self {
            poll_interval_seconds: 30,
            workspace_dir: PathBuf::from("workspaces"),
            workspace_storage: Storage::default(),
            match_interval_minutes: 60,
            match_max_interval_minutes: 24 * 60,
            start_spacing_seconds: 60,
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

    fn invalid(&self) -> Vec<ValidationError> {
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

    fn validate(&self) -> Vec<ValidationError> {
        self.invalid()
    }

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
        let explicit = settings(FilesystemPreset::Zfs, Some(vec![Hardlink, Copy])).invalid();
        let fields: Vec<&str> = explicit.iter().map(|e| e.field.as_str()).collect();
        assert_eq!(fields, ["engine.workspace_storage.placement_methods"]);
    }
}
