//! Automations: a trigger and a Rhai script that answers what to do. Conditions and
//! actions make the script; [`docs/architecture/automations.md`] has the design.

mod automation_config;
pub mod automation_config_patches;
mod code;
mod event;
mod run;
mod samples;
mod shipped;
#[cfg(test)]
mod tests;
mod webhook;
mod webhook_key;

pub use automation_config::{Actions, Automation, Combine, Trigger};
pub use code::generate;
pub use event::{AutomationEvent, ReleaseValues};
pub use run::{Action, AddSteps, FUNCTIONS, Run, Step, run, shown, too_long};
pub use samples::{Sample, SampleOutcome, held_words, release_like, samples, test};
pub use shipped::SHIPPED;
pub use webhook::{Webhook, WebhookBody, WebhookRequest};
pub use webhook_key::{Jwk, KeyError, PublicKey, SIGNATURE_HEADER, WebhookKey};
