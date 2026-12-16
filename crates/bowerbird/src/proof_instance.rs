//! #2178: an instance started with `local/proof.yaml` opens no connection to any Metadata
//! source when a person searches, adds and refreshes a Title. Each source's address is a
//! listener that counts connections; a fresh instance reaches them.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use bowerbird_core::{CallContext, Caller};
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

const PROOF_SETTINGS: &str = include_str!("../../../local/proof.yaml");
const NOT_FOUND: &[u8] =
    b"HTTP/1.1 404 Not Found\r\ncontent-length: 0\r\nconnection: close\r\n\r\n";

struct Counted {
    url: String,
    connections: Arc<AtomicUsize>,
}

impl Counted {
    /// Counted before it answers, so before the caller sees an answer. A bare 404 with no
    /// body, as a dropped connection is retried for minutes.
    async fn start() -> Self {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind");
        let url = format!("http://{}", listener.local_addr().expect("address"));
        let connections = Arc::new(AtomicUsize::new(0));
        let count = Arc::clone(&connections);
        tokio::spawn(async move {
            while let Ok((mut socket, _)) = listener.accept().await {
                count.fetch_add(1, Ordering::SeqCst);
                tokio::spawn(async move {
                    let mut request = [0; 8192];
                    let _ = socket.read(&mut request).await;
                    let _ = socket.write_all(NOT_FOUND).await;
                });
            }
        });
        Self { url, connections }
    }

    fn connections(&self) -> usize {
        self.connections.load(Ordering::SeqCst)
    }
}

/// One listener per Metadata source. The relay needs none: proof.yaml sets no relay address.
type Listeners = [(&'static str, Counted); 4];

async fn listeners() -> Listeners {
    [
        ("radarr", Counted::start().await),
        ("skyhook", Counted::start().await),
        ("tmdb", Counted::start().await),
        ("tvdb", Counted::start().await),
    ]
}

fn app(listeners: &Listeners, dir: &std::path::Path) -> crate::App {
    let [radarr, skyhook, tmdb, tvdb] = listeners.each_ref().map(|(_, c)| c.url.clone());
    let mut sources = crate::SourceConstants {
        tmdb_url: Some(tmdb),
        tvdb_url: Some(tvdb),
        ..Default::default()
    };
    sources.radarr.url = radarr;
    sources.skyhook.url = skyhook;
    crate::app_with_sources(dir, sources)
}

fn connections(listeners: &Listeners) -> [(&'static str, usize); 4] {
    listeners
        .each_ref()
        .map(|(name, c)| (*name, c.connections()))
}

async fn call(app: &crate::App, name: &str, input: Value) -> Result<Value, String> {
    let context = CallContext {
        caller: Caller::User(bowerbird_core::id::UserId::generate()),
    };
    app.registry
        .call(context, name, input)
        .await
        .map_err(|error| format!("{error:?}"))
}

/// A search for a film and a show, a show added by its id and matched, and a refresh of it.
/// The sources answer nothing, so each call's own answer is beside the point.
async fn search_add_refresh(app: &crate::App, dir: &std::path::Path) {
    let shows = dir.join("shows");
    std::fs::create_dir_all(&shows).expect("folder");
    let library = json!({"kind": "library", "id": "library", "item": {"media_paths": [
        {"id": "shows", "path": shows, "placement": [{"kind": "show"}]},
    ], "default_for_films": "shows", "default_for_shows": "shows"}});
    let saved = call(app, "settings_save", json!({"config": [library]})).await;
    assert_eq!(saved.expect("saved")["errors"], json!([]));

    let film = json!({"kind": "film", "name": "Quiet Orchard", "year": 1995});
    let _ = call(app, "title_search", film).await;
    let show = json!({"kind": "show", "name": "Harbor Lights"});
    let _ = call(app, "title_search", show).await;
    let ids = json!({"tvdb_id": 900001});
    let added = call(
        app,
        "want_add",
        json!({"kind": "show", "name": "Harbor Lights", "ids": ids}),
    )
    .await
    .expect("want_add");
    let matched = json!({"want_id": added["id"], "tvdb_id": 900001});
    let _ = call(app, "want_match", matched).await;
    let refresh = json!({"title_id": added["title"]["id"], "tvdb_id": 900001});
    let _ = call(app, "title_refresh", refresh).await;
}

#[tokio::test]
async fn a_proof_instance_opens_no_connection_to_any_metadata_source() {
    let fresh = tempfile::tempdir().expect("temp dir");
    crate::folders::Folders::under(fresh.path());
    let reached = listeners().await;
    search_add_refresh(&app(&reached, fresh.path()), fresh.path()).await;
    let [radarr, skyhook, ..] = connections(&reached);
    assert!(radarr.1 > 0 && skyhook.1 > 0, "{:?}", connections(&reached));

    let proof = tempfile::tempdir().expect("temp dir");
    let folders = crate::folders::Folders::under(proof.path());
    std::fs::write(folders.state.join("settings.yaml"), PROOF_SETTINGS).expect("settings");
    let untouched = listeners().await;
    search_add_refresh(&app(&untouched, proof.path()), proof.path()).await;
    let counts = connections(&untouched);
    assert!(counts.iter().all(|(_, count)| *count == 0), "{counts:?}");
}
