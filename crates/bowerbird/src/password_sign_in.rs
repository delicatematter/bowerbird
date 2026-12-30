//! Password sign-in off once `auth.provider` works: only someone signed in through that provider
//! may turn it off by a save, which proves the provider signs that person in; likewise only a
//! password Session leaves the provider. The settings file and the environment set either way: the
//! way back in when the provider is gone. While both sign in, one `password_sign_in` Warning
//! suggests turning the password off.

use std::collections::BTreeSet;
use std::sync::Arc;

use bowerbird::server_settings::ServerSettings;
use bowerbird_auth::{Auth, AuthSettings, SignInProvider};
use bowerbird_core::config::changed_values;
use bowerbird_core::store::Store;
use bowerbird_core::{Caller, Event, EventBus};
use bowerbird_settings::SettingsSection;
use bowerbird_settings::config::{Joint, JointCheck, JointSave, SaveFieldError};
use bowerbird_wants::warning;
use serde_json::{Map, Value};
use tokio::sync::broadcast::error::RecvError;

use crate::warning_checks;

const KEY: &str = "auth.password.enabled";
const PROVIDER_KEY: &str = "auth.provider";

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
    "a token cannot change who signs in or where: a person does, in the web UI";

/// Settings a Token never changes: all of `auth`, and the address people open with its
/// certificate. No save changes `server.listen`.
const PERSONS: [&str; 3] = [
    AuthSettings::KEY,
    "server.public_url",
    "server.custom_certificate",
];

/// What decides who the provider lets in.
const SIGN_IN: [&str; 8] = [
    "auth.provider",
    "auth.oidc",
    "auth.google_iap",
    "auth.cloudflare_access",
    "auth.pomerium",
    "auth.aws",
    "auth.allowed_emails",
    "auth.allowed_domains",
];

/// The keys at or under `key` whose value a save changes; a block added or dropped is one key.
fn changed(before: &Map<String, Value>, after: &Map<String, Value>, key: &str) -> Vec<String> {
    let at = |values: &Map<String, Value>| {
        let pointer = format!("/{}", key.replace('.', "/"));
        Value::Object(values.clone()).pointer(&pointer).cloned()
    };
    let (from, to) = (
        at(before).unwrap_or_default(),
        at(after).unwrap_or_default(),
    );
    (changed_values(key, &from, &to, &[]).into_iter())
        .map(|changed| changed.key)
        .collect()
}

