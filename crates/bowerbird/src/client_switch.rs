//! A plan of a save that chooses another download client, or gives it another address, says what
//! becomes of the Downloads in progress. The engine does it at its next look.

use std::sync::Arc;

use bowerbird_core::plugin::DownloadClientKind;
use bowerbird_engine::Engine;
use bowerbird_http::HttpClient;
use bowerbird_secrets::Secrets;
use bowerbird_settings::config::{Joint, JointCheck, JointSave};
use serde_json::{Map, Value};

use crate::download_client::{address, former_in, kind};

pub(crate) fn joint_check(engine: Engine, http: HttpClient, secrets: Secrets) -> JointCheck {
    Arc::new(move |save: JointSave| {
        let (engine, http, secrets) = (engine.clone(), http.clone(), secrets.clone());
        Box::pin(async move {
            let mut joint = Joint::default();
            // A test sends nothing to a client left before.
            let asks = save.plan && !save.refused && !save.test_client;
            if let Some((kind, address)) = switched(&save.before, &save.after).filter(|_| asks) {
                // As the engine reaches it once this is saved.
                let secrets = secrets.with_given(save.secrets);
                let former = move |kind, address: Option<&str>| {
                    let (http, secrets) = (http.clone(), secrets.clone());
                    former_in(save.after.clone(), kind, address, http, secrets)
                };
                joint.left_behind = engine.left_behind(kind, &address, &former).await?;
            }
            Ok(joint)
        })
    })
}

/// The client `after` chooses and its address, when `before` is another. None with no address:
/// the Downloads wait where they are until a client is set. Both are every section's values.
fn switched(
    before: &Map<String, Value>,
    after: &Map<String, Value>,
) -> Option<(DownloadClientKind, String)> {
    let of = |values| (kind(values), address(values));
    let after = of(after);
    (of(before) != after && !after.1.is_empty()).then_some(after)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn only_another_client_or_address_is_a_switch() {
        let values = |client: &str, qbittorrent: &str| {
            let values = json!({
                "downloads": {"client": client}, "qbittorrent": {"url": qbittorrent},
                "rtorrent": {"url": "http://r/RPC2"},
            });
            values.as_object().unwrap().clone()
        };
        let saved = values("qbittorrent", "http://q");
        let to = |client, url| switched(&saved, &values(client, url));
        assert_eq!(to("qbittorrent", "http://q/"), None);
        let moved = (DownloadClientKind::Qbittorrent, "http://new".to_owned());
        assert_eq!(to("qbittorrent", "http://new"), Some(moved));
        let other = (DownloadClientKind::RTorrent, "http://r/RPC2".to_owned());
        assert_eq!(to("rtorrent", "http://q"), Some(other));
        assert_eq!(to("qbittorrent", ""), None);
        // The one not chosen moves nothing.
        assert_eq!(
            switched(&values("rtorrent", "a"), &values("rtorrent", "b")),
            None
        );
    }
}
