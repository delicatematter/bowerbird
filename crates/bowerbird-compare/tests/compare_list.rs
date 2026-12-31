//! `compare_list` over made-up choices and records, one case per word and cause.
#![allow(clippy::unwrap_used, reason = "a failure should be loud")]

use bowerbird_compare::import::ImportSource;
use bowerbird_compare::{
    CompareRecord, CompareSettings, ComparedPart, Connection, LinkHash, RecordKind,
};
use bowerbird_core::id::{
    EventId, IndexerId, JobId, MediaPathId, ProfileId, ReleaseId, StepResultId, TitleId,
};
use bowerbird_core::plugin::{MetadataSourceName, PartMetadata};
use bowerbird_core::store::Store;
use bowerbird_core::store::feed_reject::{self, FeedReject};
use bowerbird_core::want::Announced;
use bowerbird_core::{
    Access, CallContext, Caller, DownloadLink, Event, EventBus, ExternalIds, Kind, LibraryPath,
    Part, Quality, Registry, Release, Resolution, Scope, SearchFailure, SearchTerms, Title, date,
};
use bowerbird_http::HttpClient;
use bowerbird_library::media_file::{self, Header, NewMediaFile};
use bowerbird_secrets::SecretName;
use bowerbird_wants::want::{self, NewWant};
use serde_json::{Value, json};

const HOUR: i64 = 3600;

struct World {
    _dirs: (tempfile::TempDir, tempfile::TempDir, tempfile::TempDir),
    store: Store,
    registry: Registry,
    now: i64,
    /// The size each grab of theirs gives.
    bytes: Option<u64>,
    /// Their indexer's name on each record.
    indexer: &'static str,
    /// Their download client's id on each record.
    download_id: Option<&'static str>,
}

impl World {
    /// With both Sonarr and Radarr stored, or neither.
    async fn new(connected: bool) -> Self {
        let store_dir = tempfile::tempdir().unwrap();
        let store = bowerbird_wants::testing::store(&store_dir);
        let (secrets_dir, secrets) = bowerbird_secrets::testing::secrets_with(&[]);
        let connection = |source: &str| Connection {
            url: connected.then(|| format!("http://{}", bowerbird_http::testing::REFUSING)),
            api_key: connected
                .then(|| SecretName::try_new(format!("compare.{source}.api_key")).unwrap()),
        };
        let settings = CompareSettings {
            sonarr: connection("sonarr"),
            radarr: connection("radarr"),
        };
        let (settings_dir, _saved, live) = bowerbird_settings::testing::started(&settings);
        let mut registry = Registry::default();
        let http = HttpClient::new().unwrap();
        let profiles = bowerbird_profiles::Profiles::shipped();
        let engine_settings =
            bowerbird_settings::Live::fixed(bowerbird_engine::EngineSettings::default());
        bowerbird_compare::register(
            &mut registry,
            live,
            &http,
            &secrets,
            &store,
            (
                &profiles,
                bowerbird_engine::decide_of(
                    store.clone(),
                    engine_settings.clone(),
                    bowerbird_settings::Live::fixed(Default::default()),
                    bowerbird_settings::Live::fixed(bowerbird_engine::MatchingSettings::default()),
                    std::sync::Arc::new(std::collections::BTreeMap::new),
                    profiles.clone(),
                ),
                bowerbird_engine::tracker_order_of(std::sync::Arc::new(
                    std::collections::BTreeMap::new,
                )),
            ),
            (
                engine_settings,
                bowerbird_settings::Live::fixed(Default::default()),
                bowerbird_settings::Live::fixed(bowerbird_engine::MatchingSettings::default()),
            ),
        )
        .unwrap();
        let world = Self {
            _dirs: (store_dir, secrets_dir, settings_dir),
            store,
            registry,
            now: date::now_seconds(),
            bytes: None,
            indexer: "Their Indexer",
            download_id: None,
        };
        world.compared_from("sonarr", 24.0 * 365.0).await;
        world.compared_from("radarr", 24.0 * 365.0).await;
        world
    }

    /// `source`'s grabs are compared from `hours` ago on.
    async fn compared_from(&self, source: &'static str, hours: f64) {
        let from = date::timestamp(self.ago(hours));
        self.with(move |c| {
            c.execute(
                "INSERT OR REPLACE INTO compare_from (source, compared_from) VALUES (?1, ?2)",
                (source, from),
            )
            .unwrap();
        })
        .await;
    }

    async fn list(&self, input: Value) -> Value {
        let context = CallContext {
            caller: Caller::User(bowerbird_core::id::UserId::generate()),
        };
        self.registry
            .call(context, "compare_list", input)
            .await
            .unwrap()
    }

    async fn with<T: Send + 'static>(
        &self,
        f: impl FnOnce(&mut rusqlite::Connection) -> T + Send + 'static,
    ) -> T {
        self.store.call(move |c| Ok(f(c))).await.unwrap()
    }

    /// A film Bowerbird wants, matched, with its one Part.
    async fn film(&self, name: &str, tmdb_id: u64) -> (Title, Part) {
        let name = name.to_owned();
        self.with(move |c| {
            let title = add(
                c,
                Kind::Film,
                &name,
                ExternalIds {
                    tmdb_id: Some(tmdb_id),
                    ..ExternalIds::default()
                },
            );
            want::film_part(c, &title.id).unwrap();
            matched(c, &title);
            let part = want::parts(c, &title.id).unwrap().remove(0);
            (title, part)
        })
        .await
    }

    /// A show Bowerbird wants, matched, with `episodes` of season 2.
    async fn show(&self, name: &str, tvdb_id: u64, episodes: u32) -> (Title, Vec<Part>) {
        let name = name.to_owned();
        self.with(move |c| {
            let title = add(
                c,
                Kind::Show,
                &name,
                ExternalIds {
                    tvdb_id: Some(tvdb_id),
                    ..ExternalIds::default()
                },
            );
            for number in 1..=episodes {
                let metadata = PartMetadata {
                    season: Some(2),
                    number: Some(number),
                    name: None,
                    release_dates: Default::default(),
                    running_minutes: None,
                    absolute: None,
                    tvdb_id: None,
                };
                let today = date::today();
                want::add_part(
                    c,
                    &title.id,
                    &Scope::default(),
                    &metadata,
                    &[],
                    None,
                    Announced::Before,
                    &today,
                )
                .unwrap();
            }
            matched(c, &title);
            (title.clone(), want::parts(c, &title.id).unwrap())
        })
        .await
    }

    /// Bowerbird's `title.shadow_matched` `hours` ago.
    async fn choose(&self, hours: f64, title: &Title, parts: &[Part], release: &str) -> JobId {
        self.choose_sized(hours, title, parts, release, None).await
    }

    /// [`World::choose`] of a Release of `size` bytes.
    async fn choose_sized(
        &self,
        hours: f64,
        title: &Title,
        parts: &[Part],
        release: &str,
        size: Option<u64>,
    ) -> JobId {
        let job_id = JobId::generate();
        let indexer_id = IndexerId::new("tracker");
        let event = Event::TitleShadowMatched {
            job_id: job_id.clone(),
            title: title.clone(),
            want_id: None,
            parts: parts.to_vec(),
            release_id: ReleaseId::of(&indexer_id, release),
            release_name: release.to_owned(),
            indexer_id,
            level_name: Some("Level 1, 1080p".into()),
            quality: Quality::default(),
            size,
            replaces: None,
        };
        let at = self.ago(hours);
        self.with(move |c| {
            c.execute(
                "INSERT INTO event (id, seq, happened_at, name, payload)
                 VALUES (?1, (SELECT coalesce(max(seq), 0) + 1 FROM event), ?2, ?3, ?4)",
                (
                    EventId::generate(),
                    date::timestamp(at),
                    event.name(),
                    serde_json::to_string(&event).unwrap(),
                ),
            )
            .unwrap();
        })
        .await;
        job_id
    }

    /// One record of `source`'s history `hours` ago.
    async fn theirs(
        &self,
        source: ImportSource,
        hours: f64,
        kind: RecordKind,
        part: ComparedPart,
        release: &str,
        guid: Option<&str>,
    ) {
        let record = CompareRecord {
            kind,
            at: self.ago(hours),
            release_name: release.to_owned(),
            quality: Some("WEBDL-1080p".into()),
            bytes: self.bytes,
            part,
            indexer: Some(self.indexer.into()),
            guid: guid.map(LinkHash::of),
            info_url: None,
            download_id: self.download_id.map(str::to_owned),
            grabbed_from: None,
            score: None,
        };
        self.with(move |c| {
            c.execute(
                "INSERT INTO compare_record (source, id, body)
                 VALUES (?1, (SELECT coalesce(max(id), 0) + 1 FROM compare_record), ?2)",
                (source.as_str(), serde_json::to_string(&record).unwrap()),
            )
            .unwrap();
        })
        .await;
    }

    async fn grab(&self, hours: f64, part: ComparedPart, release: &str) {
        let source = match part {
            ComparedPart::Film { .. } => ImportSource::Radarr,
            ComparedPart::Episode { .. } => ImportSource::Sonarr,
        };
        self.theirs(source, hours, RecordKind::Grabbed, part, release, None)
            .await;
    }

    /// A Feed reject of `release` for `title`, seen `hours` ago, with `info_url`.
    async fn feed_reject(&self, hours: f64, title: &Title, release: &str, info_url: &str) {
        self.kept_reject(
            hours,
            title,
            release,
            info_url,
            FeedReject::of,
            (None, ExternalIds::default()),
        )
        .await;
    }

    /// [`World::feed_reject`], kept as `kept` keeps it, from a Category that states
    /// `category_language`.
    async fn kept_reject(
        &self,
        hours: f64,
        title: &Title,
        release: &str,
        info_url: &str,
        kept: fn(&TitleId, &Release, i64) -> FeedReject,
        (category_language, ids): (Option<bowerbird_core::Language>, ExternalIds),
    ) {
        let indexer_id = IndexerId::new("tracker");
        let found = Release {
            id: ReleaseId::of(&indexer_id, release),
            indexer_id,
            name: release.to_owned(),
            link: DownloadLink::marked("https://tracker.example/dl/1", &Access::default()),
            bytes: Some(4_000_000_000),
            seeders: Some(30),
            peers: None,
            published_at: None,
            ids,
            info_url: Some(info_url.to_owned()),
            info_hash: None,
            category_language,
            added_dub: None,
            category: None,
            site_id: None,
        };
        let reject = kept(&title.id, &found, self.ago(hours));
        self.with(move |c| feed_reject::keep(c, &[reject]).unwrap())
            .await;
    }

    /// A Job for `part` that judged `release` (`outcome` `accepted` or `rejected`) and ended
    /// `state`, having taken `took`.
    async fn judged(&self, part: &Part, release: &str, outcome: &str, judged: Judged) -> JobId {
        let job_id = JobId::generate();
        let (job, part, release, outcome) = (
            job_id.clone(),
            part.clone(),
            release.to_owned(),
            outcome.to_owned(),
        );
        self.with(move |c| {
            let took = judged.took.map(|name| json!({"name": name}));
            c.execute(
                "INSERT INTO job (id, title_id, body) VALUES (?1, ?2, json_object(
                     'id', ?1, 'title_id', ?2, 'state', ?3, 'stage', ?4, 'choose_at', ?5, 'release', json(?6)))",
                (
                    &job,
                    &part.title_id,
                    judged.state,
                    judged.stage,
                    judged.choose_at,
                    took.map(|took| took.to_string()),
                ),
            )
            .unwrap();
            c.execute(
                "INSERT INTO job_part (job_id, part_id) VALUES (?1, ?2)",
                (&job, &part.id),
            )
            .unwrap();
            let step = json!({
                "stage": "decide", "step": "rule chain", "outcome": outcome,
                "reason": "too few seeders", "release_name": release,
                "happened_at": "2026-12-10T08:00:00Z",
            });
            c.execute(
                "INSERT INTO step_result (id, job_id, body) VALUES (?1, ?2, ?3)",
                (StepResultId::generate(), &job, step.to_string()),
            )
            .unwrap();
        })
        .await;
        job_id
    }

    /// Decide's accepted `rule chain` step of `job_id` for `release`, at `level`.
    /// `compared` as Decide stores it: a step from an older build has none.
    async fn decided(&self, job: (&JobId, &Title), release: &str, level: usize, compared: Value) {
        let step = json!({
            "stage": "decide", "step": "rule chain", "outcome": "accepted",
            "reason": format!("Level {level}"), "release_name": release,
            "detail": {"name": "judged", "level": level, "compared": compared},
            "happened_at": "2026-12-10T08:00:00Z",
        });
        let (job_id, title_id) = (job.0.clone(), job.1.id.clone());
        self.with(move |c| {
            c.execute(
                "INSERT INTO job (id, title_id, body) VALUES (?1, ?2, json_object(
                     'id', ?1, 'title_id', ?2, 'state', 'running', 'stage', 'fetch'))",
                (&job_id, &title_id),
            )
            .unwrap();
            c.execute(
                "INSERT INTO step_result (id, job_id, body) VALUES (?1, ?2, ?3)",
                (StepResultId::generate(), &job_id, step.to_string()),
            )
            .unwrap();
        })
        .await;
    }

    /// `job_id`'s record, holding `parts` now.
    async fn holds(&self, job_id: &JobId, title: &Title, parts: &[Part]) {
        let (job_id, title_id) = (job_id.clone(), title.id.clone());
        let parts: Vec<_> = parts.iter().map(|part| part.id.clone()).collect();
        self.with(move |c| {
            c.execute(
                "INSERT INTO job (id, title_id, body) VALUES (?1, ?2, json_object(
                     'id', ?1, 'title_id', ?2, 'state', 'running', 'stage', 'fetch'))",
                (&job_id, &title_id),
            )
            .unwrap();
            for part_id in parts {
                c.execute(
                    "INSERT INTO job_part (job_id, part_id) VALUES (?1, ?2)",
                    (&job_id, &part_id),
                )
                .unwrap();
            }
        })
        .await;
    }

    /// Compare's search, at `hours` ago, for `source`'s latest record, having taken `took`.
    async fn searched(&self, source: ImportSource, hours: f64, took: Option<&str>) {
        let search = bowerbird_compare::CompareSearch {
            at: self.ago(hours),
            took: took.map(str::to_owned),
            taken: None,
            seen: Some(true),
            their_ruled_out: None,
            their_facts: None,
            terms: Vec::new(),
        };
        self.keep_search(source, search).await;
    }

    /// `search`, kept for `source`'s latest record.
    async fn keep_search(&self, source: ImportSource, search: bowerbird_compare::CompareSearch) {
        self.with(move |c| {
            c.execute(
                "INSERT INTO compare_search (source, id, body)
                 VALUES (?1, (SELECT max(id) FROM compare_record WHERE source = ?1), ?2)",
                (source.as_str(), serde_json::to_string(&search).unwrap()),
            )
            .unwrap();
        })
        .await;
    }

    /// Compare's own search has run for every grab, and no Tracker answered it.
    async fn all_searched(&self) {
        let search = bowerbird_compare::CompareSearch {
            at: self.ago(0.0),
            took: None,
            taken: None,
            seen: None,
            their_ruled_out: None,
            their_facts: None,
            terms: vec![SearchTerms {
                indexer_id: IndexerId::new("tin-harbour"),
                terms: None,
                releases: 0,
                failed: Some(SearchFailure::Unanswered),
            }],
        };
        self.with(move |c| {
            c.execute(
                "INSERT INTO compare_search (source, id, body)
                 SELECT source, id, ?1 FROM compare_record",
                [serde_json::to_string(&search).unwrap()],
            )
            .unwrap();
        })
        .await;
    }

    /// One more step of `job_id`, `body` as stored.
    async fn step(&self, job_id: &JobId, body: Value) {
        let job_id = job_id.clone();
        self.with(move |c| {
            c.execute(
                "INSERT INTO step_result (id, job_id, body) VALUES (?1, ?2, ?3)",
                (StepResultId::generate(), &job_id, body.to_string()),
            )
            .unwrap();
        })
        .await;
    }

    async fn refuse(&self, part: &Part, release: &str) {
        let job = self.judged(part, "Other", "accepted", Judged::ENDED).await;
        let (part, release) = (part.clone(), release.to_owned());
        self.with(move |c| {
            c.execute(
                "INSERT INTO refusal (id, part_id, job_id, body)
                 VALUES ('refusal_1', ?1, ?2, json_object('release_name', ?3))",
                (&part.id, &job, release),
            )
            .unwrap();
        })
        .await;
    }

    /// A two-hour `resolution` file of `gb` GB for `part`, recorded `hours` ago, as a scan
    /// adopts it.
    async fn file(&self, part: &Part, resolution: Resolution, gb: u64, hours: f64) {
        let file = NewMediaFile {
            quality: Quality {
                resolution: Some(resolution),
                ..Quality::default()
            },
            header: Header {
                running_seconds: Some(7200),
                ..Header::default()
            },
            ..NewMediaFile::new(
                part.id.clone(),
                MediaPathId::new("films"),
                LibraryPath::new(format!("{}.mkv", part.id)),
                gb * 1_000_000_000,
            )
        };
        let at = date::timestamp(self.ago(hours));
        let part_id = part.id.clone();
        self.with(move |c| {
            held(c, &part_id);
            let id = media_file::record(c, &file).unwrap();
            c.execute(
                "UPDATE media_file SET body = json_set(body, '$.added_at', ?2) WHERE id = ?1",
                (&id, at),
            )
            .unwrap();
        })
        .await;
    }

    /// A scan found `part`'s files gone `hours` ago.
    async fn gone(&self, part: &Part, hours: f64) {
        let at = date::timestamp(self.ago(hours));
        let part_id = part.id.clone();
        self.with(move |c| {
            c.execute(
                "UPDATE media_file SET body = json_set(body, '$.gone_at', ?2) WHERE part_id = ?1",
                (&part_id, at),
            )
            .unwrap();
            c.execute(
                "UPDATE part SET body = json_set(body, '$.state', 'missing') WHERE id = ?1",
                [&part_id],
            )
            .unwrap();
        })
        .await;
    }

    fn ago(&self, hours: f64) -> i64 {
        #[allow(clippy::cast_possible_truncation, reason = "a test's few hours")]
        let seconds = (hours * HOUR as f64) as i64;
        self.now - seconds
    }
}

