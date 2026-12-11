use std::path::{Path, PathBuf};
use std::time::Duration;

use bowerbird_core::plugin::PlacementMethod;
use bowerbird_core::{Storage, ValidationError};
use bowerbird_settings::SettingsSection;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::schedule::{Backoff, Fresh, Pacer, RefreshIntervals};
use crate::stall::StallLimits;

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
    /// How long after a Part's last Job the worker searches it again on its own. Doubles
    /// with every Job in a row that ended without the Part (nothing acceptable, shadowed,
    /// or a failed grab).
    pub search_interval_minutes: u64,
    /// The most that wait grows to.
    pub search_max_interval_minutes: u64,
    /// For this many days after a Part comes out, it is searched every
    /// `fresh_interval_minutes` instead, as that is when its Releases appear.
    pub fresh_days: u64,
    /// Zero: as often as the pacer allows.
    pub fresh_interval_minutes: u64,
    /// How long after a failed try the worker matches a pending Want again; doubles with
    /// every try.
    pub match_interval_minutes: u64,
    /// The most that wait grows to.
    pub match_max_interval_minutes: u64,
    /// At least this long between two searches, and between two matches, the worker
    /// starts on its own, so hundreds of Wants never burst at an Indexer or the metadata
    /// source.
    pub start_spacing_seconds: u64,
    /// How long after an available Part's last Job the worker looks for an upgrade while
    /// its media file is below the Profile's cutoff. Doubles with every search in a row
    /// that found nothing better. Missing Parts always go first; `want_search` ignores it.
    pub upgrade_interval_hours: u64,
    /// The most that wait grows to.
    pub upgrade_max_interval_hours: u64,
    /// How often the worker asks the metadata source again about each matched show, for
    /// newly announced episodes and changed air dates. Paced with matches.
    pub refresh_interval_hours: u64,
    /// The same for a show the metadata source says has ended: it rarely changes.
    pub ended_refresh_interval_hours: u64,
    /// A Download the client says is downloading that makes no progress for this long is
    /// given up: its Release is refused and the Job tries the next. Fractional, unlike the
    /// other durations, so stubs_flow can stall a Download in about a second.
    pub stall_minutes: f64,
    /// The same for a Download that never got any data: no peers, or a magnet whose
    /// metadata never came.
    pub stall_unstarted_minutes: f64,
    /// After this many Releases refused in a row for a Part, it goes `needs_help` and is
    /// not searched until its Refusals are cleared.
    pub max_failures: u32,
}

impl Default for EngineSettings {
    fn default() -> Self {
        Self {
            shadow: true,
            poll_interval_seconds: 30,
            workspace_dir: PathBuf::from("workspaces"),
            workspace_storage: Storage::default(),
            search_interval_minutes: 6 * 60,
            search_max_interval_minutes: 2 * 24 * 60,
            fresh_days: 2,
            fresh_interval_minutes: 30,
            match_interval_minutes: 60,
            match_max_interval_minutes: 24 * 60,
            start_spacing_seconds: 60,
            upgrade_interval_hours: 24,
            upgrade_max_interval_hours: 7 * 24,
            refresh_interval_hours: 24,
            ended_refresh_interval_hours: 7 * 24,
            stall_minutes: 60.0,
            stall_unstarted_minutes: 20.0,
            max_failures: 3,
        }
    }
}

impl EngineSettings {
    pub(crate) fn search_backoff(&self) -> Backoff {
        backoff(
            self.search_interval_minutes,
            self.search_max_interval_minutes,
        )
    }

    /// For a Part first out on `out_day` (days since 1970-01-01); `None` with
    /// `fresh_days: 0`.
    pub(crate) fn fresh(&self, out_day: Option<i64>) -> Option<Fresh> {
        if self.fresh_days == 0 {
            return None;
        }
        let window = seconds(self.fresh_days.saturating_mul(86_400));
        Some(Fresh {
            until: out_day?.saturating_mul(86_400).saturating_add(window),
            interval: seconds(self.fresh_interval_minutes.saturating_mul(60)).max(1),
        })
    }

    /// Zero is allowed: a Part then gets an upgrade search at every chance the pacer gives.
    pub(crate) fn upgrade_backoff(&self) -> Backoff {
        let hours = |h: u64| seconds(h.saturating_mul(3600));
        Backoff {
            first: hours(self.upgrade_interval_hours),
            max: hours(self.upgrade_max_interval_hours),
        }
    }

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

    /// Valid once `validate` passed; anything else reads as never stalling.
    pub(crate) fn stall_limits(&self) -> StallLimits {
        let limit =
            |minutes: f64| Duration::try_from_secs_f64(minutes * 60.0).unwrap_or(Duration::MAX);
        StallLimits {
            stalled: limit(self.stall_minutes),
            unstarted: limit(self.stall_unstarted_minutes),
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
        for (key, minutes) in [
            ("engine.stall_minutes", self.stall_minutes),
            (
                "engine.stall_unstarted_minutes",
                self.stall_unstarted_minutes,
            ),
        ] {
            if !(minutes.is_finite() && minutes > 0.0) {
                errors.push(ValidationError::new(key, "must be a number above 0"));
            }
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
                filesystem,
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
