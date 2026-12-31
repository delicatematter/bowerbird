use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::id::{IndexerId, JobId, PartId, ProfileId};
use crate::parsed_release::Quality;
use crate::text_enum;

text_enum! {
    /// Why `decide` rejected a release.
    pub enum RuledOut ("ruled out") {
        /// Holds none of the Job's Parts, names no episode, or holds a Part it must not.
        Parts = "parts",
        /// A season pack that holds an episode left out by hand (4.4).
        LeftOut = "left_out",
        /// A Refusal for a Part it holds.
        Refused = "refused",
        /// A Rule rejected it; `rules` says which.
        Rules = "rules",
        /// It meets no Level of the Profile, or is a cam or the like.
        NoLevel = "no_level",
        /// It would not be better than a file already there.
        NotUpgrade = "not_upgrade",
        /// A season pack while only one episode of its season is missing: that episode's
        /// own Release is waited for.
        OneMissing = "one_missing",
        /// A pack of several seasons while a narrower Release holds what it would bring, or
        /// that brings none of the Job's own episodes (4.5).
        Narrower = "narrower",
        /// Its numbers read as different episodes in the show's Episode orders, and nothing
        /// in it says which.
        Unsure = "unsure",
    }
}

text_enum! {
    /// What a failed job came to; served only for failed jobs. Failed is only for the unexpected.
    pub enum JobOutcome ("job outcome") {
        /// The Trackers asked listed nothing for its Parts.
        NothingFound = "nothing_found",
        /// Releases were judged and none fit.
        NoneFit = "none_fit",
        /// A person's Cancel and remove ended it.
        Canceled = "canceled",
        /// Something unexpected: an error, no Tracker answered, a file that would not place.
        Failed = "failed",
    }
}

/// What a `decide` that took nothing saw: the failed `choose` step's detail, and what
/// `title_read` and `title_list_wanted` answer for a want's missing parts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Missed {
    pub job_id: JobId,
    /// The parts the job looked for.
    pub part_ids: Vec<PartId>,
    pub profile_id: ProfileId,
    /// Distinct releases judged: one two indexers offered counts once.
    pub releases: usize,
    /// Indexers that answered this search, or whose releases were judged (by feed or
    /// collected earlier). 0 with none unsearched is no indexer asked; `releases` 0 with
    /// some answering is Nothing found.
    pub asked: usize,
    /// Why none was taken, the cause of most releases first.
    pub causes: Vec<MissCause>,
    /// The best release that missed, absent when none held the parts.
    pub best: Option<BestMissed>,
    /// Indexers that could not be searched, so `releases` may be short.
    pub unsearched: Vec<IndexerId>,
    /// The parts every release that held them held only as unsure: their page says Unsure.
    #[serde(default)]
    pub unsure: Vec<PartId>,
    /// Why none was taken, in a few words: `3 found, outside the profile, 1 with no seeders`.
    // Rewritten on every read, so older steps get it.
    #[serde(default, skip_deserializing)]
    pub lead: String,
    /// What each search asked and how many releases it brought, so an empty site reads
    /// apart from a query it does not understand.
    #[serde(default)]
    pub terms: Vec<SearchTerms>,
    /// What the search came to: `failed` when no tracker answered.
    // Rewritten on every read, like `lead`.
    #[serde(default, skip_deserializing)]
    pub outcome: Option<JobOutcome>,
}

text_enum! {
    /// Why a tracker's search failed.
    pub enum SearchFailure ("search failure") {
        /// The site refused the key or the sign-in.
        Refused = "refused",
        /// The site gave no answer.
        Unanswered = "unanswered",
        /// Its Rate limit, or a pause the site asked for, holds the search back.
        RateLimited = "rate_limited",
        QuotaSpent = "quota_spent",
        /// The site answered, and its Adapter could not read it.
        Unreadable = "unreadable",
        Failed = "failed",
    }
}

/// One search of one tracker. A tracker failed when each of its searches did.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SearchTerms {
    pub indexer_id: IndexerId,
    /// The words or filter the search sent: `Made Up Show S01E07`. Null when its adapter names
    /// none.
    pub terms: Option<String>,
    /// The releases it brought.
    // Terms stored by an older build were kept only for a search that found nothing.
    #[serde(default)]
    pub releases: usize,
    /// Absent when it was answered.
    // An older build stored none that failed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failed: Option<SearchFailure>,
}

impl Missed {
    /// No Tracker answered: nothing was searched, so it failed. Some answered: a Tracker
    /// that could not be asked beside them does not fail the search.
    pub fn outcome(&self) -> JobOutcome {
        if self.asked == 0 {
            JobOutcome::Failed
        } else if self.releases == 0 {
            JobOutcome::NothingFound
        } else {
            JobOutcome::NoneFit
        }
    }

