use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::id::{IndexerId, JobId, PartId, ProfileId};
use crate::parsed_release::Quality;
use crate::text_enum;

text_enum! {
    /// Why Decide rejected a Release.
    pub enum RuledOut ("ruled out") {
        /// Holds none of the Job's Parts, names no episode, or holds a Part it must not.
        Parts = "parts",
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
        /// Its numbers read as different episodes in the show's Episode orders, and nothing
        /// in it says which.
        Unsure = "unsure",
    }
}

/// What a Decide that took nothing saw: the failed `choose` step's detail, and what
/// `want_get` and `want_list` answer for a Want's missing Parts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Missed {
    pub job_id: JobId,
    /// The Parts the Job looked for.
    pub part_ids: Vec<PartId>,
    pub profile_id: ProfileId,
    /// Distinct Releases judged: one two Indexers offered counts once.
    pub releases: usize,
    /// Indexers that answered this search, or whose Releases were judged (by Feed or
    /// collected earlier). 0 with none unsearched is no Indexer asked; `releases` 0 with
    /// some answering is nothing on offer.
    pub asked: usize,
    /// Why none was taken, the cause of most Releases first.
    pub causes: Vec<MissCause>,
    /// The best Release that missed, absent when none held the Parts.
    pub best: Option<BestMissed>,
    /// Indexers that could not be searched, so `releases` may be short.
    pub unsearched: Vec<IndexerId>,
    /// The Parts every Release that held them held only as Unsure: their page says Unsure.
    #[serde(default)]
    pub unsure: Vec<PartId>,
    /// Why none was taken, in a few words: `No release fits 4k-bluray`, `3 fit no level,
    /// 1 too few seeders`.
    // Rewritten on every read, so older steps get it.
    #[serde(default, skip_deserializing)]
    pub lead: String,
    /// `lead`, then the Search terms when nothing was found, the closest Release and the
    /// Indexers not searched: `No release fits
    /// 4k-bluray · closest Blu-ray 2160p remux 32.9GB/h, max 28GB/h`.
    // Rewritten on every read, like `lead`.
    #[serde(default, skip_deserializing)]
    pub words: String,
    /// What each search that found nothing was asked, so an empty site reads apart from a
    /// query it does not understand.
    #[serde(default)]
    pub terms: Vec<SearchTerms>,
}

/// The Search terms one Tracker was sent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SearchTerms {
    pub indexer_id: IndexerId,
    /// The words or filter the search sent: `Made Up Show S01E07`.
    pub terms: String,
}

impl Missed {
    /// Writes `lead` and `words` from its facts.
    pub fn write_words(&mut self) {
        let holding: Vec<&MissCause> = (self.causes.iter())
            .filter(|cause| cause.ruled_out != RuledOut::Parts)
            .collect();
        let unsearched: Vec<&str> = self.unsearched.iter().map(IndexerId::as_str).collect();
        let unsearched = unsearched.join(", ");
        let none_answered = self.releases == 0 && self.asked == 0 && !self.unsearched.is_empty();
        let lead = match self.causes.as_slice() {
            _ if none_answered => format!("Not searched: {unsearched}"),
            _ if self.asked == 0 => "No Tracker".to_owned(),
            _ if self.releases == 0 => "Nothing on offer".to_owned(),
            _ if matches!(holding.as_slice(), [only] if only.ruled_out == RuledOut::OneMissing) => {
                "Only season packs, 1 episode missing".to_owned()
            }
            [only] if only.ruled_out == RuledOut::NoLevel => {
                format!("No release fits {}", self.profile_id)
            }
            causes => {
                let groups: Vec<String> = (causes.iter())
                    .map(|cause| {
                        let why = cause.ruled_out.words(cause.rule.as_deref());
                        format!("{} {why}", cause.releases)
                    })
                    .collect();
                groups.join(", ")
            }
        };
        let mut words = lead.clone();
        if self.releases == 0 && !self.terms.is_empty() {
            let asked: Vec<String> = (self.terms.iter())
                .map(|one| format!("{} \"{}\"", one.indexer_id, one.terms))
                .collect();
            words.push_str(" · asked ");
            words.push_str(&asked.join(", "));
        }
        if let Some(best) = &self.best {
            words.push_str(" · closest ");
            words.push_str(&crate::words::quality_lead(&best.quality));
            if let Some(lacked) = &best.lacked {
                words.push(' ');
                words.push_str(lacked);
            }
        }
        if !self.unsearched.is_empty() && !none_answered {
            words.push_str(" · not searched: ");
            words.push_str(&unsearched);
        }
        self.lead = lead;
        self.words = words;
    }
}

impl RuledOut {
    /// Why it was ruled out, in a word or two, as a pill: `Few seeders`. `rule` is the Rule
    /// that turned it down, when `self` is `Rules`.
    pub fn short(self, rule: Option<&str>) -> &'static str {
        match self {
            Self::Parts => "Other episodes",
            Self::Refused => "Refused",
            Self::NoLevel => "No level",
            Self::NotUpgrade => "Not better",
            Self::OneMissing => "1 episode missing",
            Self::Unsure => "Unsure",
            Self::Rules => rule_words(rule).short,
        }
    }

    /// Why Releases were ruled out, after their count: `3 fit no level`. `rule` is the
    /// Rule that turned them down, when `self` is `Rules`.
    pub fn words(self, rule: Option<&str>) -> &'static str {
        match self {
            Self::Parts => "for other episodes",
            Self::Refused => "refused before",
            Self::NoLevel => "fit no level",
            Self::NotUpgrade => "no better than the file held",
            Self::OneMissing => "season packs, 1 episode missing",
            Self::Unsure => "unsure",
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
        Some("title_match") => ("Other title", "another title"),
        Some("same_named") => ("Same name", "fit more than one title"),
        Some("min_seeders") => ("Few seeders", "too few seeders"),
        Some("languages") => ("Other language", "in other languages"),
        Some("reject_hardcoded_subs") => ("Hardcoded subs", "hardcoded subtitles"),
        Some("reject_3d") => ("3D", "in 3D"),
        _ => ("Ruled out", "turned down by a Rule"),
    };
    RuleWords { short, after_count }
}

/// Distinct Releases ruled out for one reason.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct MissCause {
    pub ruled_out: RuledOut,
    /// The Rule, when `ruled_out` is `rules`.
    pub rule: Option<String>,
    pub releases: usize,
}

/// The Release that came closest, never one of another title: meeting the best Level, else
/// of the highest resolution, then the largest.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct BestMissed {
    pub release_name: String,
    /// Size per Part.
    pub quality: Quality,
    pub ruled_out: RuledOut,
    /// The Rule, when `ruled_out` is `rules`.
    pub rule: Option<String>,
    /// In words, as its `rule chain` step says it.
    pub reason: String,
    /// When it met no Level, why, read after its Quality, with the numbers for the Title in
    /// hand: `32.9GB/h, max 28GB/h`.
    #[serde(default)]
    pub lacked: Option<String>,
}
