//! The Live stream: server-sent events the UI reads to stay current. Logged events in log
//! order, each with its id so a reconnect resumes after the last one seen; Nudges as they
//! happen; and `reload` when the browser should re-read its pages instead of catching up.

use std::convert::Infallible;
use std::sync::Arc;
use std::time::Duration;

use axum::extract::{Query, State};
use axum::http::HeaderMap;
use axum::response::sse::{Event as SseEvent, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Extension, Router};
use bowerbird_auth::Auth;
use bowerbird_core::id::EventId;
use bowerbird_core::store::{Store, StoreError, event_log};
use bowerbird_core::{
    Caller, ErrorKind, EventBus, LoggedEvent, OperationError, TokenScope, shown_text,
};
use bowerbird_http::rest::ApiError;
use serde::Deserialize;
use tokio::sync::{OwnedSemaphorePermit, Semaphore, broadcast, mpsc, watch};
use tokio::time::{Instant, MissedTickBehavior, interval_at};

pub const LIVE_PATH: &str = "/api/v1/live";

/// Each stream is a task and a socket; a browser holds one for all its tabs.
const MAX_STREAMS: usize = 64;
/// Further behind than this, the browser re-reads its pages: cheaper than replaying a scan.
const MAX_BEHIND: u32 = 200;
/// Messages queued per stream while the socket is slow; Events wait, a Nudge that finds it
/// full becomes a `reload`.
const QUEUE: usize = 32;
/// Ends a stream whose Session or Token stopped being valid (no Event says so), and reads
/// the log again for an Event committed but never published: its caller hung up first.
const TICK: Duration = Duration::from_secs(10);

#[derive(Clone)]
pub(crate) struct Live {
    store: Store,
    bus: EventBus,
    slots: Arc<Semaphore>,
    closed: Arc<watch::Sender<bool>>,
}

#[derive(Debug, Deserialize)]
struct LiveQuery {
    /// The last Event the browser saw. `Last-Event-ID` works too.
    after: Option<String>,
}

impl Live {
    pub(crate) fn new(store: Store, bus: EventBus) -> Self {
        Self {
            store,
            bus,
            slots: Arc::new(Semaphore::new(MAX_STREAMS)),
            closed: Arc::new(watch::Sender::new(false)),
        }
    }

    /// Expects the server's auth layer around it, like the REST surface; `auth` re-checks
    /// the stream's credential every tick.
    pub(crate) fn router(&self, auth: Auth) -> Router {
        Router::new()
            .route(LIVE_PATH, get(open))
            .with_state((self.clone(), auth))
    }

    /// Ends every stream, so graceful shutdown does not wait on them forever.
    pub(crate) fn close(&self) {
        self.closed.send_replace(true);
    }

    /// Each open stream holds a slot until its task ends.
    pub(crate) fn streams(&self) -> usize {
        MAX_STREAMS - self.slots.available_permits()
    }
}

async fn open(
    State((live, auth)): State<(Live, Auth)>,
    Query(query): Query<LiveQuery>,
    caller: Option<Extension<Caller>>,
    headers: HeaderMap,
) -> Response {
    // None only when the router is mounted without the auth layer.
    let Some(Extension(caller)) = caller else {
        let error = OperationError::new(ErrorKind::Unauthenticated, "sign in first");
        return ApiError(error).into_response();
    };
    if let Err(refused) = bowerbird_http::rest::needs(&caller, TokenScope::Read) {
        return refused.into_response();
    }
    let Ok(permit) = Arc::clone(&live.slots).try_acquire_owned() else {
        let error = OperationError::new(ErrorKind::Unavailable, "too many live streams open")
            .with_hint("close other Bowerbird tabs; pages fall back to reading every so often");
        return ApiError(error).into_response();
    };
    let after = query.after.or_else(|| {
        headers
            .get("last-event-id")
            .and_then(|value| value.to_str().ok())
            .map(str::to_owned)
    });
    let (sender, receiver) = mpsc::channel(QUEUE);
    tokio::spawn(run(live, auth, headers, after, sender, permit));
    // Ends when the task drops its sender.
    let stream = futures::stream::unfold(receiver, |mut receiver| async move {
        let message = receiver.recv().await?;
        Some((Ok::<_, Infallible>(message), receiver))
    });
    Sse::new(stream)
        .keep_alive(KeepAlive::default())
        .into_response()
}

/// The stream ends: the browser went away, the server is closing, or the log is unreadable.
struct Gone;

