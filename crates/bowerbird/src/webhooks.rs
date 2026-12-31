//! Sends the webhooks Automations ask for, signed with this install's key.

use std::time::Duration;

use bowerbird_automations::{Automation, PublicKey, SIGNATURE_HEADER, WebhookKey};
use bowerbird_core::config::ConfigKind as _;
use bowerbird_core::id::TaskId;
use bowerbird_core::store::StoreError;
use bowerbird_core::{
    CallContext, ErrorKind, NoInput, Operation, OperationError, Registry, RegistryError, Span,
    ToolClass, date,
};
use bowerbird_engine::Engine;
use bowerbird_http::WebhookClient;
use bowerbird_secrets::{Plaintext, SecretName, SecretUse, Secrets};
use bowerbird_settings::{Live, SettingsSection};
use bowerbird_wants::automation::DueWebhook;
use futures::StreamExt as _;
use futures::stream::FuturesUnordered;
use reqwest::Url;
use reqwest::header::{CONTENT_TYPE, HeaderMap, HeaderName, HeaderValue};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use tokio::time::MissedTickBehavior;

/// What the Secrets page names the key's use by.
const USE: &str = "webhook";

#[allow(
    clippy::expect_used,
    reason = "a constant, and every start of the tests' app makes it"
)]
fn key_name() -> SecretName {
    SecretName::try_new("webhook.signing_key").expect("a valid secret name")
}

/// Bowerbird's own, which no save sets and no field names.
pub(crate) fn own_secret() -> (SecretName, &'static str) {
    (key_name(), USE)
}

/// Gives an install its own key when it has none, or one on P-256 from an older build.
pub(crate) fn make_key(secrets: &Secrets) -> anyhow::Result<()> {
    let name = key_name();
    let older = (secrets.peek(&name)).is_some_and(|kept| WebhookKey::read(&kept).is_err());
    if older || !secrets.is_set(&name) {
        secrets.set_blocking(&name, &WebhookKey::generate()?)?;
    }
    if older {
        tracing::info!("webhook signing key replaced: receivers need the new public key");
    }
    Ok(())
}

