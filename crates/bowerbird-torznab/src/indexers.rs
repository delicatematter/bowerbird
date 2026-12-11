use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use bowerbird_core::KindReceiver;
use bowerbird_core::id::IndexerId;
use bowerbird_core::plugin::IndexerProtocol;
use bowerbird_http::HttpClient;

use crate::indexer::Indexer;
use crate::torznab::Torznab;

type Built = BTreeMap<IndexerId, Arc<dyn IndexerProtocol>>;

/// The Indexers in Config, one `Torznab` each. Rebuilt only when an apply replaces the
/// items, so each keeps its fetched Capabilities between searches.
pub struct Indexers {
    config: KindReceiver<Indexer>,
    http: HttpClient,
    built: Mutex<Option<BuiltFrom>>,
}

struct BuiltFrom {
    items: Arc<BTreeMap<IndexerId, Indexer>>,
    indexers: Built,
}

impl Indexers {
    pub fn new(config: KindReceiver<Indexer>, http: HttpClient) -> Self {
        Self {
            config,
            http,
            built: Mutex::new(None),
        }
    }

    pub fn indexers(&self) -> Built {
        let items = Arc::clone(&self.config.borrow());
        // A poisoned lock only loses the cache: build afresh and leave it.
        let Ok(mut built) = self.built.lock() else {
            return self.build(&items);
        };
        if let Some(cached) = built.as_ref()
            && Arc::ptr_eq(&cached.items, &items)
        {
            return cached.indexers.clone();
        }
        // Built under the lock; fine only while `Torznab::new` does no I/O.
        let indexers = self.build(&items);
        *built = Some(BuiltFrom {
            items,
            indexers: indexers.clone(),
        });
        indexers
    }

    fn build(&self, items: &BTreeMap<IndexerId, Indexer>) -> Built {
        let mut indexers = Built::new();
        for (id, indexer) in items {
            // Rare: `Indexer::validate` already checks the URL.
            match Torznab::new(id.clone(), indexer.clone(), self.http.clone()) {
                Ok(torznab) => {
                    indexers.insert(id.clone(), Arc::new(torznab));
                }
                Err(error) => tracing::warn!(indexer_id = %id, %error, "skipping an Indexer"),
            }
        }
        indexers
    }
}
