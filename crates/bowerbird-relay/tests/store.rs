//! The hosted relay's store, as the container calls it: the Durable Object reads and answers
//! the same calls in `deploy/relay/worker/answers.test.ts`.

#![allow(clippy::unwrap_used, reason = "a failure should be loud")]

use crate::common;

use std::collections::BTreeMap;
use std::convert::Infallible;
use std::sync::{Arc, Mutex};

use bowerbird_relay::store::object::ObjectStore;
use bowerbird_relay::store::{Changes, Head, Position, Row, Store as _};
use common::{Options, Setup, clock};
use http_body_util::{BodyExt as _, Full};
use hyper::body::{Bytes, Incoming};
use hyper::server::conn::http1;
use hyper::service::service_fn;
use hyper::{Request, Response};
use hyper_util::rt::TokioIo;
use serde::Deserialize;
use tokio::net::TcpListener;

#[derive(Deserialize, Clone, Debug, PartialEq)]
struct Call {
    path: String,
    sent: String,
    answer: Option<String>,
}

/// Answers each request with the next call's answer, and keeps what was sent.
async fn durable_object(calls: Vec<Call>) -> (String, Arc<Mutex<Vec<(String, String)>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let sent = Arc::new(Mutex::new(Vec::new()));
    let kept = sent.clone();
    tokio::spawn(async move {
        loop {
            let (stream, _) = listener.accept().await.unwrap();
            let (calls, kept) = (calls.clone(), kept.clone());
            let service = service_fn(move |request: Request<Incoming>| {
                let (calls, kept) = (calls.clone(), kept.clone());
                async move {
                    let path = request.uri().path().to_owned();
                    let body = request.into_body().collect().await.unwrap().to_bytes();
                    let nth = {
                        let mut kept = kept.lock().unwrap();
                        kept.push((path, String::from_utf8(body.to_vec()).unwrap()));
                        kept.len() - 1
                    };
                    let answer = calls.get(nth).and_then(|call| call.answer.clone());
                    let status = if answer.is_some() { 200 } else { 204 };
                    let body = Full::new(Bytes::from(answer.unwrap_or_default()));
                    Ok::<_, Infallible>(Response::builder().status(status).body(body).unwrap())
                }
            });
            tokio::spawn(http1::Builder::new().serve_connection(TokioIo::new(stream), service));
        }
    });
    (url, sent)
}

#[tokio::test]
async fn the_container_and_the_durable_object_speak_the_same_calls() {
    let calls: Vec<Call> = serde_json::from_str(include_str!(
        "../../../deploy/relay/worker/store-calls.json"
    ))
    .unwrap();
    let (url, sent) = durable_object(calls.clone()).await;
    let store = ObjectStore::new(&url, reqwest::Client::new());
    let tvdb = "/show/tvdb/81001";
    let imdb = "/show/imdb/tt0810010";
    let show = Row {
        head: Head {
            key: tvdb.to_owned(),
            tags: vec![tvdb.to_owned()],
            asked_at: 1000,
            expires_at: 5000,
            names: None,
            seasons: vec![71],
            episodes: vec![91, 92],
            size: 4,
        },
        body: Bytes::from_static(b"body"),
    };
    let id = Row {
        head: Head {
            key: imdb.to_owned(),
            tags: vec![imdb.to_owned()],
            asked_at: 1000,
            expires_at: 2000,
            names: Some(tvdb.to_owned()),
            seasons: Vec::new(),
            episodes: Vec::new(),
            size: 0,
        },
        body: Bytes::new(),
    };
    let mut read = show.clone();
    // Only a change feed asks for these, and the Durable Object holds them apart.
    read.head.seasons.clear();
    read.head.episodes.clear();
    let position = Position {
        through: 600,
        ran_at: 1200,
    };

    store.write(show).await.unwrap();
    store.write(id.clone()).await.unwrap();
    assert_eq!(store.read(tvdb, 4999).await.unwrap(), Some(read));
    assert_eq!(store.read(imdb, 1999).await.unwrap(), Some(id));
    assert_eq!(store.read(tvdb, 5000).await.unwrap(), None);
    store.sweep(900).await.unwrap();
    store.reached("tvdb", position).await.unwrap();
    assert_eq!(
        store.positions().await.unwrap(),
        BTreeMap::from([("tvdb".to_owned(), position)])
    );
    let changes = Changes {
        titles: BTreeMap::from([("/film/tmdb/1".to_owned(), 1100)]),
        seasons: BTreeMap::from([(7, 1100)]),
        episodes: BTreeMap::from([(92, 1100)]),
    };
    store.drop_changed(changes).await.unwrap();
    assert_eq!(store.read(tvdb, 4999).await.unwrap(), None);
    store.shorten(1500).await.unwrap();
    assert_eq!(store.read(imdb, 1500).await.unwrap(), None);

    let expected: Vec<(String, String)> = calls.into_iter().map(|c| (c.path, c.sent)).collect();
    assert_eq!(*sent.lock().unwrap(), expected);
}

/// A row that is not there is one no change feed can drop, so no edge may keep its answer.
#[tokio::test]
async fn with_no_store_a_title_is_answered_and_kept_by_no_one() {
    let setup = Setup::new(Options::default()).await;
    let film = "/3/movie/9200001";
    setup.tmdb.route(film, 200, "tmdb-movie.json").await;
    let gone = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("store_url = \"http://{}\"\n", gone.local_addr().unwrap());
    drop(gone);
    let relay = common::TestRelay::start(&format!("{url}{}", setup.config), clock()).await;

    let got = relay.get("/film/tmdb/9200001").await;

    assert_eq!(got.status, 200);
    assert_eq!(got.header("cache-control"), Some("no-store"));
    assert_eq!(relay.get("/about").await.status, 200);
    assert!(!relay.relay.run().await, "a run that did not end well");
}