fn key(secrets: &Secrets) -> anyhow::Result<WebhookKey> {
    let kept = secrets.get(&key_name(), SecretUse::part(USE));
    let kept = kept.ok_or_else(|| anyhow::anyhow!("the webhook signing key is missing"))?;
    Ok(WebhookKey::read(&kept)?)
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct WebhookSettings {
    /// How long a webhook that is not taken is sent again.
    ///
    /// Counted from its first try. It is given up once its next try would be later, and its task
    /// ends as failed.
    pub max_retry_duration: Span,
}

impl Default for WebhookSettings {
    fn default() -> Self {
        Self {
            max_retry_duration: Span::hours(1),
        }
    }
}

impl SettingsSection for WebhookSettings {
    const KEY: &'static str = "webhook";
}

/// How often it looks for webhooks to send.
const LOOKS_EVERY: Duration = Duration::from_secs(1);

/// What an engine's `webhook.send` Tasks send with.
#[derive(Clone)]
pub struct Webhooks {
    secrets: Secrets,
    settings: Live<WebhookSettings>,
    client: WebhookClient,
}

impl Webhooks {
    pub(crate) fn new(secrets: Secrets, settings: Live<WebhookSettings>) -> anyhow::Result<Self> {
        let client = WebhookClient::new()?;
        Ok(Self {
            secrets,
            settings,
            client,
        })
    }

    pub(crate) async fn run(self, engine: Engine) {
        let mut looks = tokio::time::interval(LOOKS_EVERY);
        looks.set_missed_tick_behavior(MissedTickBehavior::Delay);
        let mut ids: Vec<TaskId> = Vec::new();
        let mut sending = FuturesUnordered::new();
        loop {
            tokio::select! {
                _ = looks.tick() => {}
                Some((id, ended)) = sending.next() => {
                    ids.retain(|sent| *sent != id);
                    if let Err(error) = ended {
                        tracing::error!(%error, "sending webhooks");
                        // Its Task is due again: the next tick takes it, so this never spins.
                        continue;
                    }
                }
            }
            match self.due(&engine, date::now_seconds(), ids.clone()).await {
                Ok(due) => {
                    for (id, sent) in due {
                        ids.push(id.clone());
                        sending.push(async move { (id, sent.await) });
                    }
                }
                Err(error) => tracing::error!(%error, "sending webhooks"),
            }
        }
    }

    /// The first Tasks due at `now` that may run beside `sending`, each with what runs it.
    async fn due<'a>(
        &'a self,
        engine: &'a Engine,
        now: i64,
        sending: Vec<TaskId>,
    ) -> Result<Vec<(TaskId, impl Future<Output = Result<(), StoreError>> + 'a)>, StoreError> {
        let send = move |webhook: DueWebhook| async move {
            (self.post(&webhook).await).map_err(|error| format!("webhook: {error}"))
        };
        let retried_for = self.settings.get().max_retry_duration;
        engine
            .send_webhooks_at(now, retried_for, sending, send)
            .await
    }

    async fn post(&self, webhook: &DueWebhook) -> anyhow::Result<()> {
        let url = Url::parse(&webhook.to.url)?;
        let headers = self.headers(webhook, date::now_seconds())?;
        Ok((self.client)
            .post(url, headers, webhook.content.clone())
            .await?)
    }

    /// Bowerbird's own go in last: no other takes their place.
    fn headers(&self, webhook: &DueWebhook, now: i64) -> anyhow::Result<HeaderMap> {
        let mut headers = HeaderMap::new();
        let mut set = |name: &str, value: &str, secret: bool| -> anyhow::Result<()> {
            let refused = || anyhow::anyhow!("header {name} has a value that cannot be sent");
            let mut value = HeaderValue::from_bytes(value.as_bytes()).map_err(|_| refused())?;
            value.set_sensitive(secret);
            headers.insert(HeaderName::try_from(name)?, value);
            Ok(())
        };
        for (name, value) in &webhook.headers {
            set(name, value, false)?;
        }
        for (name, secret) in &webhook.to.headers {
            let by = SecretUse::item(Automation::KEY, webhook.automation_id.clone());
            let value: Plaintext = (self.secrets.get(secret, by))
                .ok_or_else(|| anyhow::anyhow!("header {name} has no value"))?;
            set(name, value.expose(), true)?;
        }
        let signature = key(&self.secrets)?.sign(&webhook.to.url, now, &webhook.content)?;
        set(SIGNATURE_HEADER, &signature, false)?;
        set(CONTENT_TYPE.as_str(), "application/json", false)?;
        Ok(headers)
    }
}

pub(crate) fn register(registry: &mut Registry, secrets: &Secrets) -> Result<(), RegistryError> {
    registry.register(WebhookKeyGet(secrets.clone()))?;
    registry.register(WebhookKeyRotate(secrets.clone()))?;
    Ok(())
}

fn public(secrets: &Secrets) -> Result<PublicKey, OperationError> {
    let public = key(secrets).and_then(|key| Ok(key.public()?));
    public.map_err(|error| OperationError::new(ErrorKind::Internal, format!("{error:#}")))
}

struct WebhookKeyGet(Secrets);

impl Operation for WebhookKeyGet {
    const NAME: &'static str = "webhook_key_get";
    const DESCRIPTION: &'static str = "The public key of this install's webhooks.";
    const READ_ONLY: bool = true;
    type Input = NoInput;
    type Output = PublicKey;

    async fn call(&self, _: CallContext, _: NoInput) -> Result<PublicKey, OperationError> {
        public(&self.0)
    }
}

struct WebhookKeyRotate(Secrets);

impl Operation for WebhookKeyRotate {
    const NAME: &'static str = "webhook_key_rotate";
    const DESCRIPTION: &'static str = "Signs webhooks with a new key: each receiver must take it.";
    const CLASS: ToolClass = ToolClass::Settings;
    const DESTRUCTIVE: bool = true;
    type Input = NoInput;
    type Output = PublicKey;

