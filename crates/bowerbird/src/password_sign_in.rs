//! Password sign-in off once OIDC works: only a Session OIDC made may turn it off
//! by a save, which proves OIDC signs that person in; likewise only a password Session turns
//! OIDC off. The settings file and the environment set either way: the way back in when the
//! provider is gone. While both sign in, one `password_sign_in` Warning suggests turning the
//! password off.

use std::collections::BTreeSet;
use std::sync::Arc;

use bowerbird::server_settings::ServerSettings;
use bowerbird_auth::{Auth, AuthSettings};
use bowerbird_core::store::Store;
use bowerbird_core::{Caller, Event, EventBus};
use bowerbird_settings::SettingsSection;
use bowerbird_settings::config::{Joint, JointCheck, JointSave, SaveFieldError};
use serde_json::{Map, Value};
use tokio::sync::broadcast::error::RecvError;

const KEY: &str = "auth.password.enabled";
const OIDC_KEY: &str = "auth.oidc.enabled";

pub(crate) fn auth_in(values: &Map<String, Value>) -> AuthSettings {
    values
        .get(AuthSettings::KEY)
        .and_then(|section| serde_json::from_value::<AuthSettings>(section.clone()).ok())
        .unwrap_or_default()
}

pub(crate) fn has_public_url(values: &Map<String, Value>) -> bool {
    (values.get(ServerSettings::KEY)).is_some_and(|server| server["public_url"].is_string())
}

/// Who may sign in, and where they do, is a person's call: an agent could otherwise let
/// itself or someone else in.
const TOKEN_CHANGES: &str =
    "a Token cannot change who signs in or where: a person does, in the web UI";

/// Settings a Token never changes: all of `auth`, and the address people open with its
/// certificate. No save changes `server.listen`.
const PERSONS: [&str; 4] = [
    AuthSettings::KEY,
    "server.public_url",
    "server.lets_encrypt",
    "server.lets_encrypt_email",
];

/// The keys at or under `key` whose value a save changes; a block added or dropped is one key.
fn changed(before: &Map<String, Value>, after: &Map<String, Value>, key: &str) -> Vec<String> {
    fn at<'a>(values: &'a Map<String, Value>, key: &str) -> &'a Value {
        let mut path = key.split('.');
        let first = path.next().and_then(|section| values.get(section));
        path.fold(first.unwrap_or(&Value::Null), |value, key| &value[key])
    }
    fn walk(before: &Value, after: &Value, key: String, found: &mut Vec<String>) {
        match (before, after) {
            (Value::Object(was), Value::Object(is)) => {
                let keys: BTreeSet<&String> = was.keys().chain(is.keys()).collect();
                for inner in keys {
                    walk(
                        &before[inner],
                        &after[inner],
                        format!("{key}.{inner}"),
                        found,
                    );
                }
            }
            _ if before != after => found.push(key),
            _ => {}
        }
    }
    let mut found = Vec::new();
    walk(at(before, key), at(after, key), key.to_owned(), &mut found);
    found
}

