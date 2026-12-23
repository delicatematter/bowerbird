//! A local server answering from recorded fixtures, for the tests of the crates that call
//! an outside service. Each crate keeps only its rule from a call to a fixture name.

use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use axum::Router;
use axum::extract::{Query, State};
use axum::http::{HeaderMap, Method, StatusCode, Uri, header};
use axum::response::{IntoResponse, Response};

/// Fixture bodies by their path below the fixtures folder, `/`-separated.
type Recorded = Arc<HashMap<String, Vec<u8>>>;

/// A call the server received.
pub struct Call {
    pub method: Method,
    pub path: String,
    pub query: HashMap<String, String>,
    pub headers: HeaderMap,
    pub body: Vec<u8>,
    recorded: Recorded,
}

impl Call {
    pub fn is_recorded(&self, name: &str) -> bool {
        self.recorded.contains_key(name)
    }
}

pub enum Answer {
    /// The fixture `name` as JSON with the status; 404 when it was not recorded.
    Recorded(String, StatusCode),
    /// An answer no fixture holds, such as a refusal the service makes up.
    /// docs/conventions/tests.md wants answers from fixtures: keep this to statuses with no
    /// body worth recording.
    Made(Response),
}

/// Serves the fixtures under `dir` at the returned `http://127.0.0.1:<port>`, answering
/// each call as `answer` says.
pub async fn replay<A>(dir: PathBuf, answer: A) -> io::Result<String>
where
    A: Fn(&Call) -> Answer + Send + Sync + 'static,
{
    let recorded = tokio::task::spawn_blocking(move || read_all(&dir))
        .await
        .map_err(io::Error::other)??;
    let replay = Arc::new(Replay {
        recorded: Arc::new(recorded),
        answer,
    });
    let app = Router::new().fallback(respond::<A>).with_state(replay);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let url = format!("http://{}", listener.local_addr()?);
    tokio::spawn(async move { axum::serve(listener, app).await });
    Ok(url)
}

struct Replay<A> {
    recorded: Recorded,
    answer: A,
}

async fn respond<A>(
    State(replay): State<Arc<Replay<A>>>,
    method: Method,
    uri: Uri,
    headers: HeaderMap,
    Query(query): Query<HashMap<String, String>>,
    body: axum::body::Bytes,
) -> Response
where
    A: Fn(&Call) -> Answer + Send + Sync + 'static,
{
    let call = Call {
        method,
        path: uri.path().to_owned(),
        query,
        headers,
        body: body.to_vec(),
        recorded: replay.recorded.clone(),
    };
    match (replay.answer)(&call) {
        Answer::Recorded(name, status) => match replay.recorded.get(&name) {
            Some(body) => (
                status,
                [(header::CONTENT_TYPE, "application/json")],
                body.clone(),
            )
                .into_response(),
            None => (StatusCode::NOT_FOUND, format!("not recorded: {name}")).into_response(),
        },
        Answer::Made(response) => response,
    }
}

fn read_all(dir: &Path) -> io::Result<HashMap<String, Vec<u8>>> {
    let mut recorded = HashMap::new();
    let mut folders = vec![(dir.to_path_buf(), String::new())];
    while let Some((folder, prefix)) = folders.pop() {
        for entry in std::fs::read_dir(&folder)? {
            let entry = entry?;
            let name = format!("{prefix}{}", entry.file_name().to_string_lossy());
            if entry.file_type()?.is_dir() {
                folders.push((entry.path(), format!("{name}/")));
            } else {
                recorded.insert(name, std::fs::read(entry.path())?);
            }
        }
    }
    Ok(recorded)
}