struct Judged {
    state: &'static str,
    stage: &'static str,
    choose_at: Option<&'static str>,
    took: Option<&'static str>,
}

impl Judged {
    const ENDED: Self = Self {
        state: "failed",
        stage: "decide",
        choose_at: None,
        took: None,
    };
}

fn add(c: &mut rusqlite::Connection, kind: Kind, name: &str, ids: ExternalIds) -> Title {
    let input = NewWant {
        kind,
        name: name.to_owned(),
        year: Some(2024),
        ids,
        scope: Scope::default(),
        profile_id: ProfileId::new("1080p-compressed"),
    };
    want::add(c, &EventBus::default(), input, "test")
        .unwrap()
        .title
}

fn matched(c: &mut rusqlite::Connection, title: &Title) {
    c.execute(
        "UPDATE want SET body = json_set(body, '$.matched_at', '2026-01-01T00:00:00Z')
         WHERE title_id = ?1",
        [&title.id],
    )
    .unwrap();
}

fn film(tmdb_id: u64) -> ComparedPart {
    ComparedPart::Film { tmdb_id }
}

fn episode(tvdb_id: u64, number: u32) -> ComparedPart {
    ComparedPart::Episode {
        tvdb_id,
        season: 2,
        number,
    }
}

/// Each row's name and word: `matched`, or the side that chose nothing, else `differed`.
fn words(list: &Value) -> Vec<(String, String)> {
    let items = list["items"].as_array().unwrap();
    (items.iter())
        .map(|row| {
            let name = row["name"].as_str().unwrap_or("-").to_owned();
            (name, word(row))
        })
        .collect()
}

fn word(row: &Value) -> String {
    let none = |side: &str| row[side]["lines"] == json!([]);
    match row["outcome"].as_str().unwrap() {
        "matched" => "matched",
        _ if none("bowerbird") => "bowerbird_nothing",
        _ if none("theirs") => "their_nothing",
        _ => "differed",
    }
    .to_owned()
}

#[tokio::test]
async fn each_word_is_counted_newest_first() {
    let world = World::new(true).await;
    let (same, part) = world.film("Paper Lanterns", 1).await;
    world
        .choose(4.0, &same, &[part], "Paper.Lanterns.2024.1080p-GRP")
        .await;
    world
        .grab(4.0, film(1), "paper.lanterns.2024.1080p-grp")
        .await;
    let (different, part) = world.film("Copper Fields", 2).await;
    world
        .choose(3.0, &different, &[part], "Copper.Fields.2024.2160p-GRP")
        .await;
    world
        .grab(3.0, film(2), "Copper.Fields.2024.1080p-OTHER")
        .await;
    world.grab(2.0, film(3), "Long.Tide.2024.720p-GRP").await;
    let (ours, part) = world.film("Quiet Harbor", 4).await;
    world
        .choose(1.0, &ours, &[part], "Quiet.Harbor.2024.1080p-GRP")
        .await;
    world
        .with(|c| {
            c.execute(
                "INSERT INTO warning (id, body) VALUES ('warning_1', '{}')",
                [],
            )
            .unwrap();
        })
        .await;

    let list = world.list(json!({})).await;

    assert_eq!(
        words(&list),
        [
            ("Quiet Harbor".into(), "their_nothing".into()),
            ("-".into(), "bowerbird_nothing".into()),
            ("Copper Fields".into(), "differed".into()),
            ("Paper Lanterns".into(), "matched".into()),
        ]
    );
    let counts = &list["counts"];
    assert_eq!([&counts["matched"], &counts["differed"]], [1, 3]);
    // Before their files are read, all Compare knows is that they grabbed nothing.
    assert_eq!(list["items"][0]["theirs"]["nothing"], "not_read");
    assert_eq!(list["items"][0]["bowerbird"]["nothing"], Value::Null);
    assert_eq!(list["connected"], json!({"sonarr": true, "radarr": true}));
    assert_eq!(list["warnings"], 1);
    let different = &list["items"][2];
    assert_eq!(
        different["bowerbird"]["lines"][0]["release"],
        "Copper.Fields.2024.2160p-GRP"
    );
    assert_eq!(
        different["bowerbird"]["lines"][0]["level"],
        "Level 1, 1080p"
    );
    assert_eq!(different["theirs"]["lines"][0]["event"], "grabbed");
    assert_eq!(different["theirs"]["lines"][0]["quality"], "WEBDL-1080p");
    assert_eq!(different["ids"], json!({"kind": "film", "tmdb_id": 2}));
}

#[tokio::test]
async fn a_season_choice_against_ten_single_grabs_of_the_same_pack_is_one_row() {
    let world = World::new(true).await;
    let (show, parts) = world.show("Quiet Harbor", 70, 10).await;
    world
        .choose(5.0, &show, &parts, "Quiet.Harbor.S02.1080p-GRP")
        .await;
    for number in 1..=10 {
        world
            .grab(4.0, episode(70, number), "Quiet.Harbor.S02.1080p-GRP")
            .await;
    }

    let list = world.list(json!({})).await;

    assert_eq!(list["total"], 1, "{list}");
    let row = &list["items"][0];
    assert_eq!(row["parts"], "S02E01–E10");
    assert_eq!(row["outcome"], "matched");
    assert_eq!(row["bowerbird"]["lines"].as_array().unwrap().len(), 1);
    assert_eq!(row["theirs"]["lines"].as_array().unwrap().len(), 1);
    assert_eq!(row["theirs"]["lines"][0]["named"], "S02");
    assert_eq!(row["theirs"]["lines"][0]["named_differs"], false);
}

#[tokio::test]
async fn named_says_what_numbers_each_name_carries_and_whether_it_is_another_episode() {
    let world = World::new(true).await;
    world.show("Harbor Lights", 71, 6).await;
    world
        .grab(5.0, episode(71, 3), "Harbor.Lights.S02E03.1080p-GRP")
        .await;
    // Their scene numbering: the source's S02E04 is the releases' S03E01.
    world
        .grab(4.0, episode(71, 4), "Harbor.Lights.S03E01.1080p-GRP")
        .await;
    world
        .grab(3.0, episode(71, 5), "[SubGrp] Harbor Lights - 149 [1080p]")
        .await;
    world
        .grab(2.0, episode(71, 6), "Harbor.Lights.S01E06E07.1080p-GRP")
        .await;

    let list = world.list(json!({"outcome": "differed"})).await;

    let named = |row: &Value| {
        let line = &row["theirs"]["lines"][0];
        (
            row["parts"].as_str().unwrap().to_owned(),
            line["named"].clone(),
            line["named_differs"].clone(),
        )
    };
    let items = list["items"].as_array().unwrap();
    assert_eq!(
        items.iter().map(named).collect::<Vec<_>>(),
        [
            ("S02E06".into(), json!("S01E06–E07"), json!(true)),
            ("S02E05".into(), json!("episode 149"), json!(false)),
            ("S02E04".into(), json!("S03E01"), json!(true)),
            ("S02E03".into(), json!("S02E03"), json!(false)),
        ]
    );
}

#[tokio::test]
async fn named_is_absent_for_a_film() {
    let world = World::new(true).await;
    world
        .grab(1.0, film(9), "Blade.Hill.2049.2024.1080p-GRP")
        .await;

    let list = world.list(json!({})).await;

    let line = &list["items"][0]["theirs"]["lines"][0];
    assert_eq!(
        [&line["named"], &line["named_differs"]],
        [&json!(null), &json!(false)]
    );
}

#[tokio::test]
async fn bowerbird_nothing_says_why_and_each_cause_is_counted() {
    let world = World::new(true).await;
    // Not wanted: no Title has the id.
    world
        .grab(9.0, film(10), "Salt.Meridian.2024.1080p-GRP")
        .await;
    // Not matched.
    let (unmatched, _) = world.film("Copper Fields", 11).await;
    let id = unmatched.id.clone();
    world
        .with(move |c| {
            c.execute(
                "UPDATE want SET body = json_set(body, '$.matched_at', NULL) WHERE title_id = ?1",
                [&id],
            )
            .unwrap();
        })
        .await;
    world
        .grab(8.0, film(11), "Copper.Fields.2024.1080p-GRP")
        .await;
    // Refused.
    let (_, part) = world.film("Paper Lanterns", 12).await;
    world.refuse(&part, "paper.lanterns.2024.1080p-grp").await;
    world
        .grab(7.0, film(12), "Paper.Lanterns.2024.1080p-GRP")
        .await;
    // Ruled out by a Rule.
    let (_, part) = world.film("Long Tide", 13).await;
    let rejected = world
        .judged(&part, "Long.Tide.2024.720p-GRP", "rejected", Judged::ENDED)
        .await;
    world.grab(6.0, film(13), "Long.Tide.2024.720p-GRP").await;
    // Ruled out by a better one.
    let (_, part) = world.film("Brass Avenue", 14).await;
    let beaten = world
        .judged(
            &part,
            "Brass.Avenue.2024.720p-GRP",
            "accepted",
            Judged {
                state: "running",
                stage: "fetch",
                choose_at: None,
                took: Some("Brass.Avenue.2024.1080p-BEST"),
            },
        )
        .await;
    world
        .grab(5.0, film(14), "Brass.Avenue.2024.720p-GRP")
        .await;
    // Choosing.
    let (_, part) = world.film("Glass Orchard", 15).await;
    let choosing = world
        .judged(
            &part,
            "Glass.Orchard.2024.1080p-GRP",
            "accepted",
            Judged {
                state: "running",
                stage: "decide",
                choose_at: Some("2026-12-20T00:00:00Z"),
                took: None,
            },
        )
        .await;
    world
        .grab(4.0, film(15), "Glass.Orchard.2024.1080p-GRP")
        .await;
    // Ruled out: a Shadow choice held at Fetch keeps its `choose_at`.
    let (_, part) = world.film("Amber Coast", 17).await;
    let held = world
        .judged(
            &part,
            "Amber.Coast.2024.720p-GRP",
            "accepted",
            Judged {
                state: "running",
                stage: "fetch",
                choose_at: Some("2026-12-10T08:00:00Z"),
                took: Some("Amber.Coast.2024.1080p-BEST"),
            },
        )
        .await;
    world.grab(2.0, film(17), "Amber.Coast.2024.720p-GRP").await;
    // Not seen: Bowerbird judged only another Release.
    let (_, part) = world.film("Iron Lake", 16).await;
    world
        .judged(&part, "Iron.Lake.2024.2160p-GRP", "rejected", Judged::ENDED)
        .await;
    world.grab(3.0, film(16), "Iron.Lake.2024.1080p-GRP").await;
    // Not listed: an episode the Want takes once a refresh lists it.
    world.show("Silver Reach", 18, 1).await;
    world
        .grab(1.0, episode(18, 2), "Silver.Reach.S02E02.1080p-GRP")
        .await;

    let list = world.list(json!({"outcome": "differed"})).await;

    let missed: Vec<&Value> = (list["items"].as_array().unwrap().iter())
        .map(|row| &row["bowerbird"]["nothing"])
        .collect();
    assert_eq!(
        missed,
        [
            &json!({"cause": "not_listed"}),
            &json!({"cause": "ruled_out", "by": {"kind": "job", "job_id": held},
                "judged_at": "2026-12-10T08:00:00Z",
                "reason": null, "beaten_by": "Amber.Coast.2024.1080p-BEST"}),
            &json!({"cause": "not_seen", "verdict": {"verdict": "size_unknown"}, "failed": []}),
            &json!({"cause": "choosing", "job_id": choosing}),
            &json!({"cause": "ruled_out", "by": {"kind": "job", "job_id": beaten},
                "judged_at": "2026-12-10T08:00:00Z",
                "reason": null, "beaten_by": "Brass.Avenue.2024.1080p-BEST"}),
            &json!({"cause": "ruled_out", "by": {"kind": "job", "job_id": rejected},
                "judged_at": "2026-12-10T08:00:00Z",
                "reason": "too few seeders", "beaten_by": null}),
            &json!({"cause": "refused"}),
            &json!({"cause": "not_matched"}),
            &json!({"cause": "not_wanted"}),
        ]
    );
    assert_eq!(
        list["items"][1]["theirs"]["lines"][0]["indexer"],
        "Their Indexer"
    );
}