/// OIDC needs `server.public_url`, and someone its lists let in. A way to sign in is never turned off by a Session made with
/// it: password sign-in goes off only from an OIDC Session, OIDC only from a password Session.
/// A Token changes none of [`PERSONS`], nor a Secret under `auth.`.
pub(crate) fn joint_check() -> JointCheck {
    Arc::new(|save: JointSave| {
        Box::pin(async move {
            let (before, after) = (auth_in(&save.before), auth_in(&save.after));
            let password_off = before.password.enabled && !after.password.enabled;
            let oidc_off = before.oidc_on() && !after.oidc_on();
            let mut refused = Vec::new();
            let mut refuse = |key: &str, message: &str| {
                refused.push(SaveFieldError::new(None, None, key, message));
            };
            // Built into the provider's Redirect URL at start. Missing before the save, it
            // refuses none about something else.
            let nowhere = |auth: &AuthSettings, values| auth.oidc_on() && !has_public_url(values);
            if nowhere(&after, &save.after) && !nowhere(&before, &save.before) {
                refuse(
                    OIDC_KEY,
                    "needs server.public_url, to build its Redirect URL",
                );
                refuse("server.public_url", "cannot be empty while auth.oidc is on");
            }
            // An older build's empty lists refuse only a save about signing in.
            let touched =
                password_off || !changed(&save.before, &save.after, "auth.oidc").is_empty();
            if touched
                && after
                    .oidc
                    .as_ref()
                    .is_some_and(|oidc| oidc.enabled && !oidc.allows_someone())
            {
                refuse(
                    "auth.oidc.allowed_emails",
                    "fill in this or allowed_domains, or nobody can sign in with OIDC",
                );
            }
            match save.caller {
                Caller::OidcUser(_) if oidc_off => refuse(
                    OIDC_KEY,
                    "needs a Session made with a password: sign in with a password first",
                ),
                Caller::User(_) if password_off => {
                    refuse(KEY, "needs a Session made by OIDC: sign in with OIDC first");
                }
                Caller::Token { .. } => {
                    let keys = PERSONS
                        .iter()
                        .flat_map(|key| changed(&save.before, &save.after, key));
                    let secrets = (save.secrets.keys())
                        .map(ToString::to_string)
                        .filter(|name| name.starts_with("auth."));
                    for key in keys.chain(secrets).collect::<BTreeSet<_>>() {
                        refuse(&key, TOKEN_CHANGES);
                    }
                }
                _ => {}
            }
            Ok(Joint {
                refused,
                ..Joint::default()
            })
        })
    })
}

/// Keeps the `password_sign_in` Warning open exactly while OIDC lets someone in and a password
/// signs in, and `oidc_allows_no_one` while OIDC runs with both its lists empty.
#[derive(Clone)]
pub(crate) struct PasswordSignIn {
    pub(crate) auth: Auth,
    pub(crate) store: Store,
    pub(crate) bus: EventBus,
}

impl PasswordSignIn {
    pub(crate) async fn check(&self) -> anyhow::Result<()> {
        let no_one = self.auth.oidc_allows_no_one();
        let both = self.auth.oidc_running() && !no_one && self.auth.password_sign_in();
        let logged = (self.store)
            .call(move |connection| {
                let transaction = connection.transaction()?;
                let mut logged = bowerbird_wants::warning::password_sign_in(&transaction, both)?;
                logged.extend(bowerbird_wants::warning::oidc_allows_no_one(
                    &transaction,
                    no_one,
                )?);
                transaction.commit()?;
                Ok(logged)
            })
            .await?;
        for event in logged {
            self.bus.publish(event);
        }
        Ok(())
    }

    /// A failed check is logged: it must not stop the start. Subscribes first, so a save
    /// during the first check is checked again.
    pub(crate) async fn start(self) {
        let mut events = self.bus.subscribe();
        if let Err(error) = self.check().await {
            tracing::warn!(%error, "checking password sign-in");
        }
        tokio::spawn(async move {
            loop {
                match events.recv().await {
                    Ok(logged) if !matches!(logged.event, Event::SettingsSaved { .. }) => {}
                    Ok(_) | Err(RecvError::Lagged(_)) => {
                        if let Err(error) = self.check().await {
                            tracing::warn!(%error, "checking password sign-in");
                        }
                    }
                    Err(RecvError::Closed) => break,
                }
            }
        });
    }
}

#[cfg(test)]
#[allow(clippy::disallowed_methods, reason = "tests set up their own files")]
mod tests {
    use std::path::Path;

    use bowerbird_core::id::{TokenId, UserId};
    use bowerbird_core::{CallContext, Caller};
    use serde_json::{Value, json};

    use bowerbird_auth::OidcButton;

    use super::PasswordSignIn;

    /// OIDC at an issuer nobody calls: these tests sign in by Session only.
    const OIDC: &str = "server:\n  public_url: 'https://bowerbird.example.com'\nauth:\n  oidc:\n    issuer: 'http://127.0.0.1:9'\n    client_id: c\n    client_secret: auth.oidc.client_secret\n    allowed_domains: ['example.com']\n";
    const PASSWORD: &str = "correct horse battery";

    fn with_settings(dir: &Path, settings: &str) -> anyhow::Result<crate::App> {
        let state = dir.join("state");
        std::fs::create_dir_all(&state)?;
        std::fs::write(state.join(bowerbird_settings::SETTINGS_FILE), settings)?;
        crate::try_app_in(dir, crate::SourceConstants::default())
    }