    /// Writes `lead` and `outcome` from its facts. Pages add `terms`, `best` and `unsearched`
    /// with Trackers by name (`MissedWords` in the UI).
    pub fn write_words(&mut self) {
        self.outcome = Some(self.outcome());
        let holding: Vec<&MissCause> = (self.causes.iter())
            .filter(|cause| !matches!(cause.ruled_out, RuledOut::Parts | RuledOut::LeftOut))
            .collect();
        let unsearched: Vec<&str> = self.unsearched.iter().map(IndexerId::as_str).collect();
        let unsearched = unsearched.join(", ");
        let none_answered = self.releases == 0 && self.asked == 0 && !self.unsearched.is_empty();
        self.lead = match self.causes.as_slice() {
            _ if none_answered => format!("Not searched: {unsearched}"),
            _ if self.asked == 0 => "No tracker".to_owned(),
            _ if self.releases == 0 => "Nothing found".to_owned(),
            _ if matches!(holding.as_slice(), [only] if only.ruled_out == RuledOut::OneMissing) => {
                "Only season packs, 1 episode missing".to_owned()
            }
            causes => {
                let groups: Vec<String> = (causes.iter())
                    .map(|cause| {
                        let why = match (cause.ruled_out, cause.releases) {
                            (RuledOut::LeftOut, 1) => "season pack holds episodes left out",
                            (RuledOut::OneMissing, 1) => "season pack, 1 episode missing",
                            (ruled_out, _) => ruled_out.words(cause.rule.as_deref()),
                        };
                        format!("{} {why}", cause.releases)
                    })
                    .collect();
                groups.join(", ")
            }
        };
    }
}

/// [`RuledOut::NotUpgrade`] of the file held itself, and of one that reads as it.
pub const SAME_FILE: &str = "Same file";
pub const SAME_FILE_ASKED: &str = "Same file?";

impl RuledOut {
    /// `words` say [`Self::NotUpgrade`], in any of its ways.
    pub fn is_not_upgrade(words: &str) -> bool {
        [Self::NotUpgrade.short(None), SAME_FILE, SAME_FILE_ASKED].contains(&words)
    }

    /// Why it was ruled out, in a word or two, as a pill: `No seeders`. `rule` is the Rule
    /// that turned it down, when `self` is `Rules`.
    pub fn short(self, rule: Option<&str>) -> &'static str {
        match self {
            Self::Parts => "Other episodes",
            Self::LeftOut => "Left out",
            Self::Refused => "Refused",
            Self::NoLevel => "Outside the profile",
            Self::NotUpgrade => "Not better",
            Self::OneMissing => "1 episode missing",
            Self::Narrower => "Smaller pack fits",
            Self::Unsure => "Unsure",
            Self::Rules => rule_words(rule).short,
        }
    }

    /// Why Releases were ruled out, after their count: `3 found, outside the profile`. `rule` is the
    /// Rule that turned them down, when `self` is `Rules`.
    pub fn words(self, rule: Option<&str>) -> &'static str {
        match self {
            Self::Parts => "for other episodes",
            Self::LeftOut => "season packs hold episodes left out",
            Self::Refused => "already refused",
            Self::NoLevel => "found, outside the profile",
            Self::NotUpgrade => "no better than the existing file",
            Self::OneMissing => "season packs, 1 episode missing",
            Self::Narrower => "packs of several seasons, a smaller one first",
            Self::Unsure => "with unclear episode numbers",
            Self::Rules => rule_words(rule).after_count,
        }
    }
}

/// A Rule's reject, as a pill and after a count.
struct RuleWords {
    short: &'static str,
    after_count: &'static str,
}

fn rule_words(rule: Option<&str>) -> RuleWords {
    let (short, after_count) = match rule {
        Some("title_match") => ("Other title", "for another show or film"),
        Some("same_named") => ("Same name", "fit more than one title"),
        Some("min_seeders") => ("No seeders", "with no seeders"),
        Some("languages") => ("Other language", "in other languages"),
        Some("reject_hardcoded_subs") => ("Hardcoded subs", "with hardcoded subtitles"),
        Some("reject_3d") => ("3D", "in 3D"),
        Some("reject_extras") => ("Extras", "of extras"),
        Some("reject_disc") => ("Disc image", "disc images"),
        _ => ("Ruled out", "turned down by a rule"),
    };
    RuleWords { short, after_count }
}

/// Distinct releases ruled out for one reason.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct MissCause {
    pub ruled_out: RuledOut,
    /// The rule, when `ruled_out` is `rules`.
    pub rule: Option<String>,
    pub releases: usize,
}

