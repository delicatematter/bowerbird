//! How acceptable Releases are ordered: the one ranking Decide, `release_explain` and a
//! shadowed choice share. Only the Tier decides whether a Release replaces a file
//! (`CompiledProfile::upgrade`); every rung below it only picks among Releases.

use std::cmp::{Ordering, Reverse};

use bowerbird_core::id::ReleaseId;
use bowerbird_core::text_enum;

text_enum! {
    /// The first rung of the ranking on which the chosen Release beat the next best.
    pub enum DecidedBy ("decided by") {
        /// No other Release was acceptable.
        Only = "only",
        /// It holds more Parts: a season pack over single episodes.
        Parts = "parts",
        /// A better Tier of the Profile.
        Tier = "tier",
        /// A PROPER or REPACK over the first release.
        Revision = "revision",
        /// More seeders, by order of magnitude.
        Seeders = "seeders",
        /// From the Indexer with the lower `priority`.
        Indexer = "indexer",
        /// The smaller file.
        Size = "size",
        /// Equal on every rung: the lower Release id, so the same Releases give the same pick.
        Tie = "tie",
    }
}

/// What a Release is ranked on. `Ord`: greater is better.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rank {
    /// Parts it holds, so a pack beats the singles it covers.
    pub parts: usize,
    /// The Profile's Tier, best being 0.
    pub tier: Option<usize>,
    /// Higher for a PROPER or REPACK.
    pub revision: u8,
    /// `None` when the Indexer did not say.
    pub seeders: Option<u32>,
    /// Its Indexer's `priority`: lower first, unset after every set one.
    pub indexer_priority: Option<u32>,
    /// Bytes per Part held.
    pub size: Option<u64>,
    /// The last tie-break, so the same Releases always give the same pick.
    pub release_id: ReleaseId,
}

impl Rank {
    /// The first rung on which `self` and `other` differ.
    pub fn decided_by(&self, other: &Rank) -> DecidedBy {
        self.first_difference(other)
            .map_or(DecidedBy::Tie, |(_, by)| by)
    }

    fn first_difference(&self, other: &Rank) -> Option<(Ordering, DecidedBy)> {
        let rungs = [
            (self.parts.cmp(&other.parts), DecidedBy::Parts),
            (tier(self).cmp(&tier(other)), DecidedBy::Tier),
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
                lower_first(self.size).cmp(&lower_first(other.size)),
                DecidedBy::Size,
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

fn tier(rank: &Rank) -> Reverse<usize> {
    Reverse(rank.tier.unwrap_or(usize::MAX))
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
fn lower_first<T: Ord>(value: Option<T>) -> Reverse<(bool, Option<T>)> {
    Reverse((value.is_none(), value))
}

#[cfg(test)]
mod tests {
    use bowerbird_core::id::IndexerId;

    use super::*;

    fn rank(name: &str) -> Rank {
        Rank {
            parts: 1,
            tier: Some(1),
            revision: 1,
            seeders: Some(50),
            indexer_priority: None,
            size: Some(10),
            release_id: ReleaseId::of(&IndexerId::new("a"), name),
        }
    }

    #[test]
    fn each_rung_decides_only_when_those_above_are_equal() {
        let base = rank("x");
        // A change that makes it better, the rung it is decided by, and one a rung above
        // that outweighs it.
        type Change = fn(&mut Rank);
        let cases: &[(Change, DecidedBy)] = &[
            (|r| r.parts = 2, DecidedBy::Parts),
            (|r| r.tier = Some(0), DecidedBy::Tier),
            (|r| r.revision = 2, DecidedBy::Revision),
            (|r| r.seeders = Some(100), DecidedBy::Seeders),
            (|r| r.indexer_priority = Some(1), DecidedBy::Indexer),
            (|r| r.size = Some(9), DecidedBy::Size),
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
    fn unset_priority_and_unknown_size_come_last() {
        let first = Rank {
            indexer_priority: Some(9),
            ..rank("x")
        };
        let unset = rank("y");
        assert_eq!(first.decided_by(&unset), DecidedBy::Indexer);
        assert!(first > unset);
        let sized = rank("x");
        let unknown = Rank {
            size: None,
            ..rank("y")
        };
        assert!(sized > unknown);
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
