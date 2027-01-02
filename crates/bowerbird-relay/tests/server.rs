#![allow(clippy::unwrap_used, reason = "a failure should be loud")]
use crate::common;

use std::sync::Arc;

use bowerbird_relay::config::Startup;
use bowerbird_relay::{Deps, Handler, server};
use common::{Captured, Options, Setup, clock};
use tokio::net::{TcpListener, TcpStream};

async fn relay(setup: &Setup) -> Arc<Handler> {
    let config = Startup::from_toml(&setup.config).unwrap();
    let deps = Deps {
        clock: clock(),
        log: Arc::new(Captured::default()),
    };
    Arc::new(Handler::start(&config, deps).await.unwrap())
}

#[tokio::test]
async fn a_stop_finishes_the_answer_in_flight_and_takes_no_new_connection() {
    let setup = Setup::new(Options::default()).await;
    setup
        .tmdb
        .route("/3/movie/9200001", 200, "tmdb-movie.json")
        .await;
    let gate = setup.tmdb.hold();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let (stop, stopped) = tokio::sync::oneshot::channel::<()>();
    let mut serving = tokio::spawn(server::serve(listener, relay(&setup).await, async move {
        let _ = stopped.await;
    }));

    let in_flight = tokio::spawn(
        common::client()
            .get(format!("http://{addr}/film/tmdb/9200001"))
            .send(),
    );
    setup.tmdb.arrived().await;
    stop.send(()).unwrap();
    // Once the listener is closed, the server is waiting on the one answer left.
    while TcpStream::connect(addr).await.is_ok() {
        tokio::task::yield_now().await;
    }
    assert!(
        !serving.is_finished(),
        "the server waits for the answer in flight"
    );

    gate.add_permits(1);
    let got = in_flight.await.unwrap().unwrap();
    assert_eq!(got.status(), 200, "the answer in flight is sent");
    let film = bowerbird_metadata_api::relay::decode(&got.bytes().await.unwrap()).unwrap();
    assert_eq!(film.name, "The Lighthouse Keeper", "whole");
    (&mut serving).await.unwrap();
}