    async fn call(app: &crate::App, caller: &Caller, name: &str, input: Value) -> Value {
        let context = CallContext {
            caller: caller.clone(),
        };
        match app.registry.call(context, name, input).await {
            Ok(answer) => answer,
            Err(error) => json!({"refused": error.message}),
        }
    }

    async fn save_off(app: &crate::App, caller: &Caller) -> Vec<String> {
        let input = json!({"values": {"auth.password.enabled": false}});
        let answer = call(app, caller, "settings_save", input).await;
        (answer["errors"].as_array().expect("errors").iter())
            .map(|error| format!("{}: {}", error["field"], error["message"]))
            .collect()
    }

    /// Ada set up with a password: her id.
    async fn ada(app: &crate::App) -> UserId {
        let email = "ada@example.com".parse().expect("email");
        let session = (app.auth.setup(email, None, PASSWORD.into()).await)
            .expect("setup")
            .expect("no user yet");
        let caller = app.auth.verify(&session).await.expect("verify");
        caller.expect("signed in").user_id().clone()
    }

    async fn password_signs_in(app: &crate::App) -> bool {
        let email = "ada@example.com".parse().expect("email");
        match app.auth.sign_in(email, PASSWORD.into()).await {
            Ok(session) => session.is_some(),
            Err(error) => {
                assert!(
                    error.to_string().contains("auth.password.enabled"),
                    "{error}"
                );
                false
            }
        }
    }

    /// Only a Session made by OIDC turns password sign-in off; a password Session
    /// and a Token are refused. Off, no password signs in or is set, and the Sessions there
    /// stay; on again, the stored password signs in again.
    #[tokio::test]
    async fn only_a_session_made_by_oidc_turns_password_sign_in_off() {
        let dir = tempfile::tempdir().expect("temp dir");
        let app = with_settings(dir.path(), OIDC).expect("starts");
        let ada = ada(&app).await;
        let by_password = Caller::User(ada.clone());
        let token = Caller::Token {
            user: ada.clone(),
            token: TokenId::generate(),
        };
        let by_oidc = Caller::OidcUser(ada.clone());
        let kept = (app
            .auth
            .sign_in("ada@example.com".parse().expect("email"), PASSWORD.into()))
        .await
        .expect("sign-in")
        .expect("signed in");

        let refused = save_off(&app, &by_password).await;
        assert!(
            refused.len() == 1 && refused[0].contains("made by OIDC"),
            "{refused:?}"
        );
        let refused = save_off(&app, &token).await;
        assert!(
            refused.len() == 1 && refused[0].contains("a Token"),
            "{refused:?}"
        );
        assert!(password_signs_in(&app).await, "nothing saved");

        assert_eq!(save_off(&app, &by_oidc).await, Vec::<String>::new());
        assert!(!password_signs_in(&app).await);
        assert!(
            app.auth.verify(&kept).await.expect("verify").is_some(),
            "Sessions stay"
        );
        let added = json!({"email": "bob@example.com", "password": PASSWORD});
        let answer = call(&app, &by_oidc, "user_add", added).await;
        assert!(
            answer["refused"]
                .as_str()
                .is_some_and(|m| m.contains("auth.password.enabled")),
            "{answer}"
        );
        let changed = json!({"password": "another horse battery"});
        let answer = call(&app, &by_oidc, "user_set", changed).await;
        assert!(
            answer["refused"]
                .as_str()
                .is_some_and(|m| m.contains("auth.password.enabled")),
            "{answer}"
        );

        let on = json!({"values": {"auth.password.enabled": true}});
        let answer = call(&app, &by_password, "settings_save", on).await;
        assert_eq!(answer["errors"], json!([]), "{answer}");
        assert!(
            password_signs_in(&app).await,
            "the stored password signs in again"
        );
    }