#[tokio::test]
async fn a_grab_a_feed_turned_down_reads_ruled_out_with_release_explains_answer() {
    let world = World::new(true).await;
    // By name, case aside.
    let (named, _) = world.film("Long Tide", 20).await;
    world
        .feed_reject(
            30.0,
            &named,
            "LONG.TIDE.1999.1080P-GRP",
            "https://tracker.example/t/20",
        )
        .await;
    world.grab(3.0, film(20), "Long.Tide.1999.1080p-GRP").await;
    // By their site link, under another name; a newer reject with their name comes second.
    let (linked, _) = world.film("Brass Avenue", 21).await;
    world
        .feed_reject(
            20.0,
            &linked,
            "Brass.Avenue.2024.2160p-GRP",
            "https://tracker.example/t/21",
        )
        .await;
    world
        .feed_reject(
            10.0,
            &linked,
            "Brass.Avenue.2024.1080p-GRP",
            "https://tracker.example/t/99",
        )
        .await;
    world
        .theirs(
            ImportSource::Radarr,
            2.0,
            RecordKind::Grabbed,
            film(21),
            "Brass.Avenue.2024.1080p-GRP",
            Some("https://tracker.example/t/21"),
        )
        .await;
    // Another Title's reject with their name is not this one's.
    let (other, _) = world.film("Iron Lake", 22).await;
    world.film("Glass Orchard", 23).await;
    world
        .feed_reject(
            10.0,
            &other,
            "Glass.Orchard.2024.1080p-GRP",
            "https://tracker.example/t/23",
        )
        .await;
    world
        .grab(1.0, film(23), "Glass.Orchard.2024.1080p-GRP")
        .await;

    let list = world.list(json!({"outcome": "differed"})).await;

    let missed: Vec<&Value> = (list["items"].as_array().unwrap().iter())
        .map(|row| &row["bowerbird"]["nothing"])
        .collect();
    let judged_at = |at: &Value| {
        let at = date::seconds(at.as_str().unwrap()).unwrap();
        (world.now - 60..=date::now_seconds()).contains(&at)
    };
    assert!(judged_at(&missed[1]["judged_at"]), "{list}");
    assert!(judged_at(&missed[2]["judged_at"]), "{list}");
    let seen_at = |hours| json!(date::timestamp(world.ago(hours)));
    assert_eq!(missed[0]["cause"], "not_seen");
    assert_eq!(
        missed[1],
        &json!({"cause": "ruled_out",
            "by": {"kind": "feed", "indexer_id": "tracker", "seen_at": seen_at(20.0)},
            "judged_at": missed[1]["judged_at"], "reason": "meets no level: 2160p, 4GB, no level for 2160p",
            "beaten_by": null}),
    );
    assert_eq!(
        missed[2],
        &json!({"cause": "ruled_out",
            "by": {"kind": "feed", "indexer_id": "tracker", "seen_at": seen_at(30.0)},
            "judged_at": missed[2]["judged_at"],
            "reason": "turned down: year 1999, not 2024",
            "beaten_by": null}),
    );
}

/// A Feed's Release from a Tracker not used for the Title was never judged; it reads
/// ruled out for that reason, as of when the Feed showed it, not not seen.
#[tokio::test]
async fn a_grab_from_a_tracker_not_used_for_the_title_reads_ruled_out() {
    let world = World::new(true).await;
    let (title, _) = world.film("Glass Orchard", 24).await;
    let name = "Glass.Orchard.2024.1080p-GRP";
    world
        .kept_reject(
            10.0,
            &title,
            name,
            "https://tracker.example/t/24",
            FeedReject::passed_over,
            (None, ExternalIds::default()),
        )
        .await;
    world.grab(1.0, film(24), name).await;

    let list = world.list(json!({"outcome": "differed"})).await;

    let seen_at = json!(date::timestamp(world.ago(10.0)));
    assert_eq!(
        list["items"][0]["bowerbird"]["nothing"],
        json!({"cause": "ruled_out",
            "by": {"kind": "feed", "indexer_id": "tracker", "seen_at": seen_at},
            "judged_at": seen_at, "reason": "Tracker not used for it", "beaten_by": null}),
    );
}

/// A Feed showed an episode the source did not list, even looked up again. By the
/// time Compare reads, the source lists it and today's rules take the name. The row gives
/// the reason as it stood when the Feed showed it.
#[tokio::test]
async fn a_grab_a_feed_kept_as_not_listed_reads_ruled_out_for_that_reason() {
    let world = World::new(true).await;
    let (title, _) = world.show("Silver Reach", 76, 2).await;
    let name = "Silver.Reach.S02E02.1080p.WEB-DL-GRP";
    world
        .kept_reject(
            10.0,
            &title,
            name,
            "https://tracker.example/t/76",
            FeedReject::not_listed,
            (None, ExternalIds::default()),
        )
        .await;
    world.grab(1.0, episode(76, 2), name).await;

    let list = world.list(json!({"outcome": "differed"})).await;

    let seen_at = json!(date::timestamp(world.ago(10.0)));
    assert_eq!(list["items"][0]["parts"], "S02E02", "{list}");
    assert_eq!(
        list["items"][0]["bowerbird"]["nothing"],
        json!({"cause": "ruled_out",
            "by": {"kind": "feed", "indexer_id": "tracker", "seen_at": seen_at},
            "judged_at": seen_at, "reason": "Source did not list it", "beaten_by": null}),
    );
}

#[tokio::test]
async fn a_feed_reject_todays_rules_take_has_no_reason_and_a_pack_is_one_row() {
    let world = World::new(true).await;
    // 4 GB of 1080p for two hours: the 1080p Profile takes it today.
    let (taken, _) = world.film("Quiet Harbor", 30).await;
    world
        .feed_reject(
            20.0,
            &taken,
            "Quiet.Harbor.2024.1080p.WEB-DL-GRP",
            "https://tracker.example/t/30",
        )
        .await;
    world
        .grab(2.0, film(30), "Quiet.Harbor.2024.1080p.WEB-DL-GRP")
        .await;
    // Sonarr records the pack once per episode; the episodes run 40 and 60 minutes. Its
    // 4GB is sized as two episodes: 2GB each.
    let (show, _) = world.show("Iron Lake", 71, 2).await;
    let id = show.id.clone();
    world
        .with(move |c| {
            c.execute(
                "UPDATE part SET body = json_set(body, '$.running_minutes',
                     20 + 20 * json_extract(body, '$.number')) WHERE title_id = ?1",
                [&id],
            )
            .unwrap();
        })
        .await;
    let pack = "Iron.Lake.S02.2160p.WEB-DL-GRP";
    world
        .feed_reject(20.0, &show, pack, "https://tracker.example/t/71")
        .await;
    for number in 1..=2 {
        world.grab(1.0, episode(71, number), pack).await;
    }

    let list = world.list(json!({"outcome": "differed"})).await;

    assert_eq!(list["total"], 2, "{list}");
    let row = &list["items"][0];
    assert_eq!(row["parts"], "S02E01–E02", "{list}");
    assert_eq!(
        row["bowerbird"]["nothing"]["reason"],
        "meets no level: WEB-DL 2160p, 2GB, no level for 2160p",
        "{list}"
    );
    let row = &list["items"][1];
    assert_eq!(row["name"], "Quiet Harbor", "{list}");
    assert_eq!(row["bowerbird"]["nothing"]["cause"], "ruled_out", "{list}");
    assert_eq!(row["bowerbird"]["nothing"]["reason"], Value::Null, "{list}");
}

/// A Release in the film's own language is `original`, as Decide reads it, not a dub.
#[tokio::test]
async fn a_feed_reject_in_the_films_own_language_is_not_explained_as_a_dub() {
    let world = World::new(true).await;
    let (korean, _) = world.film("Quiet Harbor", 40).await;
    let id = korean.id.clone();
    world
        .with(move |c| {
            let tag = bowerbird_core::Tag::new("korean").unwrap();
            bowerbird_wants::tag::set(c, &id, &tag, bowerbird_core::TagOrigin::Added).unwrap();
        })
        .await;
    let (other, _) = world.film("Brass Avenue", 41).await;
    for (title, tmdb_id, name) in [
        (&korean, 40, "Quiet.Harbor.2024.KOREAN.1080p.WEB-DL-GRP"),
        (&other, 41, "Brass.Avenue.2024.KOREAN.1080p.WEB-DL-GRP"),
    ] {
        let link = format!("https://tracker.example/t/{tmdb_id}");
        world.feed_reject(20.0, title, name, &link).await;
        world.grab(2.0, film(tmdb_id), name).await;
    }

    let list = world.list(json!({"outcome": "differed"})).await;

    let reason = |name: &str| {
        (list["items"].as_array().unwrap().iter())
            .find(|row| row["name"] == name)
            .map(|row| row["bowerbird"]["nothing"]["reason"].clone())
            .unwrap()
    };
    assert_eq!(reason("Quiet Harbor"), Value::Null, "{list}");
    assert_eq!(
        reason("Brass Avenue"),
        "turned down: Korean audio, not in languages",
        "{list}"
    );
}

/// BEHAVIORS.md 4.50: a bare name from a Hungarian Category is explained as the
/// Hungarian dub Decide turned down.
#[tokio::test]
async fn a_feed_rejects_category_language_gives_its_reason() {
    let world = World::new(true).await;
    let (title, _) = world.film("Quiet Harbor", 42).await;
    let name = "Quiet.Harbor.2024.1080p.WEB-DL-GRP";
    let link = "https://tracker.example/t/42";
    let hungarian = Some(bowerbird_core::Language::Hungarian);
    world
        .kept_reject(
            20.0,
            &title,
            name,
            link,
            FeedReject::of,
            (hungarian, ExternalIds::default()),
        )
        .await;
    world.grab(2.0, film(42), name).await;

    let list = world.list(json!({"outcome": "differed"})).await;

    assert_eq!(
        list["items"][0]["bowerbird"]["nothing"]["reason"],
        "turned down: Hungarian audio, not in languages",
        "{list}"
    );
}

#[tokio::test]
async fn a_feed_reject_in_the_films_second_own_language_is_not_explained_as_a_dub() {
    let world = World::new(true).await;
    let (title, _) = world.film("Quiet Harbor", 40).await;
    let id = title.id.clone();
    world
        .with(move |c| {
            for language in ["japanese", "korean"] {
                let tag = bowerbird_core::Tag::new(language).unwrap();
                bowerbird_wants::tag::set(c, &id, &tag, bowerbird_core::TagOrigin::Added).unwrap();
            }
        })
        .await;
    let name = "Quiet.Harbor.2024.KOREAN.1080p.WEB-DL-GRP";
    world
        .feed_reject(20.0, &title, name, "https://tracker.example/t/40")
        .await;
    world.grab(2.0, film(40), name).await;

    let list = world.list(json!({"outcome": "differed"})).await;

    let row = &list["items"][0];
    assert_eq!(row["name"], "Quiet Harbor", "{list}");
    assert_eq!(row["bowerbird"]["nothing"]["reason"], Value::Null, "{list}");
}

#[tokio::test]
async fn outcome_and_since_leave_rows_out() {
    let world = World::new(true).await;
    let (title, part) = world.film("Paper Lanterns", 1).await;
    world
        .choose(1.0, &title, &[part], "Paper.Lanterns.2024.1080p-GRP")
        .await;
    world
        .grab(2.0, film(2), "Copper.Fields.2024.1080p-GRP")
        .await;
    world
        .grab(24.0 * 10.0, film(3), "Long.Tide.2024.1080p-GRP")
        .await;

    let week = world.list(json!({})).await;
    let since = date::timestamp(world.ago(1.5));
    let recent = world.list(json!({"since": since})).await;

    assert_eq!(
        words(&week),
        [
            ("Paper Lanterns".into(), "their_nothing".into()),
            ("-".into(), "bowerbird_nothing".into())
        ]
    );
    assert_eq!(
        words(&recent),
        [("Paper Lanterns".into(), "their_nothing".into())]
    );
    let differed = world.list(json!({"outcome": "differed"})).await;
    assert_eq!(differed["total"], 2);
    let matched = world.list(json!({"outcome": "matched"})).await;
    assert_eq!(matched["total"], 0);
    assert_eq!(matched["counts"]["differed"], 2, "counts ignore the filter");
}

#[tokio::test]
async fn with_no_connection_stored_every_row_is_bowerbirds_alone() {
    let world = World::new(false).await;
    let (title, part) = world.film("Paper Lanterns", 1).await;
    world
        .choose(1.0, &title, &[part], "Paper.Lanterns.2024.1080p-GRP")
        .await;
    world
        .grab(1.0, film(1), "Paper.Lanterns.2024.1080p-GRP")
        .await;
    world
        .grab(1.0, film(2), "Copper.Fields.2024.1080p-GRP")
        .await;

    let list = world.list(json!({})).await;

    assert_eq!(list["connected"], json!({"sonarr": false, "radarr": false}));
    assert_eq!(
        words(&list),
        [("Paper Lanterns".into(), "their_nothing".into())]
    );
    assert_eq!(list["items"][0]["theirs"]["lines"], json!([]));
    assert_eq!(list["items"][0]["theirs"]["nothing"], "not_connected");
}

/// Sets the Part `available`, as a scan does when it finds the file.
fn held(c: &mut rusqlite::Connection, part: &bowerbird_core::id::PartId) {
    c.execute(
        "UPDATE part SET body = json_set(body, '$.state', 'available') WHERE id = ?1",
        [part],
    )
    .unwrap();
}

fn done(c: &mut rusqlite::Connection, title: &Title) {
    c.execute(
        "UPDATE want SET body = json_set(body, '$.done_at', '2026-01-02T00:00:00Z')
         WHERE title_id = ?1",
        [&title.id],
    )
    .unwrap();
}

fn cancel(c: &mut rusqlite::Connection, title: &Title) {
    let held = want::of_title(c, &title.id).unwrap().unwrap();
    want::cancel(c, &EventBus::default(), &held.id, "test").unwrap();
}

fn rescope(c: &mut rusqlite::Connection, title: &Title, scope: Scope) {
    want::ask_scope(c, &title.id, &scope, &date::today(), "test").unwrap();
}

/// Why Bowerbird chose nothing on each row, newest first.
fn causes(list: &Value) -> Vec<&Value> {
    (list["items"].as_array().unwrap().iter())
        .map(|row| &row["bowerbird"]["nothing"]["cause"])
        .collect()
}

/// A person canceled the Want of a film Bowerbird holds; Radarr then grabs an upgrade.
/// Bowerbird was not looking, so the row reads not wanted.
#[tokio::test]
async fn a_grab_for_a_canceled_held_film_reads_not_wanted() {
    let world = World::new(true).await;
    let (title, part) = world.film("Quiet Ember", 21).await;
    world
        .with(move |c| {
            held(c, &part.id);
            cancel(c, &title);
        })
        .await;
    world
        .grab(1.0, film(21), "Quiet.Ember.2024.2160p.WEB-DL-GRP")
        .await;
    let list = world.list(json!({})).await;
    assert_eq!(
        list["items"][0]["bowerbird"]["nothing"],
        json!({"cause": "not_wanted"}),
        "{list}"
    );
}

