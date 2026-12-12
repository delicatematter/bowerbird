//! Plan and apply a Takeover: what Radarr and Sonarr monitor becomes Profiles on what is
//! in the Library and Wants for what is missing.

use std::collections::{BTreeMap, BTreeSet};

use bowerbird_core::id::{ProfileId, TitleId};
use bowerbird_core::{
    ErrorKind, Event, EventBus, ExternalIds, Kind, OperationError, PartNumber, PartState, Scope,
};
use bowerbird_store::want::{self, Commit, NewWant, TitleChange};
use bowerbird_store::{StoreError, event_log};
use rusqlite::Connection;
use schemars::JsonSchema;
use serde::Serialize;

use crate::monitored::{Monitored, ShowMonitoring};
use crate::takeover_source::TakeoverSource;

/// Their quality profile names to Bowerbird Profiles.
#[derive(Debug, Clone, Default)]
pub struct ProfileMap {
    pub profiles: BTreeMap<String, ProfileId>,
    /// For a name not in `profiles`.
    pub default: Option<ProfileId>,
}

impl ProfileMap {
    pub fn get(&self, quality_profile: &str) -> Option<&ProfileId> {
        self.profiles.get(quality_profile).or(self.default.as_ref())
    }

    /// Every monitored item's quality profile maps to a Profile; otherwise an error naming
    /// each one that does not.
    pub fn check(&self, items: &[(TakeoverSource, Monitored)]) -> Result<(), OperationError> {
        let unmapped: BTreeSet<(TakeoverSource, &str)> = items
            .iter()
            .filter(|(_, item)| item.monitored && self.get(&item.quality_profile).is_none())
            .map(|(source, item)| (*source, item.quality_profile.as_str()))
            .collect();
        if unmapped.is_empty() {
            return Ok(());
        }
        let named: Vec<String> = unmapped
            .iter()
            .map(|(source, name)| format!("{}'s {name:?}", source.display_name()))
            .collect();
        Err(OperationError::new(
            ErrorKind::InvalidInput,
            format!("no Profile for the quality profile {}", named.join(", ")),
        )
        .with_hint("add each to profiles, or give default_profile"))
    }
}

bowerbird_core::text_enum! {
    /// What applying does to one item.
    pub enum TakeoverAction ("takeover action") {
        /// Not monitored and not in the Library, or wanted here: left alone.
        Unmonitored = "unmonitored",
        /// Not monitored and in the Library: its Title is set to never upgrade, so no
        /// scan's `adopted_profile` starts upgrading it.
        NeverUpgrade = "never_upgrade",
        /// Its Title was removed from the Library: left out, as a person chose.
        Removed = "removed",
        /// No TMDB, TVDB or IMDb id to match it by, and never by name.
        NoIds = "no_ids",
        /// Nothing differs.
        Unchanged = "unchanged",
        /// In the Library with nothing missing: its Title gets the Profile and follow choice.
        TitleSet = "title_set",
        /// Something monitored is missing: a Want with the Scope, Profile and follow choice.
        WantAdd = "want_add",
        /// The Title's Want takes the Scope, Profile and follow choice.
        WantChange = "want_change",
    }
}

/// One film or show a source holds, and what applying does with it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct TakeoverItem {
    pub source: TakeoverSource,
    pub kind: Kind,
    pub name: String,
    pub year: Option<u16>,
    pub ids: ExternalIds,
    pub monitored: bool,
    /// The source's quality profile.
    pub quality_profile: String,
    /// The Bowerbird Profile it maps to; none for an unmonitored item.
    pub profile_id: Option<ProfileId>,
    /// A show's monitored seasons and episodes; `future` is whether new ones are followed.
    pub scope: Option<Scope>,
    /// The Title in the Library with one of its ids.
    pub title_id: Option<TitleId>,
    /// Monitored Parts not in the Library: a film's 1 or 0, a show's episodes. 0 when
    /// unmonitored.
    pub missing: u32,
    pub action: TakeoverAction,
}

/// What a Takeover did, or for a plan would do.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, JsonSchema)]
pub struct TakeoverCounts {
    pub titles_set: u32,
    /// Unmonitored Titles in the Library set to never upgrade.
    pub never_upgrade: u32,
    pub wants_added: u32,
    pub wants_changed: u32,
    pub unchanged: u32,
    /// Unmonitored, removed or without ids.
    pub skipped: u32,
}

