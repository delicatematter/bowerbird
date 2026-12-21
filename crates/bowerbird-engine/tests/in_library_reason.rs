//! #2791: a Want holding its file reads In Library; why it still wants better is one reason
//! constant, and the Library's Wants better lists exactly the Wants that show one.
#![allow(
    clippy::unwrap_used,
    reason = "test helpers, outside #[test] functions"
)]

mod common;

use bowerbird_core::id::{TitleId, UserId};
use bowerbird_core::{CallContext, Caller, Language, LanguagePoints, PartState, Tag, TagOrigin};
use bowerbird_engine::{Engine, EngineSettings};
use bowerbird_rules::Profiles;
use bowerbird_wants::{tag, want};
use common::{World, now};
use serde_json::{Value, json};

const GB: u64 = 1_000_000_000;

/// 2160p up to 45 GB/h aiming at 10, as `4k-web`, then 1080p. The film runs two hours.
fn profiles() -> Profiles {
    common::profiles(json!({"two": {
        "levels": [
            { "resolution": "2160p", "max": "45GB/h", "target": "10GB/h" },
            { "resolution": "1080p" },
        ],
    }}))
}

/// Arrow Lake, English, held at `resolution` and `gb` GB, placed from `release_name`.
struct Held {
    resolution: &'static str,
    gb: u64,
    release_name: &'static str,
    locked: bool,
    /// The source no longer lists the Part, so it does not count toward done.
    dropped: bool,
}

const ON_TARGET: Held = Held {
    resolution: "2160p",
    gb: 20,
    release_name: "Arrow.Lake.2019.2160p.WEB-DL.ENG-GROUP",
    locked: false,
    dropped: false,
};

struct Harness {
    world: World,
    engine: Engine,
    title_id: TitleId,
}

impl Harness {
    async fn new(held: Held) -> Self {
        let world = World::new();
        let plugins = bowerbird_engine::Plugins {
            profiles: profiles(),
            ..world.plugins()
        };
        let settings = EngineSettings {
            languages: vec![
                LanguagePoints::new(Language::Original, 100),
                LanguagePoints::new(Language::Hungarian, 50),
            ],
            ..world.settings()
        };
        let engine = world.engine(settings, plugins);
        let (want, part) = world
            .matched_film("Arrow Lake", 2019, "two", PartState::Missing, Some(120))
            .await;
        let title_id = want.title.id.clone();
        let path = "Arrow Lake (2019)/Arrow Lake (2019).mkv";
        let on_disk = world.path("films").join(path);
        std::fs::create_dir_all(on_disk.parent().unwrap()).unwrap();
        std::fs::write(&on_disk, b"").unwrap();
        let quality = format!(
            r#"{{"source":"web_dl","resolution":"{}","modifier":null}}"#,
            held.resolution
        );
        let id = title_id.clone();
        world
            .store
            .call(move |c| {
                tag::set(c, &id, &Tag::new("english").unwrap(), TagOrigin::Added)?;
                want::set_part_state(c, &part, PartState::Available)?;
                c.execute(
                    "UPDATE part SET body = json_set(body, '$.running_minutes', 120) WHERE id = ?1",
                    [&part],
                )?;
                if held.dropped {
                    c.execute(
                        "UPDATE part SET body = json_set(body, '$.dropped', json('true')) WHERE id = ?1",
                        [&part],
                    )?;
                }
                let file = common::hold(c, &part, "films", path, held.gb * GB, &quality)?;
                c.execute(
                    "UPDATE media_file SET body = json_set(body, '$.release_name', ?2)
                     WHERE id = ?1",
                    (&file, held.release_name),
                )?;
                want::fulfill(c, &id)?;
                Ok(())
            })
            .await
            .unwrap();
        let h = Self {
            world,
            engine,
            title_id,
        };
        if held.locked {
            h.call(
                "title_set",
                json!({ "title_id": h.title_id, "locked": true }),
            )
            .await;
        }
        h.engine.tick_at(now()).await.unwrap();
        h
    }

