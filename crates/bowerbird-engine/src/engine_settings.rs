use std::path::{Path, PathBuf};

use bowerbird_core::plugin::PlacementMethod;
use bowerbird_core::{FilesystemPreset, Storage};
use bowerbird_settings::SettingsSection;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::pacing::{Backoff, CallBudget, Pacer};

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct EngineSettings {
    /// Constant: how often the worker looks at unfinished Jobs when nothing wakes it.
    #[serde(skip)]
    pub poll_interval_seconds: u64,
    /// Where a Job makes its Workspace, a copy of the Download that unpacking and other Processors
    /// change while the original keeps seeding; one folder per Job. A relative path starts at
    /// the state folder. On the Download's filesystem the copy shares blocks instead of taking
    /// space.
    pub workspace_dir: PathBuf,
    /// How files are copied into a Workspace. Never by hardlink: a Processor would change the
    /// seeding file.
    pub workspace_storage: Storage,
    /// Constant: the first wait before a Want or adopted Title that failed to match is tried
    /// again; it doubles with every failed try.
    #[serde(skip)]
    pub match_interval_minutes: u64,
    /// Constant: the longest that wait grows to.
    #[serde(skip)]
    pub match_max_interval_minutes: u64,
    /// Constant: the least time between two searches for missing Parts, and between two
    /// matches of new Wants, so many Wants never burst at the Indexers or the metadata source.
    #[serde(skip)]
    pub start_spacing_seconds: u64,
    /// Constant: metadata source calls a minute spent matching adopted Titles, apart from
    /// Wants; capped at start to the source's Rate limit.
    #[serde(skip)]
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
            // Never probed: unset already meant zfs.
            workspace_storage: Storage {
                filesystem: Some(FilesystemPreset::Zfs),
            },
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

    fn resolve_paths(&mut self, state: &Path) {
        self.workspace_dir = state.join(&self.workspace_dir);
    }
}

#[cfg(test)]
mod tests {
    use bowerbird_core::plugin::PlacementMethod::{BlockShare, Copy};

    use super::*;

    fn settings(filesystem: FilesystemPreset) -> EngineSettings {
        EngineSettings {
            workspace_storage: Storage {
                filesystem: Some(filesystem),
            },
            ..EngineSettings::default()
        }
    }

    #[test]
    fn a_workspace_never_hardlinks() {
        assert_eq!(
            settings(FilesystemPreset::Plain).workspace_methods(),
            [Copy]
        );
        assert_eq!(
            settings(FilesystemPreset::Zfs).workspace_methods(),
            [BlockShare, Copy]
        );
    }
}
