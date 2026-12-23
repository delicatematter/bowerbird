//! Which Release Decide takes, and why, asked of [`decide`] itself: one table per rule. The
//! whole-engine tests of a rule check only that a search, a Feed and the pages ask it.
#![allow(
    clippy::unwrap_used,
    reason = "test helpers, outside #[test] functions"
)]

use bowerbird_core::id::{ProfileId, ReleaseId, TitleId};
use bowerbird_core::plugin::ReleaseDates;
use bowerbird_core::{
    Access, DownloadLink, ExternalIds, LanguagePoints, Point, Profile, Scoring, Tag, Word,
};
use serde_json::{Value, json};

use super::*;

const GB: u64 = 1_000_000_000;
const TRACKER: &str = "tracker";

/// One Title, one Part of it wanted, and the settings it is judged by.
struct Ask {
    kind: Kind,
    name: &'static str,
    year: u16,
    minutes: u32,
    /// The Title's own languages, as its Tags name them.
    own: Vec<&'static str>,
    levels: Value,
    languages: Vec<LanguagePoints>,
    /// The points of each Tracker for a Title of this Kind.
    trackers: Vec<(&'static str, i64)>,
    /// The Part's file, as placed from this Release.
    held: Option<Release>,
}

/// The film Glass Orchard (2019), two hours, English.
fn film(levels: Value) -> Ask {
    Ask {
        kind: Kind::Film,
        name: "Glass Orchard",
        year: 2019,
        minutes: 120,
        own: vec!["english"],
        levels,
        languages: vec![Language::Original.into()],
        trackers: Vec::new(),
        held: None,
    }
}

fn from(tracker: &str, name: &str, bytes: u64) -> Release {
    let indexer_id = IndexerId::new(tracker);
    Release {
        id: ReleaseId::of(&indexer_id, name),
        indexer_id,
        name: name.into(),
        link: DownloadLink::marked("magnet:?", &Access::default()),
        bytes: Some(bytes),
        seeders: Some(50),
        peers: None,
        published_at: None,
        ids: ExternalIds::default(),
        info_url: None,
        info_hash: None,
        category_language: None,
        added_dub: None,
        category: None,
        site_id: None,
    }
}

fn gb(name: &str, gb: u64) -> Release {
    from(TRACKER, name, gb * GB)
}

impl Ask {
    fn holding(mut self, release: Release) -> Self {
        self.held = Some(release);
        self
    }

    fn in_languages(mut self, listed: &[(Language, i32)]) -> Self {
        self.languages = (listed.iter())
            .map(|&(language, points)| LanguagePoints::new(language, points))
            .collect();
        self
    }