    async fn call(&self, _: CallContext, _: NoInput) -> Result<PublicKey, OperationError> {
        let made = WebhookKey::generate()
            .map_err(|error| OperationError::new(ErrorKind::Internal, error.to_string()))?;
        self.0.set(key_name(), made).await?;
        public(&self.0)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use axum::Router;
    use axum::http::StatusCode;
    use base64::Engine as _;
    use base64::engine::general_purpose::URL_SAFE_NO_PAD;
    use bowerbird_core::Caller;
    use bowerbird_core::id::{TokenId, UserId};
    use serde_json::{Value, json};
    use tokio::sync::mpsc;

    use super::*;
    use crate::testing::{call, call_as};

    const TYPED: &str = "Bearer hunter2";

    /// With a Media path, so a film can be asked for.
    async fn installed() -> (tempfile::TempDir, crate::App) {
        let (dir, app) = crate::test_app();
        let media = dir.path().join("media");
        std::fs::create_dir_all(&media).unwrap();
        crate::onboarding_steps::save_media_paths(&app.registry, &[("media", &media)]).await;
        (dir, app)
    }

    /// The requests a stand-in receiver got, each answered the next of `statuses`, the last one on.
    async fn receiver(statuses: &'static [u16]) -> (String, Arc<Mutex<Vec<(HeaderMap, String)>>>) {
        let got: Arc<Mutex<Vec<(HeaderMap, String)>>> = Arc::default();
        let kept = Arc::clone(&got);
        let router = Router::new().fallback(move |headers: HeaderMap, body: String| async move {
            let mut kept = kept.lock().unwrap();
            let status = statuses[kept.len().min(statuses.len() - 1)];
            kept.push((headers, body));
            let to = [("location", "http://127.0.0.1:1/elsewhere")];
            (StatusCode::from_u16(status).unwrap(), to, "hunter3")
        });
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/hook", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, router).await });
        (url, got)
    }

    /// The film each request to a stand-in receiver is about, as it comes. A `silent` one never
    /// answers.
    async fn watched(silent: bool) -> (String, mpsc::UnboundedReceiver<String>) {
        let (told, got) = mpsc::unbounded_channel();
        let router = Router::new().fallback(move |headers: HeaderMap| async move {
            told.send(headers["x-title"].to_str().unwrap().to_owned())
                .unwrap();
            if silent {
                std::future::pending::<()>().await;
            }
            StatusCode::NO_CONTENT
        });
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/hook", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, router).await });
        (url, got)
    }

    fn automation_to(url: &str, headers: &Value) -> Value {
        let code = r#"fn run(event) {
            [webhook_send(#{"x-title": event.title.name, "x-team": "from code"})]
        }"#;
        json!({"kind": "automation", "id": "tell", "item": {
            "name": "Tell", "triggers": ["title.requested"], "code": code,
            "webhook": {"url": url, "headers": headers},
        }})
    }

    fn save_to(url: &str) -> Value {
        let name = |header: &str| format!("automation.tell.webhook.headers.{header}");
        let headers = json!({
            "authorization": name("authorization"), "x-team": name("x-team"),
        });
        json!({
            "config": [automation_to(url, &headers)],
            "secrets": {name("authorization"): TYPED, name("x-team"): "films"},
        })
    }

    /// Asks for a film, which runs the Automation, and sends its webhook.
    async fn ask(app: &crate::App, name: &str) {
        call(app, "title_create", json!({"kind": "film", "name": name})).await;
        assert_eq!(due(app, date::now_seconds()).await, 1, "{name}");
    }

    /// How many webhooks were tried at `now`.
    async fn due(app: &crate::App, now: i64) -> usize {
        let due = app
            .webhooks
            .due(&app.engine, now, Vec::new())
            .await
            .unwrap();
        let ended = futures::future::join_all(due.into_iter().map(|(_, sent)| sent)).await;
        assert!(ended.iter().all(Result::is_ok), "{ended:?}");
        ended.len()
    }

    /// The key its signature names. `a_signature_holds_for_its_body_header_and_key_alone` checks
    /// what a signature covers.
    fn signed_by((headers, _): &(HeaderMap, String)) -> Value {
        let jws = headers[SIGNATURE_HEADER].to_str().unwrap();
        let (header, _) = jws.split_once("..").unwrap();
        let header = URL_SAFE_NO_PAD.decode(header).unwrap();
        serde_json::from_slice::<Value>(&header).unwrap()["kid"].clone()
    }

    /// From the save to the receiver: the headers a person filled in win over the script's, and
    /// it is signed with the key there is, a new one after Rotate.
    #[tokio::test]
    async fn a_webhook_arrives_signed_and_with_its_headers() {
        let (_dir, app) = installed().await;
        let (url, got) = receiver(&[204]).await;
        let saved = call(&app, "settings_save", save_to(&url)).await;
        assert_eq!(saved["errors"], json!([]), "{saved}");
        ask(&app, "Salt").await;
        let old = call(&app, "webhook_key_get", json!({})).await;
        let new = call(&app, "webhook_key_rotate", json!({})).await;
        assert_ne!(old["kid"], new["kid"]);
        assert_eq!(call(&app, "webhook_key_get", json!({})).await, new);
        ask(&app, "Sand").await;

        let got = got.lock().unwrap().clone();
        let [first, second] = got.as_slice() else {
            panic!("{got:?}");
        };
        let header = |name: &str| first.0[name].to_str().unwrap();
        assert_eq!(header("authorization"), TYPED);
        assert_eq!(header("x-team"), "films");
        assert_eq!(header("x-title"), "Salt");
        assert_eq!(header("content-type"), "application/json");
        assert_eq!(
            [signed_by(first), signed_by(second)],
            [old["kid"].clone(), new["kid"].clone()]
        );
        let runs = call(&app, "automation_list", json!({})).await;
        assert_eq!(runs["automations"][0]["last_run"].get("error"), None);
    }

    /// The Automation's own Warnings that are open, and the webhook's error in its last run.
    async fn failing(app: &crate::App) -> (Vec<Value>, Option<String>) {
        let warnings = call(app, "warning_list", json!({})).await;
        let warnings = (warnings["items"].as_array().unwrap().iter())
            .map(|warning| warning["kind"].clone())
            .filter(|kind| kind == "webhook_failed" || kind == "automation_failed")
            .collect();
        let runs = call(app, "automation_list", json!({})).await;
        let error = runs["automations"][0]["last_run"]["webhook_error"].as_str();
        (warnings, error.map(str::to_owned))
    }

    /// A refusal and a redirect fail alike. The step goes on, and the same webhook is sent again
    /// after 5 minutes, then after 10. The first one taken closes the Warning.
    #[tokio::test]
    async fn a_webhook_not_taken_is_sent_again_until_it_is() {
        let (_dir, app) = installed().await;
        let (url, got) = receiver(&[500, 307, 204]).await;
        let saved = call(&app, "settings_save", save_to(&url)).await;
        assert_eq!(saved["errors"], json!([]), "{saved}");
        call(
            &app,
            "title_create",
            json!({"kind": "film", "name": "Salt"}),
        )
        .await;
        let start = date::now_seconds();
        let mut now = start;
        for (status, wait) in [("500", 5 * 60), ("307", 10 * 60)] {
            assert_eq!(due(&app, now).await, 1, "{status}");
            let (warnings, error) = failing(&app).await;
            assert_eq!(warnings, ["webhook_failed"], "one for all tries");
            assert!(error.unwrap().contains(status));
            assert_eq!(due(&app, now + wait - 1).await, 0, "{status}");
            now += wait;
        }
        let titles = call(&app, "title_list", json!({"held": null})).await;
        assert_eq!(titles["items"][0]["title"]["name"], "Salt", "{titles}");
        assert_eq!(due(&app, now).await, 1);
        assert_eq!(failing(&app).await, (Vec::new(), None));
        assert_eq!(
            due(&app, now + 24 * 60 * 60).await,
            0,
            "sent once it was taken"
        );
        let got = got.lock().unwrap().clone();
        assert_eq!(got.len(), 3);
        assert!(got.iter().all(|(_, body)| *body == got[0].1), "one id");
    }

    /// It is given up at the last try before the limit and no sooner, counted from its first try,
    /// and until then each wait ends in a try. The setting is saved while the webhook waits.
    #[tokio::test]
    async fn a_webhook_is_given_up_at_the_limit() {
        const MINUTE: i64 = 60;
        for (limit, tried_at) in [
            (None, &[0, 5, 15, 30, 50][..]),
            (Some("51m"), &[0, 5, 15, 30, 50]),
            (Some("50m"), &[0, 5, 15, 30]),
            (Some("2h"), &[0, 5, 15, 30, 50, 75, 105]),
            (Some("0s"), &[0]),
        ] {
            let (_dir, app) = installed().await;
            let (url, got) = receiver(&[500]).await;
            call(&app, "settings_save", save_to(&url)).await;
            let film = json!({"kind": "film", "name": "Salt"});
            call(&app, "title_create", film).await;
            let state = async || {
                let tasks = call(&app, "task_list", json!({})).await;
                (tasks["items"].as_array().unwrap().iter())
                    .find(|task| task["change"]["kind"] == "webhook.send")
                    .map(|task| task["state"].clone())
                    .unwrap()
            };
            // As after a stop of 3 hours.
            let first = date::now_seconds() + 180 * MINUTE;
            assert_eq!(due(&app, first).await, 1, "{limit:?}");
            assert_eq!(state().await, "queued", "{limit:?}");
            if let Some(limit) = limit {
                let set = json!({"values": {"webhook.max_retry_duration": limit}});
                let saved = call(&app, "settings_save", set).await;
                assert_eq!(saved["errors"], json!([]), "{saved}");
            }
            let last = *tried_at.last().unwrap();
            for minute in 0..=180 {
                let sent = due(&app, first + minute * MINUTE).await;
                let tried = minute > 0 && tried_at.contains(&minute);
                assert_eq!(sent, usize::from(tried), "{limit:?} at {minute}");
                if minute <= last {
                    let expected = if minute < last { "queued" } else { "failed" };
                    assert_eq!(state().await, expected, "{limit:?} at {minute}");
                }
            }
            assert_eq!(state().await, "failed", "{limit:?}");
            assert_eq!(got.lock().unwrap().len(), tried_at.len(), "{limit:?}");
            assert_eq!(failing(&app).await.0, ["webhook_failed"], "{limit:?}");
        }
    }

    /// Bowerbird was stopped while its next try came due, and the limit passed.
    #[tokio::test]
    async fn a_webhook_overdue_past_the_limit_is_not_tried() {
        let (_dir, app) = installed().await;
        let (url, got) = receiver(&[500]).await;
        call(&app, "settings_save", save_to(&url)).await;
        ask(&app, "Salt").await;
        assert_eq!(due(&app, date::now_seconds() + 61 * 60).await, 0);
        let tasks = call(&app, "task_list", json!({"without_background": true})).await;
        assert_eq!(tasks["items"][0]["state"], "failed", "{tasks}");
        assert_eq!(got.lock().unwrap().len(), 1);
    }

    /// The receiver is back: the older webhooks of that Automation go out with no more wait, and
    /// those of another go on waiting.
    #[tokio::test]
    async fn a_webhook_taken_makes_the_waiting_ones_due() {
        let (_dir, app) = installed().await;
        let (url, got) = receiver(&[500, 500, 204]).await;
        let (down, _) = receiver(&[500]).await;
        let mut other = automation_to(&down, &json!({}));
        other["id"] = json!("other");
        let both = json!({"config": [automation_to(&url, &json!({})), other]});
        let saved = call(&app, "settings_save", both).await;
        assert_eq!(saved["errors"], json!([]), "{saved}");
        let film = async |name: &str| {
            call(&app, "title_create", json!({"kind": "film", "name": name})).await;
        };
        film("Salt").await;
        film("Sand").await;
        let now = date::now_seconds();
        assert_eq!(due(&app, now).await, 4, "two films, two automations");
        assert_eq!(due(&app, now).await, 0, "each waits");
        film("Silt").await;
        assert_eq!(due(&app, now).await, 2, "the new one of each");
        assert_eq!(due(&app, now).await, 2, "the two that waited for `url`");
        assert_eq!(due(&app, now).await, 0, "the other's still wait");
        let mut titles: Vec<_> = (got.lock().unwrap().iter())
            .map(|(headers, _)| headers["x-title"].to_str().unwrap().to_owned())
            .collect();
        // Those due together are sent together.
        titles[..2].sort();
        titles[3..].sort();
        assert_eq!(titles, ["Salt", "Sand", "Silt", "Salt", "Sand"]);
    }

    /// While one receiver gives no answer, a webhook asked for later reaches another. The first is
    /// still being sent then, once, and has not failed.
    #[tokio::test]
    async fn a_silent_receiver_holds_up_no_other_webhook() {
        let (_dir, app) = installed().await;
        let (silent, mut asked) = watched(true).await;
        let (good, mut got) = watched(false).await;
        let mut other = automation_to(&silent, &json!({}));
        other["id"] = json!("other");
        let both = json!({"config": [automation_to(&good, &json!({})), other]});
        let saved = call(&app, "settings_save", both).await;
        assert_eq!(saved["errors"], json!([]), "{saved}");
        let worker = tokio::spawn(app.webhooks.clone().run(app.engine.clone()));
        for name in ["Salt", "Sand"] {
            call(&app, "title_create", json!({"kind": "film", "name": name})).await;
            assert_eq!(got.recv().await.unwrap(), name);
            assert_eq!(asked.recv().await.unwrap(), name);
        }
        assert!(failing(&app).await.0.is_empty(), "none gave up yet");
        assert!(asked.is_empty(), "each was sent once");
        worker.abort();
    }

    /// Each webhook is a Task the pages show. It leaves with its Automation, or once it is canceled,
    /// alone or with all.
    #[tokio::test]
    async fn a_webhook_is_a_task_the_pages_show() {
        let (_dir, app) = installed().await;
        let (url, got) = receiver(&[500]).await;
        call(&app, "settings_save", save_to(&url)).await;
        ask(&app, "Salt").await;
        ask(&app, "Sand").await;
        let shown = call(&app, "task_list", json!({"without_background": true})).await;
        assert_eq!(shown["total"], 2, "{shown}");
        let task = &shown["items"][0];
        let said = json!([task["change"]["kind"], task["name"], task["state"]]);
        assert_eq!(said, json!(["webhook.send", "Tell", "queued"]));
        let later = date::now_seconds() + 30 * 60;
        call(&app, "task_cancel", json!({"task_id": task["id"]})).await;
        assert_eq!(due(&app, later).await, 1, "the other one");
        call(&app, "task_cancel", json!({"all": true})).await;
        let kept = (app.store)
            .call(|c| {
                Ok(c.query_row("SELECT count(*) FROM webhook", [], |row| {
                    row.get::<_, u32>(0)
                })?)
            })
            .await;
        assert_eq!(kept.unwrap(), 0, "canceled with its task");
        ask(&app, "Silt").await;
        let gone = json!({"config": [{"kind": "automation", "id": "tell", "item": null}]});
        call(&app, "settings_save", gone).await;
        for ran in [false, true] {
            if ran {
                due(&app, later + 60 * 60).await;
            }
            let shown = call(&app, "task_list", json!({})).await;
            let shown = shown["items"].as_array().unwrap();
            let named = shown
                .iter()
                .filter(|task| task["change"]["kind"] == "webhook.send")
                .map(|task| task["name"].as_str().unwrap());
            let named: Vec<_> = named.collect();
            assert!(!named.is_empty(), "ran: {ran}");
            assert!(named.iter().all(|name| *name == "Tell"), "{named:?}");
        }
        assert_eq!(got.lock().unwrap().len(), 4);
        assert_eq!(due(&app, later + 24 * 60 * 60).await, 0);
    }

    /// A save that leaves nobody to send for ends the waiting Tasks as canceled, never as done, and
    /// the Event of the closed Warning says what the save did, not that a webhook was sent.
    #[tokio::test]
    async fn a_save_that_drops_waiting_webhooks_ends_their_tasks() {
        let item = |url: &str| automation_to(url, &json!({}));
        let with = |url: &str, key: &str, value: Value| {
            let mut one = item(url);
            one["item"][key] = value;
            one
        };
        for (change, dropped) in [
            ("turned_off", 2),
            ("deleted", 2),
            ("url_removed", 2),
            ("saved", 0),
        ] {
            let (_dir, app) = installed().await;
            let (url, got) = receiver(&[500]).await;
            let saved = call(&app, "settings_save", json!({"config": [item(&url)]})).await;
            assert_eq!(saved["errors"], json!([]), "{saved}");
            ask(&app, "Salt").await;
            ask(&app, "Sand").await;
            let now = date::now_seconds();
            let one = match change {
                "turned_off" => with(&url, "enabled", json!(false)),
                "deleted" => json!({"kind": "automation", "id": "tell", "item": null}),
                "url_removed" => {
                    let mut one = with(&url, "code", json!("fn run(event) { [] }"));
                    one["item"].as_object_mut().unwrap().remove("webhook");
                    one
                }
                _ => with(&url, "description", json!("Tells")),
            };
            let saved = call(&app, "settings_save", json!({"config": [one]})).await;
            assert_eq!(saved["errors"], json!([]), "{change}: {saved}");
            assert!(failing(&app).await.0.is_empty(), "{change}");
            let events = call(&app, "event_list", json!({})).await;
            let closed = (events["items"].as_array().unwrap().iter())
                .find(|logged| logged["name"] == "warning.closed")
                .unwrap_or_else(|| panic!("{events}"));
            assert_eq!(
                closed["saved"],
                json!({"change": change, "not_sent": dropped})
            );
            let tasks = call(&app, "task_list", json!({})).await;
            let state = if dropped > 0 { "canceled" } else { "queued" };
            let states: Vec<_> = (tasks["items"].as_array().unwrap().iter())
                .filter(|task| task["change"]["kind"] == "webhook.send")
                .map(|task| task["state"].as_str().unwrap())
                .collect();
            assert_eq!(states, [state, state], "{change}");
            assert_eq!(due(&app, now + 5 * 60).await, 2 - dropped, "{change}");
            assert_eq!(got.lock().unwrap().len(), 4 - dropped, "{change}");
        }
    }

    /// Activity has no other place to read it from.
    #[tokio::test]
    async fn the_event_of_a_deleted_automation_keeps_its_name() {
        let (_dir, app) = installed().await;
        call(&app, "settings_save", save_to("http://127.0.0.1:9/hook")).await;
        let gone = json!({"config": [{"kind": "automation", "id": "tell", "item": null}]});
        call(&app, "settings_save", gone).await;
        let events = call(&app, "event_list", json!({})).await;
        let deleted = (events["items"].as_array().unwrap().iter())
            .flat_map(|logged| logged["changes"].as_array().into_iter().flatten())
            .find(|change| change["action"] == "delete")
            .unwrap_or_else(|| panic!("{events}"));
        assert_eq!(deleted["name"], "Tell");
    }

    /// Neither the private key nor a header's value is in any answer, any stored row or any
    /// plain file, a failed send included. No one sets or names the key.
    #[tokio::test]
    async fn the_key_and_the_header_values_never_leave() {
        let (dir, app) = installed().await;
        let (url, _) = receiver(&[500]).await;
        let saved = call(&app, "settings_save", save_to(&url)).await;
        assert_eq!(saved["errors"], json!([]), "{saved}");
        ask(&app, "Salt").await;
        let kept = app.webhooks.secrets.peek(&key_name()).unwrap();
        let mut said = saved.to_string();
        for (operation, input) in [
            ("webhook_key_get", json!({})),
            ("automation_list", json!({})),
            ("config_list", json!({})),
            ("settings_get", json!({})),
            ("secret_list", json!({})),
            ("warning_list", json!({})),
            ("event_list", json!({})),
        ] {
            said.push_str(&call(&app, operation, input).await.to_string());
        }
        let dumped = (app.store)
            .call(|c| {
                let mut tables =
                    c.prepare("SELECT name FROM sqlite_schema WHERE type = 'table'")?;
                let names = tables.query_map([], |row| row.get::<_, String>(0))?;
                let mut dumped = String::new();
                for name in names.collect::<Result<Vec<_>, _>>()? {
                    let mut rows = c.prepare(&format!("SELECT * FROM \"{name}\""))?;
                    let columns = rows.column_count();
                    let mut rows = rows.query([])?;
                    while let Some(row) = rows.next()? {
                        for at in 0..columns {
                            dumped.push_str(&format!("{:?}", row.get_ref(at)?));
                        }
                    }
                }
                Ok(dumped)
            })
            .await
            .unwrap();
        let mut folders = vec![dir.path().to_owned()];
        let mut files = Vec::new();
        while let Some(folder) = folders.pop() {
            for entry in std::fs::read_dir(folder).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    folders.push(path);
                } else {
                    files.extend(std::fs::read(&path).unwrap());
                }
            }
        }
        let files = String::from_utf8_lossy(&files);
        for secret in [TYPED, kept.expose()] {
            assert!(!said.contains(secret), "an answer");
            assert!(!dumped.contains(secret), "a row");
            assert!(!files.contains(secret), "a file");
        }

        let key = "webhook.signing_key";
        let set = call(&app, "settings_save", json!({"secrets": {key: "x"}})).await;
        assert_ne!(set["errors"], json!([]), "{set}");
        let named = json!({"config": [automation_to(&url, &json!({"x-team": key}))]});
        let named = call(&app, "settings_save", named).await;
        assert_ne!(named["errors"], json!([]), "{named}");
        assert_eq!(app.webhooks.secrets.peek(&key_name()), Some(kept));
    }

