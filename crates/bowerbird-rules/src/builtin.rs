//! The Rules every Release passes whatever its Profile: is it the right film or show, can
//! it download, is it watchable. The Profile only says which qualities are wanted.

use bowerbird_core::plugin::{Candidate, Decision, Rule};
use bowerbird_core::title::comparable;
use bowerbird_core::{ExternalIds, Language, OperationError};

/// Ids the Indexer attaches decide when they agree with the Title's or contradict them.
/// Otherwise the name must be the Title's or one of its aliases, and the year the Title's
/// within `year_tolerance`. A name without a year passes: some Indexers strip it.
pub(crate) struct TitleMatch {
    pub year_tolerance: u16,
}

impl Rule for TitleMatch {
    fn decide(&self, candidate: &Candidate<'_>) -> Result<Decision, OperationError> {
        let title = candidate.title;
        match compare_ids(&candidate.release.ids, &title.ids) {
            Some(Err(contradiction)) => return Ok(Decision::reject(contradiction)),
            Some(Ok(agreed)) => return Ok(Decision::accept(0, agreed)),
            None => {}
        }
        let wanted = &title.name;
        let names: Vec<String> = std::iter::once(wanted)
            .chain(&title.aliases)
            .map(|name| comparable(name))
            .collect();
        let Some(found) = candidate
            .parsed
            .titles
            .iter()
            .find(|title| names.contains(&comparable(title)))
        else {
            let named = candidate.parsed.title().unwrap_or("nothing");
            return Ok(Decision::reject(format!("names {named:?}, not {wanted:?}")));
        };
        Ok(match (candidate.parsed.year, candidate.title.year) {
            (Some(named), Some(year)) if named.abs_diff(year) > self.year_tolerance => {
                Decision::reject(format!("year {named}, not {year}"))
            }
            (None, _) => Decision::accept(0, format!("title {found:?}, no year in name")),
            (Some(_), None) => Decision::accept(0, format!("title {found:?}, no year wanted")),
            _ => Decision::accept(0, format!("title {found:?} and year match")),
        })
    }
}

/// `Some(Ok)` naming the id the Release and the Title share, `Some(Err)` naming one they
/// disagree on, `None` when no id is on both. A disagreement wins over an agreement.
fn compare_ids(release: &ExternalIds, title: &ExternalIds) -> Option<Result<String, String>> {
    let imdb = |id: &Option<String>| {
        id.as_deref()
            .and_then(|id| id.trim_start_matches("tt").parse::<u64>().ok())
    };
    let pairs = [
        ("tmdb", release.tmdb_id, title.tmdb_id),
        ("tvdb", release.tvdb_id, title.tvdb_id),
        ("imdb", imdb(&release.imdb_id), imdb(&title.imdb_id)),
    ];
    let mut agreed = None;
    for (source, found, wanted) in pairs {
        let (Some(found), Some(wanted)) = (found, wanted) else {
            continue;
        };
        if found != wanted {
            return Some(Err(format!("{source} id {found}, not {wanted}")));
        }
        agreed.get_or_insert_with(|| format!("{source} id {found} matches"));
    }
    agreed.map(Ok)
}

/// Unknown seeders pass: Usenet has none.
pub(crate) struct MinSeeders {
    pub min: u32,
}

impl Rule for MinSeeders {
    fn decide(&self, candidate: &Candidate<'_>) -> Result<Decision, OperationError> {
        let min = self.min;
        Ok(match candidate.release.seeders {
            None => Decision::accept(0, "seeders unknown"),
            Some(seeders) if seeders < min => {
                Decision::reject(format!("{seeders} seeders, fewer than {min}"))
            }
            Some(seeders) => Decision::accept(0, format!("{seeders} seeders")),
        })
    }
}

/// A name that tags languages but none of `keep` is a dub. A name with no language tag is
/// taken to carry the original audio, as release naming assumes.
pub(crate) struct RejectDubOnly {
    pub keep: Vec<Language>,
}

impl Rule for RejectDubOnly {
    fn decide(&self, candidate: &Candidate<'_>) -> Result<Decision, OperationError> {
        let languages = &candidate.parsed.languages;
        if languages.is_empty() {
            return Ok(Decision::accept(0, "no language tagged"));
        }
        let names: Vec<&str> = languages.iter().map(|l| l.as_str()).collect();
        let names = names.join(", ");
        Ok(if languages.iter().any(|l| self.keep.contains(l)) {
            Decision::accept(0, format!("audio: {names}"))
        } else {
            Decision::reject(format!("dubbed only: {names}"))
        })
    }
}

pub(crate) struct RejectHardcodedSubs;

impl Rule for RejectHardcodedSubs {
    fn decide(&self, candidate: &Candidate<'_>) -> Result<Decision, OperationError> {
        Ok(match &candidate.parsed.hardcoded_subs {
            Some(subs) => Decision::reject(format!("hardcoded subs: {subs}")),
            None => Decision::accept(0, "no hardcoded subs"),
        })
    }
}

