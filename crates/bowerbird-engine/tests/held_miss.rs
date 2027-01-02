//! BEHAVIORS.md 4.54: a miss's closest Release says a file the Title holds came from it, by
//! the name the Import stored, not by what the file is called now.
#![allow(
    clippy::unwrap_used,
    reason = "test helpers, outside #[test] functions"
)]
#![allow(
    clippy::disallowed_methods,
    reason = "tests lay out their own library files"
)]

use crate::common;

use bowerbird_core::PartState;
use bowerbird_core::fake::FakeFeed;
use bowerbird_titles::want;
use common::{GB, Rig, hd, now};
use serde_json::{Value, json};

const PATH: &str = "Mirror Hall Live (2007)/Mirror Hall Live (2007).mkv";
const CLOSEST: &str = "Mirror.Hall.Live.2007.720p.WEB-DL-GRP";
const OTHER: &str = "Mirror.Hall.Live.2007.480p.WEB-DL-OLD";

/// A 480p film file placed from `from` (none: a file nobody knows the Release of) under a
/// 1080p Profile, searched while a tracker offers [`CLOSEST`]; the closest Release it saw.
async fn closest(from: Option<&str>) -> Value {
    let tracker = FakeFeed::finding(vec![common::release_from("tracker", CLOSEST)]);
    let rig = Rig::new(hd(), &tracker);
    let (want, part_id) = rig
        .matched_film("Mirror Hall Live", 2007, "hd", PartState::Missing, Some(90))
        .await;
    let film = rig.path("films").join(PATH);
    std::fs::create_dir_all(film.parent().unwrap()).unwrap();
    std::fs::write(&film, b"video").unwrap();
    let (title_id, from) = (want.title.id.clone(), from.map(str::to_owned));
    let id = title_id.clone();
    rig.store
        .call(move |c| {
            let quality = r#"{"source": "web_dl", "resolution": "480p", "three_d": false, "interlaced": false}"#;
            common::hold(c, &part_id, "films", PATH, 2 * GB, quality)?;
            want::set_part_state(c, &part_id, PartState::Available)?;
            want::fulfill(c, &id)?;
            c.execute(
                "UPDATE media_file SET body = json_set(body, '$.release_name', ?1)",
                [from],
            )?;
            Ok(())
        })
        .await
        .unwrap();
    rig.engine.search_title(title_id.clone()).await.unwrap();
    for at in [now(), now() + 60] {
        rig.pace(at).await;
    }
    assert_eq!(tracker.searches(), 1, "searched");
    let jobs = rig.call("job_list", json!({ "title_id": title_id })).await;
    let job_id = jobs["items"][0]["id"].clone();
    let got = rig.call("job_get", json!({ "job_id": job_id })).await;
    let missed = (got["steps"].as_array().unwrap().iter())
        .find(|step| step["detail"]["name"] == "missed")
        .unwrap_or_else(|| panic!("no miss: {got:#}"));
    missed["detail"]["missed"]["best"].clone()
}

#[tokio::test(start_paused = true)]
async fn the_closest_release_is_held_only_when_a_held_file_came_from_it() {
    for (from, held) in [
        (Some(CLOSEST), Some(json!(true))),
        (Some(OTHER), None),
        (None, None),
    ] {
        let best = closest(from).await;
        assert_eq!(best["release_name"], CLOSEST, "{best}");
        assert_eq!(best.get("held"), held.as_ref(), "{best}");
    }
}