/// Not wanted only where Bowerbird looks for nothing: a canceled show's held episodes, a
/// Want canceled before its match, a Title removed, one set Locked, an episode
/// narrowed out of the Scope, a file held at their grab that the Want looked for nothing
/// better than, a picked file. An open Want's held film, a Want asked for again, a file
/// that wants better, a file adopted after their grab and one gone before it are looked
/// for.
#[tokio::test]
async fn not_wanted_is_only_where_bowerbird_looks_for_nothing() {
    let world = World::new(true).await;
    // Held episodes of a canceled show.
    let (show, parts) = world.show("Iron Lake", 80, 2).await;
    world
        .with(move |c| {
            parts.iter().for_each(|part| held(c, &part.id));
            cancel(c, &show);
        })
        .await;
    world
        .grab(9.0, episode(80, 1), "Iron.Lake.S02E01.2160p-GRP")
        .await;
    // Canceled before a match: not wanted, not "not matched".
    let (unmatched, _) = world.film("Copper Fields", 81).await;
    world
        .with(move |c| {
            c.execute(
                "UPDATE want SET body = json_set(body, '$.matched_at', NULL) WHERE title_id = ?1",
                [&unmatched.id],
            )
            .unwrap();
            cancel(c, &unmatched);
        })
        .await;
    world
        .grab(8.0, film(81), "Copper.Fields.2024.1080p-GRP")
        .await;
    // Removed: no Title has the id, so the row has no name.
    let (removed, _) = world.film("Brass Avenue", 82).await;
    world
        .with(move |c| {
            want::remove_title(c, &removed.id, "test").unwrap();
        })
        .await;
    world
        .grab(7.0, film(82), "Brass.Avenue.2024.1080p-GRP")
        .await;
    // Locked, its Want canceled.
    let (never, part) = world.film("Glass Orchard", 83).await;
    world
        .with(move |c| {
            held(c, &part.id);
            let change = want::TitleChange {
                locked: Some(true),
                ..want::TitleChange::default()
            };
            cancel(c, &never);
            want::set_title_in(c, &never.id, &change).unwrap();
        })
        .await;
    world
        .grab(6.0, film(83), "Glass.Orchard.2024.2160p-GRP")
        .await;
    // Narrowed to season 3: season 2's held episode is skipped.
    let (narrowed, parts) = world.show("Amber Coast", 84, 1).await;
    world
        .with(move |c| {
            held(c, &parts[0].id);
            let selection = bowerbird_core::want::Selection::Chosen {
                seasons: [3].into(),
                seasonless: false,
            };
            let scope = Scope {
                selection,
                future: false,
                specials: false,
            };
            rescope(c, &narrowed, scope);
        })
        .await;
    world
        .grab(5.0, episode(84, 1), "Amber.Coast.S02E01.1080p-GRP")
        .await;
    // Near-miss: an open Want's held film, upgraded on their side.
    let (_, part) = world.film("Paper Lanterns", 85).await;
    world.with(move |c| held(c, &part.id)).await;
    world
        .grab(4.0, film(85), "Paper.Lanterns.2024.2160p-GRP")
        .await;
    // Near-miss: canceled, then asked for again.
    let (again, part) = world.film("Long Tide", 86).await;
    world
        .with(move |c| {
            held(c, &part.id);
            cancel(c, &again);
            rescope(c, &again, Scope::default());
        })
        .await;
    world.grab(3.0, film(86), "Long.Tide.2024.2160p-GRP").await;
    // An open Want's file at the top Level, on target, held at their grab.
    let (_, part) = world.film("Velvet Harbor", 87).await;
    world.file(&part, Resolution::P1080, 6, 30.0).await;
    world
        .grab(2.75, film(87), "Velvet.Harbor.2024.2160p-GRP")
        .await;
    // Near-miss: a done Want's file at the top Level, off target, is still looked for.
    let (finished, part) = world.film("Hollow Pines", 88).await;
    world.file(&part, Resolution::P1080, 4, 30.0).await;
    world.with(move |c| done(c, &finished)).await;
    world
        .grab(2.5, film(88), "Hollow.Pines.2024.1080p-GRP")
        .await;
    // A picked file that wants better is still never bettered.
    let (_, part) = world.film("Crimson Weir", 89).await;
    world.file(&part, Resolution::P720, 4, 30.0).await;
    let picked = part.id.clone();
    world
        .with(move |c| want::set_picked(c, &[picked], true).unwrap())
        .await;
    world
        .grab(2.0, film(89), "Crimson.Weir.2024.1080p-GRP")
        .await;
    // Near-miss: an open Want's file below the top Level wants better.
    let (_, part) = world.film("Tin Meadow", 90).await;
    world.file(&part, Resolution::P720, 4, 30.0).await;
    world.grab(1.5, film(90), "Tin.Meadow.2024.1080p-GRP").await;
    // Near-miss: they grabbed a missing film and the scan adopted their file after.
    let (_, part) = world.film("Night Ferry", 91).await;
    world.file(&part, Resolution::P1080, 10, 0.75).await;
    world
        .grab(1.0, film(91), "Night.Ferry.2024.1080p-GRP")
        .await;
    // Near-miss: a good file gone before their grab.
    let (_, part) = world.film("Ash Garden", 92).await;
    world.file(&part, Resolution::P1080, 10, 30.0).await;
    world.gone(&part, 20.0).await;
    world.grab(0.5, film(92), "Ash.Garden.2024.1080p-GRP").await;

    world.all_searched().await;
    let list = world.list(json!({"outcome": "differed"})).await;

    assert_eq!(
        causes(&list),
        [
            "not_seen",
            "not_seen",
            "not_seen",
            "not_wanted",
            "not_seen",
            "not_wanted",
            "not_seen",
            "not_seen",
            "not_wanted",
            "not_wanted",
            "not_wanted",
            "not_wanted",
            "not_wanted",
        ],
        "{list}"
    );
    assert_eq!(list["items"][10]["name"], Value::Null, "{list}");
}

/// The latest choice on each side decides: a re-grab of our choice is Matched, their later
/// upgrade differs, and our choice of their upgrade is Matched again.
#[tokio::test]
async fn a_regrab_and_an_upgrade_on_their_side_compare_by_the_latest_choices() {
    let world = World::new(true).await;
    let (regrab, part) = world.film("Paper Lanterns", 90).await;
    world
        .choose(6.0, &regrab, &[part], "Paper.Lanterns.2024.1080p-GRP")
        .await;
    world
        .grab(6.0, film(90), "Paper.Lanterns.2024.1080p-GRP")
        .await;
    world
        .grab(5.0, film(90), "Paper.Lanterns.2024.1080p-GRP")
        .await;
    let (upgraded, part) = world.film("Copper Fields", 91).await;
    world
        .choose(4.0, &upgraded, &[part], "Copper.Fields.2024.1080p-GRP")
        .await;
    world
        .grab(4.0, film(91), "Copper.Fields.2024.1080p-GRP")
        .await;
    world
        .grab(3.0, film(91), "Copper.Fields.2024.2160p-GRP")
        .await;
    let (followed, part) = world.film("Long Tide", 92).await;
    world.grab(2.5, film(92), "Long.Tide.2024.1080p-GRP").await;
    world.grab(2.0, film(92), "Long.Tide.2024.2160p-GRP").await;
    world
        .choose(1.0, &followed, &[part], "Long.Tide.2024.2160p-GRP")
        .await;

    let list = world.list(json!({})).await;

    assert_eq!(
        words(&list),
        [
            ("Long Tide".into(), "matched".into()),
            ("Copper Fields".into(), "differed".into()),
            ("Paper Lanterns".into(), "matched".into()),
        ]
    );
}

/// Our season pack beside their single episodes of other names is a row per episode: each
/// pair names different Releases. An episode only we chose differs by their nothing; one
/// only they grabbed by ours.
#[tokio::test]
async fn a_season_choice_beside_single_episodes_is_a_row_each() {
    let world = World::new(true).await;
    let (show, parts) = world.show("Quiet Harbor", 93, 4).await;
    world
        .choose(5.0, &show, &parts[..3], "Quiet.Harbor.S02.1080p-GRP")
        .await;
    for number in [1, 2, 4] {
        let hours = if number == 4 { 3.0 } else { 4.0 };
        let name = format!("Quiet.Harbor.S02E0{number}.1080p-OTHER");
        world.grab(hours, episode(93, number), &name).await;
    }

    let list = world.list(json!({})).await;

    let rows: Vec<(&Value, String)> = (list["items"].as_array().unwrap().iter())
        .map(|row| (&row["parts"], word(row)))
        .collect();
    assert_eq!(
        rows,
        [
            (&json!("S02E04"), "bowerbird_nothing".into()),
            (&json!("S02E01"), "differed".into()),
            (&json!("S02E02"), "differed".into()),
            (&json!("S02E03"), "their_nothing".into()),
        ],
        "{list}"
    );
    assert_eq!(
        list["counts"],
        json!({"matched": 0, "differed": 1}),
        "one show"
    );
    assert_eq!(
        list["items"][0]["bowerbird"]["nothing"]["cause"], "not_seen",
        "{list}"
    );
}

/// One pack is one row though an episode between is not its own, and a show with a matched and
/// a differed row counts, and is filtered, as differed.
#[tokio::test]
async fn one_pack_over_episodes_apart_is_one_row_and_a_show_counts_once() {
    let world = World::new(true).await;
    let (show, parts) = world.show("Quiet Harbor", 93, 10).await;
    let apart = [parts[7].clone(), parts[9].clone()];
    world
        .choose(5.0, &show, &apart, "Quiet.Harbor.S02.1080p-GRP")
        .await;
    let single = "Quiet.Harbor.S02E09.1080p-GRP";
    world.choose(4.0, &show, &parts[8..9], single).await;
    world.grab(4.0, episode(93, 9), single).await;
    let (film_title, part) = world.film("Paper Lanterns", 94).await;
    let same = "Paper.Lanterns.2024.1080p-GRP";
    world.choose(3.0, &film_title, &[part], same).await;
    world.grab(3.0, film(94), same).await;

    let rows = |list: &Value| -> Vec<(String, String)> {
        (list["items"].as_array().unwrap().iter())
            .map(|row| {
                let parts = row["parts"].as_str().unwrap_or("film");
                (parts.to_owned(), word(row))
            })
            .collect()
    };
    let all = world.list(json!({})).await;
    assert_eq!(
        rows(&all),
        [
            ("film".into(), "matched".into()),
            ("S02E09".into(), "matched".into()),
            ("S02E08, S02E10".into(), "their_nothing".into()),
        ]
    );
    assert_eq!(all["counts"], json!({"matched": 1, "differed": 1}));
    let matched = world.list(json!({"outcome": "matched"})).await;
    assert_eq!(rows(&matched), [("film".into(), "matched".into())]);
    let differed = world.list(json!({"outcome": "differed"})).await;
    assert_eq!(rows(&differed).len(), 1);
}

/// One side's facts as a Job kept them, at `level` with `score` points in `parts`.
fn facts(level: usize, score: i64, parts: Value) -> Value {
    json!({"level": level, "resolution": "1080p", "source": "web_dl", "hdr": "sdr",
        "bytes_per_hour": 3 * GB, "language": "original",
        "score": {"total": score, "parts": parts}})
}

/// A `rule chain` step of `release`, with `detail` beside what every judged step has.
fn judged_step(release: &str, outcome: &str, detail: Value) -> Value {
    let mut step = json!({"stage": "decide", "step": "rule chain", "outcome": outcome,
        "reason": "too few seeders", "release_name": release,
        "detail": {"name": "judged", "level": 1},
        "happened_at": "2026-12-10T08:00:00Z"});
    for (name, value) in detail.as_object().unwrap() {
        step["detail"][name] = value.clone();
    }
    step
}

/// Two different Releases are Matched while neither would upgrade the other by the Title's
/// threshold, 200 here. A Release Bowerbird ruled out is Differed at any score.
#[tokio::test]
async fn two_releases_match_by_their_scores_alone() {
    let world = World::new(true).await;
    let ours = "Amber.Coast.2024.1080p.WEB-DL-OURS";
    let theirs = "Amber.Coast.2024.1080p.WEB-DL-THEM";
    let of = |level, score| json!({"facts": facts(level, score, json!([]))});
    let ruled_out = |cause: &str| {
        let mut detail = of(1, 1290);
        detail["ruled_out"] = json!(cause);
        judged_step(theirs, "rejected", detail)
    };
    let full_season = facts(
        1,
        2290,
        json!([{"point": "on_target", "points": 1290}, {"point": "full_season", "points": 1000}]),
    );
    for (id, (case, mine, judged, outcome)) in (1..).zip([
        (
            "199 lower",
            of(1, 1290),
            vec![judged_step(theirs, "accepted", of(1, 1091))],
            "matched",
        ),
        (
            "200 lower",
            of(1, 1290),
            vec![judged_step(theirs, "accepted", of(1, 1090))],
            "differed",
        ),
        (
            "199 higher",
            of(1, 1290),
            vec![judged_step(theirs, "accepted", of(1, 1489))],
            "matched",
        ),
        (
            "200 higher",
            of(1, 1290),
            vec![judged_step(theirs, "accepted", of(1, 1490))],
            "differed",
        ),
        (
            "a lower level with less",
            of(1, 1290),
            vec![judged_step(theirs, "accepted", of(2, 1289))],
            "matched",
        ),
        (
            "a full season counts for nothing",
            json!({ "facts": full_season }),
            vec![judged_step(theirs, "accepted", of(1, 1290))],
            "matched",
        ),
        (
            "ruled out at one score",
            of(1, 1290),
            vec![ruled_out("rules")],
            "matched",
        ),
        (
            "kept out only by a file held",
            of(1, 1290),
            vec![ruled_out("not_upgrade")],
            "matched",
        ),
        (
            "one copy passed",
            of(1, 1290),
            vec![
                judged_step(theirs, "accepted", of(1, 1290)),
                ruled_out("rules"),
            ],
            "matched",
        ),
        (
            "theirs has no score",
            of(1, 1290),
            vec![judged_step(theirs, "accepted", json!({}))],
            "differed",
        ),
    ]) {
        let (title, part) = world.film("Amber Coast", id).await;
        let job = world.choose(2.0, &title, &[part], ours).await;
        world.decided((&job, &title), ours, 1, json!([])).await;
        world.step(&job, judged_step(ours, "accepted", mine)).await;
        for judged in judged {
            world.step(&job, judged).await;
        }
        world.grab(2.0, film(id), theirs).await;

        let list = world.list(json!({})).await;
        let row = (list["items"].as_array().unwrap().iter())
            .find(|row| row["ids"]["tmdb_id"] == id)
            .unwrap();
        assert_eq!(row["outcome"], outcome, "{case}: {row}");
        let cause = &row["bowerbird"]["nothing"];
        if case == "ruled out at one score" {
            assert_eq!(cause["reason"], "too few seeders", "{case}: {row}");
        } else {
            assert_eq!(cause, &Value::Null, "{case}: {row}");
        }
    }
}

/// Until its own search has answered, Bowerbird has not passed their Release over: the Job's of a
/// film with no file, Compare's own of a film it holds.
#[tokio::test]
async fn a_grab_whose_search_still_runs_reads_choosing() {
    let world = World::new(true).await;
    let (_, part) = world.film("Amber Coast", 1).await;
    let at_work = |state, stage| Judged {
        state,
        stage,
        choose_at: None,
        took: None,
    };
    let other = "Amber.Coast.2024.720p-OTHER";
    let job = world
        .judged(&part, other, "rejected", at_work("running", "decide"))
        .await;
    let (_, part) = world.film("Copper Fields", 2).await;
    world
        .judged(&part, other, "rejected", at_work("running", "fetch"))
        .await;
    let (_, held) = world.film("Paper Lanterns", 3).await;
    world.file(&held, Resolution::P1080, 1, 10.0).await;
    for (id, name) in [
        (1, "Amber.Coast"),
        (2, "Copper.Fields"),
        (3, "Paper.Lanterns"),
    ] {
        let release = format!("{name}.2024.1080p.WEB-DL-GRP");
        world.grab(5.0 - id as f64, film(id), &release).await;
    }

    let read = |list: &Value| -> Vec<Value> {
        (list["items"].as_array().unwrap().iter())
            .map(|row| {
                let nothing = &row["bowerbird"]["nothing"];
                json!([nothing["cause"], nothing["job_id"]])
            })
            .collect()
    };
    let before = read(&world.list(json!({})).await);
    world.all_searched().await;
    let after = read(&world.list(json!({})).await);

    let theirs = [json!(["not_seen", null]), json!(["choosing", job])];
    assert_eq!(before[0], json!(["choosing", null]), "{before:?}");
    assert_eq!(before[1..], theirs, "a job past choosing is done");
    assert_eq!(after[0], json!(["not_seen", null]), "{after:?}");
    assert_eq!(after[1..], theirs);
}

