//! A plan of a save that chooses another download client, or gives it another address, says how
//! many Downloads in progress it loses. The engine leaves them at its next round.

use std::sync::Arc;

use bowerbird_config::config::{Joint, JointCheck, JointSave};
use bowerbird_core::plugin::DownloadClientKind;
use bowerbird_engine::Engine;
use serde_json::{Map, Value};

use crate::download_client::{address, kind};

pub(crate) fn joint_check(engine: Engine) -> JointCheck {
    Arc::new(move |save: JointSave| {
        let engine = engine.clone();
        Box::pin(async move {
            let mut joint = Joint::default();
            if let Some((kind, address)) = switched(&save.before, &save.after).filter(|_| save.plan)
            {
                joint.lost_downloads = engine.lost_downloads(kind, &address).await?;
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
