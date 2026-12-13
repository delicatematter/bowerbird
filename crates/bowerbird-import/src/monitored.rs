//! What Radarr or Sonarr holds, in Bowerbird's terms, whichever said it.

use std::collections::BTreeSet;
use std::path::PathBuf;

use bowerbird_core::id::MediaPathId;
use bowerbird_core::{ExternalIds, Kind, PartNumber, Scope, Selection};

/// One film or show as its source holds it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceItem {
    pub kind: Kind,
    pub name: String,
    pub year: Option<u16>,
    pub ids: ExternalIds,
    pub monitored: bool,
    /// A film's: the source has its file, wherever that is.
    pub has_file: bool,
    /// A show's; `None` for a film.
    pub show: Option<ShowMonitoring>,
    pub files: Vec<SourceFile>,
    /// The source's tag labels.
    pub tags: Vec<String>,
    /// The source's root folder it lies under, at the path the source sees.
    pub root_folder: Option<PathBuf>,
    /// Its root folder's Media path: the Title's pick unless it has one.
    pub media_path_id: Option<MediaPathId>,
    /// The source's quality profile id.
    pub quality_profile: Option<u64>,
}

/// A file the source recorded, at the path the source sees.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceFile {
    pub path: PathBuf,
    /// The episodes in it; empty for a film.
    pub episodes: Vec<PartNumber>,
}

