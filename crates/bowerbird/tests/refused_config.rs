//! Invariant 6 (#984): a value typed into the wrong field of a Config item, maybe a secret,
//! never comes back in the error, the log line or an Event, whichever check refuses it.
//! Its own binary, as the log subscriber is global.
#![allow(clippy::unwrap_used, reason = "test; a failure should be loud")]
#![allow(clippy::disallowed_methods, reason = "the test writes its own files")]

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io;
use std::path::Path;
use std::sync::{Arc, Mutex};

use bowerbird_core::id::ConfigItemId;
use bowerbird_core::store::{Store, event_log};
use bowerbird_core::{Caller, EventBus};
use bowerbird_indexers::script::{ScriptHost, ScriptLimits};
use bowerbird_secrets::Secrets;
use bowerbird_settings::config::{Change, Config};
use serde_json::Value;
use tempfile::TempDir;

/// Made up; fits a Secret name's and an id's pattern, as many real keys do.
const TYPED: &str = "made-up-key-5f0c9a17e2";
/// Made up, for the number fields.
const NUMBER: &str = "731.5";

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

/// Each kind wired as `main` wires it.
fn config(dir: &Path, store: &Store) -> Config {
    let secrets = Secrets::open(&dir.join("key"), &dir.join("secrets")).unwrap();
    let config_dir = dir.join("config");
    let mut config = Config::new(
        config_dir.clone(),
        store.clone(),
        EventBus::default(),
        secrets,
    );
    let own_folders =
        bowerbird_library::OwnFolders::state(dir).with("the Config folder", config_dir);
    let profiles = bowerbird_profiles::Profiles::new(config.kind().unwrap());
    config
        .kind_checked(
            bowerbird_library::validate_library(&own_folders, profiles),
            bowerbird_library::library_on_save,
        )
        .unwrap();
    let adapters = Arc::new(ScriptHost::new(ScriptLimits::default()));
    let adapters = bowerbird_indexers::Adapters::new(
        config
            .kind_validated(bowerbird_indexers::validate_adapter(&adapters))
            .unwrap(),
    );
    config
        .kind_validated::<bowerbird_indexers::Tracker>(bowerbird_indexers::validate_indexer(
            adapters,
        ))
        .unwrap();
    config.kind::<bowerbird::events::JellyfinSink>().unwrap();
    config
}

/// One refused item per check that can refuse it, each with the typed value in it.
fn cases(dir: &Path) -> Vec<(&'static str, &'static str, String)> {
    let config = dir.join("config").display().to_string();
    let library = |media_paths: &str| format!("media_paths: {media_paths}\n");
    let indexer = |more: &str| format!("url: https://a.example/\nadapter: example-form\n{more}\n");
    let adapter = |more: &str| format!("source: 'fn search(input) {{ [] }}'\n{more}\n");
    let sink =
        |more: &str| format!("url: https://a.example/\napi_key: jellyfin_sink.s.key\n{more}\n");
    vec![
        (
            "profile",
            "p",
            format!("levels:\n  - resolution: {TYPED}\n"),
        ),
        ("profile", "p", format!("levels: {TYPED}\n")),
        ("profile", "p", format!("tolerance: {TYPED}\n")),
        ("profile", "p", format!("description: [{TYPED}]\n")),
        (
            "profile",
            "p",
            format!("levels:\n  - {{resolution: 1080p, min: {NUMBER}GB/h, max: 2GB/h}}\n"),
        ),
        (
            "profile",
            "p",
            format!("levels:\n  - {{resolution: 1080p, min: {TYPED}}}\n"),
        ),
        ("profile", "p", format!("tolerance: {NUMBER}\n")),
        (
            "library",
            "library",
            library(&format!("[{{id: a, path: {TYPED}}}]")),
        ),
        (
            "library",
            "library",
            library(&format!("[{{id: a, path: /m, storage: {TYPED}}}]")),
        ),
        (
            "library",
            "library",
            library(&format!(
                "[{{id: tv, path: /m/tv}}, {{id: tv.4k, path: {TYPED}}}]"
            )),
        ),
        (
            "library",
            "library",
            library(&format!(
                "[{{id: a, path: /m, placement: [{{kind: {TYPED}}}]}}]"
            )),
        ),
        (
            "library",
            "library",
            library(&format!("[{{id: a, path: '{config}/{TYPED}'}}]")),
        ),
        (
            "library",
            "library",
            library(&format!(
                "[{{id: a, path: /m/{TYPED}}}, {{id: b, path: /m/{TYPED}}}]"
            )),
        ),
        (
            "library",
            "library",
            library(&format!("[{{id: '{TYPED}!', path: /m}}]")),
        ),
        (
            "library",
            "library",
            format!(
                "{}ask_when_missing_more_than: {TYPED}\n",
                library("[{id: a, path: /m}]")
            ),
        ),
        (
            "library",
            "library",
            format!(
                "{}profile_for_files_found_on_disk: [{TYPED}]\n",
                library("[{id: a, path: /m}]")
            ),
        ),
        (
            "library",
            "library",
            format!(
                "{}profile_for_files_found_on_disk: {TYPED}\n",
                library("[{id: a, path: /m}]")
            ),
        ),
        (
            "tracker",
            "i",
            indexer(&format!("pages_per_search: {TYPED}")),
        ),
        (
            "tracker",
            "i",
            indexer(&format!("check_new_releases: {TYPED}")),
        ),
        ("tracker", "i", indexer(&format!("rate_limit: {TYPED}"))),
        (
            "tracker",
            "i",
            format!("url: https://a.example/\nscript: {TYPED}\n"),
        ),
        (
            "tracker",
            "i",
            format!("url: {TYPED}\nadapter: example-form\n"),
        ),
        ("adapter", "s", adapter(&format!("hosts: [{TYPED}/]"))),
        (
            "adapter",
            "s",
            adapter(&format!(
                "variables: [{{name: '{TYPED}!', label: Key, secret: true}}]"
            )),
        ),
        ("adapter", "s", adapter(&format!("search: [{TYPED}]"))),
        ("adapter", "s", adapter(&format!("sign_in: [{TYPED}]"))),
        (
            "adapter",
            "s",
            adapter(&format!("categories: {{'1': {TYPED}}}")),
        ),
        (
            "adapter",
            "s",
            adapter(&format!("rate_limit: {{calls: {TYPED}}}")),
        ),
        (
            "jellyfin_sink",
            "s",
            sink(&format!(
                "path_mappings: [{{local: {TYPED}, jellyfin: /m}}]"
            )),
        ),
        (
            "jellyfin_sink",
            "s",
            format!("url: {TYPED}\napi_key: jellyfin_sink.s.key\n"),
        ),
        (
            "jellyfin_sink",
            "s",
            sink(&format!("path_mappings: {TYPED}")),
        ),
    ]
}

