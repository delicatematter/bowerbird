//! Not a unit test: `bowerbird-core` links this crate, so one would see two copies of `Kind`.
#![allow(clippy::unwrap_used, reason = "a failure should be loud")]

use bowerbird_core::Kind;
use bowerbird_metadata_api::tmdb::Show;

#[test]
fn a_show_type_nobody_mapped_is_none() {
    let show: Show = serde_json::from_value(serde_json::json!({
        "id": 4, "name": "Odd", "type": "Video"
    }))
    .unwrap();
    let odd = show.into_metadata(Kind::Show, Vec::new());
    assert_eq!(odd.facts.show_type, None);
}
