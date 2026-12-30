//! One `setting_needed` Warning per setting that a feature which is on lacks. The feature stays
//! off and Bowerbird starts: the environment may have set it before.

use std::collections::BTreeSet;
use std::sync::Arc;

use bowerbird_core::store::Store;
use bowerbird_core::{Event, EventBus};
use bowerbird_settings::{Effective, SavedSettings};
use bowerbird_wants::warning;
use tokio::sync::broadcast::error::RecvError;

use crate::password_sign_in::{auth_in, has_public_url};
use crate::warning_checks;

#[derive(Clone)]
pub(crate) struct SettingsNeeded {
    pub(crate) saved: Arc<SavedSettings>,
    pub(crate) store: Store,
    pub(crate) bus: EventBus,
}

/// The keys the features that are on lack.
fn needed(settings: &Effective) -> BTreeSet<String> {
    let values = &settings.configured;
    // No section sees both keys.
    let redirect = (auth_in(values).oidc_on() && !has_public_url(values))
        .then(|| "server.public_url".to_owned());
    (settings.needs.iter())
        .map(|need| need.key.clone())
        .chain(redirect)
        .collect()
}

impl SettingsNeeded {
    pub(crate) async fn check(&self) -> anyhow::Result<()> {
        let needed = needed(&self.saved.next()?);
        warning_checks::store_and_publish(&self.store, &self.bus, move |c| {
            warning::settings_needed(c, &needed)
        })
        .await
    }

