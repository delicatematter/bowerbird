//! A Secret's value in an operation's input: typed, or for Bowerbird to read in Prowlarr, so that
//! no page and no answer holds it (docs/architecture/secrets.md).

use std::collections::BTreeMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use bowerbird_core::{Caller, OperationError};
use bowerbird_secrets::{Plaintext, SecretName};
use schemars::JsonSchema;
use serde::de::Error as _;
use serde::{Deserialize, Deserializer};
use serde_json::Value;

// Plain comments on what a schema holds: each tool that takes a Secret repeats it, and
// `mcp_lists_tools_within_a_budget_and_answers_once` counts the bytes.
#[derive(Debug, Clone, JsonSchema)]
#[schemars(untagged)]
pub enum GivenSecret {
    Typed(Plaintext),
    InProwlarr(InProwlarr),
}

/// By hand: serde's own for an untagged enum drops why a value was refused.
impl<'de> Deserialize<'de> for GivenSecret {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = Value::deserialize(deserializer)?;
        let read = if value.is_object() {
            serde_json::from_value(value).map(Self::InProwlarr)
        } else {
            serde_json::from_value(value).map(Self::Typed)
        };
        read.map_err(D::Error::custom)
    }
}

// The key Prowlarr has for its site, read there by the server and never shown. Not for a token,
// unless it gives `url` and `api_key`.
#[derive(Debug, Clone, PartialEq, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct InProwlarr {
    // The site's number there.
    pub prowlarr: u32,
    // A Prowlarr in place of the stored one, with `api_key`.
    #[serde(default)]
    pub url: Option<String>,
    #[serde(default)]
    pub api_key: Option<Plaintext>,
}

/// The keys Prowlarr gives for a site, by the name of the tracker's field each is for.
pub type SiteKeys = BTreeMap<String, Plaintext>;

/// Reads in Prowlarr what it gives for a site.
pub type SecretSource = Arc<
    dyn Fn(
            Caller,
            InProwlarr,
        ) -> Pin<Box<dyn Future<Output = Result<SiteKeys, OperationError>> + Send>>
        + Send
        + Sync,
>;

/// For a test with no Prowlarr.
pub fn no_source() -> SecretSource {
    Arc::new(|_, _| Box::pin(async { Ok(SiteKeys::new()) }))
}

/// Each value of `given`, and the names Prowlarr has none for. A site is read once for all its
/// keys. A Prowlarr that does not answer refuses the call, not a field: nothing typed there is
/// wrong.
pub async fn read_given(
    source: &SecretSource,
    caller: &Caller,
    given: BTreeMap<SecretName, GivenSecret>,
) -> Result<(BTreeMap<SecretName, Plaintext>, Vec<SecretName>), OperationError> {
    let (mut values, mut without) = (BTreeMap::new(), Vec::new());
    let mut read: Vec<(InProwlarr, SiteKeys)> = Vec::new();
    for (name, secret) in given {
        let site = match secret {
            GivenSecret::Typed(value) => {
                values.insert(name, value);
                continue;
            }
            GivenSecret::InProwlarr(site) => site,
        };
        let field = name.as_str().rsplit('.').next().unwrap_or_default();
        let known = read.iter().find(|(known, _)| *known == site);
        let key = if let Some((_, keys)) = known {
            keys.get(field).cloned()
        } else {
            let keys = source(caller.clone(), site.clone()).await?;
            let key = keys.get(field).cloned();
            read.push((site, keys));
            key
        };
        match key {
            Some(key) => {
                values.insert(name, key);
            }
            None => without.push(name),
        }
    }
    Ok((values, without))
}

/// Of a name `read_given` found no value for.
pub const NO_KEY_THERE: &str = "Prowlarr gives no key for this site: type it";

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use bowerbird_core::id::UserId;
    use serde_json::json;

    use super::*;

    #[tokio::test]
    async fn a_site_is_read_once_for_all_its_keys() {
        let reads = Arc::new(AtomicUsize::new(0));
        let counted = reads.clone();
        let source: SecretSource = Arc::new(move |_, site| {
            counted.fetch_add(1, Ordering::Relaxed);
            let key = |name: &str| {
                let value = format!("made-up {name} of {}", site.prowlarr);
                (name.to_owned(), Plaintext::new(value))
            };
            let keys = SiteKeys::from([key("api_key"), key("passkey")]);
            Box::pin(async { Ok(keys) })
        });
        let given = serde_json::from_value(json!({
            "tracker.buoy.api_key": {"prowlarr": 3},
            "tracker.buoy.passkey": {"prowlarr": 3},
            "tracker.buoy.rss_key": {"prowlarr": 3},
            "tracker.harbor.api_key": {"prowlarr": 1},
            "tracker.harbor.rss_key": "typed",
        }));
        let caller = Caller::User(UserId::generate());
        let (values, without) = read_given(&source, &caller, given.unwrap()).await.unwrap();
        assert_eq!(reads.load(Ordering::Relaxed), 2);
        let name = |name: &str| SecretName::try_new(name).unwrap();
        let expected = [
            ("tracker.buoy.api_key", "made-up api_key of 3"),
            ("tracker.buoy.passkey", "made-up passkey of 3"),
            ("tracker.harbor.api_key", "made-up api_key of 1"),
            ("tracker.harbor.rss_key", "typed"),
        ]
        .map(|(of, value)| (name(of), Plaintext::new(value.to_owned())));
        assert!(values == BTreeMap::from(expected));
        assert_eq!(without, [name("tracker.buoy.rss_key")]);
    }
}