/// OIDC needs `server.public_url`, and any provider someone the lists let in. A way to sign in is
/// never turned off by someone who came in through it: password sign-in goes off only for someone
/// signed in through the provider, and the provider only for someone signed in with a password.
/// With passwords off, someone the proxy signed in has no Session that outlives a wrong save, as
/// OIDC's has: a save that would sign them out is refused.
/// A Token changes none of [`PERSONS`], nor a Secret under `auth.`.
pub(crate) fn joint_check(auth: Auth) -> JointCheck {
    Arc::new(move |save: JointSave| {
        let auth = auth.clone();
        Box::pin(async move {
            let (before, after) = (auth_in(&save.before), auth_in(&save.after));
            let password_off = before.password.enabled && !after.password.enabled;
            let provider = after.provider;
            let provider_left =
                before.provider != SignInProvider::None && before.provider != provider;
            let through_provider = match save.caller {
                Caller::OidcUser(_) => before.provider == SignInProvider::Oidc,
                Caller::ProxyUser(_) => before.provider != SignInProvider::Oidc,
                _ => false,
            };
            let mut refused = Vec::new();
            let mut refuse = |key: &str, message: &str| {
                refused.push(SaveFieldError::new(None, None, key, message));
            };
            // Built into the provider's Redirect URL at start. Missing before the save, it
            // refuses none about something else.
            let nowhere = |auth: &AuthSettings, values| auth.oidc_on() && !has_public_url(values);
            if nowhere(&after, &save.after) && !nowhere(&before, &save.before) {
                refuse(
                    PROVIDER_KEY,
                    "OIDC needs server.public_url, to build its Redirect URL",
                );
                refuse(
                    "server.public_url",
                    "cannot be empty while auth.provider is OIDC",
                );
            }
            // Lists a settings file left empty refuse only a save about signing in.
            let touched = password_off
                || SIGN_IN
                    .iter()
                    .any(|key| !changed(&save.before, &save.after, key).is_empty());
            if touched && provider != SignInProvider::None && !after.allows_someone() {
                refuse(
                    "auth.allowed_emails",
                    "fill in this or allowed_domains, or nobody can sign in",
                );
            }
            if touched {
                let public = after.public_domains();
                for (index, domain) in public {
                    refuse(
                        &format!("auth.allowed_domains.{index}"),
                        &format!(
                            "Anyone can get an email at {domain}. List people in allowed_emails."
                        ),
                    );
                }
            }
            if let Caller::ProxyUser(user) = &save.caller
                && !after.password.enabled
                && !provider_left
            {
                let own = format!(
                    "auth.{}",
                    save.after[AuthSettings::KEY]["provider"]
                        .as_str()
                        .unwrap_or_default()
                );
                for key in changed(&save.before, &save.after, &own) {
                    refuse(
                        &key,
                        "you came in through this: turn on auth.password.enabled first",
                    );
                }
                if after.allows_someone() && !auth.lets_in(&after, user).await? {
                    refuse(
                        "auth.allowed_emails",
                        "add your own email here or its domain to allowed_domains, or you cannot sign in",
                    );
                }
            }
            match save.caller {
                Caller::OidcUser(_) | Caller::ProxyUser(_) if provider_left => refuse(
                    PROVIDER_KEY,
                    "needs a session made with a password: sign in with a password first",
                ),
                Caller::User(_) | Caller::OidcUser(_) | Caller::ProxyUser(_)
                    if password_off && !through_provider =>
                {
                    refuse(KEY, "sign in through the provider first");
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

/// Keeps the `password_sign_in` Warning open exactly while the provider lets someone in and
/// a password signs in, and `provider_allows_no_one` while it runs with both lists empty.
#[derive(Clone)]
pub(crate) struct PasswordSignIn {
    pub(crate) auth: Auth,
    pub(crate) store: Store,
    pub(crate) bus: EventBus,
}

impl PasswordSignIn {
    pub(crate) async fn check(&self) -> anyhow::Result<()> {
        let no_one = self.auth.provider_allows_no_one();
        let both = self.auth.provider_running() && !no_one && self.auth.password_sign_in();
        warning_checks::store_and_publish(&self.store, &self.bus, move |c| {
            let mut logged = warning::password_sign_in(c, both)?;
            logged.extend(warning::provider_allows_no_one(c, no_one)?);
            Ok(logged)
        })
        .await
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
                    Ok(logged) if !matches!(logged.event, Event::ConfigUpdated { .. }) => {}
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
    const OIDC: &str = "server:\n  public_url: 'https://bowerbird.example.com'\nauth:\n  provider: oidc\n  allowed_domains: ['example.com']\n  oidc:\n    issuer: 'http://127.0.0.1:9'\n    client_id: c\n    client_secret: auth.oidc.client_secret\n";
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
            scopes: bowerbird_core::TokenScope::ALL.iter().copied().collect(),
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
            refused.len() == 1 && refused[0].contains("through the provider"),
            "{refused:?}"
        );
        let refused = save_off(&app, &token).await;
        assert!(
            refused.len() == 1 && refused[0].contains("a token"),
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
            refused.len() == 1 && refused[0].contains("provider"),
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
        let input = json!({"values": {"auth.provider": if on { "oidc" } else { "none" }}});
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
            scopes: bowerbird_core::TokenScope::ALL.iter().copied().collect(),
        };
        let by_password = Caller::User(user.clone());
        assert_eq!(
            set_oidc(&app, &Caller::OidcUser(user), false).await,
            ["auth.provider"]
        );
        assert_eq!(set_oidc(&app, &token, false).await, ["auth.provider"]);
        assert_eq!(
            set_oidc(&app, &by_password, false).await,
            Vec::<String>::new()
        );
        let off = oidc_saved(&app).await;
        assert_eq!(off["issuer"], json!("http://127.0.0.1:9"), "kept: {off}");

        assert_eq!(
            set_oidc(&app, &by_password, true).await,
            Vec::<String>::new()
        );
        let on = oidc_saved(&app).await;
        assert_eq!(on["client_id"], json!("c"), "{on}");
    }

    /// The same rules for a proxy: it is left only from a password, and the password is turned
    /// off only by someone the proxy signed in. A sign-in OIDC once made proves neither.
    #[tokio::test]
    async fn a_proxy_and_the_password_are_each_turned_off_only_from_the_other() {
        const POMERIUM: &str = "auth:\n  provider: pomerium\n  allowed_domains: ['example.com']\n  pomerium:\n    url: 'https://127.0.0.1:9'\n";
        const PASSWORD_KEY: &str = "auth.password.enabled";
        const PROVIDER: &str = "auth.provider";
        let dir = tempfile::tempdir().expect("temp dir");
        let app = with_settings(dir.path(), POMERIUM).expect("starts");
        let user = ada(&app).await;
        let by_password = Caller::User(user.clone());
        let by_oidc = Caller::OidcUser(user.clone());
        let by_proxy = Caller::ProxyUser(user);
        assert!(app.auth.provider_running());
        let password_off = json!({"values": {PASSWORD_KEY: false}});
        let none = json!({"values": {PROVIDER: "none"}});
        let google = json!({"values": {PROVIDER: "google_iap",
            "auth.google_iap.audience": "/projects/1/apps/x"}});
        for (caller, input, refused) in [
            (&by_proxy, &password_off, &[][..]),
            (&by_password, &password_off, &[PASSWORD_KEY]),
            (&by_oidc, &password_off, &[PASSWORD_KEY]),
            (&by_password, &none, &[]),
            (&by_password, &google, &[]),
            (&by_proxy, &none, &[PROVIDER]),
            (&by_oidc, &none, &[PROVIDER]),
            (&by_proxy, &google, &[PROVIDER]),
        ] {
            let got = planned(&app, caller, input.clone()).await;
            assert_eq!(got, refused, "{caller:?} {input}");
        }
        let nobody = json!({"values": {"auth.allowed_domains": []}});
        assert_eq!(
            planned(&app, &by_password, nobody).await,
            ["auth.allowed_emails"]
        );
        let both = json!({"values": {PASSWORD_KEY: false, PROVIDER: "none"}});
        assert_eq!(planned(&app, &by_password, both).await, [PASSWORD_KEY]);
    }

    /// With passwords off the proxy is the only way in, so a save may not close it on the one who
    /// makes it. A Session outlives the save, and with passwords on a password signs in.
    #[tokio::test]
    async fn with_passwords_off_nobody_the_proxy_signed_in_locks_themselves_out() {
        const ON: &str = "auth:\n  provider: pomerium\n  allowed_domains: ['example.com']\n  pomerium:\n    url: 'https://127.0.0.1:9'\n";
        const URL: &str = "auth.pomerium.url";
        const EMAILS: &str = "auth.allowed_emails";
        let dir = tempfile::tempdir().expect("temp dir");
        let app = with_settings(dir.path(), ON).expect("starts");
        let user = ada(&app).await;
        let by_proxy = Caller::ProxyUser(user.clone());
        let elsewhere = json!({"values": {URL: "https://127.0.0.1:8"}});
        let others = json!({"values": {"auth.allowed_domains": ["example.org"]}});
        let by_email = json!({"values": {"auth.allowed_domains": [], EMAILS: ["ada@example.com"]}});
        for input in [&elsewhere, &others, &by_email] {
            assert_eq!(planned(&app, &by_proxy, input.clone()).await, [""; 0]);
        }
        let with_off = json!({"values": {
            "auth.password.enabled": false, "auth.allowed_domains": ["example.org"]}});
        assert_eq!(planned(&app, &by_proxy, with_off).await, [EMAILS]);

        assert_eq!(save_off(&app, &by_proxy).await, Vec::<String>::new());
        for (caller, input, refused) in [
            (&by_proxy, &elsewhere, &[URL][..]),
            (&by_proxy, &others, &[EMAILS]),
            (&by_proxy, &by_email, &[]),
            (&Caller::User(user), &elsewhere, &[]),
        ] {
            let got = planned(&app, caller, input.clone()).await;
            assert_eq!(got, refused, "{caller:?} {input}");
        }
        let with_on = json!({"values": {
            "auth.password.enabled": true, URL: "https://127.0.0.1:8"}});
        assert_eq!(planned(&app, &by_proxy, with_on).await, [""; 0]);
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
        const NEITHER: &str = "auth.allowed_emails";
        let person = Caller::User(UserId::generate());
        let dir = tempfile::tempdir().expect("temp dir");
        let app = with_settings(dir.path(), OIDC).expect("starts");
        let set = |key: &str, value: Value| json!({"values": {key: value}});
        let none = set("auth.allowed_domains", json!([]));
        assert_eq!(planned(&app, &person, none).await, [NEITHER]);
        let email = json!({"values": {"auth.allowed_domains": [],
            "auth.allowed_emails": ["ada@example.com"]}});
        assert_eq!(planned(&app, &person, email).await, [""; 0]);
        let typo = set("auth.allowed_emails", json!(["ada"]));
        assert_eq!(
            planned(&app, &person, typo).await,
            ["auth.allowed_emails.0"]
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
        assert_eq!(kinds(&app).await, ["provider_allows_no_one"]);
        let other = set("auth.token_lifetime", json!("30d"));
        assert_eq!(planned(&app, &person, other).await, [""; 0]);
        let renamed = set("auth.oidc.provider_name", json!("Example"));
        assert_eq!(planned(&app, &person, renamed).await, [NEITHER]);
        let off = set("auth.provider", json!("none"));
        assert_eq!(planned(&app, &person, off).await, [""; 0]);
        let filled = set("auth.allowed_domains", json!(["example.com"]));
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
        assert_eq!(button().await, OidcButton::Absent, "no media path");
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

    /// A save refuses a public mail domain in any spelling. One an older build stored still
    /// starts, lets nobody in and refuses no save about something else.
    #[tokio::test]
    async fn a_public_mail_domain_lets_nobody_in() {
        let person = Caller::User(UserId::generate());
        let domains = |list: Value| json!({"values": {"auth.allowed_domains": list}});
        let dir = tempfile::tempdir().expect("temp dir");
        let app = with_settings(dir.path(), OIDC).expect("starts");
        let mixed = domains(json!(["example.com", " GMail.com ", "example.org"]));
        assert_eq!(
            planned(&app, &person, mixed).await,
            ["auth.allowed_domains.1"]
        );
        drop(app);

        let dir = tempfile::tempdir().expect("temp dir");
        let stored = OIDC.replace("example.com']", "gmail.com']");
        let app = with_settings(dir.path(), &stored).expect("starts with a public domain");
        assert!(app.auth.provider_allows_no_one());
        let other = json!({"values": {"server.log_level": "debug"}});
        assert_eq!(planned(&app, &person, other).await, [""; 0]);
    }

    /// Each way an email reaches the log: signing in, and a call refused about it.
    #[tokio::test]
    async fn no_log_line_holds_an_email() {
        let dir = tempfile::tempdir().expect("temp dir");
        let app = with_settings(dir.path(), OIDC).expect("starts");
        let logs = crate::logs::Logs::capture();
        let user = ada(&app).await;
        assert!(password_signs_in(&app).await);
        let person = Caller::User(user.clone());
        let known = json!({"email": "ada@example.com", "password": PASSWORD});
        for (name, input) in [
            ("user_add", known),
            ("user_add", json!({"email": "ada at example.com"})),
            (
                "user_set",
                json!({"email": "bob@example.com", "display_name": "Bob"}),
            ),
            ("user_remove", json!({"email": "bob@example.com"})),
        ] {
            let answer = call(&app, &person, name, input).await;
            assert!(answer["refused"].is_string(), "{name}: {answer}");
        }
        let logged = logs.finish();
        assert_eq!(logged.matches(" failed").count(), 4, "{logged}");
        assert!(logged.contains(user.as_str()), "{logged}");
        assert!(!logged.contains("example.com"), "{logged}");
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
            scopes: bowerbird_core::TokenScope::ALL.iter().copied().collect(),
        };
        let dir = tempfile::tempdir().expect("temp dir");
        let app = with_settings(dir.path(), OIDC).expect("starts");
        for (key, value) in [
            ("auth.oidc.issuer", json!("https://elsewhere.example.org")),
            ("auth.oidc.client_id", json!("d")),
            ("auth.allowed_domains", json!(["example.org"])),
            ("auth.allowed_emails", json!(["eve@example.org"])),
            ("auth.google_iap.audience", json!("/projects/1/apps/x")),
            ("auth.cloudflare_access.team", json!("evil")),
            ("auth.cloudflare_access.audience", json!("4714c135")),
            ("auth.pomerium.url", json!("https://elsewhere.example.org")),
            (
                "auth.aws.load_balancer",
                json!("arn:aws:elasticloadbalancing:us-east-1:1:loadbalancer/app/x/2"),
            ),
            ("auth.password.tries", json!("1000/m")),
            ("auth.password.hourly_tries", json!("1000/h")),
            ("auth.token_lifetime", json!("3650d")),
            ("server.public_url", json!("https://elsewhere.example.org")),
            ("server.custom_certificate.key_path", json!("/eve/key.pem")),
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
            "values": {"auth.provider": "oidc", "auth.allowed_emails": ["ada@example.com"],
                "auth.oidc": {"issuer": "https://elsewhere.example.org",
                "client_id": "c", "client_secret": "auth.oidc.client_secret"}},
            "secrets": {"auth.oidc.client_secret": "made-up"}});
        assert_eq!(
            planned(&app, &token, on.clone()).await,
            [
                "auth.allowed_emails",
                "auth.oidc",
                "auth.oidc.client_secret",
                "auth.provider"
            ]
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
