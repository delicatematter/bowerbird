//! What the poller logs for a failing source.
#![allow(clippy::unwrap_used, reason = "a failure should be loud")]

mod common;

use std::io::Write;
use std::sync::{Arc, Mutex};

use bowerbird_compare::import::ImportSource;
use bowerbird_secrets::{Plaintext, SecretName};
use common::{KEY, StandIn, World};

#[derive(Clone, Default)]
struct Log(Arc<Mutex<Vec<u8>>>);

impl Write for Log {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl Log {
    fn warnings(&self) -> Vec<String> {
        let text = String::from_utf8(std::mem::take(&mut self.0.lock().unwrap())).unwrap();
        text.lines()
            .filter(|line| line.contains("WARN"))
            .map(str::to_owned)
            .collect()
    }
}

#[tokio::test]
async fn a_refused_key_warns_once_and_the_next_poll_that_works_logs_nothing() {
    let log = Log::default();
    let writer = log.clone();
    // Global, and so alone in this binary: a thread's default misses callsites another
    // test's thread registered first.
    tracing::subscriber::set_global_default(
        tracing_subscriber::fmt()
            .with_ansi(false)
            .with_writer(move || writer.clone())
            .finish(),
    )
    .unwrap();
    let stand_in = StandIn::default();
    let url = stand_in.serve().await;
    let world = World::new();
    stand_in.set(1);
    let mut poller = world.poller(Some(format!("{url}/sonarr")), None);
    poller.round(1).await;
    let name = SecretName::try_new("compare.sonarr.api_key").unwrap();
    world
        .secrets
        .set(name.clone(), Plaintext::new("refused".to_owned()))
        .await
        .unwrap();
    poller.round(2).await;
    poller.round(3).await;
    let warned = log.warnings();
    assert_eq!(warned.len(), 1, "{warned:?}");
    assert!(warned[0].contains("cause=\"refused\""), "{warned:?}");
    assert!(!warned[0].contains(&url[7..]), "no address: {warned:?}");

    world
        .secrets
        .set(name, Plaintext::new(KEY.to_owned()))
        .await
        .unwrap();
    poller.round(5).await;
    let text = String::from_utf8(log.0.lock().unwrap().clone()).unwrap();
    assert_eq!(text, "", "nothing new, nothing logged");
    assert_eq!(world.ids(ImportSource::Sonarr).await, [101, 102, 103]);
}
