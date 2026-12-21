//! How acceptable Releases are ordered: the one ranking Decide, a choosing Job and
//! `release_explain` share (BEHAVIORS 4.3). Only `CompiledProfile::upgrade` decides whether
//! a Release replaces a file.

use std::cmp::{Ordering, Reverse};
use std::collections::HashMap;

use bowerbird_core::DecidedBy;
use bowerbird_core::id::{IndexerId, ReleaseId};
use bowerbird_core::{Kind, Language, Languages, Quality, Score, Source, Spoken};

use crate::compiled_profile::{CompiledProfile, Fit};

/// The points each Tracker adds to a Release of one Title's Kind.
#[derive(Debug, Clone, Default)]
pub struct TrackerOrder {
    /// Where a Tracker's number for the Title's Kind is not 0.
    pub points: HashMap<IndexerId, i64>,
}

impl TrackerOrder {
    /// 0 for a Tracker with no number, and for none.
    pub fn points(&self, id: Option<&IndexerId>) -> i64 {
        id.and_then(|id| self.points.get(id)).copied().unwrap_or(0)
    }
}

/// What a score reads of a Release or a held file.
#[derive(Debug, Clone, Copy)]
pub struct Scored<'a> {
    pub quality: &'a Quality,
    pub fit: &'a Fit,
    pub spoken: Spoken,
    /// It came as a whole season in one download.
    pub full_season: bool,
    /// Its Tracker's number for the Title's Kind.
    pub tracker: i64,
}

/// What a Release is ranked on. `Ord`: greater is better.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rank {
    /// Best being 0.
    pub level: usize,
    /// Its language is the `less_preferred_language` row (#3135).
    pub score: Score,
    /// Breaks an equal score: larger first.
    pub bytes_per_hour: Option<u64>,
    /// Higher for a PROPER or REPACK.
    pub revision: u8,
    /// `None` when the Indexer did not say.
    pub seeders: Option<u32>,
    /// The last tie-break, so the same Releases always give the same pick.
    pub release_id: ReleaseId,
}

/// A Release's own facts besides its score.
#[derive(Debug, Clone)]
pub struct Listed {
    pub revision: u8,
    pub seeders: Option<u32>,
    pub release_id: ReleaseId,
}

impl Rank {
    pub fn new(profile: &CompiledProfile, scored: Scored<'_>, listed: Listed) -> Rank {
        Rank {
            level: scored.fit.level,
            score: profile.score(scored),
            bytes_per_hour: scored.fit.bytes_per_hour,
            revision: listed.revision,
            seeders: listed.seeders,
            release_id: listed.release_id,
        }
    }

    /// A Release a choosing Job kept, named `name`, with what its Tracker says of its languages.
    #[allow(
        clippy::too_many_arguments,
        reason = "a stored row's columns and the Title's two orders"
    )]
    pub fn collected(
        profile: &CompiledProfile,
        kind: Kind,
        languages: &Languages,
        name: &str,
        category_language: Option<Language>,
        added_dub: Option<Language>,
        fit: Fit,
        seeders: Option<u32>,
        indexer_id: &IndexerId,
        order: &TrackerOrder,
        release_id: ReleaseId,
    ) -> Rank {
        let parsed = crate::parser::for_kind(kind)
            .parse(name)
            .listed_as(category_language, added_dub);
        let scored = Scored {
            quality: &parsed.quality,
            fit: &fit,
            spoken: languages.spoken_of(&parsed.languages, parsed.several_tracks),
            full_season: parsed.is_season_pack(),
            tracker: order.points(Some(indexer_id)),
        };
        let listed = Listed {
            revision: parsed.revision.version,
            seeders,
            release_id,
        };
        Rank::new(profile, scored, listed)
    }

    /// The first rung on which `self` and `other` differ.
    pub fn decided_by(&self, other: &Rank) -> DecidedBy {
        self.first_difference(other)
            .map_or(DecidedBy::Tie, |(_, by)| by)
    }

    fn first_difference(&self, other: &Rank) -> Option<(Ordering, DecidedBy)> {
        let rungs = [
            (
                Reverse(self.level).cmp(&Reverse(other.level)),
                DecidedBy::Level,
            ),
            (self.score.total.cmp(&other.score.total), DecidedBy::Score),
            (
                self.bytes_per_hour.cmp(&other.bytes_per_hour),
                DecidedBy::Size,
            ),
            (self.revision.cmp(&other.revision), DecidedBy::Revision),
            (
                seeders(self.seeders).cmp(&seeders(other.seeders)),
                DecidedBy::Seeders,
            ),
            (
                Reverse(self.release_id.as_str()).cmp(&Reverse(other.release_id.as_str())),
                DecidedBy::Tie,
            ),
        ];
        rungs.into_iter().find(|(ordering, _)| ordering.is_ne())
    }
}