fn folder(kind: &str) -> &'static str {
    match kind {
        "profile" => "profiles",
        "library" => "library",
        "tracker" => "trackers",
        "adapter" => "adapters",
        _ => "jellyfin_sinks",
    }
}

#[tokio::test]
async fn a_refused_items_typed_value_is_never_shown_back() {
    let log = Log::default();
    let writer = log.clone();
    tracing::subscriber::set_global_default(
        tracing_subscriber::fmt()
            .with_max_level(tracing::Level::TRACE)
            .with_writer(move || writer.clone())
            .finish(),
    )
    .unwrap();

    for index in 0..cases(Path::new("/")).len() {
        let dir = TempDir::new().unwrap();
        for name in ["config", "key", "secrets"] {
            fs::create_dir_all(dir.path().join(name)).unwrap();
        }
        let (kind, id, text) = cases(dir.path()).swap_remove(index);
        let store = Store::open(dir.path().join("bowerbird.db"), &[]).unwrap();

        // At load: the file on disk.
        let file = dir.path().join("config").join(folder(kind));
        fs::create_dir_all(&file).unwrap();
        fs::write(file.join(format!("{id}.yaml")), &text).unwrap();
        let config = config(dir.path(), &store);
        let listed = config.list(Some(kind)).unwrap();
        let errors = &listed[0].items[0].errors;
        assert!(!errors.is_empty(), "{kind} loaded:\n{text}");
        let answered = serde_json::to_string(&listed).unwrap();
        assert!(!answered.contains(TYPED), "{text}\n{answered}");
        assert!(!answered.contains(NUMBER), "{text}\n{answered}");

        // At save: the same item through the operation's path.
        fs::remove_file(file.join(format!("{id}.yaml"))).unwrap();
        let item: Value = serde_saphyr::from_str(&text).unwrap();
        let refused = config
            .save(
                vec![Change {
                    kind: kind.to_owned(),
                    id: ConfigItemId::try_new(id).unwrap(),
                    item: Some(item),
                    was: None,
                    renamed_from: None,
                }],
                None,
                BTreeMap::new(),
                BTreeSet::new(),
                &Caller::User(bowerbird_core::id::UserId::generate()),
            )
            .await
            .unwrap_err()
            .to_string();
        assert!(!refused.contains(TYPED), "{text}\n{refused}");
        assert!(!refused.contains(NUMBER), "{text}\n{refused}");

        let last = store.call(|c| event_log::last_id(c)).await.unwrap();
        assert_eq!(last, None, "a refusal logged an Event");
    }
    let logged = String::from_utf8(log.0.lock().unwrap().clone()).unwrap();
    assert!(logged.contains("ignoring invalid config item"), "{logged}");
    assert!(!logged.contains(TYPED), "{logged}");
    assert!(!logged.contains(NUMBER), "{logged}");
}