async fn run(
    live: Live,
    auth: Auth,
    headers: HeaderMap,
    after: Option<String>,
    sender: mpsc::Sender<SseEvent>,
    _permit: OwnedSemaphorePermit,
) {
    // While any is open, the engine reads running Downloads every few seconds.
    let _open = live.bus.open_live_stream();
    let mut events = live.bus.subscribe();
    let mut nudges = live.bus.subscribe_nudges();
    let mut closed = live.closed.subscribe();
    let Ok(mut cursor) = start(&live.store, after, &sender).await else {
        return;
    };
    let mut tick = interval_at(Instant::now() + TICK, TICK);
    tick.set_missed_tick_behavior(MissedTickBehavior::Delay);
    loop {
        if *closed.borrow() {
            return;
        }
        // Drops wake-ups for Events the read below covers.
        events = events.resubscribe();
        match catch_up(&live.store, &mut cursor, &sender).await {
            Ok(true) => continue,
            Ok(false) => {}
            Err(CatchUp::Gone) => return,
            Err(CatchUp::Store(error)) => {
                tracing::warn!(%error, "reading the event log for a live stream");
            }
        }
        loop {
            tokio::select! {
                _ = events.recv() => break,
                nudge = nudges.recv() => {
                    // A Nudge lost to a lag or a full queue may be the only one for its
                    // change, so the browser re-reads instead.
                    let dropped = match nudge {
                        Ok(nudge) => match message(&nudge, "nudge").map(|m| sender.try_send(m)) {
                            Some(Err(mpsc::error::TrySendError::Closed(_))) => return,
                            Some(Err(mpsc::error::TrySendError::Full(_))) => true,
                            Some(Ok(())) | None => false,
                        },
                        Err(broadcast::error::RecvError::Lagged(_)) => true,
                        Err(broadcast::error::RecvError::Closed) => return,
                    };
                    if dropped && reload(&sender, cursor.as_ref()).await.is_err() {
                        return;
                    }
                }
                _ = tick.tick() => {
                    // The browser's reconnect then gets 401 and goes to Sign-in.
                    if !still_valid(&auth, &headers).await {
                        return;
                    }
                    break;
                }
                _ = closed.changed() => return,
                () = sender.closed() => return,
            }
        }
    }
}

/// Through the same check as every request: signed out, Sessions ended by a new password,
/// the user removed, a Token revoked, or any of them or the proxy's
/// sign-in expired all end the stream.
async fn still_valid(auth: &Auth, headers: &HeaderMap) -> bool {
    match auth.caller(headers).await {
        Ok(caller) => caller.is_some_and(|caller| caller.has(TokenScope::Read)),
        Err(error) => {
            tracing::warn!(%error, "re-checking a live stream's credential");
            false
        }
    }
}

/// Where the stream starts: after `after` when the log holds it and the browser is not far
/// behind, else at the newest Event. Either way with a `reload`: Nudges sent while no
/// stream was open are gone.
async fn start(
    store: &Store,
    after: Option<String>,
    sender: &mpsc::Sender<SseEvent>,
) -> Result<Option<EventId>, Gone> {
    let after: Option<EventId> = after.and_then(|raw| raw.parse().ok());
    let found = store
        .call(move |connection| {
            if let Some(after) = after
                && event_log::contains(connection, &after)?
                && event_log::after(connection, Some(&after), MAX_BEHIND + 1)?.len()
                    <= MAX_BEHIND as usize
            {
                return Ok(Some(after));
            }
            event_log::last_id(connection)
        })
        .await;
    match found {
        Ok(cursor) => {
            reload(sender, cursor.as_ref()).await?;
            Ok(cursor)
        }
        Err(error) => {
            // Ending the stream makes the browser reconnect, after a pause.
            tracing::warn!(%error, "starting a live stream");
            Err(Gone)
        }
    }
}

enum CatchUp {
    Gone,
    Store(StoreError),
}

/// Sends the Events after `cursor`; true when it sent any, so there may be more.
async fn catch_up(
    store: &Store,
    cursor: &mut Option<EventId>,
    sender: &mpsc::Sender<SseEvent>,
) -> Result<bool, CatchUp> {
    let after = cursor.clone();
    let read = store
        .call(move |connection| {
            let batch = event_log::after(connection, after.as_ref(), MAX_BEHIND + 1)?;
            if batch.len() > MAX_BEHIND as usize {
                return Ok(Err(event_log::last_id(connection)?));
            }
            // Retention deleted the cursor, so `after` reads nothing ever again.
            if batch.is_empty()
                && let Some(after) = &after
                && !event_log::contains(connection, after)?
            {
                return Ok(Err(event_log::last_id(connection)?));
            }
            Ok(Ok(batch))
        })
        .await
        .map_err(CatchUp::Store)?;
    match read {
        Ok(batch) => {
            let sent = !batch.is_empty();
            for logged in batch {
                send_event(sender, &logged).await?;
                *cursor = Some(logged.id);
            }
            Ok(sent)
        }
        Err(newest) => {
            reload(sender, newest.as_ref())
                .await
                .map_err(|Gone| CatchUp::Gone)?;
            *cursor = newest;
            Ok(false)
        }
    }
}

