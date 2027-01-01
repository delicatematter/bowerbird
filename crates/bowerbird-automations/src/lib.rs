//! Automations: a trigger and a Rhai script that answers what to do. The form makes the
//! script; [`docs/architecture/automations.md`] has the design.

mod automation;
mod code;
mod event;
mod run;
mod samples;
mod shipped;
#[cfg(test)]
mod tests;
mod webhook;
mod webhook_key;

pub use automation::{Automation, AutomationForm, Trigger};
pub use code::generate;
pub use event::{AutomationEvent, ReleaseValues};
pub use run::{Action, AddSteps, FUNCTIONS, Run, Step, run, shown, too_long};
pub use samples::{Sample, SampleOutcome, held_words, release_like, samples, test};
pub use shipped::{PATCHES, SHIPPED};
pub use webhook::{Webhook, WebhookBody, WebhookRequest};
pub use webhook_key::{Jwk, KeyError, PublicKey, SIGNATURE_HEADER, WebhookKey};
