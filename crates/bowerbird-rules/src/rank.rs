//! How acceptable Releases are ordered: the one ranking Decide, a choosing Job and
//! `release_explain` share (BEHAVIORS 4.3). Only `CompiledProfile::upgrade` decides whether
//! a Release replaces a file.

use std::cmp::{Ordering, Reverse};
use std::collections::HashMap;

use bowerbird_core::id::{IndexerId, ReleaseId};
use bowerbird_core::{Kind, Language, Languages, Quality, Score, Source, Spoken, text_enum};

use crate::compiled_profile::{CompiledProfile, Fit};

text_enum! {
    /// The first rung of the ranking on which the chosen Release beat the next best.
    pub enum DecidedBy ("decided by") {
        /// No other Release was acceptable.
        Only = "only",
        /// A better Level of the Profile.
        Level = "level",
        /// Earlier on `engine.languages`.
        Language = "language",
        /// A higher score (#2657).
        Score = "score",
        /// Larger, at an equal score.
        Size = "size",
        /// A PROPER or REPACK over the first release.
        Revision = "revision",
        /// More seeders, by order of magnitude.
        Seeders = "seeders",
        /// From the Indexer with the lower `priority`.
        Indexer = "indexer",
        /// Equal on every rung: the lower Release id, so the same Releases give the same pick.
        Tie = "tie",
    }
}

/// The Trackers' numbers for one Title: each one's `priority`, and the points it adds to a
/// Release of the Title's Kind.
#[derive(Debug, Clone, Default)]
pub struct TrackerOrder {
    /// Where a Tracker set one.
    pub priorities: HashMap<IndexerId, u32>,
    /// Where a Tracker's number for the Title's Kind is not 0.
    pub points: HashMap<IndexerId, i64>,
}

impl TrackerOrder {
    pub fn priority(&self, id: &IndexerId) -> Option<u32> {
        self.priorities.get(id).copied()
    }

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
    /// Its place on `engine.languages`; `None` when the list does not take it.
    pub place: Option<usize>,
    pub score: Score,
    /// Breaks an equal score: larger first.
    pub bytes_per_hour: Option<u64>,
    /// Higher for a PROPER or REPACK.
    pub revision: u8,
    /// `None` when the Indexer did not say.
    pub seeders: Option<u32>,
    /// Its Indexer's `priority`: lower first, unset after every set one.
    pub indexer_priority: Option<u32>,
    /// The last tie-break, so the same Releases always give the same pick.
    pub release_id: ReleaseId,
}

/// A Release's own facts besides its score.
#[derive(Debug, Clone)]
pub struct Listed {
    pub revision: u8,
    pub seeders: Option<u32>,
    pub indexer_id: Option<IndexerId>,
    pub release_id: ReleaseId,
}

impl Rank {
    pub fn new(
        profile: &CompiledProfile,
        scored: Scored<'_>,
        listed: Listed,
        order: &TrackerOrder,
    ) -> Rank {
        Rank {
            level: scored.fit.level,
            place: scored.spoken.place,
            score: profile.score(scored),
            bytes_per_hour: scored.fit.bytes_per_hour,
            revision: listed.revision,
            seeders: listed.seeders,
            indexer_priority: (listed.indexer_id.as_ref()).and_then(|id| order.priority(id)),
            release_id: listed.release_id,
        }
    }

    /// A Release a choosing Job kept, named `name`, with its category's language.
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
        fit: Fit,
        seeders: Option<u32>,
        indexer_id: &IndexerId,
        order: &TrackerOrder,
        release_id: ReleaseId,
    ) -> Rank {
        let parsed = bowerbird_parser::for_kind(kind)
            .parse(name)
            .in_category(category_language);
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
            indexer_id: Some(indexer_id.clone()),
            release_id,
        };
        Rank::new(profile, scored, listed, order)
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
            (
                lower_first(self.place).cmp(&lower_first(other.place)),
                DecidedBy::Language,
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
                lower_first(self.indexer_priority).cmp(&lower_first(other.indexer_priority)),
                DecidedBy::Indexer,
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
            place: Some(1),
            score: Score::default(),
            bytes_per_hour: Some(15 * GB),
            revision: 1,
            seeders: Some(50),
            indexer_priority: None,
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
            (|r| r.place = Some(0), DecidedBy::Language),
            (|r| r.score = score(5000), DecidedBy::Score),
            (|r| r.bytes_per_hour = Some(25 * GB), DecidedBy::Size),
            (|r| r.revision = 2, DecidedBy::Revision),
            (|r| r.seeders = Some(100), DecidedBy::Seeders),
            (|r| r.indexer_priority = Some(1), DecidedBy::Indexer),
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

    #[test]
    fn unset_priority_comes_last() {
        let first = Rank {
            indexer_priority: Some(9),
            ..rank("x")
        };
        let unset = rank("y");
        assert_eq!(first.decided_by(&unset), DecidedBy::Indexer);
        assert!(first > unset);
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
            let quality = bowerbird_parser::for_kind(Kind::Show).parse(name).quality;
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
}
