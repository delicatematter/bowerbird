//! How this crate's tests call an operation.

use std::path::Path;

use bowerbird_core::id::UserId;
use bowerbird_core::{CallContext, Caller, Registry};
use serde_json::{Value, json};

/// A Media path's `download_folder`: there on every machine, and apart from every test's own.
pub(crate) const DOWNLOADS: &str = "/dev";

/// What `name` answers a signed-in person; a refusal fails the test.
pub(crate) async fn call(app: &crate::App, name: &str, input: Value) -> Value {
    call_on(&app.registry, name, input).await
}

pub(crate) async fn call_on(registry: &Registry, name: &str, input: Value) -> Value {
    answer(registry, Caller::User(UserId::generate()), name, input).await
}

pub(crate) async fn call_as(app: &crate::App, caller: &Caller, name: &str, input: Value) -> Value {
    answer(&app.registry, caller.clone(), name, input).await
}

async fn answer(registry: &Registry, caller: Caller, name: &str, input: Value) -> Value {
    (registry.call(CallContext { caller }, name, input).await)
        .unwrap_or_else(|error| panic!("{name}: {error:?}"))
}

/// The first user, signed in through setup.
pub(crate) async fn first_user(app: &crate::App) -> Caller {
    let email = "ada@example.com".parse().expect("email");
    let session = (app.auth.setup(email, None, "secret".into()).await)
        .expect("setup")
        .expect("no user yet");
    (app.auth.verify(&session).await)
        .expect("verify")
        .expect("signed in")
}

/// Writes each config file missing under `dir` as a new install has it, but Active: most tests are
/// about what Bowerbird fetches.
pub(crate) fn new_install(dir: &Path) {
    let config = dir.join("config");
    if !config.join(bowerbird_settings::SETTINGS_FILE).exists() {
        write_settings(dir, "");
    }
    (crate::start::config_files(&config).write_missing()).expect("the config files");
}

/// Writes `sections`, YAML, as the settings of the app under `dir`, Active where they name no
/// mode.
pub(crate) fn write_settings(dir: &Path, sections: &str) {
    let mut settings: Value = match sections.trim() {
        "" => json!({}),
        sections => serde_saphyr::from_str(sections).expect("YAML"),
    };
    let server =
        (settings.as_object_mut().expect("sections").entry("server")).or_insert_with(|| json!({}));
    (server
        .as_object_mut()
        .expect("the server section")
        .entry("mode"))
    .or_insert_with(|| json!("active"));
    let text = serde_saphyr::to_string(&settings).expect("YAML");
    bowerbird_settings::testing::write_settings(&dir.join("config"), &text);
}
