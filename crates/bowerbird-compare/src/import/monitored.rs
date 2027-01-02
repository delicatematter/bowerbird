//! What Radarr or Sonarr holds, in Bowerbird's terms, whichever said it.

use std::collections::BTreeSet;
use std::path::PathBuf;

use bowerbird_core::id::MediaPathId;
use bowerbird_core::{ExternalIds, Kind, PartNumber, Quality, Scope, Selection};
use serde::{Deserialize, Serialize};

/// One film or show as its source holds it. Setup keeps it in `import_waiting_item`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SourceItem {
    pub kind: Kind,
    pub name: String,
    pub year: Option<u16>,
    pub ids: ExternalIds,
    pub monitored: bool,
    /// A show's; `None` for a film.
    pub show: Option<ShowMonitoring>,
    pub files: Vec<SourceFile>,
    /// The source's tag labels.
    pub tags: Vec<String>,
    /// The source's root folder it lies under, at the path the source sees.
    pub root_folder: Option<PathBuf>,
    /// Its own folder, at the path the source sees.
    pub folder: Option<PathBuf>,
    /// Its root folder's Media path: the Title's pick unless it has one.
    pub media_path_id: Option<MediaPathId>,
    /// The source's quality profile id.
    pub quality_profile: Option<u64>,
}

impl SourceItem {
    /// Whether the source monitors anything of it, a season in part included.
    pub fn monitors_any(&self) -> bool {
        self.monitored && self.show.as_ref().is_none_or(ShowMonitoring::monitors_any)
    }
}

/// A file the source recorded, at the path the source sees.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SourceFile {
    pub path: PathBuf,
    /// Its size as the source recorded it.
    pub bytes: Option<u64>,
    /// The episodes in it; empty for a film.
    pub episodes: Vec<PartNumber>,
    /// The source says its quality cutoff is met; none when it did not say.
    pub cutoff_met: Option<bool>,
    /// When the source took the file in, in Unix seconds.
    pub imported_at: Option<i64>,
    pub told: Told,
}

/// What the source knows of a file that the file itself may not say.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Told {
    pub quality: Quality,
    /// None for a file the source did not grab.
    pub grabbed: Option<Grabbed>,
}

/// The Release the source grabbed a file as.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Grabbed {
    pub release_name: String,
    /// Its indexer's name, as the source calls it.
    pub indexer: Option<String>,
    /// Unix seconds.
    pub at: i64,
}

/// Whether a file's quality cutoff is met, by the ids of its film or show: what Compare
/// keeps of an Import's read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileCutoff {
    pub kind: Kind,
    pub ids: ExternalIds,
    /// The episodes in it; empty for a film.
    pub episodes: Vec<PartNumber>,
    pub met: bool,
}

impl FileCutoff {
    /// Each of the item's files whose source said.
    pub fn of(item: &SourceItem) -> impl Iterator<Item = Self> + '_ {
        item.files.iter().filter_map(|file| {
            Some(Self {
                kind: item.kind,
                ids: item.ids.clone(),
                episodes: file.episodes.clone(),
                met: file.cutoff_met?,
            })
        })
    }
}

