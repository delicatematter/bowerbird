//! Tidy rules: which Titles are to delete, and when.

use std::collections::BTreeSet;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::config::{ConfigKind, ValidationError};
use crate::id::TidyRuleId;
use crate::plugin::ShowStatus;
use crate::span::Span;
use crate::tag::Tag;
use crate::tag_rule::{InLibrary, Known, RuleMatch, TagCondition, holds_in_library};
use crate::text_enum;
use crate::title::Kind;

/// If its conditions hold for a Title in the Library, the Title is listed under To delete.
///
/// A Title with the Tag `keep`, and a show that has not ended, is never listed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(extend("x-order" = ["name", "enabled", "match", "conditions", "delete", "delete_after"]))]
pub struct TidyRule {
    /// What people call it.
    #[schemars(example = "Watched films")]
    pub name: String,
    /// If it lists Titles.
    #[serde(default = "enabled")]
    pub enabled: bool,
    /// If all conditions must hold, or any one.
    #[serde(rename = "match", default = "all")]
    pub combine: RuleMatch,
    /// What to test: at least one.
    pub conditions: Vec<TagCondition>,
    /// Who deletes what it lists.
    ///
    /// `asks_first`: you. `by_itself`: the rule, within `tidy`'s limit. `when_space_runs_low`: the
    /// rule, within the same limit, only what a download of a Title with no file needs room for.
    #[serde(default = "asks_first")]
    pub delete: TidyDelete,
    /// How long a Title is listed before the rule deletes it.
    #[serde(default = "a_week")]
    pub delete_after: Span,
}

text_enum! {
    /// Who deletes what a Tidy rule lists.
    pub enum TidyDelete ("way to delete") {
        AsksFirst = "asks_first",
        ByItself = "by_itself",
        WhenSpaceRunsLow = "when_space_runs_low",
    }
}

fn enabled() -> bool {
    true
}

fn all() -> RuleMatch {
    RuleMatch::All
}

fn asks_first() -> TidyDelete {
    TidyDelete::AsksFirst
}

fn a_week() -> Span {
    Span::days(7)
}

/// The Tag that keeps a Title off every list.
pub const KEEP: &str = "keep";

impl TidyRule {
    /// Whether it reads a player's plays, so matches nothing while they are not fresh.
    pub fn reads_plays(&self) -> bool {
        (self.conditions.iter()).any(|condition| condition.fact.is_play())
    }

    /// Whether it lists a Title: `plays_fresh` while every syncing player answered the last read.
    pub fn matches(
        &self,
        title: &Known<'_>,
        tags: &[Tag],
        in_library: &InLibrary,
        plays_fresh: bool,
    ) -> bool {
        let running = title.kind == Kind::Show && title.status != Some(ShowStatus::Ended);
        !(self.conditions.is_empty()
            || running
            || is_kept(tags)
            || (self.reads_plays() && !plays_fresh))
            && holds_in_library(self.combine, &self.conditions, title, tags, in_library)
    }
}

pub fn is_kept(tags: &[Tag]) -> bool {
    tags.iter().any(|tag| tag.key().eq(KEEP.chars()))
}

impl ConfigKind for TidyRule {
    const KEY: &'static str = "tidy_rule";
    const FOLDER: &'static str = "tidy_rules";
    type Id = TidyRuleId;

    fn validate(&self) -> Vec<ValidationError> {
        let mut errors = Vec::new();
        if self.name.trim().is_empty() {
            errors.push(ValidationError::new("name", "a name"));
        }
        if self.conditions.is_empty() {
            errors.push(ValidationError::new("conditions", "at least one condition"));
        }
        // A rule saved never deletes the same day.
        if self.delete_after < Span::days(1) {
            errors.push(ValidationError::new("delete_after", "at least 1 day"));
        }
        for (i, condition) in self.conditions.iter().enumerate() {
            errors.extend(condition.validate(&format!("conditions.{i}")));
        }
        errors
    }
}

/// How much the rules delete by themselves, all of them together.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TidyLimit {
    pub bytes: Option<u64>,
    pub titles: Option<u32>,
    /// Counted over this many seconds back from a deletion.
    pub window: i64,
}

