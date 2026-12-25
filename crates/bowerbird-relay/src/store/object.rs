//! The hosted relay's store: the SQLite database of the Durable Object in front of the
//! container, which outlives the container's sleep. The Durable Object also purges the edge
//! (`deploy/relay/worker/answers.ts`).

use std::collections::BTreeMap;
use std::time::Duration;

use hyper::body::Bytes;
use serde::Serialize;
use serde_json::json;

use super::{Answered, Changes, Position, Row, Store, StoreError};

/// A lookup that takes longer counts as a miss, so a store in trouble cannot hold up answers.
const TIMEOUT: Duration = Duration::from_secs(5);

pub struct ObjectStore {
    base: String,
    client: reqwest::Client,
}

impl ObjectStore {
    pub fn new(base: &str, client: reqwest::Client) -> Self {
        Self {
            base: base.trim_end_matches('/').to_owned(),
            client,
        }
    }

    /// The answer's body, or `None` for a 204. Always a `POST`, which no cache keeps.
    async fn call(&self, path: &str, body: Vec<u8>) -> Result<Option<Bytes>, StoreError> {
        let failed = |e: reqwest::Error| StoreError(e.without_url().to_string());
        let response = self
            .client
            .post(format!("{}{path}", self.base))
            .timeout(TIMEOUT)
            .body(body)
            .send()
            .await
            .map_err(failed)?;
        match response.status().as_u16() {
            200 => Ok(Some(response.bytes().await.map_err(failed)?)),
            204 => Ok(None),
            status => Err(StoreError(format!("{path} answered status {status}"))),
        }
    }

    async fn tell(&self, path: &str, what: impl Serialize) -> Result<Option<Bytes>, StoreError> {
        let body = serde_json::to_vec(&what).map_err(|e| StoreError(e.to_string()))?;
        self.call(path, body).await
    }
}

impl Store for ObjectStore {
    fn read<'a>(&'a self, key: &'a str, now: u64) -> Answered<'a, Option<Row>> {
        Box::pin(async move {
            let found = self
                .tell("/read", json!({ "key": key, "now": now }))
                .await?;
            found
                .map(|body| {
                    Row::parse(&body)
                        .ok_or_else(|| StoreError("/read answered no whole row".to_owned()))
                })
                .transpose()
        })
    }

    fn write(&self, row: Row) -> Answered<'_, ()> {
        Box::pin(async move { self.call("/write", row.to_bytes()?).await.map(drop) })
    }

    fn drop_changed(&self, changes: Changes) -> Answered<'_, ()> {
        Box::pin(async move { self.tell("/drop", &changes).await.map(drop) })
    }

    fn positions(&self) -> Answered<'_, BTreeMap<String, Position>> {
        Box::pin(async move {
            let body = self.call("/positions", Vec::new()).await?;
            serde_json::from_slice(&body.unwrap_or_default()).map_err(|e| StoreError(e.to_string()))
        })
    }

    fn reached<'a>(&'a self, upstream: &'a str, position: Position) -> Answered<'a, ()> {
        let Position { through, ran_at } = position;
        let what = json!({ "upstream": upstream, "through": through, "ran_at": ran_at });
        Box::pin(async move { self.tell("/reached", what).await.map(drop) })
    }

    fn shorten(&self, until: u64) -> Answered<'_, ()> {
        Box::pin(async move {
            self.tell("/shorten", json!({ "until": until }))
                .await
                .map(drop)
        })
    }

    fn sweep(&self, now: u64) -> Answered<'_, ()> {
        Box::pin(async move { self.tell("/sweep", json!({ "now": now })).await.map(drop) })
    }

    /// The container's disk holds none.
    fn bytes(&self) -> u64 {
        0
    }
}
