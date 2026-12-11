//! The Decide stage: parse each Release, check it holds the Job's Part, run the Profile's
//! rule chain, pick the best. With a media file on disk, only an upgrade over it is
//! accepted.

use bowerbird_core::id::PartId;
use bowerbird_core::plugin::{Candidate, Parser, Verdict};
use bowerbird_core::{ParsedRelease, Part, PartState, Profile, Release, Title};
use bowerbird_rules::{ChainDecision, OnDisk, RuleChain};

use crate::job::StepOutcome;

/// One Release after the rule chain.
#[derive(Debug, Clone)]
pub(crate) struct Judged {
    pub release: Release,
    /// `accepted`, `rejected`, or `failed` when a Rule errored.
    pub outcome: StepOutcome,
    pub reason: String,
    /// `None` when a Rule failed or the Release does not hold the Part.
    pub decision: Option<ChainDecision>,
}

impl Judged {
    pub fn score(&self) -> i32 {
        self.decision.as_ref().map_or(0, |d| d.score)
    }
}

/// What a Job decides for: its Title and Part, and the Title's other Parts, which a
/// Release may hold too.
pub(crate) struct Wanted<'a> {
    pub title: &'a Title,
    pub part: &'a Part,
    pub parts: &'a [Part],
}

/// Judges every Release and returns the index of the winner: the highest score among the
/// accepted, the first found on a tie.
pub(crate) fn decide(
    parser: &dyn Parser,
    profile: &Profile,
    chain: &RuleChain,
    wanted: &Wanted<'_>,
    on_disk: Option<&OnDisk>,
    releases: Vec<Release>,
) -> (Vec<Judged>, Option<usize>) {
    let mut judged = Vec::with_capacity(releases.len());
    for release in releases {
        judged.push(judge(parser, profile, chain, wanted, on_disk, release));
    }
    let mut best: Option<usize> = None;
    for (index, candidate) in judged.iter().enumerate() {
        if candidate.outcome != StepOutcome::Accepted {
            continue;
        }
        if best.is_none_or(|best| candidate.score() > judged[best].score()) {
            best = Some(index);
        }
    }
    (judged, best)
}

fn judge(
    parser: &dyn Parser,
    profile: &Profile,
    chain: &RuleChain,
    wanted: &Wanted<'_>,
    on_disk: Option<&OnDisk>,
    release: Release,
) -> Judged {
    let parsed = parser.parse(&release.name);
    if let Err(reason) = held(&parsed, wanted.part, wanted.parts) {
        return Judged {
            release,
            outcome: StepOutcome::Rejected,
            reason,
            decision: None,
        };
    }
    let candidate = Candidate {
        release: &release,
        parsed: &parsed,
        title: wanted.title,
        profile,
    };
    let upgrade = on_disk.map(|on_disk| bowerbird_rules::upgrade(profile, on_disk, &parsed));
    let (outcome, reason, decision) = match chain.decide(&candidate) {
        Ok(decision) if decision.verdict == Verdict::Accept => match upgrade {
            Some(upgrade) if let Some(refusal) = upgrade.refusal() => {
                (StepOutcome::Rejected, refusal, Some(decision))
            }
            Some(upgrade) => (
                StepOutcome::Accepted,
                format!("score {}, upgrade: {}", decision.score, upgrade.reason),
                Some(decision),
            ),
            None => (
                StepOutcome::Accepted,
                format!("score {}", decision.score),
                Some(decision),
            ),
        },
        Ok(decision) => {
            let reasons: Vec<String> = decision
                .rejections()
                .map(|r| format!("{}: {}", r.rule, r.decision.reason))
                .collect();
            (StepOutcome::Rejected, reasons.join("; "), Some(decision))
        }
        Err(error) => (StepOutcome::Failed, format!("a Rule failed: {error}"), None),
    };
    Judged {
        release,
        outcome,
        reason,
        decision,
    }
}