/// A Title a rule deleted, or may.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Deletion {
    /// Unix seconds: when it went, or the soonest it may.
    pub at: i64,
    pub bytes: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Deletes {
    /// Unix seconds: no sooner.
    At(i64),
    /// Larger than the limit alone.
    OverLimit,
    /// There is no limit, so no rule deletes.
    NoLimit,
}

impl TidyLimit {
    fn is_set(&self) -> bool {
        self.bytes.is_some() || self.titles.is_some()
    }

    /// Whether `more` fits at `at` beside what went in the window before it.
    pub fn allows(&self, gone: &[Deletion], more: &[u64], at: i64) -> bool {
        let recent = || {
            (gone.iter())
                .filter(|one| one.at > at.saturating_sub(self.window))
                .map(|one| one.bytes)
                .chain(more.iter().copied())
        };
        self.is_set()
            && (self.bytes).is_none_or(|most| recent().fold(0, u64::saturating_add) <= most)
            && (self.titles).is_none_or(|most| recent().count() <= most as usize)
    }

    /// When each of `waiting`, in the order they go, is deleted: none before one ahead of it.
    pub fn schedule(&self, gone: &[Deletion], waiting: &[Deletion], now: i64) -> Vec<Deletes> {
        if !self.is_set() {
            return vec![Deletes::NoLimit; waiting.len()];
        }
        let mut gone = gone.to_vec();
        let mut at = now;
        (waiting.iter())
            .map(|one| {
                if !self.allows(&[], &[one.bytes], at) {
                    return Deletes::OverLimit;
                }
                at = at.max(one.at);
                while !self.allows(&gone, &[one.bytes], at) {
                    // Room comes back as the oldest one in the window leaves it.
                    let oldest = (gone.iter())
                        .map(|one| one.at.saturating_add(self.window))
                        .filter(|leaves| *leaves > at)
                        .min();
                    let Some(leaves) = oldest else { break };
                    at = leaves;
                }
                gone.push(Deletion { at, ..*one });
                Deletes::At(at)
            })
            .collect()
    }
}

/// A Title that could go to make room.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Candidate {
    /// What deleting it frees.
    pub bytes: u64,
    /// Seconds since its last play, or since it came when never played.
    pub unused: u64,
}

/// `candidates` by index, the first to delete first: the larger, and the longer unused.
/// The one place that says so, for Make room and for rules that delete when space runs low.
pub fn rank_for_room(candidates: &[Candidate]) -> Vec<usize> {
    let score = |at: &usize| {
        (candidates.get(*at)).map_or(0, |one| u128::from(one.bytes) * u128::from(one.unused))
    };
    let mut ranked: Vec<usize> = (0..candidates.len()).collect();
    ranked.sort_by_key(|at| std::cmp::Reverse(score(at)));
    ranked
}

