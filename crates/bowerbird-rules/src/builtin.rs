//! The built-in Rules other than the score tables. Each reads its arguments once, when the
//! chain is built, and refuses fields it does not know.

use bowerbird_core::plugin::{Candidate, Decision, Rule};
use bowerbird_core::title::comparable;
use bowerbird_core::{ExternalIds, Language, OperationError};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::Value;

use crate::score_table;

pub(crate) const NAMES: &[&str] = &[
    "title_match",
    "resolution",
    "source",
    "codec",
    "size",
    "min_seeders",
    "reject_dub_only",
    "reject_hardcoded_subs",
    "revision",
];

pub(crate) fn build(name: &str, arguments: &Value) -> Result<Box<dyn Rule>, String> {
    Ok(match name {
        "title_match" => Box::new(arguments_of::<TitleMatch>(arguments)?),
        "resolution" => Box::new(score_table::resolution(arguments)?),
        "source" => Box::new(score_table::source(arguments)?),
        "codec" => Box::new(score_table::codec(arguments)?),
        "size" => Box::new(Size::new(arguments_of(arguments)?)?),
        "min_seeders" => Box::new(arguments_of::<MinSeeders>(arguments)?),
        "reject_dub_only" => Box::new(arguments_of::<RejectDubOnly>(arguments)?),
        "reject_hardcoded_subs" => Box::new(arguments_of::<RejectHardcodedSubs>(arguments)?),
        "revision" => Box::new(arguments_of::<RevisionBonus>(arguments)?),
        _ => {
            return Err(format!(
                "unknown Rule; built in: {}, or script",
                NAMES.join(", ")
            ));
        }
    })
}

/// A Rule with no arguments may leave them out, which arrives as `null`.
fn arguments_of<T: DeserializeOwned>(arguments: &Value) -> Result<T, String> {
    let arguments = match arguments {
        Value::Null => Value::Object(serde_json::Map::new()),
        other => other.clone(),
    };
    serde_json::from_value(arguments).map_err(|error| error.to_string())
}

/// Ids the Indexer attaches decide when they agree with the Title's or contradict them.
/// Otherwise the name must be the Title's or one of its aliases, and the year the Title's
/// within `year_tolerance`. A name without a year passes: some Indexers strip it.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct TitleMatch {
    #[serde(default)]
    year_tolerance: u16,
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

const GIB: f64 = 1024.0 * 1024.0 * 1024.0;

/// Bounds in GiB per Part: `film` for a film, `episode` for each episode a show's Release
/// holds, so a pack is judged by its size over its episodes. A unit without bounds, or a
/// Release of unknown size, passes: not every Indexer reports one.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct SizeArguments {
    #[serde(default)]
    film: Option<SizeBounds>,
    #[serde(default)]
    episode: Option<SizeBounds>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct SizeBounds {
    #[serde(default)]
    min_gib: Option<f64>,
    #[serde(default)]
    max_gib: Option<f64>,
}

impl SizeBounds {
    fn check(&self, unit: &str) -> Result<(), String> {
        for (field, value) in [("min_gib", self.min_gib), ("max_gib", self.max_gib)] {
            if let Some(value) = value
                && (!value.is_finite() || value < 0.0)
            {
                return Err(format!("{unit}.{field} {value} is not a size"));
            }
        }
        if let (Some(min), Some(max)) = (self.min_gib, self.max_gib)
            && min > max
        {
            return Err(format!("{unit}.min_gib {min} is above max_gib {max}"));
        }
        Ok(())
    }
}

struct Size {
    film: SizeBounds,
    episode: SizeBounds,
}

impl Size {
    fn new(arguments: SizeArguments) -> Result<Self, String> {
        let film = arguments.film.unwrap_or_default();
        let episode = arguments.episode.unwrap_or_default();
        film.check("film")?;
        episode.check("episode")?;
        Ok(Self { film, episode })
    }
}

impl Rule for Size {
    fn decide(&self, candidate: &Candidate<'_>) -> Result<Decision, OperationError> {
        let Some(bytes) = candidate.release.bytes else {
            return Ok(Decision::accept(0, "size unknown"));
        };
        let parts = candidate.part_count.max(1);
        let bounds = if candidate.title.kind.is_show() {
            &self.episode
        } else {
            &self.film
        };
        #[allow(
            clippy::cast_precision_loss,
            reason = "sizes are compared in GiB to two decimals"
        )]
        let gib = bytes as f64 / GIB / f64::from(parts);
        let size = if parts > 1 {
            format!("{gib:.2} GiB per episode of {parts}")
        } else {
            format!("{gib:.2} GiB")
        };
        Ok(match (bounds.min_gib, bounds.max_gib) {
            (Some(min), _) if gib < min => Decision::reject(format!("{size} is below {min} GiB")),
            (_, Some(max)) if gib > max => Decision::reject(format!("{size} is above {max} GiB")),
            _ => Decision::accept(0, format!("{size} is within bounds")),
        })
    }
}

/// Unknown seeders pass: Usenet has none.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct MinSeeders {
    min: u32,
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
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RejectDubOnly {
    #[serde(default = "default_keep")]
    keep: Vec<Language>,
}

fn default_keep() -> Vec<Language> {
    vec![Language::Original, Language::English]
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

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RejectHardcodedSubs {}

impl Rule for RejectHardcodedSubs {
    fn decide(&self, candidate: &Candidate<'_>) -> Result<Decision, OperationError> {
        Ok(match &candidate.parsed.hardcoded_subs {
            Some(subs) => Decision::reject(format!("hardcoded subs: {subs}")),
            None => Decision::accept(0, "no hardcoded subs"),
        })
    }
}

/// Prefers a PROPER or REPACK: `per_revision` for each revision past the first.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RevisionBonus {
    #[serde(default = "default_per_revision")]
    per_revision: i32,
}