/// The release that came closest, never one of another title: meeting the best level, else
/// of the highest resolution, then the largest.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct BestMissed {
    pub release_name: String,
    /// Size per part.
    pub quality: Quality,
    pub ruled_out: RuledOut,
    /// The rule, when `ruled_out` is `rules`.
    pub rule: Option<String>,
    /// In words, as its `rule chain` step says it.
    pub reason: String,
    /// When it met no level, why, read after its quality, with the numbers for the title in
    /// hand: `32.9GB/h, max 28GB/h`.
    #[serde(default)]
    pub lacked: Option<String>,
    /// A file the title holds came from this release, by what the import stored. Absent on a
    /// step stored by an older build.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub held: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A closest Release stored by the fixture's first build has no `held`.
    #[test]
    fn a_best_stored_without_held_still_reads() {
        let stored = r#"{"release_name":"Salt.Meridian.2021.480p-GRP","quality":{"source":"web_dl","resolution":"1080p","modifier":null,"codec":null,"hdr":null,"audio":null,"size":4000000000},"ruled_out":"no_level","rule":"level","reason":"meets no level","lacked":"1080p"}"#;
        let old: BestMissed = serde_json::from_str(stored).expect("a stored best reads");
        assert!(!old.held);
        assert!(!serde_json::to_string(&old).unwrap().contains("held"));
        let held = stored.replace(r#""lacked":"1080p""#, r#""lacked":"1080p","held":true"#);
        assert!(serde_json::from_str::<BestMissed>(&held).unwrap().held);
    }

    fn missed(releases: usize, causes: Vec<MissCause>) -> Missed {
        Missed {
            job_id: JobId::generate(),
            part_ids: Vec::new(),
            profile_id: ProfileId::new("hd"),
            releases,
            asked: 1,
            causes,
            best: None,
            unsearched: Vec::new(),
            unsure: Vec::new(),
            lead: String::new(),
            terms: Vec::new(),
            outcome: None,
        }
    }

    fn cause(ruled_out: RuledOut, rule: Option<&str>, releases: usize) -> MissCause {
        MissCause {
            ruled_out,
            rule: rule.map(str::to_owned),
            releases,
        }
    }

    // vocabulary.md, "Miss reasons".
    #[test]
    fn missed_reasons_read_as_words() {
        let mut some = missed(
            17,
            vec![
                cause(RuledOut::NoLevel, None, 12),
                cause(RuledOut::Rules, Some("languages"), 4),
                cause(RuledOut::Refused, None, 1),
            ],
        );
        some.write_words();
        assert_eq!(
            some.lead,
            "12 found, outside the profile, 4 in other languages, 1 already refused"
        );

        let mut one = missed(3, vec![cause(RuledOut::NoLevel, None, 3)]);
        one.write_words();
        assert_eq!(one.lead, "3 found, outside the profile", "no profile id");

        for (ruled_out, rule, words, short) in [
            (
                RuledOut::Parts,
                None,
                "for other episodes",
                "Other episodes",
            ),
            (RuledOut::Refused, None, "already refused", "Refused"),
            (
                RuledOut::NoLevel,
                None,
                "found, outside the profile",
                "Outside the profile",
            ),
            (
                RuledOut::NotUpgrade,
                None,
                "no better than the existing file",
                "Not better",
            ),
            (
                RuledOut::OneMissing,
                None,
                "season packs, 1 episode missing",
                "1 episode missing",
            ),
            (
                RuledOut::Unsure,
                None,
                "with unclear episode numbers",
                "Unsure",
            ),
            (
                RuledOut::Rules,
                Some("title_match"),
                "for another show or film",
                "Other title",
            ),
            (
                RuledOut::Rules,
                Some("languages"),
                "in other languages",
                "Other language",
            ),
        ] {
            assert_eq!(ruled_out.words(rule), words);
            assert_eq!(ruled_out.short(rule), short);
        }
    }

    /// A pack holding an episode left out reads as its own cause, one pack or many.
    #[test]
    fn packs_holding_left_out_episodes_read_as_their_own_cause() {
        for (releases, lead) in [
            (1, "1 season pack holds episodes left out"),
            (4, "4 season packs hold episodes left out"),
        ] {
            let mut packs = missed(releases, vec![cause(RuledOut::LeftOut, None, releases)]);
            packs.write_words();
            assert_eq!(packs.lead, lead);
        }
        assert_eq!(RuledOut::LeftOut.short(None), "Left out");
    }

    /// Beside another cause, one pack missing an episode reads in the singular.
    #[test]
    fn one_pack_missing_an_episode_beside_another_cause_reads_singular() {
        for (packs, lead) in [
            (
                1,
                "3 found, outside the profile, 1 season pack, 1 episode missing",
            ),
            (
                2,
                "3 found, outside the profile, 2 season packs, 1 episode missing",
            ),
        ] {
            let mut missed = missed(
                3 + packs,
                vec![
                    cause(RuledOut::NoLevel, None, 3),
                    cause(RuledOut::OneMissing, None, packs),
                ],
            );
            missed.write_words();
            assert_eq!(missed.lead, lead);
        }
    }

    /// Terms stored before `releases` existed still read.
    #[test]
    fn stored_terms_without_releases_read_as_none_brought() {
        let terms: SearchTerms =
            serde_json::from_str(r#"{"indexer_id":"site","terms":"tt0000042"}"#)
                .expect("an older body reads");
        assert_eq!(terms.releases, 0);
    }
}