/// A Release not seen names the Trackers that failed in the last search: the newest Job's, else
/// Compare's own for the grab.
#[tokio::test]
async fn a_grab_not_seen_names_the_trackers_that_failed_in_the_last_search() {
    let world = World::new(true).await;
    let (_, part) = world.film("Amber Coast", 1).await;
    world
        .grab(1.0, film(1), "Amber.Coast.2024.1080p.WEB-DL-GRP")
        .await;
    let searched = |tracker: &str, outcome: &str, failed: Option<&str>| {
        json!({"stage": "search", "step": format!("indexer {tracker}"), "outcome": outcome,
            "reason": "", "happened_at": "2026-12-10T08:00:00Z",
            "detail": {"name": "searched", "indexer_ids": [tracker], "releases": 0,
                "feed": false, "failed": failed}})
    };
    let jobs = [
        ("an older one", vec![searched("fern", "failed", None)]),
        (
            "the newest",
            vec![
                searched("moth-lane", "failed", Some("refused")),
                searched("tin-harbour", "ok", None),
            ],
        ),
    ];
    let other = "Amber.Coast.2024.720p-OTHER";
    let failed = async || {
        let list = world.list(json!({})).await;
        list["items"][0]["bowerbird"]["nothing"]["failed"].clone()
    };
    let refused = json!([{"indexer_id": "moth-lane", "failed": "refused"}]);
    let wants = [
        json!([{"indexer_id": "fern", "failed": "failed"}]),
        refused.clone(),
    ];
    for ((case, steps), want) in jobs.into_iter().zip(wants) {
        let job = world.judged(&part, other, "rejected", Judged::ENDED).await;
        for step in steps {
            world.step(&job, step).await;
        }
        assert_eq!(failed().await, want, "{case}");
    }
    // A Job that asked no Tracker, as a Feed's, is no search.
    world.judged(&part, other, "rejected", Judged::ENDED).await;
    assert_eq!(failed().await, refused, "a feed's job after it");
    world.all_searched().await;
    let own = json!([{"indexer_id": "tin-harbour", "failed": "unanswered"}]);
    assert_eq!(failed().await, own, "compare's own search");
}

/// A choice an older build kept no facts of, and a grab no Job judged, are both scored now. Their
/// pack is measured over all its episodes, though each stands beside one of ours.
#[tokio::test]
async fn releases_nothing_scored_are_judged_now() {
    let mut world = World::new(true).await;
    let (show, parts) = world.show("Quiet Harbor", 93, 2).await;
    world.bytes = Some(5 * GB);
    for (part, number) in parts.iter().zip(1..) {
        let ours = format!("Quiet.Harbor.S02E0{number}.1080p.WEB-DL-OURS");
        world
            .choose_sized(
                2.0,
                &show,
                std::slice::from_ref(part),
                &ours,
                Some(5 * GB / 2),
            )
            .await;
        world
            .grab(
                2.0,
                episode(93, number),
                "Quiet.Harbor.S02.1080p.WEB-DL-THEM",
            )
            .await;
    }

    let list = world.list(json!({})).await;

    let rows = list["items"].as_array().unwrap();
    assert_eq!(rows.len(), 2, "{list}");
    for row in rows {
        let (ours, theirs) = (&row["bowerbird"]["facts"], &row["theirs"]["facts"]);
        assert!(ours["score"]["total"].is_i64(), "{row}");
        assert_eq!(ours["score"], theirs["score"], "{row}");
        assert_eq!(ours["bytes_per_hour"], theirs["bytes_per_hour"], "{row}");
        assert_eq!(row["outcome"], "matched", "{row}");
        assert_eq!(row["bowerbird"]["nothing"]["cause"], "not_seen", "{row}");
    }
}

/// A show's Want takes every episode, those announced later too. Sonarr grabs an
/// episode Bowerbird's metadata does not list yet. Bowerbird will look for it once it is
/// listed, so the row does not read not wanted.
#[tokio::test]
async fn a_grab_of_an_episode_not_yet_listed_under_a_want_taking_later_ones_reads_not_listed() {
    let world = World::new(true).await;
    let (_, parts) = world.show("Silver Reach", 70, 2).await;
    world
        .with(move |c| parts.iter().for_each(|part| held(c, &part.id)))
        .await;
    world
        .grab(1.0, episode(70, 3), "Silver.Reach.S02E03.1080p-GRP")
        .await;
    let list = world.list(json!({"outcome": "differed"})).await;
    assert_eq!(list["items"][0]["parts"], "S02E03", "{list}");
    assert_eq!(causes(&list), ["not_listed"], "{list}");
}

/// An episode not listed yet reads not listed only where the Scope takes it once a refresh
/// lists it: a chosen season names it, but `all` without `future` on a show that lists
/// episodes, another season, or a special outside `specials` leave it out.
#[tokio::test]
async fn not_listed_is_only_where_the_scope_takes_the_episode_once_listed() {
    let world = World::new(true).await;
    let chosen = |seasons: &[u32], future| Scope {
        selection: bowerbird_core::want::Selection::Chosen {
            seasons: seasons.iter().copied().collect(),
            seasonless: false,
        },
        future,
        specials: false,
    };
    // Season 2 chosen, nothing later: the season names its later episodes.
    let (show, _) = world.show("Silver Reach", 71, 1).await;
    let scope = chosen(&[2], false);
    world.with(move |c| rescope(c, &show, scope)).await;
    world
        .grab(4.0, episode(71, 2), "Silver.Reach.S02E02.1080p-GRP")
        .await;
    // Season 1 chosen, nothing later.
    let (show, _) = world.show("Iron Lake", 72, 1).await;
    let scope = chosen(&[1], false);
    world.with(move |c| rescope(c, &show, scope)).await;
    world
        .grab(3.0, episode(72, 2), "Iron.Lake.S02E02.1080p-GRP")
        .await;
    // Every episode listed now, nothing later.
    let (show, _) = world.show("Amber Coast", 73, 1).await;
    let scope = Scope {
        future: false,
        ..Scope::default()
    };
    world.with(move |c| rescope(c, &show, scope)).await;
    world
        .grab(2.0, episode(73, 2), "Amber.Coast.S02E02.1080p-GRP")
        .await;
    // Later ones too, but a special without `specials`.
    world.show("Glass Orchard", 74, 1).await;
    let special = ComparedPart::Episode {
        tvdb_id: 74,
        season: 0,
        number: 1,
    };
    world
        .grab(1.0, special, "Glass.Orchard.S00E01.1080p-GRP")
        .await;
    // Nothing later, but nothing listed yet: the first listing joins "all".
    let (show, _) = world.show("Copper Bay", 75, 0).await;
    let scope = Scope {
        future: false,
        ..Scope::default()
    };
    world.with(move |c| rescope(c, &show, scope)).await;
    world
        .grab(0.5, episode(75, 1), "Copper.Bay.S02E01.1080p-GRP")
        .await;

    let list = world.list(json!({"outcome": "differed"})).await;

    assert_eq!(
        causes(&list),
        [
            "not_listed",
            "not_wanted",
            "not_wanted",
            "not_wanted",
            "not_listed"
        ],
        "{list}"
    );
}

const GB: u64 = 1_000_000_000;

/// A choice judged again reads its latest step, its Level and Comparison both. One that,
/// judged again, is no longer taken is gone.
#[tokio::test]
async fn a_choice_judged_again_reads_its_latest_step_and_one_no_longer_taken_is_gone() {
    let world = World::new(true).await;
    let (film, part) = world.film("Low Tide", 21).await;
    world.file(&part, Resolution::P720, 4, 10.0).await;
    let release = "Low.Tide.2024.1080p.WEB-DL-GRP";
    let job = world.choose(1.0, &film, &[part], release).await;
    // As an older build stored it: no Comparison.
    world.decided((&job, &film), release, 1, json!([])).await;
    let side = |level: usize, resolution: &str| {
        json!({"level": level, "resolution": resolution, "source": "web_dl", "hdr": "sdr",
            "bytes_per_hour": 2 * GB, "language": "original"})
    };
    let compared = json!([{"reason": "level_up", "better": true, "decided": "level",
        "held": side(3, "720p"), "release": side(2, "1080p"), "target": null}]);
    world
        .step(
            &job,
            json!({"stage": "decide", "step": "rule chain", "outcome": "accepted",
                "reason": "Level 2", "release_name": release,
                "detail": {"name": "judged", "level": 2, "level_name": "Level 2, 1080p",
                           "compared": compared},
                "happened_at": "2026-12-10T09:00:00Z"}),
        )
        .await;

    let (gone, part) = world.film("Even Keel", 22).await;
    let release = "Even.Keel.2024.1080p.BluRay-GRP";
    let job = world.choose(2.0, &gone, &[part], release).await;
    world.decided((&job, &gone), release, 1, json!([])).await;
    world
        .step(
            &job,
            json!({"stage": "fetch", "step": "shadow", "outcome": "ok",
                "reason": bowerbird_engine::JUDGED_NOT_TAKEN, "release_name": release,
                "happened_at": "2026-12-10T09:00:00Z"}),
        )
        .await;

    let since = date::timestamp(world.ago(24.0));
    let list = world.list(json!({"since": since})).await;
    let names: Vec<&Value> = (list["items"].as_array().unwrap().iter())
        .map(|row| &row["name"])
        .collect();
    assert_eq!(names, ["Low Tide"], "{list}");
    let line = &list["items"][0]["bowerbird"]["lines"][0];
    assert_eq!(line["level"], "Level 2, 1080p", "{line}");
    let compared = &line["compared"][0];
    assert_eq!(
        [&compared["reason"], &compared["held"]["level"]],
        [&json!("level_up"), &json!(3)],
        "{line}"
    );
}

/// A pack's rows follow its Job as it is now. A season pack was chosen for
/// seven episodes, then judged again to hold only three.
#[tokio::test]
async fn a_pack_choice_shows_only_on_the_episodes_it_still_holds() {
    let world = World::new(true).await;
    let (show, parts) = world.show("Silo", 41, 10).await;
    let release = "Silo S03 2160p ATVP WEB-DL DDP5 1 Atmos H 265-playWEB";
    let chosen: Vec<Part> = (parts.iter())
        .filter(|part| [1, 2, 3, 4, 5, 6, 10].contains(&part.number.unwrap()))
        .cloned()
        .collect();
    let job = world.choose(2.0, &show, &chosen, release).await;
    let still: Vec<Part> = (chosen.iter())
        .filter(|part| [3, 5, 10].contains(&part.number.unwrap()))
        .cloned()
        .collect();
    world.holds(&job, &show, &still).await;
    world
        .grab(
            1.0,
            episode(41, 1),
            "Silo.S03E01.2160p.ATVP.WEB-DL.DDP5.1.DV.H.265-THEM",
        )
        .await;

    let since = date::timestamp(world.ago(24.0));
    let list = world.list(json!({"since": since})).await;
    let mut ours: Vec<&str> = (list["items"].as_array().unwrap().iter())
        .filter(|row| !row["bowerbird"]["lines"].as_array().unwrap().is_empty())
        .map(|row| row["parts"].as_str().unwrap())
        .collect();
    ours.sort_unstable();
    assert_eq!(ours, ["S02E03, S02E05, S02E10"], "{list}");
    let first = (list["items"].as_array().unwrap().iter())
        .find(|row| row["parts"] == "S02E01")
        .unwrap();
    assert_eq!(word(first), "bowerbird_nothing", "{first}");
}

/// A line kept from the search at their grab follows Bowerbird's own Job for that
/// Release. A kept line with no Job stays as it was read then.
#[tokio::test]
async fn a_kept_search_follows_bowerbirds_own_job_for_its_release() {
    let world = World::new(true).await;
    let (title, part) = world.film("The Long Way to Lantern Bay", 51).await;
    let theirs = "The.Long.Way.to.Lantern.Bay.2024.HDR.2160p.WEB.h265-THEM";
    let took = "The Long Way to Lantern Bay 2024 2160p AMZN WEB-DL DDP5 1 HDR H 265-OURS";
    world.grab(3.0, film(51), theirs).await;
    world.searched(ImportSource::Radarr, 3.0, Some(took)).await;
    let job = world.choose(2.0, &title, &[part], took).await;
    world.decided((&job, &title), took, 1, json!([])).await;
    world
        .step(
            &job,
            json!({"stage": "fetch", "step": "shadow", "outcome": "ok",
                "reason": bowerbird_engine::JUDGED_NOT_TAKEN, "release_name": took,
                "happened_at": "2026-12-10T09:00:00Z"}),
        )
        .await;

    world.film("Quiet Harbor", 52).await;
    let alone = "Quiet.Harbor.2024.1080p.WEB-DL-OURS";
    world
        .grab(3.0, film(52), "Quiet.Harbor.2024.1080p.WEB-DL-THEM")
        .await;
    world.searched(ImportSource::Radarr, 3.0, Some(alone)).await;

    let since = date::timestamp(world.ago(24.0));
    let list = world.list(json!({"since": since})).await;
    let lines = |name: &str| -> Vec<String> {
        let row = (list["items"].as_array().unwrap().iter())
            .find(|row| row["name"] == name)
            .unwrap();
        (row["bowerbird"]["lines"].as_array().unwrap().iter())
            .map(|line| line["release"].as_str().unwrap().to_owned())
            .collect()
    };
    assert!(lines("The Long Way to Lantern Bay").is_empty(), "{list}");
    assert_eq!(lines("Quiet Harbor"), [alone], "{list}");
}

/// An older build kept a search's choice by its name alone: with no size it meets no Level.
#[tokio::test]
async fn a_choice_with_no_score_says_why() {
    let world = World::new(true).await;
    world.film("Quiet Harbor", 52).await;
    world
        .grab(3.0, film(52), "Quiet.Harbor.2024.1080p.WEB-DL-THEM")
        .await;
    let alone = "Quiet.Harbor.2024.1080p.WEB-DL-OURS";
    world.searched(ImportSource::Radarr, 3.0, Some(alone)).await;

    let since = date::timestamp(world.ago(24.0));
    let list = world.list(json!({"since": since})).await;
    let ours = &list["items"][0]["bowerbird"];
    assert_eq!(ours["facts"], json!(null), "{list}");
    let why = ours["not_scored"].as_str().unwrap_or_default();
    assert!(why.contains("unknown size"), "{list}");
}