/// The Parts a Release holds, the Job's `part` among them, or why it is refused. A film
/// Release holds the film. Every other Part it holds must still be wanted: a file that
/// also holds a skipped or available episode would bring back what was refused or had.
pub(crate) fn held(
    parsed: &ParsedRelease,
    part: &Part,
    parts: &[Part],
) -> Result<Vec<PartId>, String> {
    if part.season.is_none() {
        return Ok(vec![part.id]);
    }
    if parsed.is_season_pack() {
        // A Job holds one Part until #118.
        return Err("a season pack; only single episodes are taken for now".into());
    }
    if parsed.season_part.is_some() {
        return Err("part of a season, without naming which episodes".into());
    }
    let places = season_places(parts);
    let holds = |other: &Part| -> bool {
        if let Some(date) = &parsed.air_date {
            return other.release_dates.air.as_ref() == Some(date);
        }
        if !parsed.numbers.is_empty() {
            return other.season.is_some_and(|s| parsed.seasons.contains(&s))
                && other.number.is_some_and(|n| parsed.numbers.contains(&n));
        }
        absolute(other, &places).is_some_and(|n| parsed.absolute_numbers.contains(&n))
    };
    let named = parsed.air_date.is_some()
        || !parsed.numbers.is_empty()
        || !parsed.absolute_numbers.is_empty();
    if !named {
        return Err("names no episode".into());
    }
    if !holds(part) {
        return Err(format!("does not hold {}", label(part)));
    }
    let mut held = vec![part.id];
    for other in parts.iter().filter(|other| other.id != part.id) {
        if !holds(other) {
            continue;
        }
        if matches!(other.state, PartState::Skipped | PartState::Available) {
            return Err(format!(
                "also holds {}, which is {}",
                label(other),
                other.state
            ));
        }
        held.push(other.id);
    }
    Ok(held)
}

fn place(part: &Part) -> (u32, u32) {
    (part.season.unwrap_or(0), part.number.unwrap_or(0))
}

/// Sorted places of every Part outside specials, so `absolute` is a binary search
/// rather than a scan per Part.
fn season_places(parts: &[Part]) -> Vec<(u32, u32)> {
    let mut places: Vec<_> = parts
        .iter()
        .filter(|p| p.season.is_some_and(|season| season > 0))
        .map(place)
        .collect();
    places.sort_unstable();
    places
}

/// A Part's place counting across seasons, as anime numbers it; specials have none.
fn absolute(part: &Part, places: &[(u32, u32)]) -> Option<u32> {
    if part.season.is_none_or(|season| season == 0) {
        return None;
    }
    let before = places.partition_point(|p| *p < place(part));
    u32::try_from(before + 1).ok()
}

