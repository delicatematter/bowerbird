//! How acceptable Releases are ordered: the one ranking Decide and `release_explain`
//! share. Only `CompiledProfile::upgrade` decides whether a Release replaces
//! a file; every rung here only picks among Releases.

use std::cmp::{Ordering, Reverse};
use std::collections::{HashMap, HashSet};

use bowerbird_core::id::{IndexerId, ReleaseId};
use bowerbird_core::{Hdr, Kind, Language, Languages, Source, Spoken, text_enum};

use crate::compiled_profile::Fit;

text_enum! {
    /// The first rung of the ranking on which the chosen Release beat the next best.
    pub enum DecidedBy ("decided by") {
        /// No other Release was acceptable.
        Only = "only",
        /// It holds more Parts: a season pack over single episodes.
        Parts = "parts",
        /// A better Level of the Profile.
        Level = "level",
        /// In a better language standing: earlier on `engine.languages`, or alone.
        Language = "language",
        /// From a Tracker preferred for the Title.
        Preferred = "preferred",
        /// Not a broadcast capture where the other is.
        Capture = "capture",
        /// Not upscaled where the other is (#2650).
        Upscaled = "upscaled",
        /// HDR where the other has none, in a Level that prefers HDR.
        Hdr = "hdr",
        /// HDR with a base layer where the other is Dolby Vision alone, in a Level that
        /// prefers HDR.
        HdrBase = "hdr_base",
        /// On target where the other is not.
        OnTarget = "on_target",
        /// Closer to the Level's target.
        Distance = "distance",
        /// Larger, as close to the target or with no target.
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

/// The Trackers' rungs for one Title: each one's `priority`, and those preferred for it.
#[derive(Debug, Clone, Default)]
pub struct TrackerOrder {
    /// Where a Tracker set one.
    pub priorities: HashMap<IndexerId, u32>,
    /// Its `searching.preferred_for` matches the Title.
    pub preferred: HashSet<IndexerId>,
}

impl TrackerOrder {
    pub fn priority(&self, id: &IndexerId) -> Option<u32> {
        self.priorities.get(id).copied()
    }

    pub fn preferred(&self, id: &IndexerId) -> bool {
        self.preferred.contains(id)
    }
}

/// What a Release is ranked on. `Ord`: greater is better.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rank {
    /// Parts it holds, so a pack beats the singles it covers.
    pub parts: usize,
    /// The Level it meets.
    pub fit: Option<Fit>,
    /// Its language standing, as [`standing`] orders it.
    pub language: Spoken,
    /// From a Tracker preferred for the Title.
    pub preferred: bool,
    /// See [`capture`].
    pub capture: bool,
    /// Its name says upscaled: it ranks after every Release of its Level that is not.
    pub upscaled: bool,
    /// See [`hdr_base`]. Counts only where `Fit::hdr_preferred`.
    pub hdr_base: bool,
    /// Higher for a PROPER or REPACK.
    pub revision: u8,
    /// `None` when the Indexer did not say.
    pub seeders: Option<u32>,
    /// Its Indexer's `priority`: lower first, unset after every set one.
    pub indexer_priority: Option<u32>,
    /// The last tie-break, so the same Releases always give the same pick.
    pub release_id: ReleaseId,
}

impl Rank {
    /// A Release a choosing Job kept, named `name`, with its category's language. Kept per
    /// Part, so the Parts rung ties at 0.
    #[allow(
        clippy::too_many_arguments,
        reason = "a stored row's columns and the Title's two orders"
    )]
    pub fn collected(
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
        Rank {
            parts: 0,
            fit: Some(fit),
            language: languages.spoken_of(&parsed.languages, parsed.several_tracks),
            preferred: order.preferred(indexer_id),
            capture: capture(parsed.quality.source),
            upscaled: parsed.quality.upscaled,
            hdr_base: hdr_base(parsed.quality.hdr),
            revision: parsed.revision.version,
            seeders,
            indexer_priority: order.priority(indexer_id),
            release_id,
        }
    }

    /// The first rung on which `self` and `other` differ.
    pub fn decided_by(&self, other: &Rank) -> DecidedBy {
        self.first_difference(other)
            .map_or(DecidedBy::Tie, |(_, by)| by)
    }

    fn first_difference(&self, other: &Rank) -> Option<(Ordering, DecidedBy)> {
        let (mine, theirs) = (self.fit.as_ref(), other.fit.as_ref());
        let rungs = [
            (self.parts.cmp(&other.parts), DecidedBy::Parts),
            (level(mine).cmp(&level(theirs)), DecidedBy::Level),
            (
                standing(self.language).cmp(&standing(other.language)),
                DecidedBy::Language,
            ),
            (self.preferred.cmp(&other.preferred), DecidedBy::Preferred),
            (other.capture.cmp(&self.capture), DecidedBy::Capture),
            (other.upscaled.cmp(&self.upscaled), DecidedBy::Upscaled),
            (hdr(mine).cmp(&hdr(theirs)), DecidedBy::Hdr),
            (
                (hdr(mine) && self.hdr_base).cmp(&(hdr(theirs) && other.hdr_base)),
                DecidedBy::HdrBase,
            ),
            (on_target(mine).cmp(&on_target(theirs)), DecidedBy::OnTarget),
            (
                lower_first(mine.and_then(|f| f.distance))
                    .cmp(&lower_first(theirs.and_then(|f| f.distance))),
                DecidedBy::Distance,
            ),
            (larger(mine).cmp(&larger(theirs)), DecidedBy::Size),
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

/// HDR with a base layer (HDR10, HDR10+ or HLG, alone or under Dolby Vision): it plays
/// right on a screen without Dolby Vision, where Dolby Vision alone shows wrong colors
/// (#2253).
pub fn hdr_base(hdr: Option<Hdr>) -> bool {
    hdr.is_some_and(|hdr| {
        let (_, base) = hdr.facts();
        base.is_some()
    })
}

fn level(fit: Option<&Fit>) -> Reverse<usize> {
    Reverse(fit.map_or(usize::MAX, |fit| fit.level))
}

fn hdr(fit: Option<&Fit>) -> bool {
    fit.is_some_and(|fit| fit.hdr_preferred)
}

fn on_target(fit: Option<&Fit>) -> bool {
    fit.is_some_and(|fit| fit.on_target)
}

fn larger(fit: Option<&Fit>) -> Option<u64> {
    fit.and_then(|fit| fit.bytes_per_hour)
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

/// Better language standing, greater first: a language earlier on `engine.languages`, then
/// at the same place one held alone over one beside another (#2103). The one order both
/// choosing and replacing compare.
pub fn standing(spoken: Spoken) -> impl Ord {
    (lower_first(spoken.place), spoken.alone)
}

/// Greater for a smaller value, least for none.
pub(crate) fn lower_first<T: Ord>(value: Option<T>) -> Reverse<(bool, Option<T>)> {
    Reverse((value.is_none(), value))
}

#[cfg(test)]
mod tests {
    use bowerbird_core::id::IndexerId;

    use super::*;

    const GB: u64 = 1_000_000_000;

    fn rank(name: &str) -> Rank {
        Rank {
            parts: 1,
            fit: Some(Fit {
                level: 1,
                on_target: false,
                distance: Some(5 * GB),
                bytes_per_hour: Some(15 * GB),
                hdr_preferred: false,
            }),
            language: Spoken {
                language: Language::Hungarian,
                place: Some(1),
                alone: false,
            },
            preferred: false,
            capture: true,
            upscaled: true,
            hdr_base: false,
            revision: 1,
            seeders: Some(50),
            indexer_priority: None,
            release_id: ReleaseId::of(&IndexerId::new("a"), name),
        }
    }

    fn fit(rank: &mut Rank) -> &mut Fit {
        rank.fit.as_mut().unwrap()
    }

    #[test]
    fn each_rung_decides_only_when_those_above_are_equal() {
        let base = rank("x");
        // A change that makes it better, the rung it is decided by, and one a rung above
        // that outweighs it.
        type Change = fn(&mut Rank);
        let cases: &[(Change, DecidedBy)] = &[
            (|r| r.parts = 2, DecidedBy::Parts),
            (|r| fit(r).level = 0, DecidedBy::Level),
            (|r| r.language.place = Some(0), DecidedBy::Language),
            (|r| r.language.alone = true, DecidedBy::Language),
            (|r| r.preferred = true, DecidedBy::Preferred),
            (|r| r.capture = false, DecidedBy::Capture),
            (|r| r.upscaled = false, DecidedBy::Upscaled),
            (|r| fit(r).hdr_preferred = true, DecidedBy::Hdr),
            (|r| fit(r).on_target = true, DecidedBy::OnTarget),
            (|r| fit(r).distance = Some(GB), DecidedBy::Distance),
            (|r| fit(r).bytes_per_hour = Some(25 * GB), DecidedBy::Size),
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

    /// #2253: inside the HDR line a base ranks before Dolby Vision alone, Dolby Vision alone
    /// still before no HDR, and the base counts only where HDR does.
    #[test]
    fn a_base_ranks_before_dolby_vision_alone_only_inside_the_hdr_line() {
        let hdr = |hdr_preferred, hdr_base| {
            let mut rank = rank("x");
            fit(&mut rank).hdr_preferred = hdr_preferred;
            rank.hdr_base = hdr_base;
            rank
        };
        let (base, alone, none) = (hdr(true, true), hdr(true, false), hdr(false, false));
        assert!(base > alone);
        assert_eq!(base.decided_by(&alone), DecidedBy::HdrBase);
        assert!(alone > none);
        assert_eq!(alone.decided_by(&none), DecidedBy::Hdr);
        assert_eq!(hdr(false, true).decided_by(&none), DecidedBy::Tie);
        let on_target = {
            let mut rank = alone.clone();
            fit(&mut rank).on_target = true;
            rank
        };
        assert_eq!(base.decided_by(&on_target), DecidedBy::HdrBase);
        let preferred = Rank {
            preferred: true,
            ..alone
        };
        assert!(preferred > base);
        assert_eq!(preferred.decided_by(&base), DecidedBy::Preferred);
    }

    #[test]
    fn without_a_target_the_larger_wins() {
        let without = |bytes| Rank {
            fit: Some(Fit {
                level: 0,
                on_target: false,
                distance: None,
                bytes_per_hour: Some(bytes),
                hdr_preferred: false,
            }),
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
}