impl Ord for Rank {
    fn cmp(&self, other: &Self) -> Ordering {
        self.first_difference(other)
            .map_or(Ordering::Equal, |(ordering, _)| ordering)
    }
}

impl PartialOrd for Rank {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

/// A broadcast capture: the parser's TV source (HDTV, PDTV, DSR, SDTV). An unknown source
/// is not one.
pub fn capture(source: Option<Source>) -> bool {
    source == Some(Source::Tv)
}

/// Seeders by order of magnitude, so near-equal counts decide nothing: none, unknown, 1 to
/// 9, 10 to 99, 100 to 999, 1000 and up. Unknown sits above none: the Indexer may simply
/// not report them (Usenet never does), while none is a dead torrent.
fn seeders(seeders: Option<u32>) -> u8 {
    match seeders {
        Some(0) => 0,
        None => 1,
        Some(1..=9) => 2,
        Some(10..=99) => 3,
        Some(100..=999) => 4,
        Some(_) => 5,
    }
}

/// Greater for a smaller value, least for none.
pub(crate) fn lower_first<T: Ord>(value: Option<T>) -> Reverse<(bool, Option<T>)> {
    Reverse((value.is_none(), value))
}

#[cfg(test)]
mod tests {
    use bowerbird_core::id::IndexerId;
    use bowerbird_core::{Point, ScorePart};

    use super::*;

    const GB: u64 = 1_000_000_000;

    fn rank(name: &str) -> Rank {
        Rank {
            level: 1,
            score: Score::default(),
            bytes_per_hour: Some(15 * GB),
            revision: 1,
            seeders: Some(50),
            release_id: ReleaseId::of(&IndexerId::new("a"), name),
        }
    }

    fn score(total: i64) -> Score {
        Score {
            total,
            parts: vec![ScorePart {
                point: Point::OnTarget,
                points: total,
            }],
        }
    }

    #[test]
    fn each_rung_decides_only_when_those_above_are_equal() {
        let base = rank("x");
        // A change that makes it better, the rung it is decided by, and one a rung above
        // that outweighs it.
        type Change = fn(&mut Rank);
        let cases: &[(Change, DecidedBy)] = &[
            (|r| r.level = 0, DecidedBy::Level),
            (|r| r.score = score(5000), DecidedBy::Score),
            (|r| r.bytes_per_hour = Some(25 * GB), DecidedBy::Size),
            (|r| r.revision = 2, DecidedBy::Revision),
            (|r| r.seeders = Some(100), DecidedBy::Seeders),
        ];
        for (index, (better, by)) in cases.iter().enumerate() {
            let mut winner = base.clone();
            better(&mut winner);
            assert!(winner > base, "{by}");
            assert_eq!(winner.decided_by(&base), *by);
            assert_eq!(base.decided_by(&winner), *by, "either way round");
            for (above, above_by) in &cases[..index] {
                let mut outweighs = base.clone();
                above(&mut outweighs);
                assert!(outweighs > winner, "{above_by} outweighs {by}");
                assert_eq!(outweighs.decided_by(&winner), *above_by);
            }
        }
    }