    /// A failed check is logged: it must not stop the start. Subscribes first, so a save
    /// during the first check is checked again.
    pub(crate) async fn start(self) {
        let mut events = self.bus.subscribe();
        if let Err(error) = self.check().await {
            tracing::warn!(%error, "checking for settings needed");
        }
        tokio::spawn(async move {
            loop {
                match events.recv().await {
                    Ok(logged) if !matches!(logged.event, Event::ConfigUpdated { .. }) => {}
                    Ok(_) | Err(RecvError::Lagged(_)) => {
                        if let Err(error) = self.check().await {
                            tracing::warn!(%error, "checking for settings needed");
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

    use bowerbird_core::id::UserId;
    use bowerbird_core::{CallContext, Caller};
    use serde_json::{Value, json};

    const NAMED: &str = "server: {public_url: 'https://bowerbird.example.com'}\n";

    fn started_on(dir: &Path, text: &str) -> anyhow::Result<crate::App> {
        let state = dir.join("state");
        std::fs::create_dir_all(&state)?;
        std::fs::write(state.join(bowerbird_settings::SETTINGS_FILE), text)?;
        crate::try_app_in(dir, crate::SourceConstants::default())
    }

    async fn call(app: &crate::App, name: &str, input: Value) -> Value {
        let caller = Caller::User(UserId::generate());
        let answer = app.registry.call(CallContext { caller }, name, input).await;
        answer.unwrap_or_else(|error| panic!("{name}: {}", error.message))
    }

    /// The fields a save is refused at.
    async fn save(app: &crate::App, input: Value) -> Vec<String> {
        let answer = call(app, "settings_save", input).await;
        (answer["errors"].as_array().expect("errors").iter())
            .map(|error| error["field"].as_str().expect("field").to_owned())
            .collect()
    }

    /// The settings the open Warnings name, checked twice: a second check raises none again.
    async fn needed(app: &crate::App) -> Vec<String> {
        app.settings_needed.check().await.expect("checked");
        app.settings_needed.check().await.expect("checked again");
        let listed = call(app, "warning_list", json!({})).await;
        let mut keys: Vec<String> = (listed["items"].as_array().expect("items").iter())
            .filter(|warning| warning["kind"] == "setting_needed")
            .map(|warning| warning["reason"].as_str().expect("reason").to_owned())
            .collect();
        keys.sort();
        keys
    }

    /// What a settings file holds once the environment that set the rest is gone: each starts,
    /// with the feature off and a Warning per setting it lacks. A save about something else goes
    /// through.
    #[tokio::test]
    async fn a_start_goes_on_without_a_setting_a_feature_needs_and_names_it() {
        const ISSUER: &str = "issuer: 'https://id.example.com'";
        let oidc = |inner: &str| format!("{NAMED}auth: {{provider: oidc, oidc: {{{inner}}}}}\n");
        let proxy = |name: &str| format!("auth: {{provider: {name}}}\n");
        let cases: [(&str, String, &[&str]); 16] = [
            (
                "OIDC off, as the page wrote it",
                format!("{NAMED}auth: {{oidc: {{provider_name: Google}}}}\n"),
                &[],
            ),
            (
                "OIDC off, no DNS name",
                "auth: {oidc: {provider_name: Google}}\n".to_owned(),
                &[],
            ),
            (
                "OIDC on, empty",
                format!("{NAMED}auth: {{provider: oidc}}\n"),
                &["auth.oidc.client_id", "auth.oidc.issuer"],
            ),
            (
                "OIDC on, no client id",
                oidc(ISSUER),
                &["auth.oidc.client_id"],
            ),
            (
                "OIDC on, no issuer",
                oidc("client_id: c"),
                &["auth.oidc.issuer"],
            ),
            (
                "OIDC on, no DNS name",
                format!("auth: {{provider: oidc, oidc: {{{ISSUER}, client_id: c}}}}\n"),
                &["server.public_url"],
            ),
            (
                "Google IAP, empty",
                proxy("google_iap"),
                &["auth.google_iap.audience"],
            ),
            (
                "Cloudflare Access, empty",
                proxy("cloudflare_access"),
                &["auth.cloudflare_access.audience", "auth.cloudflare_access.team"],
            ),
            ("Pomerium, empty", proxy("pomerium"), &["auth.pomerium.url"]),
            ("AWS, empty", proxy("aws"), &["auth.aws.load_balancer"]),
            (
                "both sign-ins off",
                "auth: {password: {enabled: false}}\n".to_owned(),
                &["auth.provider"],
            ),
            (
                "Custom certificate on, no DNS name",
                "server: {custom_certificate: {enabled: true, certificate_path: /c/c.pem, key_path: /c/k.pem}}\n".to_owned(),
                &["server.public_url"],
            ),
            (
                "Custom certificate on, no path",
                "server: {public_url: 'https://bowerbird.example.com', custom_certificate: {enabled: true}}\n"
                    .to_owned(),
                &[
                    "server.custom_certificate.certificate_path",
                    "server.custom_certificate.key_path",
                ],
            ),
            (
                "Prowlarr's key alone",
                "prowlarr: {api_key: prowlarr.api_key}\n".to_owned(),
                &["prowlarr.url"],
            ),
            (
                "Prowlarr's address alone",
                "prowlarr: {url: 'http://127.0.0.1:1'}\n".to_owned(),
                &["prowlarr.api_key"],
            ),
            (
                "Sonarr's key alone",
                "compare: {sonarr: {api_key: compare.sonarr.api_key}}\n".to_owned(),
                &["compare.sonarr.url"],
            ),
        ];
        for (case, file, keys) in cases {
            let dir = tempfile::tempdir().expect("temp dir");
            let app = match started_on(dir.path(), &file) {
                Ok(app) => app,
                Err(error) => panic!("{case}: {error:#}"),
            };
            assert!(!app.auth.provider_running(), "{case}");
            assert!(app.auth.password_sign_in(), "{case}");
            assert_eq!(needed(&app).await, keys, "{case}");
            let other = json!({"values": {"server.log_level": "debug"}});
            assert_eq!(save(&app, other).await, [""; 0], "{case}");
        }
    }

    /// The page completes an OIDC block that lacks a setting, and drops one. It turns none on
    /// that lacks one.
    #[tokio::test]
    async fn a_save_completes_or_clears_an_oidc_block_that_lacks_a_setting() {
        let whole = json!({"values": {
            "auth.provider": "oidc",
            "auth.oidc.issuer": "https://id.example.com",
            "auth.oidc.client_id": "c",
            "auth.allowed_domains": ["example.com"],
        }});
        for provider in ["none", "oidc"] {
            let file = format!(
                "{NAMED}auth: {{provider: {provider}, allowed_domains: [example.com], oidc: {{provider_name: Google}}}}\n"
            );
            let dir = tempfile::tempdir().expect("temp dir");
            let app = started_on(dir.path(), &file).expect("starts");
            if provider == "none" {
                let on = json!({"values": {"auth.provider": "oidc"}});
                assert_eq!(
                    save(&app, on).await,
                    ["auth.oidc.issuer", "auth.oidc.client_id"]
                );
            }
            assert_eq!(save(&app, whole.clone()).await, [""; 0]);
            assert_eq!(needed(&app).await, [""; 0], "the save closes them");
            drop(app);
            let app = crate::app_in(dir.path());
            assert!(app.auth.provider_running(), "from provider: {provider}");
            drop(app);

            let dir = tempfile::tempdir().expect("temp dir");
            let app = started_on(dir.path(), &file).expect("starts");
            assert_eq!(
                save(&app, json!({"reset": ["auth.provider"]})).await,
                [""; 0]
            );
            assert_eq!(needed(&app).await, [""; 0]);
        }
    }
}