impl TakeoverCounts {
    fn of(items: &[TakeoverItem]) -> Self {
        let mut counts = Self::default();
        for item in items {
            let count = match item.action {
                TakeoverAction::TitleSet => &mut counts.titles_set,
                TakeoverAction::NeverUpgrade => &mut counts.never_upgrade,
                TakeoverAction::WantAdd => &mut counts.wants_added,
                TakeoverAction::WantChange => &mut counts.wants_changed,
                TakeoverAction::Unchanged => &mut counts.unchanged,
                TakeoverAction::Unmonitored | TakeoverAction::Removed | TakeoverAction::NoIds => {
                    &mut counts.skipped
                }
            };
            *count += 1;
        }
        counts
    }
}

/// Plans every item against the Library and, for [`Commit::Apply`], applies the plan in one
/// transaction and logs one `takeover_applied`, none when nothing changed. Every monitored item's quality profile must
/// map ([`ProfileMap::check`]). New Wants are only stored: the worker
/// matches and searches them at its own pace, as any other. `by` is the Caller.
pub fn takeover(
    connection: &mut Connection,
    bus: &EventBus,
    items: &[(TakeoverSource, Monitored)],
    map: &ProfileMap,
    by: &str,
    commit: Commit,
) -> Result<(Vec<TakeoverItem>, TakeoverCounts), StoreError> {
    let transaction = connection.transaction()?;
    let mut planned = Vec::with_capacity(items.len());
    for (source, item) in items {
        planned.push(plan(&transaction, *source, item, map)?);
    }
    let counts = TakeoverCounts::of(&planned);
    if commit == Commit::Plan {
        return Ok((planned, counts));
    }
    let mut title_ids = Vec::new();
    let mut want_ids = Vec::new();
    let mut logged = Vec::new();
    for ((_, item), plan) in items.iter().zip(&planned) {
        if plan.action == TakeoverAction::NeverUpgrade {
            if let Some(title_id) = &plan.title_id {
                let change = TitleChange {
                    never_upgrade: Some(true),
                    ..TitleChange::default()
                };
                want::set_title_in(&transaction, title_id, &change)?;
                title_ids.push(title_id.clone());
            }
            continue;
        }
        let Some(profile_id) = plan.profile_id.clone() else {
            continue;
        };
        match plan.action {
            TakeoverAction::TitleSet => {
                let Some(title_id) = &plan.title_id else {
                    continue;
                };
                let change = TitleChange {
                    profile_id: Some(profile_id),
                    follow: item.show.as_ref().map(|show| show.follow),
                    never_upgrade: None,
                };
                want::set_title_in(&transaction, title_id, &change)?;
                title_ids.push(title_id.clone());
            }
            TakeoverAction::WantAdd | TakeoverAction::WantChange => {
                let new = NewWant {
                    kind: item.kind,
                    name: item.name.clone(),
                    year: item.year,
                    ids: item.ids.clone(),
                    scope: plan.scope.clone().unwrap_or_default(),
                    profile_id,
                };
                let asked = want::ask_in(&transaction, new, plan.title_id.clone())?;
                let title_id = want::get(&transaction, &asked.want_id)?.title.id;
                if !asked.created {
                    logged.extend(want::fulfil(&transaction, &title_id)?);
                }
                title_ids.push(title_id);
                want_ids.push(asked.want_id);
            }
            TakeoverAction::Unmonitored
            | TakeoverAction::NeverUpgrade
            | TakeoverAction::Removed
            | TakeoverAction::NoIds
            | TakeoverAction::Unchanged => {}
        }
    }
    if !title_ids.is_empty() {
        let event = Event::TakeoverApplied {
            by: by.to_owned(),
            titles_set: counts.titles_set,
            never_upgrade: counts.never_upgrade,
            wants_added: counts.wants_added,
            wants_changed: counts.wants_changed,
            unchanged: counts.unchanged,
            skipped: counts.skipped,
            title_ids,
            want_ids,
        };
        logged.push(event_log::append(&transaction, &event)?);
    }
    transaction.commit()?;
    for event in logged {
        bus.publish(event);
    }
    Ok((planned, counts))
}