    fn own(mut self, own: &[&'static str]) -> Self {
        self.own = own.to_vec();
        self
    }

    fn profile(&self) -> CompiledProfile {
        let profile: Profile =
            serde_json::from_value(json!({ "levels": self.levels.clone() })).unwrap();
        let compiled = CompiledProfile::new(&ProfileId::new("test"), &profile).unwrap();
        compiled.with_scoring(Scoring {
            films_upgrade_threshold: 100,
            shows_upgrade_threshold: 100,
            ..Scoring::default()
        })
    }

    fn held_file(&self, release: &Release) -> Held {
        let parsed = bowerbird_profiles::parser::for_kind(self.kind).parse_release(release);
        let bytes = release.bytes.unwrap();
        Held {
            quality: parsed.quality.with_size(Some(bytes)),
            measured: Measured {
                bytes: Some(bytes),
                running: Running::known(self.minutes),
                hdr_unread: false,
            },
            picked: false,
            stated: parsed.languages,
            several_tracks: parsed.several_tracks,
            indexer_id: Some(release.indexer_id.clone()),
            placed_from: None,
            bytes,
        }
    }

    /// What Decide makes of `releases`.
    fn of(&self, releases: Vec<Release>) -> Choice {
        let title = Title {
            id: TitleId::generate(),
            tags: self.own.iter().filter_map(|tag| Tag::new(tag)).collect(),
            ..Title::new(self.kind, self.name, Some(self.year))
        };
        let episode = (self.kind == Kind::Show).then_some(1);
        let part = Part {
            id: PartId::generate(),
            title_id: title.id.clone(),
            state: match self.held {
                Some(_) => PartState::Available,
                None => PartState::Searching,
            },
            season: episode,
            number: episode,
            name: None,
            release_dates: ReleaseDates::default(),
            absolute: None,
            tvdb_id: None,
        };
        let on_disk: HashMap<PartId, Held> = (self.held.iter())
            .map(|release| (part.id.clone(), self.held_file(release)))
            .collect();
        let order = TrackerOrder {
            points: (self.trackers.iter())
                .map(|&(id, points)| (IndexerId::new(id), points))
                .collect(),
        };
        let used: HashSet<IndexerId> = releases.iter().map(|r| r.indexer_id.clone()).collect();
        let wanted = Wanted {
            title: &title,
            languages: &Languages::new(&self.languages, &title),
            allow_unchecked_files: false,
            names: NameChecks::default(),
            job_parts: std::slice::from_ref(&part.id),
            pack_for: None,
            parts: std::slice::from_ref(&part),
            on_disk: &on_disk,
            incomplete: &HashMap::new(),
            sharing: &HashMap::new(),
            refused: &HashMap::new(),
            running: &HashMap::from([(part.id.clone(), self.minutes)]),
            holders: &HashMap::new(),
            uncounted: &HashSet::new(),
            left_out: &HashMap::new(),
            same_named: &[],
            file_lists: &FileLists::new(),
            orders: &Orders::default(),
        };
        let parser = bowerbird_profiles::parser::for_kind(self.kind);
        let (judged, best) = decide(parser, &self.profile(), &wanted, &order, &used, releases);
        Choice {
            best: best.map(|(index, _)| index),
            judged,
        }
    }

    /// `offered` of a Tracker: whether it replaces the held file.
    fn takes(&self, offered: Release) -> bool {
        self.of(vec![offered]).best.is_some()
    }
}

struct Choice {
    judged: Vec<Judged>,
    best: Option<usize>,
}

impl Choice {
    /// The Release taken, and the first rung it won on.
    fn taken(&self) -> Option<(&str, DecidedBy)> {
        let best = self.best?;
        let name = self.judged[best].release.name.as_str();
        Some((name, decided_by(&self.judged, best).0))
    }

    fn judged(&self, name: &str) -> &Judged {
        (self.judged.iter())
            .find(|judged| judged.release.name == name)
            .unwrap_or_else(|| panic!("{name} not judged"))
    }

    fn score(&self, name: &str) -> i64 {
        self.judged(name).score.total
    }

    fn points(&self, name: &str) -> Vec<Word<Point>> {
        let parts = &self.judged(name).score.parts;
        parts.iter().map(|part| part.point.clone()).collect()
    }

    /// Why the Release does or does not replace the held file.
    fn upgrade(&self, name: &str) -> (bool, Word<ComparisonReason>) {
        let compared = &self.judged(name).compared[0];
        (compared.better, compared.reason.clone())
    }