    /// A save turns it off only while OIDC is on, and OIDC off only while it is on. A settings
    /// file that has both off starts, and a password signs in. The file sets it off without a
    /// Session.
    #[tokio::test]
    async fn password_sign_in_is_off_only_while_oidc_is_on() {
        let by_oidc = Caller::OidcUser(UserId::generate());
        let dir = tempfile::tempdir().expect("temp dir");
        let app = crate::app_in(dir.path());
        let refused = save_off(&app, &by_oidc).await;
        assert!(
            refused.len() == 1 && refused[0].contains("auth.oidc"),
            "{refused:?}"
        );
        drop(app);

        let dir = tempfile::tempdir().expect("temp dir");
        let off = "auth:\n  password:\n    enabled: false\n";
        let app = with_settings(dir.path(), off).expect("starts with both off");
        ada(&app).await;
        assert!(password_signs_in(&app).await, "the only way in");
        let caller = Caller::User(UserId::generate());
        let other = json!({"values": {"auth.token_lifetime": "30d"}});
        assert_eq!(planned(&app, &caller, other).await, [""; 0]);
        drop(app);

        let dir = tempfile::tempdir().expect("temp dir");
        let app = with_settings(
            dir.path(),
            &format!("{OIDC}  password:\n    enabled: false\n"),
        )
        .expect("the file sets it off");
        assert!(!password_signs_in(&app).await);
        let by_password = Caller::User(UserId::generate());
        assert_eq!(
            set_oidc(&app, &by_password, false).await,
            ["auth.password.enabled"]
        );
    }

    async fn set_oidc(app: &crate::App, caller: &Caller, on: bool) -> Vec<String> {
        let input = json!({"values": {"auth.oidc.enabled": on}});
        let answer = call(app, caller, "settings_save", input).await;
        (answer["errors"].as_array().expect("errors").iter())
            .map(|error| error["field"].as_str().expect("field").to_owned())
            .collect()
    }

    async fn oidc_saved(app: &crate::App) -> Value {
        let caller = Caller::User(UserId::generate());
        let answer = call(app, &caller, "settings_get", json!({})).await;
        answer["values"]["auth"]["oidc"].clone()
    }

    /// The other way round: only a Session made with a password turns OIDC off. Off
    /// keeps the provider's settings, so on again needs no retyping.
    #[tokio::test]
    async fn only_a_session_made_with_a_password_turns_oidc_off() {
        let dir = tempfile::tempdir().expect("temp dir");
        let app = with_settings(dir.path(), OIDC).expect("starts");
        let user = UserId::generate();
        let token = Caller::Token {
            user: user.clone(),
            token: TokenId::generate(),
        };
        let by_password = Caller::User(user.clone());
        assert_eq!(
            set_oidc(&app, &Caller::OidcUser(user), false).await,
            ["auth.oidc.enabled"]
        );
        assert_eq!(set_oidc(&app, &token, false).await, ["auth.oidc.enabled"]);
        assert_eq!(
            set_oidc(&app, &by_password, false).await,
            Vec::<String>::new()
        );
        let off = oidc_saved(&app).await;
        assert_eq!(off["enabled"], json!(false), "{off}");
        assert_eq!(off["issuer"], json!("http://127.0.0.1:9"), "kept: {off}");

        assert_eq!(
            set_oidc(&app, &by_password, true).await,
            Vec::<String>::new()
        );
        let on = oidc_saved(&app).await;
        assert_eq!(on["enabled"], json!(true), "{on}");
        assert_eq!(on["client_id"], json!("c"), "{on}");
    }

    /// What an older build stored locks nobody out: its OIDC block, with no `enabled`,
    /// reads as on, and a password signs in.
    #[tokio::test]
    async fn an_older_store_starts_with_oidc_on_and_password_sign_in_on() {
        let dir = tempfile::tempdir().expect("temp dir");
        let app = with_settings(dir.path(), OIDC).expect("starts");
        assert!(app.auth.oidc_running());
        ada(&app).await;
        assert!(password_signs_in(&app).await);
    }

    async fn open(app: &crate::App) -> Vec<Value> {
        let caller = Caller::User(UserId::generate());
        let listed = call(app, &caller, "warning_list", json!({})).await;
        (listed["items"].as_array().expect("items").iter())
            .filter(|warning| warning["kind"] == "password_sign_in")
            .cloned()
            .collect()
    }