    async fn call(&self, operation: &str, input: Value) -> Value {
        let registry = self.world.registry_with(&profiles(), &self.engine);
        let context = CallContext {
            caller: Caller::User(UserId::generate()),
        };
        (registry.call(context, operation, input).await)
            .unwrap_or_else(|error| panic!("{operation}: {}", error.message))
    }

    /// The Want's state and reason as the Wants page reads them, and whether the Library's
    /// Wants better lists its Title.
    async fn reads(&self) -> (Value, Value, bool) {
        let all = json!({ "states": ["available", "off_target"] });
        let listed = self.call("want_list", all).await;
        let want = &listed["items"][0];
        let better = (self
            .call("title_list", json!({ "wants_better": true }))
            .await)["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|item| item["title"]["id"] == self.title_id.as_str());
        (
            want["state"].clone(),
            want["progress"]["wants_better_reason"].clone(),
            better,
        )
    }
}

/// The case of #2791: a 2160p film at 32 GB/h against a target of 10. Its state stays
/// `off_target`, which the page words In Library.
///
/// Mutation: `judged` testing `off_target` after the language: the reason reads
/// language_standing.
#[tokio::test(start_paused = true)]
async fn a_held_file_off_target_says_off_target_and_is_under_wants_better() {
    let h = Harness::new(Held {
        gb: 64,
        ..ON_TARGET
    })
    .await;
    assert_eq!(
        h.reads().await,
        (json!("off_target"), json!("off_target"), true)
    );
}

/// Mutation: `wanting_better_titles` keeping every Title it judges: Wants better lists it.
#[tokio::test(start_paused = true)]
async fn a_held_file_at_the_top_level_on_target_has_no_reason_and_is_not_under_wants_better() {
    let h = Harness::new(ON_TARGET).await;
    assert_eq!(h.reads().await, (json!("available"), Value::Null, false));
}

/// Mutation: `judged_of` judging a kept-as-is Part as the others: off_target shows.
#[tokio::test(start_paused = true)]
async fn a_locked_titles_want_has_no_reason() {
    let h = Harness::new(Held {
        gb: 64,
        locked: true,
        ..ON_TARGET
    })
    .await;
    assert_eq!(h.reads().await, (json!("available"), Value::Null, false));
}

/// Each cause shows its constant on the Wants page and lists its Title under Wants better.
///
/// Mutation: `wanting_better_titles` keeping only `Judged::OffTarget`: the 1080p and the
/// Hungarian films are not listed. `judged` testing the Level last: the 1080p film reads
/// language_standing.
#[tokio::test(start_paused = true)]
async fn the_wants_page_and_wants_better_agree_for_each_cause() {
    let cases = [
        (
            Held {
                gb: 64,
                ..ON_TARGET
            },
            "off_target",
        ),
        (
            Held {
                resolution: "1080p",
                gb: 8,
                release_name: "Arrow.Lake.2019.1080p.WEB-DL.ENG-GROUP",
                locked: false,
                dropped: false,
            },
            "below_top_level",
        ),
        (
            Held {
                release_name: "Arrow.Lake.2019.2160p.WEB-DL.HUN-GROUP",
                ..ON_TARGET
            },
            "language_standing",
        ),
    ];
    for (held, reason) in cases {
        let h = Harness::new(held).await;
        let (_, shown, listed) = h.reads().await;
        assert_eq!((shown, listed), (json!(reason), true), "{reason}");
    }
}

/// A Part the source dropped still counts while it holds a file (`counts_toward_done`), so
/// its file's reason shows on the card and lists the Title under Wants better alike.
///
/// Mutation: `wanting_better_titles` keeping no Title: the Library does not list the film.
#[tokio::test(start_paused = true)]
async fn a_dropped_parts_file_reads_the_same_on_the_card_and_under_wants_better() {
    let h = Harness::new(Held {
        gb: 64,
        dropped: true,
        ..ON_TARGET
    })
    .await;
    let (_, shown, listed) = h.reads().await;
    assert_eq!((shown, listed), (json!("off_target"), true));
}