    /// Else whoever may save an address has the stored values sent to theirs.
    #[tokio::test]
    async fn a_moved_webhook_needs_its_header_values_again() {
        let (_dir, app) = crate::test_app();
        let user = UserId::generate();
        let token = TokenId::generate();
        for caller in [
            Caller::User(user.clone()),
            Caller::Token {
                user,
                token,
                scopes: bowerbird_core::TokenScope::ALL.iter().copied().collect(),
            },
        ] {
            let save = async |input: Value| {
                let saved = call_as(&app, &caller, "settings_save", input).await;
                saved["errors"].as_array().unwrap().is_empty()
            };
            let mut again = save_to("https://other.example/");
            assert!(save(save_to("https://receiver.example/")).await);
            again.as_object_mut().unwrap().remove("secrets");
            assert!(!save(again).await, "{caller:?}");
            let mut path = save_to("https://receiver.example/other");
            path.as_object_mut().unwrap().remove("secrets");
            assert!(save(path).await, "the same address, {caller:?}");
        }
    }

    /// A start keeps the key it finds, unless an older build made it on P-256.
    #[test]
    fn a_key_is_made_once() {
        // Made for this test.
        let older = "MIGHAgEAMBMGByqGSM49AgEGCCqGSM49AwEHBG0wawIBAQQg3XD95e3n8H9n9UegOdZBgLXmJAhnNHlV9-7fAo-BWn2hRANCAARV-0WmjcPxShhokErQhOBEtXu0ykhvZt9cZrOEImtPoEQqaPs5VO3PeQ5vo3Lemr3GFZrWIuTETu4Ed_7lu8R7";
        for kept in [None, Some(older)] {
            let (_dir, secrets) = bowerbird_secrets::testing::secrets();
            if let Some(kept) = kept {
                let kept = Plaintext::new(kept.to_owned());
                secrets.set_blocking(&key_name(), &kept).unwrap();
            }
            make_key(&secrets).unwrap();
            let made = secrets.peek(&key_name());
            let public = key(&secrets).unwrap().public().unwrap();
            assert_eq!(public.jwk.crv, "P-384", "{kept:?}");
            make_key(&secrets).unwrap();
            assert_eq!(secrets.peek(&key_name()), made, "{kept:?}");
        }
    }
}