    /// One Warning while OIDC runs and a password signs in. Dismissed, it stays so;
    /// password sign-in off closes it.
    #[tokio::test]
    async fn one_warning_suggests_turning_the_password_off() {
        let dir = tempfile::tempdir().expect("temp dir");
        let app = with_settings(dir.path(), OIDC).expect("starts");
        let check = PasswordSignIn {
            auth: app.auth.clone(),
            store: app.store.clone(),
            bus: bowerbird_core::EventBus::default(),
        };
        check.check().await.expect("checked");
        check.check().await.expect("checked again");
        let warnings = open(&app).await;
        assert_eq!(warnings.len(), 1, "{warnings:?}");
        let caller = Caller::OidcUser(UserId::generate());
        let dismiss = json!({"warning_id": warnings[0]["id"]});
        call(&app, &caller, "warning_dismiss", dismiss).await;
        check.check().await.expect("checked");
        let warnings = open(&app).await;
        assert!(
            warnings.len() == 1 && warnings[0]["dismissed"].is_object(),
            "{warnings:?}"
        );

        assert_eq!(save_off(&app, &caller).await, Vec::<String>::new());
        check.check().await.expect("checked");
        assert_eq!(open(&app).await, Vec::<Value>::new());
    }

    /// A save needs one list filled in. A stored OIDC with both empty still starts, raises one
    /// Warning and refuses no save about something else; filled in, the Warning closes.
    #[tokio::test]
    async fn oidc_needs_an_email_or_a_domain_to_let_in() {
        const NEITHER: &str = "auth.oidc.allowed_emails";
        let person = Caller::User(UserId::generate());
        let dir = tempfile::tempdir().expect("temp dir");
        let app = with_settings(dir.path(), OIDC).expect("starts");
        let set = |key: &str, value: Value| json!({"values": {key: value}});
        let none = set("auth.oidc.allowed_domains", json!([]));
        assert_eq!(planned(&app, &person, none).await, [NEITHER]);
        let email = json!({"values": {"auth.oidc.allowed_domains": [],
            "auth.oidc.allowed_emails": ["ada@example.com"]}});
        assert_eq!(planned(&app, &person, email).await, [""; 0]);
        let typo = set("auth.oidc.allowed_emails", json!(["ada"]));
        assert_eq!(
            planned(&app, &person, typo).await,
            ["auth.oidc.allowed_emails.0"]
        );
        drop(app);

        let dir = tempfile::tempdir().expect("temp dir");
        let stored = OIDC.replace("['example.com']", "[]");
        let app = with_settings(dir.path(), &stored).expect("starts with both empty");
        ada(&app).await;
        assert!(password_signs_in(&app).await);
        let check = PasswordSignIn {
            auth: app.auth.clone(),
            store: app.store.clone(),
            bus: bowerbird_core::EventBus::default(),
        };
        check.check().await.expect("checked");
        check.check().await.expect("checked again");
        assert_eq!(kinds(&app).await, ["oidc_allows_no_one"]);
        let other = set("auth.token_lifetime", json!("30d"));
        assert_eq!(planned(&app, &person, other).await, [""; 0]);
        let renamed = set("auth.oidc.provider_name", json!("Example"));
        assert_eq!(planned(&app, &person, renamed).await, [NEITHER]);
        let off = set("auth.oidc.enabled", json!(false));
        assert_eq!(planned(&app, &person, off).await, [""; 0]);
        let filled = set("auth.oidc.allowed_domains", json!(["example.com"]));
        let answer = call(&app, &person, "settings_save", filled).await;
        assert_eq!(answer["errors"], json!([]), "{answer}");
        drop((check, app));

        // OIDC is built at start.
        let app = crate::app_in(dir.path());
        let check = PasswordSignIn {
            auth: app.auth.clone(),
            store: app.store.clone(),
            bus: bowerbird_core::EventBus::default(),
        };
        check.check().await.expect("checked");
        assert_eq!(kinds(&app).await, ["password_sign_in"]);
    }

    /// Beside a password, the OIDC button comes once setup is ended, not at the first account or Media path.
    #[tokio::test]
    async fn the_oidc_button_comes_once_setup_is_ended() {
        let dir = tempfile::tempdir().expect("temp dir");
        let app = with_settings(dir.path(), OIDC).expect("starts");
        app.engine.begin_onboarding().await;
        let button = || async { app.auth.oidc_button().await.expect("read") };
        let person = Caller::User(UserId::generate());
        let secret = json!({"secrets": {"auth.oidc.client_secret": "s"}});
        let saved = call(&app, &person, "settings_save", secret).await;
        assert_eq!(saved["errors"], json!([]), "{saved}");
        assert_eq!(button().await, OidcButton::Absent, "no account");
        ada(&app).await;
        assert_eq!(button().await, OidcButton::Absent, "no Media path");
        let media = dir.path().join("media");
        std::fs::create_dir_all(&media).expect("made");
        crate::onboarding_steps::save_media_paths(&app.registry, &[("media", &media)]).await;
        assert_eq!(button().await, OidcButton::Absent, "not ended");
        call(&app, &person, "onboarding_skip", json!({})).await;
        assert_eq!(button().await, OidcButton::Enabled, "ended");
    }

