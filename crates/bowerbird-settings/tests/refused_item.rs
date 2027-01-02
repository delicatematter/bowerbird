//! Invariant 6: a refused Config item is named by kind, id, file and field, never by what
//! its file holds. Its own binary, as the log subscriber is global.
#![allow(clippy::disallowed_methods, reason = "the test writes its own files")]

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::fs;
use std::io;
use std::sync::{Arc, Mutex};

use bowerbird_core::id::ConfigItemId;
use bowerbird_core::store::{Store, event_log};
use bowerbird_core::{ConfigKind, EventBus, FieldCause, SaveItems, ValidationError};
use bowerbird_secrets::{Plaintext, SecretName, Secrets};
use bowerbird_settings::config::{Config, ConfigFiles, Item, KindFile};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;
use tempfile::TempDir;

/// Made up; fits a Secret name's pattern, as many real keys do.
const TYPED: &str = "made-up-key-5f0c9a17e2";

/// A kind with a Secret in each place one can be typed by hand.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Hook {
    url: String,
    #[serde(default)]
    key: Option<SecretName>,
    #[serde(default)]
    headers: BTreeMap<String, SecretName>,
    /// No Field shape fits it, so serde alone refuses a wrong value.
    #[serde(default)]
    when: Option<When>,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum When {
    Now,
    At { hour: u8 },
}

impl ConfigKind for Hook {
    const KEY: &'static str = "hook";
    const FILE: &'static str = "hooks";
    type Id = ConfigItemId;
}

#[derive(Clone, Default)]
struct Log(Arc<Mutex<Vec<u8>>>);

impl io::Write for Log {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0
            .lock()
            .map_err(|_| io::Error::other("poisoned"))?
            .extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[tokio::test]
async fn a_refused_items_secret_field_is_not_answered() {
    let log = Log::default();
    let writer = log.clone();
    tracing::subscriber::set_global_default(
        tracing_subscriber::fmt()
            .with_max_level(tracing::Level::TRACE)
            .with_writer(move || writer.clone())
            .finish(),
    )
    .unwrap();

    let dir = TempDir::new().unwrap();
    let folder = |name: &str| {
        let path = dir.path().join(name);
        fs::create_dir_all(&path).unwrap();
        path
    };
    let mut file = "version: 1\nhooks:\n".to_owned();
    for (id, text) in [
        ("key", format!("url: https://a.example/\nkey: {TYPED}\n")),
        (
            "header",
            format!("url: https://a.example/\nheaders:\n  X-Token: {TYPED}\n"),
        ),
        (
            "userinfo",
            format!("url: https://user:{TYPED}@a.example/\nkey: hook.userinfo.key\n"),
        ),
        (
            "pattern",
            format!("url: https://a.example/\nkey: \"{TYPED}!\"\n"),
        ),
        (
            "variant",
            format!("url: https://a.example/\nwhen: {TYPED}\n"),
        ),
        (
            "type",
            format!("url: https://a.example/\nwhen: {{at: {{hour: {TYPED}}}}}\n"),
        ),
        (
            "unknown",
            format!("url: https://a.example/\npassword: {TYPED}\n"),
        ),
    ] {
        writeln!(file, "  {id}:").unwrap();
        for line in text.lines() {
            writeln!(file, "    {line}").unwrap();
        }
    }
    fs::write(folder("config").join("hooks.yaml"), file).unwrap();
    let secrets = Secrets::open(&folder("key"), &folder("secrets")).unwrap();
    let name = SecretName::try_new("hook.userinfo.key").unwrap();
    secrets
        .set(name, Plaintext::new("v".to_owned()))
        .await
        .unwrap();
    let store = Store::open(dir.path().join("bowerbird.db"), &[]).unwrap();
    let hooks = KindFile::of::<Hook>(&[], &[]);
    let mut config = Config::new(
        ConfigFiles::new(dir.path().join("config"), vec![hooks]),
        store.clone(),
        EventBus::default(),
        secrets,
    );
    // Stands in for the check of a URL.
    let loaded = config
        .kind_validated(|hook: &Hook, _: &SaveItems| {
            if hook.url.contains('@') {
                vec![ValidationError::new("url", "holds a credential")]
            } else {
                Vec::new()
            }
        })
        .unwrap();
    assert!(loaded.borrow().is_empty(), "one loads");

    let listed = config.list(None).unwrap();
    let answered = serde_json::to_string(&listed).unwrap();
    assert!(!answered.contains(TYPED), "{answered}");
    let named: Vec<String> = config
        .item_secrets()
        .unwrap()
        .into_iter()
        .map(|found| found.name.to_string())
        .collect();
    assert_eq!(named, ["hook.userinfo.key"]);
    let logged = String::from_utf8(log.0.lock().unwrap().clone()).unwrap();
    assert!(
        logged.contains("\"hooks\"") && logged.contains("\"key\""),
        "{logged}"
    );
    assert!(!logged.contains(TYPED), "{logged}");
    let last = store.call(|c| event_log::last_id(c)).await.unwrap();
    assert_eq!(last, None, "a load logged an event");

    // What the person fixing the file needs: the item, the field and why.
    let items: BTreeMap<&str, &Item> = listed[0]
        .items
        .iter()
        .map(|item| (item.id.as_str(), item))
        .collect();
    assert_eq!(
        items["key"].errors,
        [ValidationError::new(
            "key",
            "not a secret's name under hook.key."
        )]
    );
    assert_eq!(
        items["key"].item,
        Some(json!({"url": "https://a.example/"}))
    );
    assert_eq!(
        items["header"].errors,
        [ValidationError::new(
            "headers.X-Token",
            "not a secret's name under hook.header."
        )]
    );
    assert_eq!(
        items["userinfo"].errors,
        [ValidationError::new("url", "holds a credential")]
    );
    assert_eq!(
        items["userinfo"].item,
        Some(json!({"key": "hook.userinfo.key"}))
    );
    assert_eq!(
        items["unknown"].errors,
        [ValidationError::new("password", "unknown key").because(FieldCause::UnknownKey)]
    );
    assert_eq!(
        items["variant"].errors,
        [ValidationError::new("when", "expected `now` or `at`")]
    );
    assert_eq!(
        items["type"].errors,
        [ValidationError::new("when.at.hour", "expected u8")]
    );
    assert_eq!(items["pattern"].errors[0].field, "key");
}