/// A row only Bowerbird chose on says whether it fills a missing Part or replaces a
/// held file, and with which Levels: the held one only in its Comparison.
#[tokio::test]
async fn a_bowerbird_choice_says_what_it_replaces() {
    let world = World::new(true).await;
    // 2 GB/h: the 1080p Profile's level 2.
    let (upgraded, part) = world.film("Low Tide", 21).await;
    world.file(&part, Resolution::P720, 4, 10.0).await;
    let side = |level: usize, resolution: &str| {
        json!({"level": level, "resolution": resolution, "source": "web_dl", "hdr": "sdr",
            "bytes_per_hour": 2 * GB, "language": "original"})
    };
    let better = json!([{"reason": "level_up", "better": true, "decided": "level",
        "held": side(2, "720p"), "release": side(1, "1080p"), "target": null}]);
    let release = "Low.Tide.2024.1080p.WEB-DL-GRP";
    let job = world
        .choose_sized(1.0, &upgraded, &[part], release, Some(9 * GB))
        .await;
    world
        .decided((&job, &upgraded), release, 1, better.clone())
        .await;
    // 4 GB/h: level 1, as the choice.
    let (same, part) = world.film("Even Keel", 22).await;
    world.file(&part, Resolution::P1080, 8, 10.0).await;
    let release = "Even.Keel.2024.1080p.BluRay-GRP";
    let job = world
        .choose_sized(2.0, &same, &[part], release, Some(10 * GB))
        .await;
    let scored = json!([{"reason": "score_up", "better": true, "decided": "score",
        "held": side(1, "1080p"), "release": side(1, "1080p"), "target": null}]);
    world.decided((&job, &same), release, 1, scored).await;
    let (missing, part) = world.film("Open Field", 23).await;
    let release = "Open.Field.2024.1080p.WEB-DL-GRP";
    world
        .choose_sized(3.0, &missing, &[part], release, Some(5 * GB))
        .await;
    // A pack over a held episode and two missing ones: one row, of no one kind.
    let (show, parts) = world.show("Harbor Lights", 60, 3).await;
    world.file(&parts[0], Resolution::P720, 2, 10.0).await;
    let release = "Harbor.Lights.S02.1080p.WEB-DL-GRP";
    let job = world
        .choose_sized(4.0, &show, &parts, release, Some(12 * GB))
        .await;
    let held_first = json!([{"reason": "level_up", "better": true, "decided": "level",
        "held": side(2, "720p"), "release": side(1, "1080p"), "target": null,
        "parts": "S02E01"}]);
    world.decided((&job, &show), release, 1, held_first).await;
    // Only the choice inside the window adds its bytes.
    let (twice, part) = world.film("Old Mill", 24).await;
    world
        .choose_sized(
            30.0,
            &twice,
            std::slice::from_ref(&part),
            "Old.Mill.2024.720p-GRP",
            Some(GB),
        )
        .await;
    world
        .choose_sized(
            5.0,
            &twice,
            &[part],
            "Old.Mill.2024.1080p-GRP",
            Some(2 * GB),
        )
        .await;

    // A held file and no step giving the chosen Level: no kind, and not counted.
    let (unjudged, part) = world.film("Still Water", 25).await;
    world.file(&part, Resolution::P720, 4, 10.0).await;
    world
        .choose(6.0, &unjudged, &[part], "Still.Water.2024.1080p-GRP")
        .await;

    let since = date::timestamp(world.ago(24.0));
    let list = world.list(json!({"since": since})).await;

    let rows: Vec<(&str, Option<&str>, &str, &Value)> = (list["items"].as_array())
        .unwrap()
        .iter()
        .map(|row| {
            let latest = row["bowerbird"]["lines"]
                .as_array()
                .unwrap()
                .last()
                .unwrap();
            (
                row["name"].as_str().unwrap(),
                row["parts"].as_str(),
                latest["kind"].as_str().unwrap_or("-"),
                &latest["bytes"],
            )
        })
        .collect();
    assert_eq!(
        rows,
        [
            ("Low Tide", None, "higher_level", &json!(9 * GB)),
            ("Even Keel", None, "same_level", &json!(10 * GB)),
            ("Open Field", None, "missing", &json!(5 * GB)),
            ("Harbor Lights", Some("S02E01–E03"), "-", &json!(12 * GB)),
            ("Old Mill", None, "missing", &json!(2 * GB)),
            ("Still Water", None, "-", &Value::Null),
        ],
        "{list}"
    );
    let compared = &list["items"][0]["bowerbird"]["lines"][0]["compared"];
    assert_eq!(compared[0]["reason"], "level_up", "{compared}");
    assert_eq!(compared[0]["decided"], "level", "{compared}");
    assert_eq!(compared[0]["held"]["level"], 2, "{compared}");
    assert_eq!(
        list["items"][2]["bowerbird"]["lines"][0]["compared"],
        json!([]),
        "no step"
    );
    assert_eq!(
        list["items"][0]["theirs"]["nothing"], "not_read",
        "nothing read of theirs"
    );
}

/// A pack's kind comes from the comparison Decide made, not from judging each held
/// file again: a 1080p file the Profile reads as Level 1 today still reads Higher level
/// when the step held it at Level 2.
#[tokio::test]
async fn one_jobs_pack_rows_read_one_kind_that_agrees_with_its_comparison() {
    let world = World::new(true).await;
    let (show, parts) = world.show("Harbor Lights", 60, 3).await;
    // The 1080p files read Level 1 today, the 720p one below it.
    world.file(&parts[0], Resolution::P1080, 8, 10.0).await;
    world.file(&parts[1], Resolution::P720, 2, 10.0).await;
    world.file(&parts[2], Resolution::P1080, 8, 10.0).await;
    let side = |level: usize, resolution: &str| {
        json!({"level": level, "resolution": resolution, "source": "web_dl", "hdr": "sdr",
            "bytes_per_hour": 2 * GB, "language": "original"})
    };
    let compared = json!([{"reason": "level_up", "better": true, "decided": "level",
        "held": side(2, "1080p"), "release": side(1, "2160p"), "target": null,
        "parts": "S02E01–E03"}]);
    let release = "Harbor.Lights.S02.2160p.WEB-DL-GRP";
    let job = world
        .choose_sized(1.0, &show, &parts, release, Some(30 * GB))
        .await;
    world.decided((&job, &show), release, 1, compared).await;

    let since = date::timestamp(world.ago(24.0));
    let list = world.list(json!({"since": since})).await;
    let rows: Vec<(&Value, Vec<&Value>)> = (list["items"].as_array().unwrap().iter())
        .map(|row| {
            let lines = row["bowerbird"]["lines"].as_array().unwrap();
            (
                &row["parts"],
                lines.iter().map(|line| &line["kind"]).collect(),
            )
        })
        .collect();
    assert_eq!(
        rows,
        [(&json!("S02E01–E03"), vec![&json!("higher_level")])],
        "{list}"
    );
}

/// A held file no comparison covers reads no kind, never Missing.
#[tokio::test]
async fn a_held_file_with_no_comparison_reads_no_kind() {
    let world = World::new(true).await;
    let (film, part) = world.film("Quiet Shore", 61).await;
    world.file(&part, Resolution::P1080, 8, 2.0).await;
    let release = "Quiet.Shore.2024.2160p.WEB-DL-GRP";
    let job = world
        .choose_sized(1.0, &film, &[part], release, Some(20 * GB))
        .await;
    world.decided((&job, &film), release, 1, json!([])).await;
    let list = world
        .list(json!({"since": date::timestamp(world.ago(24.0))}))
        .await;
    let line = &list["items"][0]["bowerbird"]["lines"][0];
    assert!(line["kind"].is_null(), "{list}");
}

/// Each row's name and Bowerbird's verdict on their Release.
fn verdicts(list: &Value) -> Vec<(String, Value)> {
    let items = list["items"].as_array().unwrap().iter();
    items
        .map(|row| {
            let name = row["name"].as_str().unwrap_or("-").to_owned();
            let mut verdict = row["bowerbird"]["nothing"]["verdict"].clone();
            // Read on its own: `comparison`.
            if let Some(verdict) = verdict.as_object_mut() {
                verdict.remove("compared");
            }
            (name, verdict)
        })
        .collect()
}

/// A Not seen grab carries Bowerbird's verdict on their Release, judged with the
/// Title's aliases and Tags and the file held at their grab, and each verdict is counted.
#[tokio::test]
async fn a_not_seen_grab_carries_bowerbirds_verdict() {
    let mut world = World::new(true).await;
    // A two-hour film: 10 GB is 5 GB/h.
    world.bytes = Some(10 * GB);
    world.film("Kite Field", 31).await;
    world
        .grab(9.0, film(31), "Kite.Field.2024.1080p.WEB-DL.x264-GRP")
        .await;
    let (title, _) = world.film("Paper Moon", 32).await;
    let id = title.id.clone();
    world
        .with(move |c| {
            c.execute(
                "UPDATE title SET body = json_set(body, '$.aliases', json('[\"Lune de Papier\"]'))
                 WHERE id = ?1",
                [&id],
            )
            .unwrap();
        })
        .await;
    world
        .grab(8.0, film(32), "Lune.de.Papier.2024.1080p.WEB-DL.x264-GRP")
        .await;
    let (title, _) = world.film("Night Garden", 33).await;
    let id = title.id.clone();
    world
        .with(move |c| {
            let tag = bowerbird_core::Tag::new("korean").unwrap();
            bowerbird_wants::tag::set(c, &id, &tag, bowerbird_core::TagOrigin::Added).unwrap();
        })
        .await;
    world
        .grab(
            7.0,
            film(33),
            "Night.Garden.2024.KOREAN.1080p.WEB-DL.x264-GRP",
        )
        .await;
    world.film("Salt Road", 34).await;
    world
        .grab(6.0, film(34), "Salt.Road.2024.1080p.HC.WEB-DL.x264-GRP")
        .await;
    world.film("Iron Bridge", 35).await;
    world
        .grab(5.0, film(35), "Copper.Bridge.2024.1080p.WEB-DL.x264-GRP")
        .await;
    // 7 GB/h held, off target, so wanted better; 8 GB/h is farther off.
    let (_, part) = world.film("Long Shore", 36).await;
    world.file(&part, Resolution::P1080, 14, 10.0).await;
    world.bytes = Some(16 * GB);
    world
        .grab(4.0, film(36), "Long.Shore.2024.1080p.WEB-DL.x264-GRP")
        .await;
    // Taken over a held 1080p file too large for any Level.
    let (_, part) = world.film("Wide Shore", 37).await;
    world.file(&part, Resolution::P1080, 26, 10.0).await;
    world.bytes = Some(10 * GB);
    world
        .grab(3.0, film(37), "Wide.Shore.2024.1080p.WEB-DL.x264-GRP")
        .await;
    world.bytes = Some(30 * GB);
    world.film("High Tide", 38).await;
    world
        .grab(2.0, film(38), "High.Tide.2024.2160p.WEB-DL.x265-GRP")
        .await;
    world.bytes = Some(2 * GB);
    world.show("Quiet Harbour", 39, 2).await;
    world
        .grab(
            1.0,
            episode(39, 2),
            "Quiet.Harbour.S02E05.1080p.WEB-DL.x264-GRP",
        )
        .await;

    world.all_searched().await;
    let list = world.list(json!({})).await;

    let takes = json!({"verdict": "takes", "level": "Level 1, 1080p"});
    let turned_down = |by: &str, level: Value, reason: &str| json!({"verdict": "turned_down", "by": by, "level": level, "reason": reason});
    let level_1 = json!("Level 1, 1080p");
    assert_eq!(
        verdicts(&list),
        [
            (
                "Quiet Harbour".to_owned(),
                json!({"verdict": "other_part", "named": "S02E05"})
            ),
            (
                "High Tide".to_owned(),
                turned_down(
                    "level",
                    Value::Null,
                    "meets no level: WEB-DL 2160p, HEVC, 30GB, no level for 2160p"
                )
            ),
            ("Wide Shore".to_owned(), takes.clone()),
            (
                "Long Shore".to_owned(),
                turned_down("upgrade", level_1.clone(), "score_short · 675 → 560")
            ),
            (
                "Iron Bridge".to_owned(),
                json!({"verdict": "other_title",
                    "reason": "names \"Copper Bridge\", not \"Iron Bridge\""})
            ),
            (
                "Salt Road".to_owned(),
                turned_down(
                    "reject_hardcoded_subs",
                    level_1.clone(),
                    "turned down: hardcoded subtitles"
                )
            ),
            ("Night Garden".to_owned(), takes.clone()),
            ("Paper Moon".to_owned(), takes.clone()),
            ("Kite Field".to_owned(), takes),
        ],
        "{list}"
    );
    // The held file against their Release, the score deciding.
    let long_shore = (list["items"].as_array().unwrap().iter())
        .find(|row| row["name"] == "Long Shore")
        .unwrap();
    let compared = &long_shore["bowerbird"]["nothing"]["verdict"]["compared"];
    assert_eq!(compared["reason"], "score_short", "{compared}");
    assert_eq!(compared["decided"], "score", "{compared}");
    assert_eq!(
        (
            &compared["held"]["score"]["total"],
            &compared["release"]["score"]["total"]
        ),
        (&json!(675), &json!(560)),
        "{compared}"
    );
    assert_eq!(compared["held"]["target"]["rate"], "3.3GB/h", "{compared}");
    assert_eq!(long_shore["your_file"]["level"], 1, "{long_shore}");
}

/// The id of a `prefix` made at `seconds`, as `generate` would have made it.
fn id_made_at(prefix: &str, seconds: i64) -> String {
    const ALPHABET: &[u8] = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz";
    let mut millis = u64::try_from(seconds * 1000).unwrap();
    let mut time = [b'0'; 8];
    for digit in time.iter_mut().rev() {
        *digit = ALPHABET[usize::try_from(millis % 62).unwrap()];
        millis /= 62;
    }
    format!(
        "{prefix}_{}000000000",
        String::from_utf8(time.to_vec()).unwrap()
    )
}

/// An episode Bowerbird listed only after their grab, of a Title it had then, reads
/// Not listed, not Not seen. A Title made after their grab is judged instead.
#[tokio::test]
async fn an_episode_listed_after_their_grab_reads_not_listed() {
    let world = World::new(true).await;
    let (_, parts) = world.show("Silver Reach", 41, 2).await;
    // Listed an hour after a grab half an hour from now.
    let part_id = parts[1].id.clone();
    let later = id_made_at("part", world.now + 2 * HOUR);
    world
        .with(move |c| {
            c.execute(
                "UPDATE part SET id = ?2, body = json_set(body, '$.id', ?2) WHERE id = ?1",
                (&part_id, &later),
            )
            .unwrap();
        })
        .await;
    world
        .grab(-1.0, episode(41, 2), "Silver.Reach.S02E02.1080p-GRP")
        .await;
    // Listed with its Title, both after the grab.
    world.show("Copper Reach", 42, 1).await;
    world
        .grab(1.0, episode(42, 1), "Copper.Reach.S02E01.1080p-GRP")
        .await;

    let list = world.list(json!({"outcome": "differed"})).await;

    assert_eq!(causes(&list), ["not_listed", "not_seen"], "{list}");
}

/// A read back makes thousands of rows; each page judges its Not seen rows, and the
/// pages hold each row once.
#[tokio::test]
async fn compare_list_pages_through_thousands_of_judged_rows() {
    const ROWS: u32 = 2000;
    const PAGE: u32 = 500;
    let mut world = World::new(true).await;
    world.bytes = Some(2 * GB);
    world.show("Long Harbour", 51, ROWS).await;
    let now = world.now;
    world
        .with(move |c| {
            let mut insert = c
                .prepare("INSERT INTO compare_record (source, id, body) VALUES ('sonarr', ?1, ?2)")
                .unwrap();
            for number in 1..=ROWS {
                let record = CompareRecord {
                    kind: RecordKind::Grabbed,
                    at: now - i64::from(number) * 60,
                    // A group each, so no two episodes fold.
                    release_name: format!("Long.Harbour.S02E{number:02}.1080p.WEB-DL-G{number}"),
                    quality: None,
                    bytes: Some(2 * GB),
                    part: episode(51, number),
                    indexer: None,
                    guid: None,
                    info_url: None,
                    download_id: None,
                    grabbed_from: None,
                    score: None,
                };
                let body = serde_json::to_string(&record).unwrap();
                insert.execute((number, body)).unwrap();
            }
        })
        .await;

    let mut names = std::collections::HashSet::new();
    for page in 0..ROWS / PAGE {
        let list = world
            .list(json!({"outcome": "differed", "offset": page * PAGE, "limit": PAGE}))
            .await;
        assert_eq!(list["total"], ROWS);
        for (name, verdict) in verdicts(&list) {
            assert_eq!(verdict["verdict"], "takes", "{name}");
        }
        for row in list["items"].as_array().unwrap() {
            assert!(names.insert(row["parts"].as_str().unwrap().to_owned()));
        }
    }
    assert_eq!(names.len(), ROWS as usize);
}