    /// #2657: a lower score never lifts a Release over a higher Level, however far apart.
    #[test]
    fn a_higher_level_wins_whatever_the_scores() {
        let higher = Rank {
            level: 0,
            score: score(-100_000),
            ..rank("x")
        };
        let lower = Rank {
            score: score(100_000),
            ..rank("y")
        };
        assert!(higher > lower);
        assert_eq!(higher.decided_by(&lower), DecidedBy::Level);
    }

    /// A Level with no target gives no `on_target` points, so its scores tie and the larger
    /// wins before seeders count.
    #[test]
    fn without_a_target_the_larger_wins() {
        let without = |bytes| Rank {
            bytes_per_hour: Some(bytes),
            ..rank("x")
        };
        let more_seeders = Rank {
            seeders: Some(1000),
            ..without(GB)
        };
        assert_eq!(without(9 * GB).decided_by(&more_seeders), DecidedBy::Size);
        assert!(without(9 * GB) > more_seeders);
    }

    #[test]
    fn seeders_count_by_order_of_magnitude() {
        let with = |seeders| Rank {
            seeders,
            ..rank("x")
        };
        let order = [Some(0), None, Some(1), Some(10), Some(100), Some(1000)];
        for pair in order.windows(2) {
            assert!(with(pair[1]) > with(pair[0]), "{pair:?}");
        }
        for (a, b) in [(51, 50), (1, 9), (10, 99), (1000, 90_000)] {
            assert_ne!(
                with(Some(a)).decided_by(&with(Some(b))),
                DecidedBy::Seeders,
                "{a} against {b}"
            );
        }
    }

    /// #3083: equal on every rung, seeders included, Releases of two Trackers go by Release
    /// id. No Tracker comes first.
    #[test]
    fn a_full_tie_across_trackers_goes_by_release_id() {
        let from = |tracker: &str| Rank {
            release_id: ReleaseId::of(&IndexerId::new(tracker), "Dune.2021.1080p"),
            ..rank("x")
        };
        let (a, b) = (from("first"), from("second"));
        assert_eq!(a.decided_by(&b), DecidedBy::Tie);
        let lower = a.release_id.clone().min(b.release_id.clone());
        assert_eq!(a.clone().max(b.clone()).release_id, lower);
        assert_eq!(b.max(a).release_id, lower);
    }

    #[test]
    fn a_true_tie_goes_by_release_id() {
        let (a, b) = (rank("a"), rank("b"));
        assert_eq!(a.decided_by(&b), DecidedBy::Tie);
        let lower = a.release_id.clone().min(b.release_id.clone());
        assert_eq!(a.clone().max(b.clone()).release_id, lower);
        assert_eq!(b.max(a).release_id, lower, "whatever the order given");
    }

    /// #2657: under `4k-web`: the whole-season pack gets `full_season`
    /// once, not per episode, and a 2160p single still ranks before the 1080p pack.
    ///
    /// Mutation: the score ranked before the Level: the pack, 1000 more, ranks first.
    #[test]
    fn a_season_pack_gets_full_season_once_and_a_2160p_single_still_wins() {
        use crate::running::{Measured, Running};
        use bowerbird_core::id::ProfileId;
        let profile = (crate::Profiles::builtin())
            .compiled(&ProfileId::new("4k-web"))
            .unwrap();
        let languages = Languages::default();
        let ranked = |name: &str, gb_per_episode: u64| {
            let quality = crate::parser::for_kind(Kind::Show).parse(name).quality;
            let measured = Measured {
                bytes: Some(gb_per_episode * GB),
                running: Running::known(60),
                hdr_unread: false,
            };
            let fit = profile.fit(&quality, measured).unwrap();
            let order = TrackerOrder::default();
            let release_id = ReleaseId::of(&IndexerId::new("a"), name);
            let indexer = IndexerId::new("a");
            Rank::collected(
                &profile,
                Kind::Show,
                &languages,
                name,
                None,
                None,
                fit,
                Some(50),
                &indexer,
                &order,
                release_id,
            )
        };
        let pack = ranked("Cinder.Coast.S02.1080p.WEB-DL.DDP5.1.H.264-GRP", 3);
        let single = ranked("Cinder.Coast.S02E01.2160p.WEB-DL.DDP5.1.H.265-GRP", 10);
        let full_season: Vec<&ScorePart> = (pack.score.parts.iter())
            .filter(|part| part.point == Point::FullSeason)
            .collect();
        assert_eq!(
            full_season,
            [&ScorePart {
                point: Point::FullSeason,
                points: 1000
            }]
        );
        assert_eq!(single.score.of(Point::FullSeason), 0);
        assert!(single > pack, "{single:?} {pack:?}");
        assert_eq!(single.decided_by(&pack), DecidedBy::Level);
    }