fn default_per_revision() -> i32 {
    10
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
    use std::sync::Arc;

    use bowerbird_core::id::{IndexerId, ProfileId, ReleaseId, TitleId};
    use bowerbird_core::plugin::Verdict;
    use bowerbird_core::{DownloadLink, Kind, Profile, Release, Title};
    use bowerbird_script::ScriptHost;

    use super::*;
    use crate::{RuleChain, builtin_profiles};

    const MIB: u64 = 1024 * 1024;
    const GIB: u64 = 1024 * MIB;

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
            follow: false,
            removed: false,
            tags: Vec::new(),
        }
    }

    /// `rule`'s verdict and reason under the built-in `profile`.
    fn verdict(
        profile: &str,
        rule: &str,
        title: &Title,
        release: &Release,
        part_count: u32,
    ) -> (Verdict, String) {
        let profile: Profile = builtin_profiles()[&ProfileId::new(profile)].clone();
        let scripts = Arc::new(ScriptHost::new(Default::default()));
        let chain = RuleChain::new(&profile, &scripts).unwrap();
        let parsed = bowerbird_parser::for_kind(title.kind).parse(&release.name);
        let decision = chain
            .decide(&Candidate {
                release,
                parsed: &parsed,
                title,
                profile: &profile,
                part_count,
            })
            .unwrap();
        let rule = decision.rules.iter().find(|r| r.rule == rule).unwrap();
        (rule.decision.verdict, rule.decision.reason.clone())
    }

    #[test]
    fn size_is_judged_per_film_or_per_episode() {
        use Verdict::{Accept, Reject};
        let show = title(Kind::Series, "Show", 2020, &[], ExternalIds::default());
        let film = title(Kind::Film, "Film", 2020, &[], ExternalIds::default());
        // Profile, Title, name, bytes, Parts held, verdict.
        type Case<'a> = (&'a str, &'a Title, &'a str, u64, u32, Verdict);
        let cases: &[Case<'_>] = &[
            (
                "1080p",
                &show,
                "Show.S01E01.720p.WEB-DL-G",
                700 * MIB,
                1,
                Accept,
            ),
            (
                "1080p",
                &show,
                "Show.S01.1080p.BluRay-G",
                60 * GIB,
                10,
                Accept,
            ),
            (
                "1080p",
                &film,
                "Film.2020.1080p.BluRay-G",
                60 * GIB,
                1,
                Reject,
            ),
            (
                "1080p",
                &film,
                "Film.2020.1080p.BluRay-G",
                12 * GIB,
                1,
                Accept,
            ),
            (
                "1080p",
                &film,
                "Film.2020.720p.WEB-DL-G",
                700 * MIB,
                1,
                Reject,
            ),
            (
                "1080p",
                &show,
                "Show.S01E01.720p.WEB-DL-G",
                100 * MIB,
                1,
                Reject,
            ),
            (
                "1080p",
                &show,
                "Show.S01E01.1080p.BluRay-G",
                12 * GIB,
                1,
                Reject,
            ),
            (
                "1080p",
                &show,
                "Show.S01.1080p.BluRay-G",
                12 * GIB,
                10,
                Accept,
            ),
            (
                "4k-preferred",
                &show,
                "Show.S01.2160p.BluRay-G",
                250 * GIB,
                8,
                Accept,
            ),
            (
                "4k-preferred",
                &show,
                "Show.S01E01.1080p.WEB-DL-G",
                200 * MIB,
                1,
                Reject,
            ),
            (
                "4k-preferred",
                &film,
                "Film.2020.2160p.BluRay-G",
                80 * GIB,
                1,
                Accept,
            ),
            (
                "4k-preferred",
                &film,
                "Film.2020.2160p.BluRay-G",
                130 * GIB,
                1,
                Reject,
            ),
        ];
        for (profile, title, name, bytes, parts, expected) in cases {
            let release = release(name, *bytes, ExternalIds::default());
            let (verdict, reason) = verdict(profile, "size", title, &release, *parts);
            assert_eq!(verdict, *expected, "{profile} {name}: {reason}");
        }
        let pack = release("Show.S01.1080p.BluRay-G", 60 * GIB, ExternalIds::default());
        assert_eq!(
            verdict("1080p", "size", &show, &pack, 10).1,
            "6.00 GiB per episode of 10 is within bounds"
        );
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
            let (verdict, reason) = verdict("any", "title_match", &show, &release, 1);
            assert_eq!(verdict, *expected, "{name}: {reason}");
        }
        let aliases = ["Sen to Chihiro no Kamikakushi"];
        let film = title(Kind::Film, "Spirited Away", 2001, &aliases, none.clone());
        let name = "Sen.to.Chihiro.no.Kamikakushi.2001.1080p.BluRay-G";
        let release_named = |name| release(name, GIB, none.clone());
        let (verdict_of, reason) = verdict("any", "title_match", &film, &release_named(name), 1);
        assert_eq!(verdict_of, Accept, "the original title: {reason}");
        let amelie = title(Kind::Film, "Amélie", 2001, &[], none.clone());
        let name = "Amelie.2001.1080p.BluRay-G";
        let (verdict_of, reason) = verdict("any", "title_match", &amelie, &release_named(name), 1);
        assert_eq!(verdict_of, Accept, "without the accent: {reason}");
    }
}