impl World {
    /// One file of `gb` holding every Part of `parts`, `hours` ago; its container gives two
    /// hours.
    async fn shared_file(&self, parts: &[Part], gb: u64, hours: f64) {
        let at = date::timestamp(self.ago(hours));
        let parts: Vec<_> = parts.iter().map(|part| part.id.clone()).collect();
        self.with(move |c| {
            for part_id in &parts {
                held(c, part_id);
                let file = NewMediaFile {
                    quality: Quality {
                        resolution: Some(Resolution::P1080),
                        ..Quality::default()
                    },
                    header: Header {
                        running_seconds: Some(7200),
                        ..Header::default()
                    },
                    ..NewMediaFile::new(
                        part_id.clone(),
                        MediaPathId::new("shows"),
                        LibraryPath::new("Show/S02E01-E02.mkv"),
                        gb * GB,
                    )
                };
                let id = media_file::record(c, &file).unwrap();
                c.execute(
                    "UPDATE media_file SET body = json_set(body, '$.added_at', ?2) WHERE id = ?1",
                    (&id, &at),
                )
                .unwrap();
            }
        })
        .await;
    }
}

/// A held two-episode file is measured as Decide measures it: its bytes split across
/// its episodes, over its container's running time. 4 GB over two hours is 2 GB/h held, off
/// the 3.3 GB/h target; their 1.5 GB episode is 2 GB/h too, no nearer, so not better. Measured
/// whole over one listed episode, the file would read 5.4 GB/h and theirs Takes.
#[tokio::test]
async fn a_held_two_episode_file_is_measured_as_decide_measures_it() {
    let mut world = World::new(true).await;
    let (_, parts) = world.show("Twin Harbour", 61, 2).await;
    world.shared_file(&parts, 4, 10.0).await;
    world.bytes = Some(1_500_000_000);
    world
        .grab(
            1.0,
            episode(61, 1),
            "Twin.Harbour.S02E01.1080p.WEB-DL.x264-GRP",
        )
        .await;

    world.all_searched().await;
    let list = world.list(json!({})).await;

    let verdict = &list["items"][0]["bowerbird"]["nothing"]["verdict"];
    assert_eq!(verdict["verdict"], "turned_down", "{list}");
    assert_eq!(verdict["by"], "upgrade", "{list}");
    assert_eq!(
        verdict["compared"]["held"]["bytes_per_hour"],
        2 * GB,
        "{list}"
    );
}

/// A season pack grabbed over two episodes, each with its own held file, folds into
/// one row judged for both: the files differ, the grab does not.
#[tokio::test]
async fn a_pack_grabbed_over_two_held_episodes_reads_one_judged_row() {
    let mut world = World::new(true).await;
    let (_, parts) = world.show("Grey Harbour", 62, 2).await;
    // 1 and 2 GB over two hours each: far under the 3.3 GB/h target, so each is wanted better.
    world.file(&parts[0], Resolution::P1080, 1, 10.0).await;
    world.file(&parts[1], Resolution::P1080, 2, 10.0).await;
    world.bytes = Some(4 * GB);
    for number in 1..=2 {
        world
            .grab(
                1.0,
                episode(62, number),
                "Grey.Harbour.S02.1080p.WEB-DL.x264-GRP",
            )
            .await;
    }

    world.all_searched().await;
    let list = world.list(json!({"outcome": "differed"})).await;

    let items = list["items"].as_array().unwrap();
    assert_eq!(items.len(), 1, "{list}");
    assert_eq!(items[0]["parts"], "S02E01–E02", "{list}");
    assert_eq!(
        items[0]["bowerbird"]["nothing"]["verdict"]["verdict"], "takes",
        "{list}"
    );
}

/// A Not seen row whose Title's Profile is gone carries no verdict.
#[tokio::test]
async fn a_not_seen_row_with_no_profile_has_a_null_verdict() {
    let world = World::new(true).await;
    let (title, _) = world.film("Bare Field", 63).await;
    let id = title.id.clone();
    world
        .with(move |c| {
            c.execute(
                "UPDATE title SET body = json_set(body, '$.profile_id', 'gone') WHERE id = ?1",
                [&id],
            )
            .unwrap();
        })
        .await;
    world
        .grab(1.0, film(63), "Bare.Field.2024.1080p.WEB-DL.x264-GRP")
        .await;

    let list = world.list(json!({"outcome": "differed"})).await;

    assert_eq!(
        list["items"][0]["bowerbird"]["nothing"],
        json!({"cause": "not_seen", "verdict": null, "failed": []}),
        "{list}"
    );
}

/// A season pack grabbed with no size is measured by the files it imported, summed
/// over its episodes: 2 GB an episode fits Level 1, so it Takes.
#[tokio::test]
async fn a_pack_grab_of_unknown_size_is_measured_by_the_files_it_imported() {
    let mut world = World::new(true).await;
    world.show("Slate Harbour", 64, 6).await;
    world.download_id = Some("DOWNLOAD0001");
    for number in 1..=6 {
        world
            .grab(
                3.0,
                episode(64, number),
                "Slate.Harbour.S02.1080p.WEB-DL.x264-GRP",
            )
            .await;
    }
    world.bytes = Some(2 * GB);
    for number in 1..=6 {
        world
            .theirs(
                ImportSource::Sonarr,
                2.0,
                RecordKind::Imported,
                episode(64, number),
                "Slate.Harbour.S02.1080p.WEB-DL.x264-GRP",
                None,
            )
            .await;
    }

    let list = world.list(json!({"outcome": "differed"})).await;

    let items = list["items"].as_array().unwrap();
    assert_eq!(items.len(), 1, "{list}");
    assert_eq!(
        items[0]["bowerbird"]["nothing"]["verdict"],
        json!({"verdict": "takes", "level": "Level 1, 1080p, on target"}),
        "{list}"
    );
}

/// A grab with no size and no import reads Size unknown, not turned down by Level.
#[tokio::test]
async fn a_grab_of_unknown_size_with_no_import_reads_size_unknown() {
    let world = World::new(true).await;
    world.film("Dust Field", 65).await;
    world
        .grab(1.0, film(65), "Dust.Field.2024.1080p.WEB-DL.x264-GRP")
        .await;

    let list = world.list(json!({"outcome": "differed"})).await;

    assert_eq!(
        list["items"][0]["bowerbird"]["nothing"]["verdict"],
        json!({"verdict": "size_unknown"}),
        "{list}"
    );
}

/// Two wanted films share a name and differ by year. Their grab naming no year could
/// be either, so it is turned down as a search would; one naming its year Takes.
#[tokio::test]
async fn a_not_seen_grab_naming_no_year_is_turned_down_for_two_same_named_films() {
    let mut world = World::new(true).await;
    world.bytes = Some(10 * GB);
    world.film("Ember Coast", 71).await;
    let (title, _) = world.film("Ember Coast", 72).await;
    let id = title.id.clone();
    world
        .with(move |c| {
            c.execute(
                "UPDATE title SET body = json_set(body, '$.year', 1998) WHERE id = ?1",
                [&id],
            )
            .unwrap();
        })
        .await;
    world
        .grab(1.0, film(71), "Ember.Coast.1080p.WEB-DL.x264-GRP")
        .await;
    world
        .grab(2.0, film(72), "Ember.Coast.1998.1080p.WEB-DL.x264-GRP")
        .await;

    let list = world.list(json!({"outcome": "differed"})).await;

    let years: Vec<_> = (list["items"].as_array().unwrap().iter())
        .map(|row| {
            (
                row["year"].clone(),
                row["bowerbird"]["nothing"]["verdict"].clone(),
            )
        })
        .collect();
    assert_eq!(
        years,
        [
            (
                json!(2024),
                json!({"verdict": "turned_down", "by": "same_named", "level": "Level 1, 1080p",
                    "reason": "turned down: fits 2 films of this name"})
            ),
            (
                json!(1998),
                json!({"verdict": "takes", "level": "Level 1, 1080p"})
            ),
        ],
        "{list}"
    );
}

/// A Feed reject under a foreign title carries its Tracker's ids, so a re-judging
/// reads the Title match as the search did. The foreign title holds the Title's name, as an
/// agreeing id needs.
#[tokio::test]
async fn a_feed_reject_under_a_foreign_title_is_judged_by_its_tracker_ids() {
    let world = World::new(true).await;
    let ids = |tmdb_id| ExternalIds {
        tmdb_id: Some(tmdb_id),
        ..ExternalIds::default()
    };
    let name = "Hosszu.Dagaly.Long.Tide.2024.1080p.WEB-DL-GRP";
    let (same, _) = world.film("Long Tide", 20).await;
    world
        .kept_reject(
            20.0,
            &same,
            name,
            "https://tracker.example/t/20",
            FeedReject::of,
            (None, ids(20)),
        )
        .await;
    world.grab(3.0, film(20), name).await;
    let (other, _) = world.film("Brass Avenue", 21).await;
    world
        .kept_reject(
            20.0,
            &other,
            name,
            "https://tracker.example/t/21",
            FeedReject::of,
            (None, ids(99)),
        )
        .await;
    world.grab(2.0, film(21), name).await;
    let (bare, _) = world.film("Iron Lake", 22).await;
    world
        .feed_reject(20.0, &bare, name, "https://tracker.example/t/22")
        .await;
    world.grab(1.0, film(22), name).await;

    let list = world.list(json!({"outcome": "differed"})).await;

    let reasons: Vec<(&Value, &Value)> = (list["items"].as_array().unwrap().iter())
        .map(|row| (&row["name"], &row["bowerbird"]["nothing"]["reason"]))
        .collect();
    let reason_of = |name: &str| {
        reasons
            .iter()
            .find(|(row, _)| **row == name)
            .map(|(_, reason)| (*reason).clone())
            .unwrap()
    };
    assert!(reason_of("Long Tide").is_null(), "{list}");
    assert_eq!(
        reason_of("Brass Avenue"),
        json!("turned down: tmdb id 99, not 21"),
        "{list}"
    );
    assert_eq!(
        reason_of("Iron Lake"),
        json!("turned down: names \"Hosszu Dagaly Long Tide\", not \"Iron Lake\""),
        "{list}"
    );
}

/// Where Bowerbird kept the files held, they stand for its side: a pack's row by the mean of its
/// episodes' files, and by none when one episode held nothing.
#[tokio::test]
async fn a_side_that_chose_nothing_stands_as_the_files_held() {
    let world = World::new(true).await;
    let held = |number: u32, score: i64| {
        json!({"reason": "score_short", "better": false, "decided": "score",
            "held": facts(1, score, json!([{"point": "on_target", "points": score}])),
            "release": facts(1, 1250, json!([])), "parts": format!("S02E0{number}")})
    };
    for (id, (case, files, score, outcome)) in (30..).zip([
        ("one file", vec![held(1, 1449)], json!(1449), "matched"),
        (
            "one far better file",
            vec![held(1, 1450)],
            json!(1450),
            "differed",
        ),
        (
            "two files near by their mean",
            vec![held(1, 950), held(2, 1350)],
            json!(1150),
            "matched",
        ),
        (
            "one of two held",
            vec![held(1, 1250), Value::Null],
            Value::Null,
            "differed",
        ),
    ]) {
        let count = u32::try_from(files.len()).unwrap();
        let (_, parts) = world.show("Long Tide", id, count).await;
        let theirs = format!("Long.Tide.S02.1080p-T{id}");
        let compared: Vec<_> = files.into_iter().filter(|file| !file.is_null()).collect();
        let job = world
            .judged(&parts[0], &theirs, "rejected", Judged::ENDED)
            .await;
        let detail = json!({"ruled_out": "not_upgrade", "compared": compared,
            "facts": facts(1, 1250, json!([]))});
        world
            .step(&job, judged_step(&theirs, "rejected", detail))
            .await;
        for (part, number) in parts.iter().zip(1..) {
            let (job, part_id) = (job.clone(), part.id.clone());
            world
                .with(move |c| {
                    c.execute(
                        "INSERT OR IGNORE INTO job_part (job_id, part_id) VALUES (?1, ?2)",
                        (&job, &part_id),
                    )
                    .unwrap();
                })
                .await;
            world.grab(2.0, episode(id, number), &theirs).await;
        }

        let list = world.list(json!({})).await;
        let rows: Vec<&Value> = (list["items"].as_array().unwrap().iter())
            .filter(|row| row["ids"]["tvdb_id"] == id)
            .collect();
        assert_eq!(rows.len(), 1, "{case}: {list}");
        assert_eq!(rows[0]["outcome"], outcome, "{case}: {}", rows[0]);
        assert_eq!(
            rows[0]["your_file"]["score"]["total"], score,
            "{case}: {}",
            rows[0]
        );
        assert_eq!(
            rows[0]["bowerbird"]["nothing"]["cause"], "same_as_their_file",
            "{case}"
        );
    }
}

/// A held file that runs 20 of 120 minutes is named on the row, marked Incomplete
/// with its Level, and their Release is held against it as `held_incomplete`. A choice
/// whose comparison is `held_incomplete` fills the film: it reads Missing.
#[tokio::test]
async fn an_incomplete_held_file_reads_incomplete_and_a_choice_over_it_reads_missing() {
    let mut world = World::new(true).await;
    world.bytes = Some(4 * GB);
    let (_, part) = world.film("Harbor of Glass", 64).await;
    world.file(&part, Resolution::P1080, 2, 10.0).await;
    let part_id = part.id.clone();
    world
        .with(move |c| {
            c.execute(
                "UPDATE part SET body = json_set(body, '$.running_minutes', 120) WHERE id = ?1",
                [&part_id],
            )
            .unwrap();
            c.execute(
                "UPDATE media_file SET body = json_set(body, '$.running_seconds', 1200)
                 WHERE part_id = ?1",
                [&part_id],
            )
            .unwrap();
        })
        .await;
    world
        .grab(1.0, film(64), "Harbor.of.Glass.2024.1080p.WEB-DL.x264-GRP")
        .await;
    let (chosen, part) = world.film("Attack of the Clones", 65).await;
    world.file(&part, Resolution::P2160, 8, 10.0).await;
    let side = |level: usize, incomplete: bool| {
        json!({"level": level, "resolution": "2160p", "source": "web_dl", "hdr": "sdr",
            "bytes_per_hour": 4 * GB, "language": "original", "incomplete": incomplete})
    };
    let compared = json!([{"reason": "held_incomplete", "better": true, "decided": "level",
        "held": side(1, true), "release": side(1, false), "target": null}]);
    let release = "Attack.of.the.Clones.2024.2160p.WEB-DL-GRP";
    let job = world
        .choose_sized(1.0, &chosen, &[part], release, Some(20 * GB))
        .await;
    world.decided((&job, &chosen), release, 1, compared).await;

    world.all_searched().await;
    let list = world
        .list(json!({"since": date::timestamp(world.ago(24.0))}))
        .await;
    let row = |name: &str| {
        (list["items"].as_array().unwrap().iter())
            .find(|row| row["name"] == name)
            .unwrap_or_else(|| panic!("no {name}: {list}"))
    };
    let harbor = row("Harbor of Glass");
    let held = &harbor["bowerbird"];
    assert_eq!(
        (
            &harbor["your_file"]["incomplete"],
            &harbor["your_file"]["level"]
        ),
        (&json!(true), &json!(1)),
        "{held}"
    );
    let verdict = &held["nothing"]["verdict"];
    assert_eq!(
        (
            &verdict["compared"]["reason"],
            &verdict["compared"]["held"]["incomplete"]
        ),
        (&json!("held_incomplete"), &json!(true)),
        "{held}"
    );
    let line = &row("Attack of the Clones")["bowerbird"]["lines"][0];
    assert_eq!(line["kind"], "missing", "{line}");
    assert_eq!(line["compared"][0]["held"]["incomplete"], true, "{line}");
}

/// The count is the header badge's, without dismissed Warnings.
#[tokio::test]
async fn warnings_count_those_not_dismissed() {
    let world = World::new(false).await;
    world
        .with(|c| {
            let bus = EventBus::default();
            for source in [
                MetadataSourceName::Tmdb,
                MetadataSourceName::Relay,
                MetadataSourceName::Tvdb,
            ] {
                let (reason, message) = ("down".to_owned(), "down".to_owned());
                bowerbird_wants::warning::source_unavailable(c, &bus, source, reason, message)
                    .unwrap();
            }
            let first = bowerbird_wants::warning::list(c).unwrap().remove(0);
            bowerbird_wants::warning::dismiss(c, &bus, Some(&first.id), false, "test").unwrap();
        })
        .await;
    let list = world.list(json!({})).await;
    assert_eq!(list["warnings"], 2, "{list}");
}