/// Those of `ranked` to delete to free `needs`: down the list until it is reached, then without
/// any that is not needed, the last ranked left out first. All of them when they free too little.
pub fn pick_for_room(candidates: &[Candidate], ranked: &[usize], needs: u64) -> BTreeSet<usize> {
    let bytes = |at: usize| candidates.get(at).map_or(0, |one| one.bytes);
    let mut picked = BTreeSet::new();
    let mut sum = 0u64;
    for at in ranked {
        if sum >= needs {
            break;
        }
        sum = sum.saturating_add(bytes(*at));
        picked.insert(*at);
    }
    for at in ranked.iter().rev() {
        if picked.contains(at) && sum.saturating_sub(bytes(*at)) >= needs {
            sum -= bytes(*at);
            picked.remove(at);
        }
    }
    picked
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plugin::TitleFacts;
    use crate::tag_rule::{RuleFact, RuleTest, Watched};

    const DAY: i64 = 86_400;
    const GB: u64 = 1_000_000_000;

    fn rule(conditions: &[(RuleFact, RuleTest, &str)]) -> TidyRule {
        TidyRule {
            name: "Old".into(),
            enabled: true,
            combine: RuleMatch::All,
            conditions: (conditions.iter())
                .map(|(fact, test, value)| TagCondition {
                    fact: *fact,
                    test: *test,
                    values: vec![(*value).into()],
                })
                .collect(),
            delete: TidyDelete::AsksFirst,
            delete_after: a_week(),
        }
    }

    fn film() -> InLibrary {
        InLibrary {
            bytes: 60 * GB,
            arrived_ago: Some(400 * 86_400),
            watched_ago: Some(8 * 86_400),
            watched: Some(Watched::All),
            watched_by: BTreeSet::from(["Anna".into()]),
        }
    }

    fn matches(rule: &TidyRule, kind: Kind, status: Option<ShowStatus>, tags: &[&str]) -> bool {
        let facts = TitleFacts::default();
        let title = Known {
            kind,
            year: None,
            status,
            facts: Some(&facts),
        };
        let tags: Vec<Tag> = tags.iter().filter_map(|tag| Tag::new(tag)).collect();
        rule.matches(&title, &tags, &film(), true)
    }

    #[test]
    fn each_library_fact_is_tested_and_one_not_known_never_holds() {
        use RuleFact::{Arrived, LastWatched, Size, Watched as Seen, WatchedBy};
        use RuleTest::{From, Is, Over, To};
        let facts = TitleFacts::default();
        let title = Known {
            kind: Kind::Film,
            year: None,
            status: None,
            facts: Some(&facts),
        };
        for (fact, test, value, holds) in [
            (Arrived, Over, "1 year", true),
            (Arrived, Over, "14 months", false),
            (LastWatched, Over, "7 days", true),
            (LastWatched, Over, "2 weeks", false),
            (Size, From, "60GB", true),
            (Size, From, "60.1GB", false),
            (Size, To, "0.06TB", true),
            (Seen, Is, "all", true),
            (Seen, Is, "never", false),
            (WatchedBy, Is, "anna", true),
            (WatchedBy, Is, "ben", false),
        ] {
            let rule = rule(&[(fact, test, value)]);
            assert!(rule.validate().is_empty(), "{fact} {value}");
            assert_eq!(
                rule.matches(&title, &[], &film(), true),
                holds,
                "{fact} {value}"
            );
            let unknown = InLibrary::default();
            if fact != Size {
                assert!(
                    !rule.matches(&title, &[], &unknown, true),
                    "{fact} not known"
                );
            }
        }
    }

    #[test]
    fn a_kept_title_and_a_show_still_running_are_never_listed() {
        let any = rule(&[(RuleFact::Size, RuleTest::From, "1GB")]);
        let ended = Some(ShowStatus::Ended);
        for (kind, status, tags, listed) in [
            (Kind::Film, None, &["drama"][..], true),
            (Kind::Film, None, &["Keep"], false),
            (Kind::Show, ended, &[], true),
            (Kind::Show, ended, &["keep"], false),
            (Kind::Show, Some(ShowStatus::Continuing), &[], false),
            (Kind::Show, None, &[], false),
        ] {
            assert_eq!(
                matches(&any, kind, status, tags),
                listed,
                "{kind} {status:?} {tags:?}"
            );
        }
    }

    #[test]
    fn a_rule_that_reads_plays_lists_nothing_while_they_are_not_fresh() {
        let facts = TitleFacts::default();
        let title = Known {
            kind: Kind::Film,
            year: None,
            status: None,
            facts: Some(&facts),
        };
        let mut plays = rule(&[
            (RuleFact::Size, RuleTest::From, "1GB"),
            (RuleFact::Watched, RuleTest::Is, "all"),
        ]);
        plays.combine = RuleMatch::Any;
        assert!(plays.matches(&title, &[], &film(), true));
        assert!(!plays.matches(&title, &[], &film(), false));
        let size = rule(&[(RuleFact::Size, RuleTest::From, "1GB")]);
        assert!(size.matches(&title, &[], &film(), false));
    }

    #[test]
    fn a_rule_that_would_list_everything_or_reads_nonsense_is_refused() {
        assert_eq!(rule(&[]).validate()[0].field, "conditions");
        for (fact, test, value) in [
            (RuleFact::Arrived, RuleTest::Over, "0 days"),
            (RuleFact::Arrived, RuleTest::Over, "7"),
            (RuleFact::Arrived, RuleTest::Is, "7 days"),
            (RuleFact::Size, RuleTest::From, "big"),
            (RuleFact::Watched, RuleTest::IsNot, "all"),
            (RuleFact::Year, RuleTest::Over, "1999"),
        ] {
            assert!(
                !rule(&[(fact, test, value)]).validate().is_empty(),
                "{fact} {test} {value}"
            );
        }
    }

    fn limit(gb: Option<u64>, titles: Option<u32>) -> TidyLimit {
        TidyLimit {
            bytes: gb.map(|gb| gb * GB),
            titles,
            window: 7 * DAY,
        }
    }

    fn of(all: &[(i64, u64)]) -> Vec<Deletion> {
        let one = |(day, gb): &(i64, u64)| Deletion {
            at: day * DAY,
            bytes: gb * GB,
        };
        all.iter().map(one).collect()
    }

    #[test]
    fn deletions_wait_for_room_in_the_one_limit() {
        use Deletes::{At, NoLimit, OverLimit};
        let day = |day: i64| At(day * DAY);
        for (limit, gone, waiting, on) in [
            (
                limit(Some(50), None),
                &[][..],
                &[(20, 40), (20, 10)][..],
                vec![day(20), day(20)],
            ),
            (
                limit(Some(50), None),
                &[],
                &[(20, 40), (20, 11)],
                vec![day(20), day(27)],
            ),
            (
                limit(Some(50), None),
                &[(18, 45)],
                &[(20, 10)],
                vec![day(25)],
            ),
            (
                limit(Some(50), None),
                &[(12, 45)],
                &[(20, 10)],
                vec![day(20)],
            ),
            (
                limit(Some(50), None),
                &[],
                &[(20, 51), (20, 10)],
                vec![OverLimit, day(20)],
            ),
            (
                limit(None, Some(1)),
                &[],
                &[(19, 1), (30, 1)],
                vec![day(20), day(30)],
            ),
            (
                limit(Some(50), Some(1)),
                &[],
                &[(20, 1), (20, 1)],
                vec![day(20), day(27)],
            ),
            (limit(None, None), &[], &[(20, 1)], vec![NoLimit]),
        ] {
            let planned = limit.schedule(&of(gone), &of(waiting), 20 * DAY);
            assert_eq!(planned, on, "{limit:?} {gone:?} {waiting:?}");
        }
        assert!(
            !limit(None, None).allows(&[], &[], 0),
            "no limit, no deletion"
        );
    }

    #[test]
    fn room_is_made_from_the_large_and_long_unused_and_no_more_than_needed() {
        let months = |(gb, months): (u64, u64)| Candidate {
            bytes: gb * GB,
            unused: months * 30 * 86_400,
        };
        let all = [(142, 16), (88, 21), (56, 26), (31, 30), (96, 9), (20, 40)].map(months);
        let ranked = rank_for_room(&all);
        assert_eq!(ranked, [0, 1, 2, 3, 4, 5]);
        for (needs, picked) in [
            (300, vec![0, 1, 2, 3]),
            (286, vec![0, 1, 2]),
            // Reaching 90 with the first alone.
            (90, vec![0]),
            // 142 + 88 reach 200, and neither can go.
            (200, vec![0, 1]),
            (0, vec![]),
            (9_999, vec![0, 1, 2, 3, 4, 5]),
        ] {
            let got = pick_for_room(&all, &ranked, needs * GB);
            assert_eq!(got.into_iter().collect::<Vec<_>>(), picked, "{needs}");
        }
        // The first is not needed once the second, larger one, is in.
        let two = [(30, 100), (100, 10)].map(months);
        let got = pick_for_room(&two, &rank_for_room(&two), 100 * GB);
        assert_eq!(got, BTreeSet::from([1]));
    }
}