/// Which of a show's seasons and episodes its source monitors.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ShowMonitoring {
    pub seasons: Vec<SeasonMonitoring>,
    /// Sonarr's "monitor new items": seasons announced later are monitored.
    pub follow: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SeasonMonitoring {
    pub number: u32,
    pub monitored: bool,
    pub episodes: Vec<EpisodeMonitoring>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EpisodeMonitoring {
    pub number: u32,
    pub monitored: bool,
    pub has_file: bool,
}

impl ShowMonitoring {
    /// A monitored season with every episode monitored is a chosen season, which also takes
    /// episodes announced later; otherwise its monitored episodes are chosen one by one.
    /// Every season whole is `"all"`, with `specials` when season 0 is whole too; season 0
    /// left out entirely still counts as whole. Following is `future`.
    ///
    /// An episode in `outside`, held by the source outside every Media path, counts as not monitored.
    pub fn scope(&self, outside: &BTreeSet<PartNumber>) -> Scope {
        let mut seasons = BTreeSet::new();
        let mut parts = BTreeSet::new();
        let mut whole = self.seasons.iter().any(|season| season.number != 0);
        let mut specials = false;
        for season in &self.seasons {
            let at = |episode: &EpisodeMonitoring| PartNumber {
                season: season.number,
                number: episode.number,
            };
            let monitored = |e: &&EpisodeMonitoring| e.monitored && !outside.contains(&at(e));
            if season.monitored && season.episodes.iter().all(|e| monitored(&e)) {
                seasons.insert(season.number);
                specials |= season.number == 0;
                continue;
            }
            let none = !season.monitored && !season.episodes.iter().any(|e| monitored(&e));
            if season.number == 0 && none {
                continue;
            }
            whole = false;
            parts.extend(season.episodes.iter().filter(monitored).map(at));
        }
        if whole {
            return Scope {
                selection: Selection::All,
                future: self.follow,
                specials,
            };
        }
        Scope {
            selection: Selection::Chosen { seasons, parts },
            future: self.follow,
            specials: false,
        }
    }

    /// Every episode the source monitors and has no file of.
    pub fn wanted_parts(&self) -> BTreeSet<PartNumber> {
        let mut parts = BTreeSet::new();
        for season in &self.seasons {
            for episode in season
                .episodes
                .iter()
                .filter(|e| e.monitored && !e.has_file)
            {
                parts.insert(PartNumber {
                    season: season.number,
                    number: episode.number,
                });
            }
        }
        parts
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn season(number: u32, monitored: bool, episodes: &[bool]) -> SeasonMonitoring {
        SeasonMonitoring {
            number,
            monitored,
            episodes: (1..)
                .zip(episodes)
                .map(|(number, &monitored)| EpisodeMonitoring {
                    number,
                    monitored,
                    has_file: false,
                })
                .collect(),
        }
    }

    fn chosen(seasons: &[u32], parts: &[(u32, u32)], future: bool) -> Scope {
        Scope {
            selection: Selection::Chosen {
                seasons: seasons.iter().copied().collect(),
                parts: parts
                    .iter()
                    .map(|&(season, number)| PartNumber { season, number })
                    .collect(),
            },
            future,
            specials: false,
        }
    }

    #[test]
    fn sonarr_monitoring_maps_to_a_scope() {
        let show = |seasons: Vec<SeasonMonitoring>, follow| ShowMonitoring { seasons, follow };
        let cases = [
            (
                "every season whole",
                show(
                    vec![season(1, true, &[true, true]), season(2, true, &[true])],
                    true,
                ),
                Scope {
                    selection: Selection::All,
                    future: true,
                    specials: false,
                },
            ),
            (
                "specials left out, as Sonarr does by default",
                show(
                    vec![season(0, false, &[false]), season(1, true, &[true, true])],
                    true,
                ),
                Scope {
                    selection: Selection::All,
                    future: true,
                    specials: false,
                },
            ),
            (
                "specials monitored with every season",
                show(
                    vec![season(0, true, &[true]), season(1, true, &[true, true])],
                    false,
                ),
                Scope {
                    selection: Selection::All,
                    future: false,
                    specials: true,
                },
            ),
            (
                "one special monitored is chosen by episode",
                show(
                    vec![season(0, false, &[false, true]), season(1, true, &[true])],
                    false,
                ),
                chosen(&[1], &[(0, 2)], false),
            ),
            (
                "one season monitored, new ones not",
                show(
                    vec![season(1, false, &[false, false]), season(2, true, &[true])],
                    false,
                ),
                chosen(&[2], &[], false),
            ),
            (
                "a season monitored with an episode left out is chosen by episode",
                show(vec![season(1, true, &[true, false, true])], true),
                chosen(&[], &[(1, 1), (1, 3)], true),
            ),
            (
                "future episodes only: the unaired ones, and new seasons",
                show(
                    vec![
                        season(1, false, &[false, false]),
                        season(2, true, &[false, true]),
                    ],
                    true,
                ),
                chosen(&[], &[(2, 2)], true),
            ),
            (
                "a monitored season with no episodes yet takes those to come",
                show(
                    vec![season(1, false, &[false]), season(2, true, &[])],
                    false,
                ),
                chosen(&[2], &[], false),
            ),
            ("nothing listed", show(vec![], true), chosen(&[], &[], true)),
        ];
        for (case, show, scope) in cases {
            assert_eq!(show.scope(&BTreeSet::new()), scope, "{case}");
        }
    }

    #[test]
    fn episodes_held_outside_every_media_path_leave_the_scope() {
        let show = ShowMonitoring {
            seasons: vec![
                season(0, false, &[true]),
                season(1, true, &[true, true]),
                season(2, true, &[true, true]),
            ],
            follow: true,
        };
        let outside =
            [(0, 1), (1, 1), (1, 2), (2, 1)].map(|(season, number)| PartNumber { season, number });
        let scope = show.scope(&BTreeSet::from(outside));
        assert_eq!(scope, chosen(&[], &[(2, 2)], true));
        let all = [(0, 1), (1, 1), (1, 2), (2, 1), (2, 2)]
            .map(|(season, number)| PartNumber { season, number });
        assert_eq!(show.scope(&BTreeSet::from(all)), chosen(&[], &[], true));
    }

    #[test]
    fn wanted_parts_are_monitored_episodes_without_a_file() {
        let mut show = ShowMonitoring {
            seasons: vec![
                season(1, true, &[true, false, true]),
                season(2, false, &[true]),
            ],
            follow: false,
        };
        show.seasons[0].episodes[2].has_file = true;
        let parts: Vec<(u32, u32)> = show
            .wanted_parts()
            .into_iter()
            .map(|p| (p.season, p.number))
            .collect();
        assert_eq!(parts, [(1, 1), (2, 1)]);
    }
}
