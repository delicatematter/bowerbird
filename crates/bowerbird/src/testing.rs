//! How this crate's tests call an operation.

use bowerbird_core::id::UserId;
use bowerbird_core::{CallContext, Caller, Registry};
use serde_json::Value;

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