async fn send_event(sender: &mpsc::Sender<SseEvent>, logged: &LoggedEvent) -> Result<(), CatchUp> {
    let Some(message) = message(logged, "event") else {
        return Ok(());
    };
    sender
        .send(message.id(logged.id.as_str()))
        .await
        .map_err(|_| CatchUp::Gone)
}

/// The id moves the browser's cursor, so a reconnect does not replay what it re-reads.
async fn reload(sender: &mpsc::Sender<SseEvent>, newest: Option<&EventId>) -> Result<(), Gone> {
    let message = SseEvent::default()
        .event("reload")
        .id(newest.map_or("", EventId::as_str))
        // A message without data never reaches the browser's listener.
        .data("{}");
    sender.send(message).await.map_err(|_| Gone)
}

fn message<T: serde::Serialize>(value: &T, name: &str) -> Option<SseEvent> {
    let message = serde_json::to_value(value).map_err(axum::Error::new);
    let message = message.and_then(|mut value| {
        shown_text::clean(&mut value);
        SseEvent::default().event(name).json_data(value)
    });
    match message {
        Ok(message) => Some(message),
        Err(error) => {
            tracing::error!(%error, name, "serializing a live message");
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use axum::body::{Body, BodyDataStream};
    use axum::http::{Request, StatusCode};
    use bowerbird_core::id::IndexerId;
    use bowerbird_core::{Event, Nudge};
    use futures::StreamExt as _;
    use tower::ServiceExt as _;

    use super::*;
    use bowerbird_auth::TokenValue;

    struct Fixture {
        _dir: tempfile::TempDir,
        store: Store,
        bus: EventBus,
        live: Live,
        router: Router,
        session: TokenValue,
    }

    async fn fixture() -> Fixture {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(
            dir.path().join("bowerbird.db"),
            &[crate::events::TABLES, bowerbird_auth::TABLES],
        )
        .unwrap();
        let (_secrets, secrets) = bowerbird_secrets::testing::secrets();
        let (_settings, _saved, live) =
            bowerbird_settings::testing::started(&bowerbird_auth::AuthSettings::default());
        let auth = Auth::new(
            live,
            None,
            store.clone(),
            EventBus::default(),
            secrets,
            Arc::new(|_| Ok(false)),
        )
        .unwrap();
        let session = auth
            .setup("ada@example.com".parse().unwrap(), None, "root".into())
            .await
            .unwrap()
            .unwrap();
        let bus = EventBus::default();
        let live = Live::new(store.clone(), bus.clone());
        let router = live
            .router(auth.clone())
            .layer(axum::middleware::from_fn_with_state(
                auth,
                bowerbird_auth::authenticate,
            ));
        Fixture {
            _dir: dir,
            store,
            bus,
            live,
            router,
            session,
        }
    }

    fn gap(pages: u32) -> Event {
        Event::HistoryPruned {
            events: u64::from(pages),
            jobs: 0,
        }
    }

    impl Fixture {
        /// Logs `count` Events and publishes them, as the engine does after commit.
        async fn append(&self, first: u32, count: u32) -> Vec<LoggedEvent> {
            let logged = self
                .store
                .call(move |connection| {
                    (first..first + count)
                        .map(|pages| event_log::append(connection, &gap(pages)))
                        .collect::<Result<Vec<_>, _>>()
                })
                .await
                .unwrap();
            for event in &logged {
                self.bus.publish(event.clone());
            }
            logged
        }

        async fn open(&self, after: Option<&EventId>) -> Stream {
            let uri = match after {
                Some(id) => format!("{LIVE_PATH}?after={id}"),
                None => LIVE_PATH.to_owned(),
            };
            let response = self
                .router
                .clone()
                .oneshot(self.request(&uri))
                .await
                .unwrap();
            assert_eq!(response.status(), StatusCode::OK);
            Stream {
                body: response.into_body().into_data_stream(),
                buffer: String::new(),
            }
        }

        fn request(&self, uri: &str) -> Request<Body> {
            Request::get(uri)
                .header("authorization", format!("Bearer {}", self.session.expose()))
                .body(Body::empty())
                .unwrap()
        }
    }

    struct Stream {
        body: BodyDataStream,
        buffer: String,
    }

    #[derive(Debug, PartialEq)]
    struct Message {
        name: String,
        id: Option<String>,
        data: serde_json::Value,
    }

    impl Stream {
        async fn next(&mut self) -> Option<Message> {
            loop {
                if let Some(end) = self.buffer.find("\n\n") {
                    let block: String = self.buffer.drain(..end + 2).collect();
                    let mut message = Message {
                        name: String::new(),
                        id: None,
                        data: serde_json::Value::Null,
                    };
                    for line in block.lines() {
                        match line.split_once(':') {
                            Some(("event", value)) => message.name = value.trim().to_owned(),
                            Some(("id", value)) => message.id = Some(value.trim().to_owned()),
                            Some(("data", value)) => {
                                message.data = serde_json::from_str(value.trim()).unwrap();
                            }
                            _ => {}
                        }
                    }
                    if message.name.is_empty() {
                        continue; // a keep-alive comment
                    }
                    return Some(message);
                }
                let chunk = tokio::time::timeout(Duration::from_secs(5), self.body.next())
                    .await
                    .expect("a message within 5 s")?
                    .unwrap();
                self.buffer.push_str(std::str::from_utf8(&chunk).unwrap());
            }
        }

        async fn event(&mut self) -> Message {
            let message = self.next().await.unwrap();
            assert_eq!(message.name, "event", "{message:?}");
            message
        }
    }

    fn pages(message: &Message) -> u64 {
        message.data["events"].as_u64().unwrap()
    }

    #[tokio::test]
    async fn a_fresh_stream_says_reload_at_the_newest_event_then_follows_the_log() {
        let fixture = fixture().await;
        let old = fixture.append(0, 2).await;
        let mut stream = fixture.open(None).await;
        let first = stream.next().await.unwrap();
        assert_eq!(first.name, "reload");
        assert_eq!(first.id.as_deref(), Some(old[1].id.as_str()));

        let new = fixture.append(10, 3).await;
        for expected in &new {
            let message = stream.event().await;
            assert_eq!(message.id.as_deref(), Some(expected.id.as_str()));
            assert_eq!(message.data["name"], "history.pruned");
        }
    }

    #[tokio::test]
    async fn an_event_holds_no_hidden_character() {
        let fixture = fixture().await;
        let mut stream = fixture.open(None).await;
        assert_eq!(stream.next().await.unwrap().name, "reload");
        let failed = Event::SinkFailed {
            kind: "jellyfin_sink".to_owned(),
            sink_id: bowerbird_core::id::ConfigItemId::try_new("shelf").unwrap(),
            reason: "no\u{200b} an\u{202e}swer".to_owned(),
        };
        let logged = (fixture.store)
            .call(move |connection| event_log::append(connection, &failed))
            .await
            .unwrap();
        fixture.bus.publish(logged);
        assert_eq!(stream.event().await.data["reason"], "no answer");
    }

    #[tokio::test]
    async fn a_reconnect_resumes_after_the_last_event_seen_in_order() {
        let fixture = fixture().await;
        let logged = fixture.append(0, 5).await;
        let mut stream = fixture.open(Some(&logged[1].id)).await;
        let reload = stream.next().await.unwrap();
        assert_eq!(reload.name, "reload");
        assert_eq!(reload.id.as_deref(), Some(logged[1].id.as_str()));
        let seen: Vec<u64> = [
            stream.event().await,
            stream.event().await,
            stream.event().await,
        ]
        .iter()
        .map(pages)
        .collect();
        assert_eq!(seen, [2, 3, 4], "nothing replayed, nothing missed");
        fixture.append(5, 1).await;
        assert_eq!(pages(&stream.event().await), 5);
    }

    #[tokio::test]
    async fn a_browser_far_behind_is_told_to_reload_instead_of_replaying() {
        let fixture = fixture().await;
        let logged = fixture.append(0, MAX_BEHIND + 5).await;
        let mut stream = fixture.open(Some(&logged[0].id)).await;
        let first = stream.next().await.unwrap();
        assert_eq!(first.name, "reload");
        assert_eq!(first.id.as_deref(), logged.last().map(|e| e.id.as_str()));
        fixture.append(1000, 1).await;
        assert_eq!(pages(&stream.event().await), 1000);
    }

    #[tokio::test]
    async fn an_unknown_cursor_reloads() {
        let fixture = fixture().await;
        fixture.append(0, 1).await;
        let mut stream = fixture.open(Some(&EventId::generate())).await;
        assert_eq!(stream.next().await.unwrap().name, "reload");
    }

    /// Retention may delete the Event a stream already stands on.
    #[tokio::test]
    async fn a_stream_whose_cursor_was_pruned_reloads_at_the_newest_event() {
        let fixture = fixture().await;
        let logged = fixture.append(0, 2).await;
        let (sender, mut receiver) = mpsc::channel(QUEUE);
        let mut cursor = Some(EventId::generate());
        let sent = catch_up(&fixture.store, &mut cursor, &sender).await;
        assert!(matches!(sent, Ok(false)));
        assert_eq!(cursor.as_ref(), Some(&logged[1].id));
        assert!(receiver.try_recv().is_ok(), "a reload was sent");
    }

    /// A browser that went away must not hold a slot until the next Event or poll: the
    /// limit would fill with dead streams and refuse live tabs.
    #[tokio::test]
    async fn a_dropped_client_frees_its_slot_at_once_and_a_full_server_answers_503() {
        let fixture = fixture().await;
        let mut streams = Vec::new();
        for _ in 0..MAX_STREAMS {
            streams.push(fixture.open(None).await);
        }
        let request = fixture.request(LIVE_PATH);
        let refused = fixture.router.clone().oneshot(request).await.unwrap();
        assert_eq!(refused.status(), StatusCode::SERVICE_UNAVAILABLE);

        // Past its first message, the task waits on the bus, not on a send that would fail.
        let mut idle = streams.pop().unwrap();
        assert_eq!(idle.next().await.unwrap().name, "reload");
        drop(idle);
        let freed = tokio::time::timeout(Duration::from_secs(5), fixture.live.slots.acquire())
            .await
            .expect("the slot is back well before the 10 s tick");
        drop(freed);
        fixture.open(None).await;
    }

    fn feed_nudge() -> Nudge {
        Nudge::Feed {
            indexer_id: IndexerId::new("tracker"),
        }
    }

    /// Nudges are not logged: one sent while the browser was away is gone, so the page
    /// re-reads even when the gap was too short to show it was offline.
    #[tokio::test]
    async fn a_reconnect_says_reload_for_the_nudges_sent_while_it_was_away() {
        let fixture = fixture().await;
        let logged = fixture.append(0, 1).await;
        fixture.bus.nudge(feed_nudge());
        let mut stream = fixture.open(Some(&logged[0].id)).await;
        let first = stream.next().await.unwrap();
        assert_eq!(first.name, "reload");
        assert_eq!(first.id.as_deref(), Some(logged[0].id.as_str()));
    }

    /// The test runtime runs the stream's task only while the test awaits, so every Nudge
    /// below is sent before the task reads one.
    #[tokio::test]
    async fn a_stream_whose_nudges_lagged_says_reload() {
        let fixture = fixture().await;
        let mut stream = fixture.open(None).await;
        assert_eq!(stream.next().await.unwrap().name, "reload");
        for _ in 0..=64 {
            fixture.bus.nudge(feed_nudge());
        }
        assert_eq!(stream.next().await.unwrap().name, "reload");
    }

    #[tokio::test]
    async fn a_nudge_that_finds_the_queue_full_becomes_a_reload() {
        let fixture = fixture().await;
        let mut stream = fixture.open(None).await;
        assert_eq!(stream.next().await.unwrap().name, "reload");
        for _ in 0..=QUEUE {
            fixture.bus.nudge(feed_nudge());
        }
        for _ in 0..QUEUE {
            assert_eq!(stream.next().await.unwrap().name, "nudge");
        }
        assert_eq!(stream.next().await.unwrap().name, "reload");
    }

    #[tokio::test]
    async fn nudges_pass_through_and_close_ends_the_stream() {
        let fixture = fixture().await;
        let mut stream = fixture.open(None).await;
        assert_eq!(stream.next().await.unwrap().name, "reload");
        // The task subscribes before its first read, so once reload arrived it hears this.
        fixture.bus.nudge(Nudge::Feed {
            indexer_id: IndexerId::new("tracker"),
        });
        let nudge = stream.next().await.unwrap();
        assert_eq!(nudge.name, "nudge");
        assert_eq!(nudge.data["name"], "feed");
        fixture.live.close();
        assert_eq!(stream.next().await, None);
    }
}
