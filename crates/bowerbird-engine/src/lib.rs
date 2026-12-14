//! The engine: Jobs that walk their Parts through the Stages over the plugin points,
//! recording a step result for every Step.

mod decide;
mod download_settings;
mod engine;
mod engine_settings;
mod feed;
mod follow;
mod gauges;
mod indexer_settings;
mod job;
mod live_progress;
mod match_attempt;
mod operations;
mod pacing;
mod placing;
mod plugins;
mod refusal;
mod seeding;
mod stall;
mod transfer;
mod verify;

pub use decide::indexer_priorities_of;
pub use download_settings::{AfterPlacing, DownloadSettings};
pub use engine::{Engine, MissingSearch, judged_of};
pub use engine_settings::EngineSettings;
pub use feed::Feed;
pub use follow::Polls;
pub use indexer_settings::IndexerSettings;
pub use job::{Job, JobState, Stage, StepOutcome, StepResult, TABLES, history as job_history};
pub use match_attempt::MatchAttempt;
pub use operations::register;
pub use pacing::PastJob;
pub use plugins::{Indexers, Plugins, has_indexer};
pub use refusal::Refusal;