/// A grab from before its app is compared is no row and no count. Bowerbird's choice for that
/// film is a row, whether or not `since` reaches back to the grab. An app not compared yet has no
/// row at all, and the other app's rows stay.
#[tokio::test]
async fn only_grabs_from_when_their_app_is_compared_are_rows() {
    let world = World::new(true).await;
    world.compared_from("radarr", 2.0).await;
    world.grab(3.0, film(1), "Long.Tide.2024.1080p-GRP").await;
    let (chosen, part) = world.film("Copper Fields", 2).await;
    world
        .grab(72.0, film(2), "Copper.Fields.2024.1080p-GRP")
        .await;
    world
        .choose(1.0, &chosen, &[part], "Copper.Fields.2024.1080p-GRP")
        .await;
    // Grabbed before and after: only the later grab is on the row.
    world.film("Amber Coast", 3).await;
    world.grab(3.0, film(3), "Amber.Coast.2024.720p-GRP").await;
    world.grab(1.5, film(3), "Amber.Coast.2024.1080p-GRP").await;
    let (show, parts) = world.show("Quiet Harbor", 70, 2).await;
    world
        .choose(1.0, &show, &parts[..1], "Quiet.Harbor.S02E01.1080p-GRP")
        .await;
    world
        .choose(0.25, &show, &parts[1..], "Quiet.Harbor.S02E02.1080p-GRP")
        .await;
    world
        .grab(0.5, episode(70, 1), "Quiet.Harbor.S02E01.1080p-GRP")
        .await;

    let list = world.list(json!({})).await;
    assert_eq!(
        words(&list),
        [
            ("Quiet Harbor".into(), "their_nothing".into()),
            ("Quiet Harbor".into(), "matched".into()),
            ("Copper Fields".into(), "their_nothing".into()),
            ("Amber Coast".into(), "bowerbird_nothing".into()),
        ],
        "{list}"
    );
    assert_eq!(
        list["counts"],
        json!({"matched": 0, "differed": 3}),
        "the show has a differed row"
    );
    for (row, count) in [(2, 0), (3, 1)] {
        let lines = list["items"][row]["theirs"]["lines"].as_array().unwrap();
        assert_eq!(lines.len(), count, "{list}");
    }
    let short = world
        .list(json!({"since": date::timestamp(world.ago(24.0))}))
        .await;
    assert_eq!(words(&short), words(&list), "{short}");

    world
        .with(|c| {
            c.execute("DELETE FROM compare_from WHERE source = 'sonarr'", [])
                .unwrap();
        })
        .await;
    let list = world.list(json!({})).await;
    assert_eq!(
        words(&list),
        [
            ("Copper Fields".into(), "their_nothing".into()),
            ("Amber Coast".into(), "bowerbird_nothing".into()),
        ],
        "{list}"
    );
}

/// A grab is no row while the first search of its own film or episode waits or runs, and is one
/// once that ended. One with no such search is a row at once: an episode beside those searched
/// for, or a film searched before that a new Tracker is asked for.
#[tokio::test]
async fn a_grab_is_a_row_once_its_own_first_search_has_run() {
    let world = World::new(true).await;
    let (film_waiting, film_part) = world.film("Long Tide", 1).await;
    let (searched, searched_part) = world.film("Copper Fields", 2).await;
    let (show, parts) = world.show("Quiet Harbor", 70, 2).await;
    world.grab(1.0, film(1), "Long.Tide.2024.1080p-GRP").await;
    world
        .grab(2.0, film(2), "Copper.Fields.2024.1080p-GRP")
        .await;
    for (hours, number) in [(3.0, 1), (4.0, 2)] {
        let release = format!("Quiet.Harbor.S02E0{number}.1080p-GRP");
        world.grab(hours, episode(70, number), &release).await;
    }
    let ids = searched.ids.clone();
    let (title_id, part_id) = (searched.id.clone(), searched_part.id.clone());
    world
        .with(move |c| {
            let body = json!({
                "part_ids": [part_id], "ids": ids, "answered": ["tracker"], "releases": [],
            });
            c.execute(
                "INSERT INTO last_search_result (title_id, asked_for, searched_at, body)
                 VALUES (?1, ?2, 1, ?3)",
                (&title_id, &part_id, body.to_string()),
            )
            .unwrap();
        })
        .await;
    let tasks = [
        ("task_0VdydslcM5axCbP2E", &film_waiting, &film_part),
        ("task_0VdydslcM5axCbP2F", &searched, &searched_part),
        ("task_0VdydslcM5axCbP2G", &show, &parts[0]),
    ];
    for (id, title, part) in tasks {
        let body = json!({
            "id": id, "state": "queued", "by": "bowerbird", "queued_at": "2026-12-16T14:49:28Z",
            "change": {"kind": "title.search_missing", "title_id": title.id},
            "owed": [{"part_ids": [part.id], "trackers": ["tracker"], "since": 2}],
        });
        world
            .with(move |c| {
                c.execute(
                    "INSERT INTO task (id, run, body) VALUES (?1, 'run', ?2)",
                    (id, body.to_string()),
                )
                .unwrap();
            })
            .await;
    }

    // Each state of the Tasks, and the hours ago of the grabs then listed.
    for (state, rows, titles) in [
        ("queued", vec![2.0, 4.0], 2),
        ("running", vec![2.0, 4.0], 2),
        ("done", vec![1.0, 2.0, 3.0, 4.0], 3),
    ] {
        world
            .with(move |c| {
                c.execute(
                    "UPDATE task SET body = json_set(body, '$.state', ?1)",
                    [state],
                )
                .unwrap();
            })
            .await;
        let list = world.list(json!({})).await;
        let listed: Vec<&str> = (list["items"].as_array().unwrap().iter())
            .map(|row| row["theirs"]["lines"][0]["at"].as_str().unwrap())
            .collect();
        let expected: Vec<String> = (rows.iter())
            .map(|hours| date::timestamp(world.ago(*hours)))
            .collect();
        assert_eq!(listed, expected, "{state}: {list}");
        assert_eq!(list["counts"]["differed"], titles, "{state}");
    }
}

/// Bowerbird took in a film they do not monitor with the file they had just grabbed. It never
/// turned that Release away. A film it holds another file of reads as before.
#[tokio::test]
async fn a_film_that_came_with_the_grabbed_file_never_reads_not_wanted() {
    let mut world = World::new(true).await;
    world.download_id = Some("DOWNLOAD1");
    for (name, id, gb) in [("Glass Orchard", 1, 6), ("Iron Lake", 2, 4)] {
        let (title, part) = world.film(name, id).await;
        let release = format!("{}.2024.1080p-GRP", name.replace(' ', "."));
        world.bytes = None;
        #[allow(clippy::cast_precision_loss, reason = "two small ids")]
        let hours = 2.0 + id as f64;
        world.grab(hours, film(id), &release).await;
        world.bytes = Some(6 * GB);
        world
            .theirs(
                ImportSource::Radarr,
                hours - 0.5,
                RecordKind::Imported,
                film(id),
                &release,
                None,
            )
            .await;
        world.file(&part, Resolution::P1080, gb, 0.5).await;
        world.with(move |c| cancel(c, &title)).await;
    }

    let list = world.list(json!({})).await;
    assert_eq!(causes(&list), ["not_seen", "not_wanted"], "{list}");
}

/// A pack stays one row over what tells its episodes apart and not the choice: each import is
/// named by its file, and a file held may meet Sonarr's cutoff or not. The row says what most of
/// its episodes have.
#[tokio::test]
async fn a_pack_is_one_row_over_its_imports_and_over_why_they_took_nothing() {
    let mut world = World::new(true).await;
    world.show("Slate Harbour", 64, 3).await;
    world.download_id = Some("DOWNLOAD0001");
    let pack = "Slate.Harbour.S02.1080p.WEB-DL-GRP";
    for number in 1..=3 {
        world.grab(3.0, episode(64, number), pack).await;
        let file = format!("Slate.Harbour.S02E0{number}.The.Tide.1080p.WEB-DL-GRP");
        let kind = RecordKind::Imported;
        world
            .theirs(
                ImportSource::Sonarr,
                2.0,
                kind,
                episode(64, number),
                &file,
                None,
            )
            .await;
    }
    let (show, parts) = world.show("Quiet Harbor", 65, 3).await;
    let ours = "Quiet.Harbor.S02.1080p.WEB-DL-GRP";
    world.choose(5.0, &show, &parts, ours).await;
    world
        .with(|c| {
            c.execute(
                "INSERT INTO compare_cutoff_read (source, read_at)
                 VALUES ('sonarr', '2026-12-01T00:00:00Z')",
                [],
            )
            .unwrap();
            for (number, met) in [(1, false), (2, true), (3, true)] {
                c.execute(
                    "INSERT INTO compare_cutoff (source, part, met) VALUES ('sonarr', ?1, ?2)",
                    (serde_json::to_string(&episode(65, number)).unwrap(), met),
                )
                .unwrap();
            }
        })
        .await;

    let list = world.list(json!({})).await;

    assert_eq!(list["total"], 2, "{list}");
    let (theirs, ours) = (&list["items"][0], &list["items"][1]);
    assert_eq!(theirs["parts"], "S02E01–E03", "{theirs}");
    for line in theirs["theirs"]["lines"].as_array().unwrap() {
        assert_eq!(line["release"], pack, "{theirs}");
    }
    assert_eq!(ours["parts"], "S02E01–E03", "{ours}");
    assert_eq!(ours["theirs"]["nothing"], "met", "{ours}");
}

/// A pack no Job kept a score of is measured over every episode it holds, each by its own
/// running time, though its row holds fewer: Decide measures it so.
#[tokio::test]
async fn a_pack_nothing_scored_is_measured_over_every_episode_it_holds() {
    let mut world = World::new(true).await;
    let (show, parts) = world.show("Iron Lake", 71, 4).await;
    world
        .with(move |c| {
            c.execute(
                "UPDATE part SET body = json_set(body, '$.running_minutes',
                     iif(json_extract(body, '$.number') = 1, 60, 20)) WHERE title_id = ?1",
                [&show.id],
            )
            .unwrap();
        })
        .await;
    let show = parts[0].title_id.clone();
    let show = world.with(move |c| want::title(c, &show).unwrap()).await;
    // 6 GB over two hours.
    world.bytes = Some(6 * GB);
    let pack = "Iron.Lake.S02.1080p.WEB-DL";
    world
        .choose_sized(
            3.0,
            &show,
            &parts[2..],
            &format!("{pack}-OURS"),
            Some(6 * GB),
        )
        .await;
    for number in 1..=4 {
        world
            .grab(2.0, episode(71, number), &format!("{pack}-THEM"))
            .await;
    }

    let list = world.list(json!({})).await;

    let rows = list["items"].as_array().unwrap();
    assert_eq!(rows.len(), 2, "{list}");
    for row in rows {
        assert_eq!(row["theirs"]["facts"]["bytes_per_hour"], 3 * GB, "{row}");
    }
    let ours = rows
        .iter()
        .find(|row| row["parts"] == "S02E03–E04")
        .unwrap();
    assert_eq!(
        ours["bowerbird"]["facts"]["bytes_per_hour"],
        3 * GB,
        "{ours}"
    );
}

/// A Shadow choice its Job still holds stands, however old: their grab of the same Release
/// matches it. One let go is no side.
#[tokio::test]
async fn a_choice_older_than_the_window_stands_while_its_job_holds_it() {
    let world = World::new(true).await;
    let nine_days = 9.0 * 24.0;
    let name = |id: u64| format!("Amber.Coast.{id}.2024.1080p.WEB-DL-GRP");
    for (id, state, outcome) in [
        (1, "running", "matched"),
        (2, "canceled", "bowerbird_nothing"),
    ] {
        let (title, part) = world.film("Amber Coast", id).await;
        let parts = [part];
        let job = world.choose(nine_days, &title, &parts, &name(id)).await;
        world.holds(&job, &title, &parts).await;
        world
            .with(move |c| {
                c.execute(
                    "UPDATE job SET body = json_set(body, '$.state', ?2,
                         '$.shadowed_at', '2026-12-01T00:00:00Z') WHERE id = ?1",
                    (&job, state),
                )
                .unwrap();
            })
            .await;
        // A standing choice alone is no row: neither side chose in the window.
        let before = world.list(json!({})).await;
        assert_eq!(before["total"], id - 1, "{state}: {before}");
        world.grab(2.0, film(id), &name(id)).await;
        let list = world.list(json!({})).await;
        let row = (list["items"].as_array().unwrap().iter())
            .find(|row| row["ids"]["tmdb_id"] == id)
            .unwrap();
        assert_eq!(word(row), outcome, "{state}: {row}");
    }
}

/// Each source writes one Release's dots, spaces and case its own way.
#[tokio::test]
async fn one_release_written_two_ways_is_one_release() {
    let world = World::new(true).await;
    let dots = "Countess.of.Static.2024.1080p.WEB-DL.DDP5.1.H.264-STAT";
    let spaces = "Countess of Static 2024 1080p WEB-DL DDP5 1 H 264-STAT";
    let (title, part) = world.film("Countess of Static", 1).await;
    world.choose(3.0, &title, &[part], dots).await;
    world.grab(2.0, film(1), spaces).await;
    let (_, part) = world.film("Countess of Static", 2).await;
    world.judged(&part, dots, "rejected", Judged::ENDED).await;
    world.grab(1.0, film(2), spaces).await;

    let list = world.list(json!({})).await;

    let (judged, chosen) = (&list["items"][0], &list["items"][1]);
    assert_eq!(chosen["outcome"], "matched", "{chosen}");
    let nothing = &judged["bowerbird"]["nothing"];
    assert_eq!(nothing["cause"], "ruled_out", "{judged}");
    assert_eq!(nothing["reason"], "too few seeders", "{judged}");
}

/// Compare's own search and a feed that found their Release no better than the file held ruled
/// nothing out.
#[tokio::test]
async fn a_release_no_better_than_the_file_held_is_not_ruled_out() {
    let mut world = World::new(true).await;
    world.bytes = Some(4 * GB);
    let name = |id: u64| format!("Amber.Coast.{id}.2024.1080p.WEB-DL-GRP");
    let words = ["Not better", "Same file", "Same file?"];
    for (id, words) in (1..).zip(words) {
        world.film("Amber Coast", id).await;
        world.grab(2.0, film(id), &name(id)).await;
        let search = bowerbird_compare::CompareSearch {
            at: world.ago(1.0),
            took: None,
            taken: None,
            seen: Some(true),
            their_ruled_out: Some(words.to_owned()),
            their_facts: None,
            terms: Vec::new(),
        };
        world.keep_search(ImportSource::Radarr, search).await;
    }
    let (title, part) = world.film("Paper Lanterns", 4).await;
    let lanterns = "Paper.Lanterns.2024.1080p.WEB-DL-GRP";
    world.file(&part, Resolution::P1080, 5, 10.0).await;
    world
        .feed_reject(3.0, &title, lanterns, "https://tracker.example/t/4")
        .await;
    world.grab(2.0, film(4), lanterns).await;

    let list = world.list(json!({})).await;

    assert_eq!(list["total"], 4, "{list}");
    for row in list["items"].as_array().unwrap() {
        let nothing = &row["bowerbird"]["nothing"];
        assert_eq!(nothing["cause"], "same_as_their_file", "{row}");
    }
}
