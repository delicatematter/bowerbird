//! A Want holding its file reads In Library; why it still wants better is one reason
//! constant, and the Library's Wants better lists exactly the Wants that show one.
#![allow(
    clippy::unwrap_used,
    reason = "test helpers, outside #[test] functions"
)]

use crate::common;

use bowerbird_core::{Language, LanguagePoints, PartState, Tag, TagOrigin};
use bowerbird_engine::EngineSettings;
use bowerbird_titles::{tag, want};
use common::{GB, Rig, World, now};
use serde_json::{Value, json};

/// The film Arrow Lake, English, two hours, held at `gb` GB as placed from the Release named
/// `quality`. `mark` is `locked`, `dropped` (the source no longer lists its Part) or nothing.
/// Its Want's state and reason as the Wants page reads them, and whether the Library's Wants
/// better lists its Title.
async fn reads(quality: &str, gb: u64, mark: &str) -> (Value, Value, bool) {
    let world = World::new();
    let settings = EngineSettings {
        languages: vec![
            LanguagePoints::new(Language::Original, 100),
            LanguagePoints::new(Language::Hungarian, 50),
        ],
        ..world.settings()
    };
    // `uhd-web`'s 2160p, then 1080p.
    let profiles = json!({ "two": { "levels": [
        { "resolution": "2160p", "max": "45GB/h", "target": "10GB/h" },
        { "resolution": "1080p" },
    ] } });
    let rig = Rig::with_settings(world, settings, profiles, |_| {});
    let (want, part) = rig
        .matched_film("Arrow Lake", 2019, "two", PartState::Missing, Some(120))
        .await;
    let title_id = want.title.id;
    let path = "Arrow Lake (2019)/Arrow Lake (2019).mkv";
    let on_disk = rig.path("films").join(path);
    std::fs::create_dir_all(on_disk.parent().unwrap()).unwrap();
    std::fs::write(&on_disk, b"").unwrap();
    let release_name = format!("Arrow.Lake.2019.{quality}-GROUP");
    let (resolution, _) = quality.split_once('.').unwrap();
    let quality = json!({ "source": "web_dl", "resolution": resolution, "three_d": false, "interlaced": false }).to_string();
    let (id, dropped) = (title_id.clone(), mark == "dropped");
    rig.store
        .call(move |c| {
            tag::set(c, &id, &Tag::new("english").unwrap(), TagOrigin::Added)?;
            want::set_part_state(c, &part, PartState::Available)?;
            if dropped {
                c.execute(
                    "UPDATE part SET body = json_set(body, '$.dropped', json('true')) WHERE id = ?1",
                    [&part],
                )?;
            }
            let file = common::hold(c, &part, "films", path, gb * GB, &quality)?;
            c.execute(
                "UPDATE media_file SET body = json_set(body, '$.release_name', ?2) WHERE id = ?1",
                (&file, release_name),
            )?;
            want::fulfill(c, &id)?;
            Ok(())
        })
        .await
        .unwrap();
    if mark == "locked" {
        let input = json!({ "title_id": title_id, "locked": true });
        rig.call("title_update", input).await;
    }
    rig.engine.tick_at(now()).await.unwrap();

    let all = json!({ "states": ["available", "off_target"] });
    let listed = rig.call("title_list_wanted", all).await;
    let want = &listed["items"][0];
    let better = rig
        .call("title_list", json!({ "wants_better": true }))
        .await;
    let better = (better["items"].as_array().unwrap().iter())
        .any(|item| item["title"]["id"] == title_id.as_str());
    let reason = &want["progress"]["wants_better_reason"];
    (want["state"].clone(), reason.clone(), better)
}

/// On target is 20 GB at 2160p.
#[tokio::test(start_paused = true)]
async fn the_wants_page_and_wants_better_agree_for_each_cause() {
    for (quality, gb, mark, state, reason) in [
        // 32 GB/h against a target of 10. The page words the state In Library.
        (
            "2160p.WEB-DL.ENG",
            64,
            "",
            Some("off_target"),
            Some("off_target"),
        ),
        ("1080p.WEB-DL.ENG", 8, "", None, Some("below_top_level")),
        ("2160p.WEB-DL.ENG", 20, "", Some("available"), None),
        // A language with fewer points (2.9).
        ("2160p.WEB-DL.HUN", 20, "", Some("available"), None),
        ("2160p.WEB-DL.ENG", 64, "locked", Some("available"), None),
        // Counted while it holds a file (`counts_toward_done`).
        ("2160p.WEB-DL.ENG", 64, "dropped", None, Some("off_target")),
    ] {
        let case = format!("{quality}, {gb} GB {mark}");
        let (read, shown, listed) = reads(quality, gb, mark).await;
        if let Some(state) = state {
            assert_eq!(read, state, "{case}");
        }
        assert_eq!(shown, json!(reason), "{case}");
        assert_eq!(listed, reason.is_some(), "{case}: under Wants better");
    }
}