fn plan(
    connection: &Connection,
    source: TakeoverSource,
    item: &Monitored,
    map: &ProfileMap,
) -> Result<TakeoverItem, StoreError> {
    let scope = item.show.as_ref().map(ShowMonitoring::scope);
    let ids = &item.ids;
    let has_ids = ids.tmdb_id.is_some() || ids.imdb_id.is_some() || ids.tvdb_id.is_some();
    // The lookup `ask_in` makes, so the plan and the apply touch the same Title: with ids
    // it may also find an id-less Title a scan adopted by name and year.
    let found = if has_ids {
        want::find(connection, item.kind, &item.name, item.year, ids)?
    } else {
        None
    };
    let mut planned = TakeoverItem {
        source,
        kind: item.kind,
        name: item.name.clone(),
        year: item.year,
        ids: ids.clone(),
        monitored: item.monitored,
        quality_profile: item.quality_profile.clone(),
        profile_id: item
            .monitored
            .then(|| map.get(&item.quality_profile).cloned())
            .flatten(),
        scope: scope.clone(),
        title_id: found.as_ref().map(|title| title.id.clone()),
        missing: 0,
        action: TakeoverAction::Unchanged,
    };
    let wanted = item.show.as_ref().map(ShowMonitoring::monitored_parts);
    let Some(title) = found else {
        if !item.monitored {
            planned.action = TakeoverAction::Unmonitored;
            return Ok(planned);
        }
        planned.missing = wanted.map_or(1, |parts| count(parts.len()));
        let follow = scope.as_ref().is_some_and(|scope| scope.future);
        // A monitored show with every season unmonitored and nothing to follow asks nothing.
        planned.action = if planned.missing == 0 && !follow {
            TakeoverAction::Unmonitored
        } else if has_ids {
            TakeoverAction::WantAdd
        } else {
            TakeoverAction::NoIds
        };
        return Ok(planned);
    };
    if !item.monitored {
        let open = want::of_title(connection, &title.id)?;
        planned.action = match open {
            _ if title.removed => TakeoverAction::Removed,
            Some(_) => TakeoverAction::Unmonitored,
            None if title.never_upgrade => TakeoverAction::Unchanged,
            None => TakeoverAction::NeverUpgrade,
        };
        return Ok(planned);
    }
    let available: BTreeSet<Option<PartNumber>> = want::parts(connection, &title.id)?
        .into_iter()
        .filter(|part| part.state == PartState::Available)
        .map(|part| {
            Some(PartNumber {
                season: part.season?,
                number: part.number?,
            })
        })
        .collect();
    planned.missing = match &wanted {
        // A film's one Part has no season or number.
        None => u32::from(available.is_empty()),
        Some(parts) => count(
            parts
                .iter()
                .filter(|part| !available.contains(&Some(**part)))
                .count(),
        ),
    };
    if title.removed {
        planned.action = TakeoverAction::Removed;
        return Ok(planned);
    }
    let follow = scope.as_ref().is_some_and(|scope| scope.future);
    let title_differs =
        title.profile_id != planned.profile_id || (item.kind.is_show() && title.follow != follow);
    planned.action = match want::of_title(connection, &title.id)? {
        _ if planned.missing == 0 && title_differs => TakeoverAction::TitleSet,
        _ if planned.missing == 0 => TakeoverAction::Unchanged,
        None => TakeoverAction::WantAdd,
        Some(open) => {
            let scope_differs = scope.as_ref().is_some_and(|scope| *scope != open.scope);
            if scope_differs || title_differs {
                TakeoverAction::WantChange
            } else {
                TakeoverAction::Unchanged
            }
        }
    };
    Ok(planned)
}

fn count(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}

#[cfg(test)]
mod tests {
    use bowerbird_core::{FileNumbering, Selection};
    use bowerbird_store::{Store, StoreSettings};

    use super::*;
    use crate::monitored::{EpisodeMonitoring, SeasonMonitoring};