/// Which of a show's seasons and episodes its source monitors.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShowMonitoring {
    pub seasons: Vec<SeasonMonitoring>,
    /// Sonarr's "monitor new items": seasons announced later are monitored.
    pub follow: bool,
    /// Sonarr's status reads ended: no episode is to come.
    pub ended: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SeasonMonitoring {
    pub number: u32,
    pub monitored: bool,
    pub episodes: Vec<EpisodeMonitoring>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct EpisodeMonitoring {
    pub number: u32,
    pub monitored: bool,
    pub has_file: bool,
}

impl ShowMonitoring {
    fn monitors_any(&self) -> bool {
        self.follow
            || self.seasons.iter().any(|season| {
                season.episodes.iter().any(|episode| episode.monitored)
                    || (season.monitored && season.episodes.is_empty())
            })
    }

    /// A season with every episode monitored is a chosen season, which also takes episodes
    /// announced later; one monitored in part is left out, as a Want takes whole seasons only.
    /// Every season whole and following is `"all"` with `future`, and `specials` when season 0 is
    /// whole too; season 0 left out entirely still counts as whole. Not following, the seasons are
    /// named: `"all"` would leave out the later episodes of the one airing.
    ///
    /// An episode in `outside`, held by the source outside every Media path, counts as not monitored.
    pub fn scope(&self, outside: &BTreeSet<PartNumber>) -> Scope {
        let mut seasons = BTreeSet::new();
        let mut whole = self.follow && self.seasons.iter().any(|season| season.number != 0);
        let mut specials = false;
        for season in &self.seasons {
            let at = |episode: &EpisodeMonitoring| PartNumber {
                season: season.number,
                number: episode.number,
            };
            let monitored = |e: &&EpisodeMonitoring| e.monitored && !outside.contains(&at(e));
            if (season.monitored || !season.episodes.is_empty())
                && season.episodes.iter().all(|e| monitored(&e))
            {
                seasons.insert(season.number);
                specials |= season.number == 0;
                continue;
            }
            let none = !season.monitored && !season.episodes.iter().any(|e| monitored(&e));
            if season.number == 0 && none {
                continue;
            }
            whole = false;
        }
        if whole {
            return Scope {
                selection: Selection::All,
                future: true,
                specials,
            };
        }
        Scope::seasons(seasons, self.follow)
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

    fn chosen(seasons: &[u32], future: bool) -> Scope {
        Scope::seasons(seasons.iter().copied().collect(), future)
    }

    #[test]
    fn sonarr_monitoring_maps_to_a_scope() {
        let show = |seasons: Vec<SeasonMonitoring>, follow| ShowMonitoring {
            seasons,
            follow,
            ended: false,
        };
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
                "specials left out, their default",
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
                    true,
                ),
                Scope {
                    selection: Selection::All,
                    future: true,
                    specials: true,
                },
            ),
            (
                "every season monitored, new ones not: the one airing takes its later episodes",
                show(
                    vec![
                        season(0, true, &[true]),
                        season(1, true, &[true]),
                        season(2, true, &[true]),
                    ],
                    false,
                ),
                chosen(&[0, 1, 2], false),
            ),
            (
                "one special monitored of two leaves the specials out",
                show(
                    vec![season(0, false, &[false, true]), season(1, true, &[true])],
                    false,
                ),
                chosen(&[1], false),
            ),
            (
                "every episode monitored, their season not",
                show(vec![season(1, false, &[true, true])], false),
                chosen(&[1], false),
            ),
            (
                "one season monitored, new ones not",
                show(
                    vec![season(1, false, &[false, false]), season(2, true, &[true])],
                    false,
                ),
                chosen(&[2], false),
            ),
            (
                "a season monitored with an episode left out is not wanted",
                show(vec![season(1, true, &[true, false, true])], true),
                chosen(&[], true),
            ),
            (
                "future episodes only: new ones, not the season in part",
                show(
                    vec![
                        season(1, false, &[false, false]),
                        season(2, true, &[false, true]),
                    ],
                    true,
                ),
                chosen(&[], true),
            ),
            (
                "a monitored season with no episodes yet takes those to come",
                show(
                    vec![season(1, false, &[false]), season(2, true, &[])],
                    false,
                ),
                chosen(&[2], false),
            ),
            ("nothing listed", show(vec![], true), chosen(&[], true)),
        ];
        for (case, show, scope) in cases {
            assert_eq!(show.scope(&BTreeSet::new()), scope, "{case}");
        }
    }

    #[test]
    fn a_season_held_in_part_outside_every_media_path_leaves_the_scope() {
        let show = ShowMonitoring {
            seasons: vec![
                season(0, false, &[true]),
                season(1, true, &[true, true]),
                season(2, true, &[true, true]),
            ],
            follow: true,
            ended: false,
        };
        let outside =
            [(0, 1), (1, 1), (1, 2), (2, 1)].map(|(season, number)| PartNumber { season, number });
        let scope = show.scope(&BTreeSet::from(outside));
        assert_eq!(scope, chosen(&[], true));
        let all = [(0, 1), (1, 1), (1, 2), (2, 1), (2, 2)]
            .map(|(season, number)| PartNumber { season, number });
        assert_eq!(show.scope(&BTreeSet::from(all)), chosen(&[], true));
    }
}