    /// Under `4k-web`, a two-hour film in `engine.languages` `[original, hungarian]`, the
    /// Title's own language unknown, ranked from its name at `mb_per_hour`.
    fn dune(name: &str, mb_per_hour: u64) -> Rank {
        use crate::running::{Measured, Running};
        use bowerbird_core::Title;
        use bowerbird_core::id::ProfileId;
        let profile = (crate::Profiles::builtin())
            .compiled(&ProfileId::new("4k-web"))
            .unwrap();
        let title: Title = serde_json::from_value(serde_json::json!({
            "id": bowerbird_core::id::TitleId::generate(), "kind": "film", "name": "Dune",
            "year": 2021, "ids": {}, "profile_id": null, "locked": false,
            "removed": false, "needs_pick": false, "tags": [],
        }))
        .unwrap();
        let languages = Languages::new(&[Language::Original, Language::Hungarian], &title);
        let quality = crate::parser::for_kind(Kind::Film).parse(name).quality;
        let measured = Measured {
            bytes: Some(mb_per_hour * 1_000_000 * 2),
            running: Running::known(120),
            hdr_unread: false,
        };
        let fit = profile.fit(&quality, measured).unwrap();
        let indexer = IndexerId::new("a");
        Rank::collected(
            &profile,
            Kind::Film,
            &languages,
            name,
            None,
            None,
            fit,
            Some(50),
            &indexer,
            &TrackerOrder::default(),
            ReleaseId::of(&indexer, name),
        )
    }

    /// On target at 10 GB/h with Dolby Vision over HDR10: 1,250 points before its language.
    fn hungarian_dolby_vision() -> Rank {
        let dub = dune(
            "Dune.2021.2160p.WEB-DL.HUN.DDP5.1.DV.HDR10.H.265-GRP",
            10_000,
        );
        assert_eq!(dub.score.of(Point::LessPreferredLanguage), -2000);
        assert_eq!(dub.score.total, 10_000 + 1250 - 2000);
        dub
    }

    /// #3135: a Release in a less preferred language scores `less_preferred_language` −2000, so
    /// the original wins over a gap of up to 2,000 other points. Here the dub's 1,250 beats the original's
    /// 83 at 4.5 GB/h by 1,167, and the original still ranks first.
    ///
    /// Mutation: `less_preferred_language` read as 0: the dub ranks first.
    #[test]
    fn a_preferred_language_outweighs_a_quality_gap_under_two_thousand() {
        let original = dune("Dune.2021.2160p.WEB-DL.DDP5.1.H.265-GRP", 4500);
        assert_eq!(original.score.total, 10_000 + 83);
        let dub = hungarian_dolby_vision();
        assert!(original > dub, "{original:?} {dub:?}");
        assert_eq!(original.decided_by(&dub), DecidedBy::Score);
    }

    /// #3135: past 2,000 the points win. An upscaled original at 4.5 GB/h scores −917 against
    /// the dub's −750: a gap of 2,167, so the dub ranks first.
    ///
    /// Mutation: the language ranked before the score: the original ranks first.
    #[test]
    fn a_quality_gap_over_two_thousand_outweighs_a_preferred_language() {
        let upscaled = dune("Dune.2021.2160p.UPSCALED.WEB-DL.DDP5.1.H.265-GRP", 4500);
        assert_eq!(upscaled.score.total, 10_000 + 83 - 1000);
        let dub = hungarian_dolby_vision();
        assert!(dub > upscaled, "{dub:?} {upscaled:?}");
        assert_eq!(dub.decided_by(&upscaled), DecidedBy::Score);
    }
}