    /// The reason a Rule turned the Release down with.
    fn refused(&self, name: &str) -> &str {
        let judged = self.judged(name);
        assert_eq!(judged.outcome, StepOutcome::Rejected, "{name}");
        assert_eq!(judged.ruled_out, Some(RuledOut::Rules), "{name}");
        &judged.reason
    }
}

/// One 1080p Level, on target at 5 GB/h.
fn hd() -> Value {
    json!([{ "resolution": "1080p", "min": "1GB/h", "max": "10GB/h", "target": "5GB/h" }])
}

/// One 2160p Level, on target at 9 GB/h: 16.2 to 19.8 GB over two hours.
fn uhd(prefer_hdr: bool) -> Value {
    json!([{ "resolution": "2160p", "min": "4GB/h", "max": "45GB/h", "target": "9GB/h",
             "prefer_hdr": prefer_hdr }])
}

/// 2160p in any size, then 1080p.
fn two_levels() -> Value {
    json!([{ "resolution": "2160p" }, { "resolution": "1080p", "target": "4GB/h" }])
}

/// BEHAVIORS.md 4.3 (#2214, #2657): a broadcast capture scores 300 less, and nothing is
/// refused for its source.
#[test]
fn a_capture_scores_300_less_and_is_taken_when_it_is_best_or_alone() {
    let capture = "Glass.Orchard.2019.1080p.HDTV.x264-A";
    let web = "Glass.Orchard.2019.1080p.WEB-DL.x264-B";
    let near = "Glass.Orchard.2019.1080p.WEBRip.x264-C";
    let unknown = "Glass.Orchard.2019.1080p.x264-D";
    let ask = film(hd());

    let both = ask.of(vec![gb(capture, 10), gb(web, 16)]);
    assert_eq!((both.score(capture), both.score(web)), (800, 500));
    assert_eq!(both.taken(), Some((capture, DecidedBy::Score)));

    let three = ask.of(vec![gb(capture, 10), gb(web, 16), gb(near, 10)]);
    assert_eq!(
        three.taken(),
        Some((near, DecidedBy::Score)),
        "web on target"
    );

    let alone = ask.of(vec![gb(capture, 10)]);
    assert_eq!(alone.taken(), Some((capture, DecidedBy::Only)));

    let sourceless = ask.of(vec![gb(capture, 10), gb(unknown, 10)]);
    let expected = Some((unknown, DecidedBy::Score));
    assert_eq!(sourceless.taken(), expected, "no source read is no capture");

    // On target or not (#2756).
    let held = film(hd()).holding(gb(capture, 10)).of(vec![gb(web, 10)]);
    assert_eq!(held.upgrade(web), (true, ComparisonReason::ScoreUp.into()));
}

/// Dolby Vision alone: wrong colors on a screen without it.
const DV: &str = "Glass.Orchard.2019.2160p.WEB-DL.DV.x265-A";
/// Dolby Vision over an HDR10 base.
const DV_BASE: &str = "Glass.Orchard.2019.2160p.WEB-DL.DV.HDR10.x265-B";
const HDR10: &str = "Glass.Orchard.2019.2160p.WEB-DL.HDR10.x265-C";
const SDR: &str = "Glass.Orchard.2019.2160p.WEB-DL.x265-D";

/// BEHAVIORS.md 2.3 and 4.3 (#2252): a Level that prefers HDR gives it points, Dolby Vision
/// more, its base nothing. On target is 18 GB.
#[test]
fn hdr_scores_where_the_level_prefers_it_and_its_base_scores_nothing() {
    let preferring = film(uhd(true));
    let scored = preferring.of(vec![
        gb(HDR10, 18),
        gb(DV_BASE, 18),
        gb(DV, 18),
        gb(SDR, 18),
    ]);
    let scores = [HDR10, DV_BASE, DV, SDR].map(|name| scored.score(name));
    assert_eq!(scores, [1300, 1350, 1350, 1100]);

    for (prefer_hdr, offered, taken) in [
        (true, [(DV, 18), (HDR10, 18)], DV),
        // Off target, 1267, over SDR on it, 1100.
        (true, [(DV, 24), (SDR, 18)], DV),
        (true, [(HDR10, 23), (SDR, 18)], HDR10),
        (false, [(HDR10, 23), (SDR, 18)], SDR),
        (false, [(DV, 18), (HDR10, 24)], DV),
    ] {
        let releases = offered.map(|(name, size)| gb(name, size)).to_vec();
        let choice = film(uhd(prefer_hdr)).of(releases);
        let expected = Some((taken, DecidedBy::Score));
        assert_eq!(choice.taken(), expected, "{prefer_hdr}: {offered:?}");
    }
    assert!(preferring.takes(gb(SDR, 30)), "preferred, not required");
}

/// BEHAVIORS.md 2.3 (#2252, #2756): a held file is replaced for HDR by its score alone.
#[test]
fn a_held_file_is_replaced_for_hdr_by_the_score_alone() {
    for ((held, held_gb), (offered, size), replaced) in [
        // HDR off target, 1033 before language, over SDR on it.
        ((HDR10, 30), (SDR, 18), false),
        // No HDR against HDR, both on target.
        ((SDR, 18), (HDR10, 19), true),
        ((SDR, 30), (SDR, 18), true),
        ((SDR, 30), (HDR10, 18), true),
        ((HDR10, 30), (HDR10, 18), true),
        // Never for its base alone.
        ((DV, 18), (HDR10, 18), false),
        ((DV, 24), (HDR10, 24), false),
    ] {
        let ask = film(uhd(true)).holding(gb(held, held_gb));
        let taken = ask.takes(gb(offered, size));
        assert_eq!(
            taken, replaced,
            "{held} {held_gb} GB -> {offered} {size} GB"
        );
    }
}

/// #2562: a 2160p disc naming no HDR is HDR10 by its source, so it is no `hdr_loss` against
/// Dolby Vision: the score decides.
#[test]
fn a_2160p_disc_silent_on_hdr_is_no_hdr_loss() {
    let disc = "Glass.Orchard.2019.2160p.BluRay.x265-GRP";
    let choice = film(uhd(true))
        .holding(gb(DV_BASE, 30))
        .of(vec![gb(disc, 18)]);
    assert_eq!(
        choice.upgrade(disc),
        (true, ComparisonReason::ScoreUp.into())
    );
}

/// Hot Tub Time Machine, 100 minutes, under a 4K Level that prefers HDR and a 1080p one.
fn hot_tub() -> Ask {
    let levels = json!([
        { "resolution": "2160p", "min": "4GB/h", "max": "45GB/h", "target": "10GB/h",
          "prefer_hdr": true },
        { "resolution": "1080p", "min": "1GB/h", "max": "10GB/h", "target": "3GB/h" },
    ]);
    Ask {
        name: "Hot Tub Time Machine",
        year: 2010,
        minutes: 100,
        own: Vec::new(),
        ..film(levels)
    }
}

/// BEHAVIORS.md 4.3 (#2657, #2935): an upscaled Release keeps its Level and scores 1000 less;
/// KC's bare `Ai` is an upscale with no HDR.
#[test]
fn an_upscaled_release_loses_to_any_other_4k_and_beats_1080p() {
    let upscaled = "Hot Tub Time Machine 2010 EXTENDED 2160p UPSCALED BluRay DV HDR10 x265 DTS-HD MA 5 1-RANSOM";
    let kc = "Hot Tub Time Machine 2010 BluRay 2160p PROPER Ai DTS-HD MA TrueHD 5 1 H265-KC";
    let hd = "Hot.Tub.Time.Machine.2010.UNRATED.1080p.BluRay.x264-GRP";
    let uhd = "Hot.Tub.Time.Machine.2010.2160p.WEB-DL.DDP5.1.H.265-GRP";
    let uhd_hdr = "Hot.Tub.Time.Machine.2010.2160p.WEB-DL.DDP5.1.DV.HDR10.H.265-GRP";
    let far = |name| from(TRACKER, name, 33_943_573_028);
    let on_target = |name| gb(name, 17);

    for (offered, taken, by) in [
        (vec![far(upscaled), gb(hd, 13)], upscaled, DecidedBy::Level),
        (vec![on_target(kc), gb(hd, 13)], kc, DecidedBy::Level),
        (
            vec![far(upscaled), gb(hd, 13), gb(uhd, 7)],
            uhd,
            DecidedBy::Score,
        ),
        (
            vec![on_target(kc), gb(hd, 13), gb(uhd, 7)],
            uhd,
            DecidedBy::Score,
        ),
    ] {
        assert_eq!(hot_tub().of(offered).taken(), Some((taken, by)));
    }
    let scored = hot_tub().of(vec![far(upscaled), gb(uhd, 7), on_target(kc)]);
    assert_eq!((scored.score(upscaled), scored.score(uhd)), (5054, 5133));
    let points = scored.points(kc);
    assert!(points.contains(&Point::Upscaled.into()), "{points:?}");
    assert!(!points.contains(&Point::Hdr.into()), "{points:?}");

    for (held, offered, reason) in [
        (gb(hd, 13), far(upscaled), ComparisonReason::LevelUp),
        // Far off target, 5133, against on it with HDR, 5344.
        (gb(uhd, 7), on_target(upscaled), ComparisonReason::ScoreUp),
        (far(upscaled), gb(uhd_hdr, 31), ComparisonReason::ScoreUp),
    ] {
        let (was, name) = (held.name.clone(), offered.name.clone());
        let choice = hot_tub().holding(held).of(vec![offered]);
        assert_eq!(
            choice.upgrade(&name),
            (true, reason.into()),
            "{was} -> {name}"
        );
    }
}

/// BEHAVIORS.md 4.5 (#2657): a Tracker's points weigh against the rest of the score and never
/// against a Level.
#[test]
fn a_trackers_points_outweigh_a_source_hdr_and_size_and_never_a_level() {
    let capture = "Glass.Orchard.2019.1080p.HDTV.x264-A";
    let web = "Glass.Orchard.2019.1080p.WEB-DL.x264-B";
    let any = || json!([{ "resolution": "2160p" }, { "resolution": "1080p" }]);
    for (levels, points, liked, other, taken) in [
        (
            hd(),
            1000,
            (capture, 16),
            (web, 10),
            (capture, DecidedBy::Score),
        ),
        (
            uhd(true),
            100,
            (HDR10, 18),
            (DV, 18),
            (HDR10, DecidedBy::Score),
        ),
        (any(), 500, (SDR, 10), (HDR10, 40), (SDR, DecidedBy::Score)),
        (any(), 0, (SDR, 10), (HDR10, 40), (HDR10, DecidedBy::Size)),
        (any(), 500, (web, 15), (SDR, 20), (SDR, DecidedBy::Level)),
    ] {
        let ask = Ask {
            trackers: vec![("liked", points)],
            ..film(levels)
        };
        let choice = ask.of(vec![
            from("liked", liked.0, liked.1 * GB),
            from("general", other.0, other.1 * GB),
        ]);
        assert_eq!(choice.taken(), Some(taken), "{points}: {liked:?} {other:?}");
    }
}

/// #1664: an upgrade counts each side's Tracker as a first choice does.
#[test]
fn a_held_file_keeps_its_trackers_points() {
    let a = "Glass.Orchard.2019.1080p.WEB-DL.x264-A";
    let b = "Glass.Orchard.2019.1080p.WEB-DL.x264-B";
    let levels = || json!([{ "resolution": "1080p", "target": "4GB/h" }]);
    for (held, offered, replaced) in [
        // Off target against the other Tracker's on it.
        (("liked", a, 6), ("general", b, 8), false),
        // Further from the target than another's file.
        (("general", b, 6), ("liked", a, 5), true),
        (("general", b, 6), ("general", a, 8), true),
    ] {
        let ask = Ask {
            trackers: vec![("liked", 500)],
            ..film(levels())
        };
        let ask = ask.holding(from(held.0, held.1, held.2 * GB));
        let taken = ask.takes(from(offered.0, offered.1, offered.2 * GB));
        assert_eq!(taken, replaced, "{held:?} -> {offered:?}");
    }
}

use Language::{English, French, Hungarian, NotEnglish, Original};

const PLAIN: &str = "Glass.Orchard.2019.1080p.WEB-DL-GRP";
const HUN: &str = "Glass.Orchard.2019.1080p.WEB-DL.HUN-GRP";
const HUN_ENG: &str = "Glass.Orchard.2019.1080p.WEB-DL.HUN.ENG-GRP";

/// Under `engine.languages` left at `original`, a Release is refused unless it holds one of
/// the Title's own languages: BEHAVIORS.md 4.12 (#1449, #1516, #2049, #2761).
#[test]
fn by_default_only_a_release_in_the_titles_own_language_is_taken() {
    let ita = "Glass.Orchard.2019.1080p.WEB-DL.ITA-GRP";
    let ita_eng = "Glass.Orchard.2019.1080p.WEB-DL.ITA.ENG-GRP";
    let before_group = "Glass.Orchard.2019.1080p.BluRay.x264.DTS-HUN-RLS";
    let cases: &[(&[&str], &str, Option<&str>)] = &[
        (&["english"], PLAIN, None),
        (&["english"], ita_eng, None),
        (&["english"], HUN_ENG, None),
        (&["english"], ita, Some("Italian audio, not in languages")),
        (
            &["english"],
            before_group,
            Some("Hungarian audio, not in languages"),
        ),
        // With no language Tag, English is no original.
        (&[], PLAIN, None),
        (&[], HUN, Some("Hungarian audio, not in languages")),
        (
            &[],
            HUN_ENG,
            Some("Hungarian, English audio, not in languages"),
        ),
        // `MULTi` beside a language is that language (#1137), alone it is the original.
        (&[], "Glass.Orchard.2019.MULTi.1080p.BluRay-FLO", None),
        (
            &[],
            "Glass.Orchard.2019.MULTi.VFF.1080p.BluRay-FLO",
            Some("French audio, not in languages"),
        ),
        (
            &[],
            "Glass.Orchard.2019.MULTi.GERMAN.1080p.WEB-DL-KLM",
            Some("German audio, not in languages"),
        ),
        (
            &[],
            "Glass.Orchard.2019.FRENCH.Multi-Subs.1080p.WEB-DL-SUB",
            Some("French audio, not in languages"),
        ),
        // The Title's own, named by either source's code (#1661).
        (
            &["korean"],
            "Glass.Orchard.2019.KOREAN.1080p.BluRay.x264-GRP",
            None,
        ),
        (
            &["korean"],
            "Glass.Orchard.2019.GERMAN.1080p.BluRay.x264-GRP",
            Some("German audio, not in languages"),
        ),
        (
            &["malayalam"],
            "Glass.Orchard.2019.1080p.WEB-DL.Malayalam-GRP",
            None,
        ),
        (
            &["malayalam"],
            "Glass.Orchard.2019.1080p.WEB-DL.Hindi-GRP",
            Some("Hindi audio, not in languages"),
        ),
        (
            &["vietnamese"],
            "Glass.Orchard.2019.1080p.WEB-DL.VIETNAMESE-GRP",
            None,
        ),
        (
            &["norwegian"],
            "Glass.Orchard.2019.1080p.WEB-DL.NORWEGIAN-GRP",
            None,
        ),
        // A language beside a subtitle word is not the audio (#1663).
        (&["korean"], "Glass.Orchard.2019.1080p.WEB-DL.KOR-GRP", None),
        (
            &["korean"],
            "Glass.Orchard.2019.1080p.WEB-DL.ENG.SUB-GRP",
            None,
        ),
        (
            &["korean"],
            "Glass.Orchard.2019.1080p.WEB-DL.English.Subs-GRP",
            None,
        ),
        (
            &["korean"],
            "Glass.Orchard.2019.1080p.WEB-DL.SPA.SUBTITLES-GRP",
            None,
        ),
    ];
    for &(own, name, refused) in cases {
        let choice = film(two_levels()).own(own).of(vec![gb(name, 8)]);
        match refused {
            Some(reason) => assert_eq!(choice.refused(name), reason, "{own:?}: {name}"),
            None => assert_eq!(choice.taken(), Some((name, DecidedBy::Only)), "{own:?}"),
        }
    }
}

/// #1662: an episode's own title is not its audio, offered or held.
#[test]
fn an_episode_title_naming_a_language_is_the_original() {
    let named = "Glass.Orchard.S01E01.The.French.Lesson.1080p.WEB-DL-GRP";
    let show = || {
        let ask = Ask {
            kind: Kind::Show,
            ..film(two_levels())
        };
        ask.own(&[])
    };
    assert!(show().takes(gb(named, 8)));
    let held = show()
        .in_languages(&[(Original, 300), (French, 50)])
        .holding(gb(named, 8));
    assert!(!held.takes(gb("Glass.Orchard.S01E01.1080p.WEB-DL-OTHER", 8)));
}

/// BEHAVIORS.md 4.12, 4.50: the listed language with the most points wins inside a Level, a
/// Level outweighs it, and what the Tracker's Category says counts beside the name.
#[test]
fn listed_languages_rank_by_their_points_inside_a_level() {
    let uhd_hun = "Glass.Orchard.2019.2160p.WEB-DL.HUN-GRP";
    // The Hungarian ones are larger and nearer the target.
    let (plain, hun) = (|| gb(PLAIN, 4), || gb(HUN, 8));
    let first = [(Original, 2000), (Hungarian, 100)];
    let second = [(Original, 100), (Hungarian, 2000)];
    for (listed, offered, taken) in [
        (first, vec![plain(), hun()], (PLAIN, DecidedBy::Score)),
        (second, vec![plain(), hun()], (HUN, DecidedBy::Score)),
        (second, vec![plain()], (PLAIN, DecidedBy::Only)),
        (first, vec![gb(HUN_ENG, 8)], (HUN_ENG, DecidedBy::Only)),
        (
            first,
            vec![plain(), gb(uhd_hun, 8)],
            (uhd_hun, DecidedBy::Level),
        ),
    ] {
        let ask = film(two_levels()).own(&[]).in_languages(&listed);
        assert_eq!(ask.of(offered).taken(), Some(taken), "{listed:?}");
    }
}

/// BEHAVIORS.md 4.50 (#1781, #1795).
#[test]
fn a_category_language_counts_beside_the_name() {
    let english = "Glass.Orchard.2019.1080p.WEB-DL.ENG-DUB";
    let listed_as = |name: &str, language| Release {
        category_language: Some(language),
        ..gb(name, 8)
    };
    for (own, listed, (name, category), taken) in [
        ("", Original, (PLAIN, Hungarian), false),
        ("", Hungarian, (PLAIN, Hungarian), true),
        ("", English, (english, Hungarian), true),
        // A dub of an English film alone; of a Korean one it may be the original.
        ("english", Original, (PLAIN, NotEnglish), false),
        ("korean", Original, (PLAIN, NotEnglish), true),
    ] {
        let ask = film(two_levels())
            .own(&[own])
            .in_languages(&[(listed, 100)]);
        let case = format!("{own} {listed:?}: {name} in {category:?}");
        assert_eq!(ask.takes(listed_as(name, category)), taken, "{case}");
    }
}

/// BEHAVIORS.md 2.3, 2.9 (#1565, #2049, #2135): a file is replaced for its language by points
/// alone, inside its Level; one beside the original is in the original.
#[test]
fn a_held_file_is_replaced_for_its_language_by_points_inside_its_level() {
    let multi = "Glass.Orchard.2019.1080p.WEB-DL.MULTi-GRP";
    let french = "Glass.Orchard.2019.FRENCH.1080p.WEB-DL-OLD";
    let other_hun = "Glass.Orchard.2019.1080p.BluRay.HUN-OTHER";
    let other = "Glass.Orchard.2019.1080p.WEB-DL.ENG-OTHER";
    let uhd_hun = "Glass.Orchard.2019.2160p.WEB-DL.HUN-GRP";
    let both: &[_] = &[(Original, 2000), (Hungarian, 100)];
    let original: &[_] = &[(Original, 100)];
    for (listed, held, (offered, mb), replaced) in [
        (both, HUN, (other, 6_100), true),
        (both, HUN, (HUN_ENG, 6_100), true),
        (both, HUN, (multi, 6_100), true),
        (both, HUN, (other_hun, 6_100), false),
        // On target, a dub never replaces it.
        (both, other, (HUN, 8_000), false),
        (both, HUN_ENG, (other, 6_100), false),
        (both, multi, (other, 6_100), false),
        (both, other, (uhd_hun, 20_000), true),
        // A language off the list has no points.
        (original, french, (other, 6_100), true),
        (original, other, (PLAIN, 6_100), false),
    ] {
        let ask = film(two_levels()).in_languages(listed).holding(gb(held, 6));
        let copy = from(TRACKER, offered, mb * GB / 1000);
        assert_eq!(ask.takes(copy), replaced, "{held} -> {offered}");
    }
}

/// BEHAVIORS.md 4.1: a dead torrent never finishes; Usenet reports no seeders.
#[test]
fn no_seeders_is_refused_and_unknown_seeders_pass() {
    let seeded = |name, seeders| Release {
        seeders,
        ..gb(name, 8)
    };
    let dead = "Glass.Orchard.2019.1080p.WEB-DL-DEAD";
    let choice = film(two_levels()).of(vec![seeded(dead, Some(0)), seeded(PLAIN, None)]);
    assert_eq!(choice.taken(), Some((PLAIN, DecidedBy::Only)));
    assert_eq!(choice.refused(dead), "0 seeders");

    // By order of magnitude.
    for (few, many, by) in [(9, 10, DecidedBy::Seeders), (41, 49, DecidedBy::Tie)] {
        let releases = vec![seeded(dead, Some(few)), seeded(PLAIN, Some(many))];
        let choice = film(two_levels()).of(releases);
        assert_eq!(choice.taken().unwrap().1, by, "{few}, {many}");
        if by == DecidedBy::Seeders {
            assert_eq!(choice.taken().unwrap().0, PLAIN);
        }
    }
}

/// A Release naming another year is a remake; some Indexers strip the year. Its title reads
/// before its Level (#2021).
#[test]
fn a_film_naming_another_year_is_refused_and_one_naming_none_passes() {
    let yearless = "Glass.Orchard.1080p.BluRay-BARE";
    let choice = film(two_levels()).of(vec![gb(yearless, 8)]);
    assert_eq!(choice.taken(), Some((yearless, DecidedBy::Only)));
    for remake in [
        "Glass.Orchard.1984.1080p.BluRay-OLD",
        "Glass.Orchard.1984.720p.BluRay-OLD",
    ] {
        let choice = film(two_levels()).of(vec![gb(remake, 8)]);
        assert_eq!(choice.refused(remake), "year 1984, not 2019");
    }
}

/// BEHAVIORS.md 4.53 (#2358, #2616): the extras word counts only after the title and year,
/// and an episode number makes it an episode.
#[test]
fn extras_are_refused_and_a_title_with_an_extras_word_is_not() {
    let show = |name| Ask {
        kind: Kind::Show,
        name,
        ..film(two_levels())
    };
    let bonus = || Ask {
        name: "Bonus Track",
        ..film(two_levels())
    };
    for (ask, name, extras) in [
        (
            film(two_levels()),
            "Glass.Orchard.2019.EXTRAS.1080p.Bluray.REMUX.DD2.0.AVC-GRP",
            true,
        ),
        (
            bonus(),
            "Bonus.Track.2019.1080p.WEB-DL.DDP5.1.H.264-GRP",
            false,
        ),
        (
            show("Fernhollow"),
            "Fernhollow.S01.EXTRAS.1080p.WEB-DL.AAC2.0.H.264-GRP",
            true,
        ),
        (
            show("Fernhollow"),
            "Fernhollow.S01E01.Behind.the.Scenes.1080p.WEB-DL.H.264-GRP",
            false,
        ),
        (
            show("Bonus Track"),
            "Bonus.Track.S01.1080p.WEB-DL-GRP",
            false,
        ),
    ] {
        let choice = ask.of(vec![gb(name, 8)]);
        if extras {
            assert_eq!(choice.refused(name), bowerbird_profiles::EXTRAS_REFUSED);
        } else {
            assert_ne!(
                choice.judged(name).ruled_out,
                Some(RuledOut::Rules),
                "{name}"
            );
        }
    }
}

/// docs/architecture/choosing.md's Level, with its target or without: 20 to 60 GB for a
/// two-hour film, on target at 32 to 48.
fn choosing(target: bool) -> Value {
    let mut level = json!({ "resolution": "2160p", "min": "10GB/h", "max": "30GB/h" });
    if target {
        level["target"] = json!("20GB/h");
    }
    json!([level])
}

/// choosing.md's rows with nothing held: the nearest the target, else the largest in range.
#[test]
fn the_release_nearest_the_target_or_else_the_largest_in_range_is_taken() {
    let name = |size: u64| format!("Glass.Orchard.2019.2160p.BluRay.x265-G{size}");
    for (target, sizes, taken) in [
        (true, &[32, 50][..], Some(32)),
        // As far from the target: the larger.
        (true, &[30, 50], Some(50)),
        (true, &[120], None),
        (true, &[120, 26], Some(26)),
        (false, &[55, 26, 39, 61], Some(55)),
    ] {
        let offered = sizes.iter().map(|&size| gb(&name(size), size)).collect();
        let choice = film(choosing(target)).of(offered);
        let got = choice.taken().map(|(name, _)| name.to_owned());
        assert_eq!(got, taken.map(name), "{target}: {sizes:?}");
    }
}

/// choosing.md's held rows (#2106, #2657, #2756): sizes in tenths of a GB/h.
#[test]
fn a_file_is_replaced_by_a_score_higher_by_the_threshold() {
    let band = |target: bool| {
        let mut level = json!({ "resolution": "1080p", "min": "1.8GB/h", "max": "10GB/h" });
        if target {
            level["target"] = json!("5GB/h");
        }
        json!([level])
    };
    for (levels, resolution, held, offered, replaced) in [
        (choosing(true), "2160p", 210, 205, false),
        (choosing(true), "2160p", 130, 195, true),
        (choosing(true), "2160p", 110, 150, true),
        (choosing(true), "2160p", 110, 115, false),
        // No target: a larger copy scores no more.
        (choosing(false), "2160p", 130, 275, false),
        (band(true), "1080p", 20, 35, true),
        (band(true), "1080p", 30, 33, false),
        (band(true), "1080p", 53, 50, false),
        (band(true), "1080p", 50, 54, false),
        // A smaller copy, nearer.
        (band(true), "1080p", 90, 60, true),
        (band(false), "1080p", 30, 80, false),
    ] {
        let copy = |group, tenths: u64| {
            let name = format!("Glass.Orchard.2019.{resolution}.BluRay.x265-{group}");
            from(TRACKER, &name, tenths * 2 * GB / 10)
        };
        let ask = film(levels).holding(copy("OLD", held));
        assert_eq!(
            ask.takes(copy("NEW", offered)),
            replaced,
            "{held} -> {offered}"
        );
    }
}
