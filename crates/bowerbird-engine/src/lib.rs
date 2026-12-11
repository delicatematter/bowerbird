//! The engine: Jobs that walk one Part through the Stages over the plugin points,
//! recording a step result for every Step. Shadow mode stops after Decide.

mod decide;
mod engine;
mod engine_settings;
mod job;
mod operations;
mod plugins;

pub use engine::Engine;
pub use engine_settings::EngineSettings;
pub use job::{Job, JobState, MIGRATIONS, Stage, StepOutcome, StepResult};
pub use operations::register;
pub use plugins::{Named, Plugins, RuleChain, RuleChains};
