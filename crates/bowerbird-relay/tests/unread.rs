//! Clients that ask and never read: each answer has a deadline, and all of them a bound.

#![allow(clippy::unwrap_used, reason = "a failure should be loud")]

use crate::common;

use std::time::Duration;

use common::{Options, Setup, TestRelay, clock, gzip_bytes, send};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::{TcpSocket, TcpStream};

const UNSENT: &str = "relay_unsent_bytes";

/// Bytes gzip cannot shrink, from a fixed xorshift seed.
fn noise(len: usize) -> Vec<u8> {
    let mut state: u64 = 0x9e37_79b9_7f4a_7c15;
    (0..len)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state.to_le_bytes()[0]
        })
        .collect()
}

/// A route whose answer, taken as gzip, is about `len` bytes.
async fn big(setup: &Setup, len: usize) -> u64 {
    let body = gzip_bytes(&noise(len));
    let size = u64::try_from(body.len()).unwrap();
    setup.tmdb.labelled_gzip_route("/3/movie/1", body).await;
    size
}

/// Asks for the big answer with a tiny receive window and never reads.
async fn stalled(relay: &TestRelay) -> TcpStream {
    let socket = TcpSocket::new_v4().unwrap();
    socket.set_recv_buffer_size(4096).unwrap();
    let mut stream = socket.connect(relay.addr).await.unwrap();
    stream
        .write_all(b"GET /tmdb/movie/1 HTTP/1.1\r\nhost: relay\r\nuser-agent: bowerbird/1.0.0\r\naccept-encoding: gzip\r\n\r\n")
        .await
        .unwrap();
    stream
}

/// Waits for the relay to hand `bytes` to connections. Bounded, so a bug fails, not hangs.
async fn until_held(relay: &TestRelay, bytes: u64) {
    for _ in 0..100_000 {
        if relay.metric(UNSENT).await >= bytes {
            return;
        }
        tokio::task::yield_now().await;
    }
}

#[tokio::test]
async fn an_answer_not_read_by_its_deadline_is_cut_and_its_memory_freed() {
    let setup = Setup::new(Options::default()).await;
    let size = big(&setup, 4 << 20).await;
    let clock = clock();
    let relay = setup.relay(clock.clone()).await;

    let mut reader = stalled(&relay).await;
    until_held(&relay, size).await;
    assert_eq!(relay.metric(UNSENT).await, size, "held while unread");

    clock.advance(Duration::from_secs(29));
    relay.relay.cut_slow();
    assert_eq!(
        relay.metric(UNSENT).await,
        size,
        "within request_timeout_secs"
    );

    clock.advance(Duration::from_secs(1));
    relay.relay.cut_slow();
    assert_eq!(relay.metric(UNSENT).await, 0, "freed at the deadline");
    let mut got = Vec::new();
    // A guard against a hang, not a wait: the relay has closed the connection by now.
    let closed = tokio::time::timeout(Duration::from_secs(10), reader.read_to_end(&mut got)).await;
    assert!(closed.is_ok(), "the connection is closed");
    assert!(
        u64::try_from(got.len()).unwrap() < size,
        "before the answer was whole"
    );
    assert_eq!(
        relay
            .metric(r#"relay_refusals_total{upstream="none",reason="write_deadline"}"#)
            .await,
        1,
        "counted"
    );
}

#[tokio::test]
async fn unread_answers_together_stay_under_their_bound() {
    // 64 × 5 MiB: 320 MiB in all.
    let setup = Setup::new(Options {
        max_body_bytes: 5 << 20,
        ..Options::default()
    })
    .await;
    let size = big(&setup, 4 << 20).await;
    let clock = clock();
    let relay = setup.relay(clock.clone()).await;
    let fit = (320 << 20) / size;

    let mut held = Vec::new();
    for n in 0..fit {
        held.push(stalled(&relay).await);
        until_held(&relay, size * (n + 1)).await;
    }
    let past = send(gzip(&relay)).await;

    assert_eq!(
        relay.metric(UNSENT).await,
        fit * size,
        "held up to the bound"
    );
    assert_eq!(past.status, 503, "past it, refused");
    assert_eq!(past.body, r#"{"error":"unread_answers"}"#, "reason");
    assert_eq!(past.header("retry-after"), Some("1"), "soon");

    clock.advance(Duration::from_secs(30));
    relay.relay.cut_slow();
    let later = send(gzip(&relay)).await;
    assert_eq!(later.status, 200, "room again once the readers are cut");
    assert_eq!(u64::try_from(later.body.len()).unwrap(), size, "whole");
}

fn gzip(relay: &TestRelay) -> reqwest::RequestBuilder {
    common::client()
        .get(relay.url("/tmdb/movie/1"))
        .header("accept-encoding", "gzip")
}