fn label(part: &Part) -> String {
    match (part.season, part.number) {
        (Some(season), Some(number)) => format!("S{season:02}E{number:02}"),
        _ => format!("part {}", part.id),
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use bowerbird_core::id::{IndexerId, TitleId};
    use bowerbird_core::plugin::ReleaseDates;
    use bowerbird_core::{DownloadLink, ExternalIds, Kind};
    use bowerbird_parser::{FilmParser, SeriesParser};
    use bowerbird_script::ScriptHost;
    use serde_json::json;

    use super::*;

    fn release(name: &str) -> Release {
        Release {
            indexer_id: IndexerId::new("fake"),
            name: name.into(),
            link: DownloadLink::new("magnet:?"),
            bytes: None,
            seeders: None,
            peers: None,
            published_at: None,
            categories: Vec::new(),
            ids: ExternalIds::default(),
            info_url: None,
        }
    }

    fn title() -> Title {
        Title {
            id: TitleId::new(1),
            kind: Kind::Film,
            name: "Dune".into(),
            year: Some(2021),
            ids: ExternalIds::default(),
            poster: None,
        }
    }

    fn run(rules: serde_json::Value, names: &[&str]) -> (Vec<Judged>, Option<usize>) {
        let profile: Profile = serde_json::from_value(json!({ "rules": rules })).unwrap();
        let scripts = Arc::new(ScriptHost::new(Default::default()));
        let chain = RuleChain::new(&profile, &scripts).unwrap();
        let releases = names.iter().map(|name| release(name)).collect();
        let film = part(1, None, None, PartState::Missing);
        let wanted = Wanted {
            title: &title(),
            part: &film,
            parts: std::slice::from_ref(&film),
        };
        decide(&FilmParser, &profile, &chain, &wanted, None, releases)
    }

    fn part(id: i64, season: Option<u32>, number: Option<u32>, state: PartState) -> Part {
        Part {
            id: PartId::new(id),
            title_id: TitleId::new(1),
            state,
            season,
            number,
            release_dates: ReleaseDates::default(),
        }
    }

    #[test]
    fn a_release_holds_the_parts_it_names() {
        use PartState::{Available, Missing, Searching, Skipped};
        let episode = |id, season, number, state| part(id, Some(season), Some(number), state);
        // Season 1 has three episodes, season 2 one; E03 is outside the Scope.
        let parts = [
            episode(1, 1, 1, Searching),
            episode(2, 1, 2, Missing),
            episode(3, 1, 3, Skipped),
            episode(4, 2, 1, Available),
        ];
        // Release name, index of the Job's Part, the Parts it holds or why not.
        type Case<'a> = (&'a str, usize, Result<&'a [i64], &'a str>);
        let cases: &[Case<'_>] = &[
            ("Show.S01E01.1080p.WEB-DL-G", 0, Ok(&[1])),
            ("Show.S01E01E02.1080p.WEB-DL-G", 0, Ok(&[1, 2])),
            ("Show.S01E02.1080p.WEB-DL-G", 0, Err("does not hold S01E01")),
            ("Show.S02E01.1080p.WEB-DL-G", 0, Err("does not hold S01E01")),
            (
                "Show.S01E02E03.1080p.WEB-DL-G",
                1,
                Err("also holds S01E03, which is skipped"),
            ),
            (
                "Show.S01.1080p.WEB-DL-G",
                0,
                Err("a season pack; only single episodes are taken for now"),
            ),
            ("Show.1080p.WEB-DL-G", 0, Err("names no episode")),
        ];
        for (name, job_part, expected) in cases {
            let parsed = SeriesParser.parse(name);
            let held = held(&parsed, &parts[*job_part], &parts);
            let expected = expected
                .map(|ids| ids.iter().map(|id| PartId::new(*id)).collect::<Vec<_>>())
                .map_err(str::to_owned);
            assert_eq!(held, expected, "{name}");
        }
        let film = part(9, None, None, Missing);
        let parsed = FilmParser.parse("Dune.2021.1080p.WEB-DL-G");
        assert_eq!(held(&parsed, &film, &[]), Ok(vec![PartId::new(9)]));
    }

    #[test]
    fn anime_absolute_numbers_count_across_seasons() {
        let episode = |id, season, number| part(id, Some(season), Some(number), PartState::Missing);
        let parts = [
            episode(1, 0, 1),
            episode(2, 1, 1),
            episode(3, 1, 2),
            episode(4, 2, 1),
        ];
        let parsed = SeriesParser.parse("[SubsPlease] Frieren - 03 (1080p) [ABCD1234].mkv");
        assert_eq!(parsed.absolute_numbers, [3], "{parsed:?}");
        assert_eq!(held(&parsed, &parts[3], &parts), Ok(vec![PartId::new(4)]));
    }

    #[test]
    fn highest_accepted_score_wins_and_ties_keep_the_first() {
        let rules = json!([
            { "rule": "title_match" },
            { "rule": "resolution", "arguments": { "scores": { "1080p": 100, "720p": 50 } } },
        ]);
        let (judged, best) = run(
            rules,
            &[
                "Dune.2021.720p.WEB-DL-A",
                "Dune.2021.1080p.WEB-DL-B",
                "Dune.2021.1080p.BluRay-C",
                "Dune.2021.2160p.WEB-DL-D",
                "Arrival.2016.1080p.WEB-DL-E",
            ],
        );
        assert_eq!(best, Some(1), "{judged:?}");
        assert_eq!(judged[3].outcome, StepOutcome::Rejected);
        assert!(
            judged[3].reason.starts_with("resolution: "),
            "{}",
            judged[3].reason
        );
        assert_eq!(judged[4].outcome, StepOutcome::Rejected);
        assert_eq!(
            judged[4].decision.as_ref().map(|d| d.rules.len()),
            Some(2),
            "every Rule runs after a reject"
        );
    }

    #[test]
    fn a_failing_rule_drops_the_release_with_its_error() {
        let rules = json!([{ "rule": "script", "arguments": {
            "source": "fn decide(c) { throw \"script threw\" }"
        } }]);
        let (judged, best) = run(rules, &["Dune.2021.1080p"]);
        assert_eq!(best, None);
        assert_eq!(judged[0].outcome, StepOutcome::Failed);
        assert!(
            judged[0].reason.contains("script threw"),
            "{}",
            judged[0].reason
        );
    }
}
