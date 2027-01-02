//! The engine: Jobs that walk their Parts through the Stages over the plugin points,
//! recording a step result for every Step.

mod automated;
mod beside;
mod cleaning_up;
mod cleanup;
mod cleanup_settings;
mod client_switch;
mod cross_seed;
mod decide;
mod download_settings;
mod engine;
mod engine_settings;
mod feed;
mod first_lookup;
mod follow;
mod gauges;
mod held_rate;
mod hit_and_run;
mod job;
mod judged_library;
mod last_search;
mod library_search;
mod links;
mod live_progress;
mod loaded;
mod match_attempt;
mod matching_settings;
mod moving;
mod operations;
mod own_folder;
mod pacing;
mod partial;
mod pick;
mod placing;
mod plugins;
mod refusal;
mod release_rank;
mod same_file;
mod schedule_settings;
pub mod schedules;
mod scoring_settings;
mod security_settings;
mod seeding;
mod shadow_plan;
mod stall;
mod storage_settings;
mod task;
mod task_handlers;
mod title_update;
mod tracker_line;
mod transfer;
mod tuning;
mod verify;
mod webhook_task;

pub use cleanup_settings::CleanupSettings;
pub use decide::{ReleaseMeasure, tracker_order_of};
pub use download_settings::DownloadSettings;
pub use engine::{Engine, held_facts, held_measured, judged_of, looks_for_better};
pub use engine_settings::{EngineSettings, chain_settings_of, languages_of};
pub use feed::{Feed, forget_feed};
pub use follow::{Polls, StoredFeedPaces};
pub use job::{
    JUDGED_NOT_TAKEN, Job, JobState, Stage, StepOutcome, StepResult, TABLES,
    history as job_history, rename_profile,
};
pub use match_attempt::MatchAttempt;
pub use matching_settings::MatchingSettings;
pub use moving::{MoveFile, MoveMethod, MoveRefusal, MoveRefused, TitleMoveOutput};
pub use operations::register;
pub use pacing::PastJob;
pub use pick::{ListedRelease, TitleListReleasesInput, TitleListReleasesOutput, decide_of};
pub use plugins::{
    CrossSeedTo, CrossSeeding, DownloadClientNow, FormerClient, HitAndRunThreshold, Indexers,
    MustFinish, Plugins, SearchedFor, SeedingRules, has_indexer, is_searched,
};
pub use refusal::{FailedLink, Refusal};
pub use release_rank::RankedRelease;
pub use schedule_settings::ScheduleSettings;
pub use scoring_settings::{ScoringSettings, scoring_of};
pub use security_settings::SecuritySettings;
pub use storage_settings::StorageSettings;
pub use task::{
    OWN, Task, TaskAdded, TaskChange, TaskListInput, TaskListOutput, TaskState, first_searches,
};
pub use tuning::{Estimate, Replacement, Tuning, TuningWork};
pub use webhook_task::cancel_dropped as cancel_dropped_webhooks;