    /// A store with the library area's tables, where Takeover reads Parts and files.
    async fn with_store<T: Send + 'static>(
        f: impl FnOnce(&mut Connection) -> Result<T, StoreError> + Send + 'static,
    ) -> T {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::new(
            StoreSettings {
                path: dir.path().join("bowerbird.db"),
            },
            &[bowerbird_library::MIGRATIONS],
        );
        store.call(f).await.unwrap()
    }

    fn film(name: &str, tmdb_id: u64, monitored: bool, profile: &str) -> Monitored {
        Monitored {
            kind: Kind::Film,
            name: name.into(),
            year: Some(1999),
            ids: ExternalIds {
                tmdb_id: Some(tmdb_id),
                ..ExternalIds::default()
            },
            monitored,
            quality_profile: profile.into(),
            show: None,
        }
    }

    /// Seasons of `episodes` each, every episode monitored with its season.
    fn show(
        name: &str,
        tvdb_id: u64,
        episodes: u32,
        seasons: &[(u32, bool)],
        follow: bool,
    ) -> Monitored {
        let seasons = seasons
            .iter()
            .map(|&(number, monitored)| SeasonMonitoring {
                number,
                monitored,
                episodes: (1..=episodes)
                    .map(|number| EpisodeMonitoring { number, monitored })
                    .collect(),
            })
            .collect();
        Monitored {
            kind: Kind::Show,
            name: name.into(),
            year: Some(2008),
            ids: ExternalIds {
                tvdb_id: Some(tvdb_id),
                ..ExternalIds::default()
            },
            monitored: true,
            quality_profile: "HD-1080p".into(),
            show: Some(ShowMonitoring { seasons, follow }),
        }
    }

    fn map() -> ProfileMap {
        ProfileMap {
            profiles: BTreeMap::from([
                ("HD-1080p".to_owned(), ProfileId::new("1080p")),
                ("Ultra-HD".to_owned(), ProfileId::new("4k-preferred")),
            ]),
            default: None,
        }
    }

    /// A film a scan adopted: on disk, no Profile.
    fn on_disk(connection: &Connection, item: &Monitored) -> TitleId {
        let year = item.year.unwrap();
        let (title_id, _) = want::film_title(connection, &item.name, year, &item.ids)
            .unwrap()
            .unwrap();
        let part = want::film_part(connection, &title_id).unwrap();
        want::set_part_state(connection, &part, PartState::Available).unwrap();
        title_id
    }

    /// A show a scan adopted with one episode on disk, its TVDB id known from a match.
    fn show_on_disk(connection: &Connection, item: &Monitored, at: PartNumber) -> TitleId {
        let (title_id, _) = want::show_title(connection, item.kind, &item.name, item.year)
            .unwrap()
            .unwrap();
        let tvdb_id = i64::try_from(item.ids.tvdb_id.unwrap()).unwrap();
        connection
            .execute(
                "UPDATE title SET tvdb_id = ?2 WHERE id = ?1",
                (&title_id, tvdb_id),
            )
            .unwrap();
        let part = want::show_part(connection, &title_id, &FileNumbering::Numbered(at)).unwrap();
        want::set_part_state(connection, &part, PartState::Available).unwrap();
        title_id
    }

    fn all_wants(connection: &Connection) -> Result<Vec<bowerbird_core::Want>, StoreError> {
        Ok(want::list(connection, None, 0, u32::MAX)?.0)
    }

    fn actions(items: &[TakeoverItem]) -> Vec<(&str, TakeoverAction)> {
        items.iter().map(|i| (i.name.as_str(), i.action)).collect()
    }

    fn event_names(connection: &Connection) -> Vec<String> {
        let mut statement = connection
            .prepare("SELECT name FROM event ORDER BY seq")
            .unwrap();
        let rows = statement.query_map([], |row| row.get(0)).unwrap();
        rows.collect::<Result<_, _>>().unwrap()
    }

    fn run(
        connection: &mut Connection,
        items: &[(TakeoverSource, Monitored)],
        map: &ProfileMap,
        commit: Commit,
    ) -> (Vec<TakeoverItem>, TakeoverCounts) {
        map.check(items).unwrap();
        takeover(
            connection,
            &EventBus::default(),
            items,
            map,
            "local",
            commit,
        )
        .unwrap()
    }

    #[tokio::test]
    async fn a_plan_changes_nothing_apply_does_it_and_again_nothing_differs() {
        with_store(|connection| {
            let matrix = film("The Matrix", 603, true, "HD-1080p");
            let toy_story = film("Toy Story", 862, true, "Ultra-HD");
            let gump = film("Forrest Gump", 13, false, "Any");
            let breaking_bad = show("Breaking Bad", 81189, 2, &[(1, true), (2, true)], true);
            let thrones = show(
                "Game of Thrones",
                121361,
                2,
                &[(1, true), (2, false)],
                false,
            );
            let matrix_id = on_disk(connection, &matrix);
            let s01e01 = PartNumber {
                season: 1,
                number: 1,
            };
            show_on_disk(connection, &breaking_bad, s01e01);
            let items = vec![
                (TakeoverSource::Radarr, matrix),
                (TakeoverSource::Radarr, toy_story),
                (TakeoverSource::Radarr, gump),
                (TakeoverSource::Sonarr, breaking_bad),
                (TakeoverSource::Sonarr, thrones),
            ];

            let (planned, counts) = run(connection, &items, &map(), Commit::Plan);
            assert_eq!(
                actions(&planned),
                [
                    ("The Matrix", TakeoverAction::TitleSet),
                    ("Toy Story", TakeoverAction::WantAdd),
                    ("Forrest Gump", TakeoverAction::Unmonitored),
                    ("Breaking Bad", TakeoverAction::WantAdd),
                    ("Game of Thrones", TakeoverAction::WantAdd),
                ]
            );
            assert_eq!(planned[0].missing, 0, "on disk");
            assert_eq!(planned[3].missing, 3, "all but S01E01");
            let thrones_scope = planned[4].scope.as_ref().unwrap();
            assert_eq!(
                thrones_scope.selection,
                Selection::Chosen {
                    seasons: [1].into(),
                    parts: BTreeSet::new(),
                }
            );
            assert_eq!(planned[2].profile_id, None, "unmonitored needs no mapping");
            assert_eq!(counts.skipped, 1);
            assert!(all_wants(connection)?.is_empty(), "a plan changes nothing");
            assert!(event_names(connection).is_empty(), "a plan logs nothing");

            let (applied, counts) = run(connection, &items, &map(), Commit::Apply);
            assert_eq!(applied, planned, "apply does what the plan said");
            assert_eq!(
                (counts.titles_set, counts.wants_added, counts.wants_changed),
                (1, 3, 0)
            );
            assert_eq!(
                event_names(connection),
                ["takeover_applied"],
                "one Event per run"
            );
            let matrix = want::title(connection, &matrix_id)?;
            assert_eq!(
                matrix.profile_id,
                Some(ProfileId::new("1080p")),
                "what is on disk gets a Profile, so upgrades run"
            );
            let wants = all_wants(connection)?;
            let named: Vec<(&str, &str, bool)> = wants
                .iter()
                .map(|w| (w.title.name.as_str(), w.profile_id.as_str(), w.title.follow))
                .collect();
            assert_eq!(
                named,
                [
                    ("Toy Story", "4k-preferred", false),
                    ("Breaking Bad", "1080p", true),
                    ("Game of Thrones", "1080p", false),
                ]
            );
            assert_eq!(wants[1].scope.selection, Selection::All);

            let (again, counts) = run(connection, &items, &map(), Commit::Apply);
            let changed = (
                counts.titles_set,
                counts.wants_added,
                counts.wants_changed,
                counts.unchanged,
            );
            assert_eq!(changed, (0, 0, 0, 4), "{:?}", actions(&again));
            assert_eq!(all_wants(connection)?.len(), 3, "nothing asked for twice");
            assert_eq!(event_names(connection).len(), 1, "a no-op run logs nothing");
            Ok(())
        })
        .await;
    }

    #[tokio::test]
    async fn a_changed_mapping_or_scope_changes_the_want_in_place() {
        with_store(|connection| {
            let thrones = show(
                "Game of Thrones",
                121361,
                2,
                &[(1, true), (2, false)],
                false,
            );
            let items = vec![(TakeoverSource::Sonarr, thrones.clone())];
            run(connection, &items, &map(), Commit::Apply);
            let before = all_wants(connection)?;

            let mut following = thrones;
            if let Some(show) = &mut following.show {
                show.follow = true;
            }
            let mut remapped = map();
            remapped
                .profiles
                .insert("HD-1080p".into(), ProfileId::new("4k-preferred"));
            let items = vec![(TakeoverSource::Sonarr, following)];
            let (applied, counts) = run(connection, &items, &remapped, Commit::Apply);
            assert_eq!(applied[0].action, TakeoverAction::WantChange);
            assert_eq!(counts.wants_changed, 1);
            let after = all_wants(connection)?;
            assert_eq!(after.len(), 1, "changed, not duplicated");
            assert_eq!(after[0].id, before[0].id);
            assert_eq!(after[0].profile_id, ProfileId::new("4k-preferred"));
            assert!(after[0].scope.future && after[0].title.follow, "{after:?}");
            Ok(())
        })
        .await;
    }

    #[tokio::test]
    async fn removed_and_idless_items_are_left_alone() {
        with_store(|connection| {
            let matrix = film("The Matrix", 603, true, "HD-1080p");
            let title_id = on_disk(connection, &matrix);
            want::remove_title(connection, &title_id)?;
            let mut home_video = film("Home Video", 1, true, "HD-1080p");
            home_video.ids = ExternalIds::default();
            let items = vec![
                (TakeoverSource::Radarr, matrix),
                (TakeoverSource::Radarr, home_video),
            ];
            let (applied, counts) = run(connection, &items, &map(), Commit::Apply);
            assert_eq!(
                actions(&applied),
                [
                    ("The Matrix", TakeoverAction::Removed),
                    ("Home Video", TakeoverAction::NoIds),
                ]
            );
            assert_eq!(counts.skipped, 2);
            assert!(all_wants(connection)?.is_empty());
            assert!(want::title(connection, &title_id)?.removed, "stays removed");
            Ok(())
        })
        .await;
    }

    #[tokio::test]
    async fn a_removed_idless_title_found_by_name_stays_removed() {
        with_store(|connection| {
            let thrones = show("Game of Thrones", 121361, 2, &[(1, true)], false);
            let (title_id, _) =
                want::show_title(connection, thrones.kind, &thrones.name, thrones.year)?.unwrap();
            want::remove_title(connection, &title_id)?;
            let items = vec![(TakeoverSource::Sonarr, thrones)];
            let (planned, _) = run(connection, &items, &map(), Commit::Plan);
            let (applied, _) = run(connection, &items, &map(), Commit::Apply);
            assert_eq!(applied, planned);
            assert_eq!(applied[0].action, TakeoverAction::Removed);
            assert_eq!(applied[0].title_id.as_ref(), Some(&title_id));
            assert!(want::title(connection, &title_id)?.removed, "stays removed");
            assert!(all_wants(connection)?.is_empty());
            Ok(())
        })
        .await;
    }

    #[tokio::test]
    async fn a_film_on_disk_without_ids_is_planned_as_the_apply_finds_it() {
        with_store(|connection| {
            let matrix = film("The Matrix", 603, true, "HD-1080p");
            let mut idless = matrix.clone();
            idless.ids = ExternalIds::default();
            let title_id = on_disk(connection, &idless);
            let items = vec![(TakeoverSource::Radarr, matrix)];
            let (planned, _) = run(connection, &items, &map(), Commit::Plan);
            assert_eq!(planned[0].action, TakeoverAction::TitleSet);
            assert_eq!(planned[0].missing, 0, "on disk");
            let (applied, _) = run(connection, &items, &map(), Commit::Apply);
            assert_eq!(applied, planned);
            assert!(
                all_wants(connection)?.is_empty(),
                "no Want for a film on disk"
            );
            let title = want::title(connection, &title_id)?;
            assert_eq!(title.profile_id, Some(ProfileId::new("1080p")));
            Ok(())
        })
        .await;
    }

    #[tokio::test]
    async fn a_monitored_show_with_nothing_monitored_asks_nothing() {
        with_store(|connection| {
            let quiet = show("Severance", 371980, 2, &[(1, false)], false);
            let items = vec![(TakeoverSource::Sonarr, quiet)];
            let (applied, _) = run(connection, &items, &map(), Commit::Apply);
            assert_eq!(applied[0].action, TakeoverAction::Unmonitored);
            assert!(all_wants(connection)?.is_empty());
            assert!(event_names(connection).is_empty());
            Ok(())
        })
        .await;
    }

    #[test]
    fn an_unmapped_profile_without_a_default_is_named() {
        let items = vec![
            (TakeoverSource::Radarr, film("Up", 14160, true, "Remux")),
            (TakeoverSource::Radarr, film("Gump", 13, false, "Any")),
            (
                TakeoverSource::Sonarr,
                show("Severance", 371980, 1, &[(1, true)], true),
            ),
        ];
        let error = map().check(&items).unwrap_err();
        assert_eq!(error.kind, ErrorKind::InvalidInput);
        assert_eq!(
            error.message,
            "no Profile for the quality profile Radarr's \"Remux\""
        );
        let with_default = ProfileMap {
            default: Some(ProfileId::new("any")),
            ..map()
        };
        with_default.check(&items).unwrap();
        assert_eq!(
            with_default.get("Remux"),
            Some(&ProfileId::new("any")),
            "the default takes what is not listed"
        );
        assert_eq!(with_default.get("HD-1080p"), Some(&ProfileId::new("1080p")));
    }
}