/// Prefers a PROPER or REPACK: `per_revision` for each revision past the first.
pub(crate) struct RevisionBonus {
    pub per_revision: i32,
}

impl Rule for RevisionBonus {
    fn decide(&self, candidate: &Candidate<'_>) -> Result<Decision, OperationError> {
        let version = candidate.parsed.revision.version;
        if version <= 1 {
            return Ok(Decision::accept(0, "first release"));
        }
        let score = self.per_revision.saturating_mul(i32::from(version - 1));
        Ok(Decision::accept(
            score,
            format!("revision {version} scores {score}"),
        ))
    }
}

#[cfg(test)]
mod tests {
    use bowerbird_core::id::{IndexerId, ReleaseId, TitleId};
    use bowerbird_core::plugin::Verdict;
    use bowerbird_core::{DownloadLink, Kind, Release, Title};

    use super::*;
    use crate::RuleChain;

    const GIB: u64 = 1024 * 1024 * 1024;

    fn release(name: &str, bytes: u64, ids: ExternalIds) -> Release {
        Release {
            id: ReleaseId::of(&IndexerId::new("test"), name),
            indexer_id: IndexerId::new("test"),
            name: name.to_owned(),
            link: DownloadLink::new(""),
            bytes: Some(bytes),
            seeders: None,
            peers: None,
            published_at: None,
            categories: Vec::new(),
            ids,
            info_url: None,
        }
    }

    fn title(kind: Kind, name: &str, year: u16, aliases: &[&str], ids: ExternalIds) -> Title {
        Title {
            id: TitleId::generate(),
            kind,
            name: name.to_owned(),
            year: Some(year),
            ids,
            poster: None,
            aliases: aliases.iter().map(|a| (*a).to_owned()).collect(),
            profile_id: None,
            never_upgrade: false,
            follow: false,
            removed: false,
            needs_pick: false,
            tags: Vec::new(),
        }
    }

    /// `rule`'s verdict and reason.
    fn verdict(rule: &str, title: &Title, release: &Release) -> (Verdict, String) {
        let parsed = bowerbird_parser::for_kind(title.kind).parse(&release.name);
        let decision = RuleChain::new()
            .decide(&Candidate {
                release,
                parsed: &parsed,
                title,
            })
            .unwrap();
        let rule = decision.rules.iter().find(|r| r.rule == rule).unwrap();
        (rule.decision.verdict, rule.decision.reason.clone())
    }

    #[test]
    fn a_release_matches_by_name_alias_or_id() {
        use Verdict::{Accept, Reject};
        let ids = |tmdb: Option<u64>, tvdb: Option<u64>, imdb: Option<&str>| ExternalIds {
            tmdb_id: tmdb,
            tvdb_id: tvdb,
            imdb_id: imdb.map(str::to_owned),
        };
        let none = ExternalIds::default();
        let show = title(
            Kind::Anime,
            "Attack on Titan",
            2013,
            &["Shingeki no Kyojin"],
            ids(Some(1429), Some(267_440), Some("tt2560140")),
        );
        // Release name, its ids, verdict.
        let cases: &[(&str, ExternalIds, Verdict)] = &[
            ("[G] Attack on Titan - 28 (1080p)", none.clone(), Accept),
            ("[G] Shingeki no Kyojin - 28 (1080p)", none.clone(), Accept),
            (
                "Shingeki.no.Kyojin.S02E03.1080p.WEB-DL-G",
                none.clone(),
                Accept,
            ),
            ("[G] Titans Attack - 28 (1080p)", none.clone(), Reject),
            // An id on both sides decides, whatever the name.
            (
                "[G] Other Name - 28 (1080p)",
                ids(None, Some(267_440), None),
                Accept,
            ),
            (
                "[G] Other Name - 28 (1080p)",
                ids(None, None, Some("tt2560140")),
                Accept,
            ),
            (
                "[G] Attack on Titan - 28 (1080p)",
                ids(Some(99), None, None),
                Reject,
            ),
            (
                "[G] Attack on Titan - 28 (1080p)",
                ids(Some(1429), Some(1), None),
                Reject,
            ),
        ];
        for (name, release_ids, expected) in cases {
            let release = release(name, GIB, release_ids.clone());
            let (verdict, reason) = verdict("title_match", &show, &release);
            assert_eq!(verdict, *expected, "{name}: {reason}");
        }
        let aliases = ["Sen to Chihiro no Kamikakushi"];
        let film = title(Kind::Film, "Spirited Away", 2001, &aliases, none.clone());
        let name = "Sen.to.Chihiro.no.Kamikakushi.2001.1080p.BluRay-G";
        let release_named = |name| release(name, GIB, none.clone());
        let (verdict_of, reason) = verdict("title_match", &film, &release_named(name));
        assert_eq!(verdict_of, Accept, "the original title: {reason}");
        let amelie = title(Kind::Film, "Amélie", 2001, &[], none.clone());
        let name = "Amelie.2001.1080p.BluRay-G";
        let (verdict_of, reason) = verdict("title_match", &amelie, &release_named(name));
        assert_eq!(verdict_of, Accept, "without the accent: {reason}");
    }
}