    /// The open Warnings' kinds.
    async fn kinds(app: &crate::App) -> Vec<String> {
        let caller = Caller::User(UserId::generate());
        let answer = call(app, &caller, "warning_list", json!({})).await;
        (answer["items"].as_array().expect("items").iter())
            .map(|warning| warning["kind"].as_str().expect("kind").to_owned())
            .collect()
    }

    async fn planned(app: &crate::App, caller: &Caller, mut input: Value) -> Vec<String> {
        input["plan"] = json!(true);
        let answer = call(app, caller, "settings_save", input).await;
        (answer["errors"].as_array().expect("errors").iter())
            .map(|error| error["field"].as_str().expect("field").to_owned())
            .collect()
    }

    /// As for users: a Token names neither who vouches for them nor whom they may be. A
    /// person signed in does.
    #[tokio::test]
    async fn a_token_does_not_change_who_signs_in() {
        let user = UserId::generate();
        let person = Caller::User(user.clone());
        let token = Caller::Token {
            user,
            token: TokenId::generate(),
        };
        let dir = tempfile::tempdir().expect("temp dir");
        let app = with_settings(dir.path(), OIDC).expect("starts");
        for (key, value) in [
            ("auth.oidc.issuer", json!("https://elsewhere.example.org")),
            ("auth.oidc.client_id", json!("d")),
            ("auth.oidc.allowed_domains", json!(["example.org"])),
            ("auth.oidc.allowed_emails", json!(["eve@example.org"])),
            ("auth.password.tries", json!("1000/m")),
            ("auth.password.hourly_tries", json!("1000/h")),
            ("auth.token_lifetime", json!("3650d")),
            ("server.public_url", json!("https://elsewhere.example.org")),
            ("server.lets_encrypt.enabled", json!(false)),
            ("server.lets_encrypt_email", json!("eve@example.org")),
        ] {
            let input = json!({"values": {key: value}});
            assert_eq!(planned(&app, &token, input.clone()).await, [key]);
            assert_eq!(planned(&app, &person, input).await, [""; 0], "{key}");
        }
        let secret = json!({"secrets": {"auth.oidc.client_secret": "made-up"}});
        assert_eq!(
            planned(&app, &token, secret.clone()).await,
            ["auth.oidc.client_secret"]
        );
        assert_eq!(planned(&app, &person, secret).await, [""; 0]);
        let other = json!({"values": {"server.log_level": "debug"}, "secrets": {"spare": "x"}});
        assert_eq!(planned(&app, &token, other).await, [""; 0]);
        drop(app);

        let dir = tempfile::tempdir().expect("temp dir");
        let settings = "server:\n  public_url: 'https://bowerbird.example.com'\n";
        let app = with_settings(dir.path(), settings).expect("starts");
        let on = json!({
            "values": {"auth.oidc": {"enabled": true, "issuer": "https://elsewhere.example.org",
                "client_id": "c", "client_secret": "auth.oidc.client_secret",
                "allowed_emails": ["ada@example.com"]}},
            "secrets": {"auth.oidc.client_secret": "made-up"}});
        assert_eq!(
            planned(&app, &token, on.clone()).await,
            ["auth.oidc", "auth.oidc.client_secret"]
        );
        assert_eq!(planned(&app, &person, on).await, [""; 0]);
    }

    #[tokio::test]
    async fn the_signing_key_is_no_client_secret() {
        let dir = tempfile::tempdir().expect("temp dir");
        let app = with_settings(dir.path(), OIDC).expect("starts");
        let by = Caller::User(UserId::generate());
        let input = json!({"values": {"auth.oidc.client_secret": "auth.session_signing_key"}});
        assert_eq!(planned(&app, &by, input).await, ["auth.oidc.client_secret"]);
    }
}
