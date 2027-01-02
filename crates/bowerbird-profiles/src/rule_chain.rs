use bowerbird_core::RuledOut;
use bowerbird_core::plugin::{Candidate, Decision, Verdict};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::builtin::{
    languages, min_seeders, reject_3d, reject_disc, reject_extras, reject_hardcoded_subs,
    same_named, title_match,
};

type Rule = fn(&Candidate<'_>) -> Decision;

/// A Release for another film or show is not this one. Only a person's pick overrules it.
pub const TITLE_MATCH: &str = "title_match";
pub const SAME_NAMED: &str = "same_named";
pub const MIN_SEEDERS: &str = "min_seeders";
pub const LANGUAGES: &str = "languages";
pub const REJECT_HARDCODED_SUBS: &str = "reject_hardcoded_subs";
pub const REJECT_3D: &str = "reject_3d";
pub const REJECT_EXTRAS: &str = "reject_extras";
/// No pick overrules it: placement would refuse the disc.
pub const REJECT_DISC: &str = "reject_disc";

/// The Rules that read the name alone, in chain order. The rest need the film or show, or
/// seeders.
pub const NAME_RULES: [&str; 5] = [
    LANGUAGES,
    REJECT_HARDCODED_SUBS,
    REJECT_3D,
    REJECT_EXTRAS,
    REJECT_DISC,
];

/// The Rules every Release passes, whatever its Profile, in order.
pub const RULE_CHAIN: [(&str, Rule); 8] = [
    (TITLE_MATCH, title_match),
    (SAME_NAMED, same_named),
    (MIN_SEEDERS, min_seeders),
    (LANGUAGES, languages),
    (REJECT_HARDCODED_SUBS, reject_hardcoded_subs),
    (REJECT_3D, reject_3d),
    (REJECT_EXTRAS, reject_extras),
    (REJECT_DISC, reject_disc),
];

/// What the whole chain says about one release.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct ChainDecision {
    /// `release_explain`'s is final: `reject` also when every rule accepts the release but it
    /// meets no level or does not better the file it would replace.
    pub verdict: Verdict,
    /// One per rule, in chain order. Before them, for a title in the library, what rules the
    /// release out whatever the rules say, such as `refused` or `left_out`.
    pub rules: Vec<RuleDecision>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct RuleDecision {
    pub rule: String,
    #[serde(flatten)]
    pub decision: Decision,
}

impl ChainDecision {
    /// Runs every Rule even after a reject, so an explanation shows every verdict.
    pub fn of(candidate: &Candidate<'_>) -> Self {
        let rules: Vec<RuleDecision> = RULE_CHAIN
            .iter()
            .map(|(name, rule)| RuleDecision {
                rule: (*name).to_owned(),
                decision: rule(candidate),
            })
            .collect();
        let verdict = if rules.iter().any(|r| r.decision.verdict == Verdict::Reject) {
            Verdict::Reject
        } else {
            Verdict::Accept
        };
        Self { verdict, rules }
    }

    /// Rejects it for what Decide reads before the Rules.
    pub(crate) fn reject_first(&mut self, by: RuledOut, reason: &str) {
        let rule = RuleDecision {
            rule: by.as_str().to_owned(),
            decision: Decision::reject(reason),
        };
        self.rules.insert(0, rule);
        self.verdict = Verdict::Reject;
    }

    pub fn rejections(&self) -> impl Iterator<Item = &RuleDecision> {
        self.rules
            .iter()
            .filter(|rule| rule.decision.verdict == Verdict::Reject)
    }

    pub fn rejects(&self, rule: &str) -> bool {
        self.rejections().any(|rejection| rejection.rule == rule)
    }

    /// It holds nothing of this Title: another film or show, or a pack of extras (4.53).
    /// Decide reads this before anything else.
    pub fn rejects_whole(&self) -> bool {
        self.rejects(TITLE_MATCH) || self.rejects(REJECT_EXTRAS)
    }

    /// Its name rules it out whatever its size, so this reason comes before a Level's.
    pub fn rejects_at_any_size(&self) -> bool {
        self.rejects(SAME_NAMED) || self.rejects(REJECT_DISC)
    }
}

#[cfg(test)]
mod tests {
    use crate::parser::FilmParser;
    use bowerbird_core::id::{IndexerId, ReleaseId, TitleId};
    use bowerbird_core::plugin::{NameChecks, Parser};
    use bowerbird_core::{DownloadLink, ExternalIds, Kind, Language, Languages, Release, Title};

    use super::*;

    fn decide(name: &str) -> ChainDecision {
        let release = Release {
            id: ReleaseId::of(&IndexerId::new("test"), name),
            indexer_id: IndexerId::new("test"),
            name: name.to_owned(),
            link: DownloadLink::marked("", &bowerbird_core::Access::default()),
            bytes: None,
            seeders: None,
            peers: None,
            published_at: None,
            ids: ExternalIds::default(),
            info_url: None,
            info_hash: None,
            category_language: None,
            added_dub: None,
            category: None,
            site_id: None,
        };
        let title = Title {
            id: TitleId::generate(),
            ..Title::new(Kind::Film, "Alien", Some(1979))
        };
        let parsed = FilmParser.parse(name);
        ChainDecision::of(&Candidate {
            release: &release,
            parsed: &parsed,
            title: &title,
            same_named: &[],
            languages: &Languages::new(&[Language::Original.into()], &title),
            allow_unchecked_files: false,
            names: NameChecks::default(),
        })
    }

    #[test]
    fn one_reject_rejects_and_every_rule_runs() {
        let accepted = decide("Alien.1979.REPACK.1080p.BluRay.x264-GRP");
        assert_eq!(accepted.verdict, Verdict::Accept, "{accepted:#?}");

        let rejected = decide("Alien.1979.REPACK.1080p.HC.WEBRip.x264-GRP");
        assert_eq!(rejected.verdict, Verdict::Reject, "{rejected:#?}");
        assert_eq!(
            rejected.rules.len(),
            RULE_CHAIN.len(),
            "every rule runs after a reject"
        );
    }

    #[test]
    fn a_3d_release_is_refused_and_the_same_name_without_it_passes() {
        let refused = decide("Alien.1979.1080p.BluRay.3D.Half-SBS.x264-GRP");
        assert_eq!(refused.verdict, Verdict::Reject, "{refused:#?}");
        let rejections: Vec<_> = refused.rejections().collect();
        assert_eq!(rejections.len(), 1, "{rejections:#?}");
        assert_eq!(rejections[0].rule, "reject_3d");
        assert_eq!(rejections[0].decision.reason, "3D");

        let plain = decide("Alien.1979.1080p.BluRay.x264-GRP");
        assert_eq!(plain.verdict, Verdict::Accept, "{plain:#?}");
    }
}
