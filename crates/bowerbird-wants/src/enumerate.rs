//! `title.enumerated` and `season.enumerated`: what their events say is held, and one pass of the
//! `enumerate` Schedule over every Title.

use std::collections::BTreeSet;

use bowerbird_automations::{Automation, AutomationEvent, Run, Step, Trigger, too_long};
use bowerbird_core::condition::{HeldValues, SeasonValues, gigabytes};
use bowerbird_core::id::{AutomationId, TitleId};
use bowerbird_core::store::{StoreError, event_log};
use bowerbird_core::want::season_closed;
use bowerbird_core::{LoggedEvent, Part, Scope, date};
use rusqlite::Connection;

use crate::automation;
use crate::cleanup::{self, Held};
use crate::want::{self, TitleRecord, UnplaceableOf};
use crate::watched::{self, Listed};

const DAY: i64 = 86_400;

/// What the enumerated events read of one Title beside what every event does.
struct Facts {
    parts: Vec<Part>,
    scope: Option<Scope>,
    held: Vec<Held>,
    /// `None` unless a player lists it.
    listed: Option<Listed>,
    now: i64,
}

impl Facts {
    fn read(connection: &Connection, title_id: &TitleId, now: i64) -> Result<Self, StoreError> {
        Ok(Self {
            parts: want::parts(connection, title_id)?,
            scope: want::of_title(connection, title_id)?.map(|want| want.scope),
            held: cleanup::held(connection, &[title_id])?
                .remove(title_id)
                .unwrap_or_default(),
            listed: watched::listed(connection, title_id)?,
            now,
        })
    }

    fn seasons(&self) -> BTreeSet<Option<u32>> {
        self.parts.iter().map(|part| part.season).collect()
    }

    fn wants(&self, season: Option<u32>) -> bool {
        (self.scope.as_ref()).is_some_and(|scope| scope.wanted_of(season, &self.parts) > 0)
    }

    /// Whole days since `at`, which is RFC 3339.
    fn days_since(&self, at: &str) -> Option<u32> {
        let days = self.now.saturating_sub(date::seconds(at)?) / DAY;
        Some(u32::try_from(days.max(0)).unwrap_or(u32::MAX))
    }

    /// `total`: how many episodes are listed. `plays`: how many episodes of `files` were played, and the latest play.
    fn values(
        &self,
        total: usize,
        files: &[&Held],
        wanted: bool,
        plays: Option<(u32, Option<&str>)>,
    ) -> HeldValues {
        let count = |of: usize| u32::try_from(of).unwrap_or(u32::MAX);
        let held: BTreeSet<_> = files.iter().map(|file| &file.part).collect();
        let episodes = count(held.len());
        HeldValues {
            wanted: Some(wanted),
            episodes_in_library: Some(episodes),
            episodes_total: Some(count(total)),
            episodes_played: plays.map(|(played, _)| played),
            episodes_unplayed: plays.map(|(played, _)| episodes.saturating_sub(played)),
            days_since_played: plays.and_then(|(_, at)| self.days_since(at?)),
            days_since_added: (cleanup::newest_of(files.iter().copied()))
                .and_then(|at| self.days_since(at)),
            size_gb: Some(gigabytes(cleanup::bytes_of(files.iter().copied()))),
        }
    }

    fn of_season(&self, number: u32, title: &TitleRecord) -> SeasonValues {
        let season = Some(number);
        let files: Vec<&Held> = (self.held.iter())
            .filter(|file| file.season == season)
            .collect();
        let plays = (self.listed.iter())
            .flat_map(|listed| &listed.seasons)
            .find(|plays| plays.season == season)
            .map(|plays| (plays.played, plays.at.as_deref()));
        let listed = (self.parts.iter()).filter(|part| part.season == season);
        SeasonValues {
            number,
            ongoing: !season_closed(number, title.status, &self.parts),
            held: self.values(listed.count(), &files, self.wants(season), plays),
        }
    }

    fn of_title(&self, title: &TitleRecord) -> HeldValues {
        let files: Vec<&Held> = self.held.iter().collect();
        let plays = self.listed.as_ref().and_then(|listed| {
            let played = if title.kind.is_show() {
                // A show of which the players list none of the held episodes says nothing.
                if listed.seasons.is_empty() {
                    return None;
                }
                listed.seasons.iter().map(|season| season.played).sum()
            } else {
                u32::from(listed.played)
            };
            Some((played, listed.at.as_deref()))
        });
        let wanted = self.seasons().into_iter().any(|season| self.wants(season));
        self.values(self.parts.len(), &files, wanted, plays)
    }

    /// `event`, which has what every event says of the Title, with what is held. `season`: the one
    /// `season.enumerated` is about.
    fn on(
        &self,
        title: &TitleRecord,
        mut event: AutomationEvent,
        season: Option<u32>,
    ) -> AutomationEvent {
        event.title.held = self.of_title(title);
        if title.kind.is_show() {
            event.title.new_episodes = Some(self.scope.as_ref().is_some_and(|scope| scope.future));
        }
        match season {
            Some(number) => event.of_season(self.of_season(number, title)),
            None => event,
        }
    }
}

/// The events of `trigger` for the Title: one, or one for each season with its number.
pub(crate) fn events(
    connection: &Connection,
    trigger: Trigger,
    title: &TitleRecord,
    now: i64,
) -> Result<Vec<(Option<u32>, AutomationEvent)>, StoreError> {
    let facts = Facts::read(connection, &title.id, now)?;
    let files = automation::files(connection, &title.id)?;
    let event = automation::event_of(trigger, title, files, None);
    if trigger != Trigger::SeasonEnumerated {
        return Ok(vec![(None, facts.on(title, event, None))]);
    }
    if !title.kind.is_show() {
        return Ok(Vec::new());
    }
    Ok((facts.seasons().into_iter().flatten())
        .map(|season| (Some(season), facts.on(title, event.clone(), Some(season))))
        .collect())
}

/// The Automations of one pass, read and compiled once.
#[derive(Debug)]
pub struct EnumerateSteps {
    all: Vec<(AutomationId, Automation)>,
    /// A Title's own first, then its seasons'.
    steps: [Step; 2],
}

impl EnumerateSteps {
    pub fn read(connection: &Connection) -> Result<Self, StoreError> {
        let all = automation::all(connection)?;
        let steps = [Trigger::TitleEnumerated, Trigger::SeasonEnumerated]
            .map(|trigger| Step::new(all.clone(), trigger));
        Ok(Self { all, steps })
    }

    pub fn is_empty(&self) -> bool {
        self.steps.iter().all(Step::is_empty)
    }

    /// Notes all `runs` of the pass at its end. Those of an Automation saved since are left out:
    /// they were of the code from before. Publish the Events after commit.
    pub fn note(
        &self,
        connection: &Connection,
        mut runs: Vec<Run>,
    ) -> Result<Vec<LoggedEvent>, StoreError> {
        let now = automation::all(connection)?;
        runs.retain(|run| {
            let same = |one: &&(AutomationId, Automation)| one.0 == run.id;
            now.iter().find(same) == self.all.iter().find(same)
        });
        automation::note_runs(connection, &runs)
    }
}

/// What one Title's turn did.
#[derive(Debug, Default)]
pub struct Enumerated {
    /// It, or a season of it, is marked now and was not.
    pub marked: bool,
    /// For [`EnumerateSteps::note`] once the pass is over.
    pub runs: Vec<Run>,
    /// To publish after commit.
    pub logged: Vec<LoggedEvent>,
}

/// One Title's turn in a pass, in the caller's transaction. Nothing for one removed meanwhile.
pub fn enumerate(
    connection: &Connection,
    steps: &EnumerateSteps,
    title_id: &TitleId,
    unplaceable_of: &UnplaceableOf,
    now: i64,
) -> Result<Enumerated, StoreError> {
    let mut done = Enumerated::default();
    let mut title = match want::read_title(connection, title_id) {
        Err(StoreError::NotFound(_)) => return Ok(done),
        title => title?,
    };
    if title.removed_at.is_some() {
        return Ok(done);
    }
    let before = title.title();
    for step in steps.steps.iter().filter(|step| !step.is_empty()) {
        for (season, event) in events(connection, step.trigger(), &title, now)? {
            let runs = step.run(event, &mut title.tags);
            for run in runs.iter().filter(|run| run.cleanup_mark) {
                let marked =
                    cleanup::mark(connection, title_id, season, &run.name, unplaceable_of, now)?;
                done.marked |= !marked.is_empty();
                done.logged.extend(marked);
            }
            done.runs.extend(runs);
        }
    }
    let after = title.title();
    let change = want::tags_changed(&before, &after, &too_long(&done.runs));
    if !change.is_empty() {
        want::write_title(connection, &title)?;
        let event = automation::tags_updated(&done.runs, &before, after, &change);
        done.logged.push(event_log::append(connection, &event)?);
    }
    Ok(done)
}

/// The Titles a pass goes over.
pub fn title_ids(connection: &Connection) -> Result<Vec<TitleId>, StoreError> {
    Ok((want::live_titles(connection)?.into_iter())
        .map(|title| title.id)
        .collect())
}

#[cfg(test)]
mod tests {
    use bowerbird_core::condition::TitleValues;
    use bowerbird_core::watched::{WatchHistory, WatchedEpisode, WatchedFilm, WatchedShow};
    use bowerbird_core::{Event, ExternalIds, WarningKind};
    use serde_json::{Value, json};

    use super::*;
    use crate::cleanup::tests::{DAY, GB, NOW, film, held_show, hold, marked, show, with};
    use crate::warning;

    fn save(c: &Connection, id: &str, triggers: &[&str], code: &str) {
        let one = json!({"name": id, "triggers": triggers, "code": code});
        let one = serde_json::from_value(one).unwrap();
        crate::testing::save_automation(c, &AutomationId::new(id), &one).unwrap();
    }

    /// One whole pass: the Titles marked by it, and the Events logged.
    fn pass(c: &Connection) -> (u32, Vec<LoggedEvent>) {
        let steps = EnumerateSteps::read(c).unwrap();
        let (mut titles, mut runs, mut logged) = (0, Vec::new(), Vec::new());
        for id in title_ids(c).unwrap() {
            let done = enumerate(c, &steps, &id, &want::all_placeable(), NOW).unwrap();
            titles += u32::from(done.marked);
            runs.extend(done.runs);
            logged.extend(done.logged);
        }
        logged.extend(steps.note(c, runs).unwrap());
        (titles, logged)
    }

    fn marks(c: &Connection) -> Vec<(String, Option<u32>)> {
        let mut statement = c
            .prepare(
                "SELECT title.body ->> 'name', cleanup.season FROM cleanup
                 JOIN title ON title.id = cleanup.title_id
                 WHERE cleanup.body ->> 'marked_at' IS NOT NULL
                 ORDER BY title.rowid, cleanup.season",
            )
            .unwrap();
        let rows = statement.query_map([], |row| Ok((row.get(0)?, row.get(1)?)));
        rows.unwrap().map(Result::unwrap).collect()
    }

    fn tmdb(id: u64) -> ExternalIds {
        ExternalIds {
            tmdb_id: Some(id),
            ..ExternalIds::default()
        }
    }

    fn sync(c: &mut Connection, films: Vec<WatchedFilm>, episodes: Vec<WatchedEpisode>) {
        let shows = vec![WatchedShow {
            ids: tmdb(2),
            episodes,
        }];
        watched::store(c, &WatchHistory { films, shows }).unwrap();
    }

    fn play(season: u32, number: u32, at: Option<i64>) -> WatchedEpisode {
        WatchedEpisode {
            tvdb_id: None,
            season: Some(season),
            number: Some(number),
            last_number: None,
            played: at.is_some(),
            at,
        }
    }

    fn title_facts(c: &Connection, id: &TitleId) -> TitleValues {
        let title = want::read_title(c, id).unwrap();
        let mut events = events(c, Trigger::TitleEnumerated, &title, NOW).unwrap();
        events.remove(0).1.title
    }

    /// Each season's facts as JSON, `number` first.
    fn season_facts(c: &Connection, id: &TitleId) -> Vec<Value> {
        let title = want::read_title(c, id).unwrap();
        (events(c, Trigger::SeasonEnumerated, &title, NOW).unwrap())
            .into_iter()
            .map(|(_, event)| serde_json::to_value(event.season).unwrap())
            .collect()
    }

    #[test]
    fn a_film_says_what_is_held_and_played() {
        with(|c| {
            let id = film(c);
            let facts = title_facts(c, &id);
            let empty = HeldValues {
                wanted: Some(true),
                episodes_in_library: Some(0),
                episodes_total: Some(1),
                size_gb: Some(0.0),
                ..HeldValues::default()
            };
            assert_eq!((facts.new_episodes, &facts.held), (None, &empty));
            assert!(season_facts(c, &id).is_empty(), "a film has no seasons");

            hold(c, &id, None, "a.mkv", 5 * GB / 2, NOW - 2 * DAY - 1);
            let held = |c: &Connection| title_facts(c, &id).held;
            let not_listed = HeldValues {
                episodes_in_library: Some(1),
                days_since_added: Some(2),
                size_gb: Some(2.5),
                ..empty
            };
            assert_eq!(held(c), not_listed);
            for (played, at, said) in [
                (false, None, (Some(0), Some(1), None)),
                (true, None, (Some(1), Some(0), None)),
                (true, Some(NOW - 3 * DAY), (Some(1), Some(0), Some(3))),
                (true, Some(NOW + DAY), (Some(1), Some(0), Some(0))),
            ] {
                let ids = tmdb(1);
                sync(c, vec![WatchedFilm { ids, played, at }], Vec::new());
                let held = held(c);
                let plays = (
                    held.episodes_played,
                    held.episodes_unplayed,
                    held.days_since_played,
                );
                assert_eq!(plays, said, "{played} {at:?}");
            }
        });
    }

    #[test]
    fn a_show_and_its_seasons_say_what_is_held_and_played() {
        with(|c| {
            let id = held_show(c);
            hold(c, &id, Some((3, 1)), "31.mkv", GB, NOW - DAY);
            let plays = [
                play(1, 1, Some(NOW - 8 * DAY)),
                play(1, 2, None),
                play(2, 1, None),
            ];
            sync(c, Vec::new(), plays.to_vec());
            let season = |number, ongoing, wanted, plays: (Value, Value, Value), added, size| {
                json!({"number": number, "ongoing": ongoing, "wanted": wanted,
                    "episodes_in_library": if ongoing { 1 } else { 2 }, "episodes_total": 2,
                    "episodes_played": plays.0, "episodes_unplayed": plays.1,
                    "days_since_played": plays.2, "days_since_added": added, "size_gb": size})
            };
            assert_eq!(
                season_facts(c, &id),
                [
                    season(1, false, false, (json!(1), json!(1), json!(8)), 9, 2.0),
                    season(2, false, false, (json!(0), json!(2), Value::Null), 9, 2.0),
                    season(
                        3,
                        true,
                        true,
                        (Value::Null, Value::Null, Value::Null),
                        1,
                        1.0
                    ),
                ]
            );
            let facts = title_facts(c, &id);
            assert_eq!(facts.new_episodes, Some(false));
            assert_eq!(
                facts.held,
                HeldValues {
                    wanted: Some(true),
                    episodes_in_library: Some(5),
                    episodes_total: Some(6),
                    episodes_played: Some(1),
                    episodes_unplayed: Some(4),
                    days_since_played: Some(8),
                    days_since_added: Some(1),
                    size_gb: Some(5.0),
                }
            );
        });
    }

    /// A row an older build wrote says nothing of what was not played.
    #[test]
    fn plays_of_an_older_build_are_not_known() {
        with(|c| {
            let id = held_show(c);
            let row = (id.as_str(), r#"{"at": "2025-01-01T00:00:00Z", "parts": 2}"#);
            c.execute("INSERT INTO watched (title_id, body) VALUES (?1, ?2)", row)
                .unwrap();
            let held = title_facts(c, &id).held;
            assert_eq!((held.episodes_played, held.days_since_played), (None, None));
        });
    }

    #[test]
    fn each_trigger_marks_its_own() {
        with(|c| {
            let film = film(c);
            hold(c, &film, None, "a.mkv", GB, NOW - 20 * DAY);
            held_show(c);
            save(
                c,
                "seasons",
                &["season.enumerated"],
                "fn run(event) { if event.season.number == 2 { [cleanup_mark()] } else { [] } }",
            );
            assert_eq!(pass(c).0, 1);
            let two = ("Marrow".to_owned(), Some(2));
            assert_eq!(marks(c), std::slice::from_ref(&two));
            save(
                c,
                "titles",
                &["title.enumerated"],
                "fn run(event) { [cleanup_mark()] }",
            );
            assert_eq!(pass(c).0, 2);
            let whole = |name: &str| (name.to_owned(), None);
            assert_eq!(marks(c), [whole("Salt"), whole("Marrow"), two]);
            assert_eq!(pass(c).0, 0, "marked already");
        });
    }

    /// One Automation with both triggers, by its form: a season is judged by its own facts.
    #[test]
    fn a_form_on_both_triggers_reads_the_season_or_the_title() {
        with(|c| {
            let id = held_show(c);
            hold(c, &id, Some((1, 1)), "more.mkv", 4 * GB, NOW - 9 * DAY);
            let form = json!({"match": "all", "cleanup_mark": true,
                "conditions": [{"fact": "size_gb", "test": "from", "values": ["5.5"]}]});
            let one = json!({"name": "Big", "form": form,
                "triggers": ["title.enumerated", "season.enumerated"]});
            let one = serde_json::from_value(one).unwrap();
            crate::testing::save_automation(c, &AutomationId::new("big"), &one).unwrap();
            pass(c);
            let marrow = |season| ("Marrow".to_owned(), season);
            assert_eq!(marks(c), [marrow(None), marrow(Some(1))]);
        });
    }

    #[test]
    fn tags_of_a_pass_are_written_once() {
        with(|c| {
            let id = held_show(c);
            save(
                c,
                "tag",
                &["season.enumerated"],
                r#"fn run(event) { [tag_add("s" + event.season.number), tag_add(["an-episode-guide-of-more-than-forty-characters"])] }"#,
            );
            let logged = pass(c).1;
            assert!(
                matches!(&logged[..], [one] if matches!(&one.event,
                    Event::TitleTagsUpdated { change, automation: Some(name), .. }
                        if name == "tag" && change.matches("an-episode-guide-of-more-than-forty-characters").count() == 1)),
                "{logged:?}"
            );
            assert_eq!(want::title(c, &id).unwrap().tags.len(), 3);
            assert!(pass(c).1.is_empty(), "nothing changed");
        });
    }

    /// Not one whose change another undid.
    #[test]
    fn an_event_of_tags_names_the_automations_that_changed_them() {
        with(|c| {
            film(c);
            for (id, action) in [
                ("a", r#"tag_add("x")"#),
                ("b", r#"tag_remove("x")"#),
                ("c", r#"tag_add("y")"#),
                ("d", r#"tag_add("y")"#),
                ("e", r#"tag_add("z")"#),
            ] {
                let code = format!("fn run(event) {{ [{action}] }}");
                save(c, id, &["title.enumerated"], &code);
            }
            let logged = pass(c).1;
            assert!(
                matches!(&logged[..], [one] if matches!(&one.event,
                    Event::TitleTagsUpdated { automation: Some(names), .. } if names == "c, e")),
                "{logged:?}"
            );
        });
    }

    /// The whole answer of one that failed is dropped, its mark too, and it warns once.
    #[test]
    fn a_failed_automation_marks_nothing_and_warns_once() {
        with(|c| {
            held_show(c);
            save(
                c,
                "bad",
                &["season.enumerated"],
                r#"fn run(event) { if event.season.number > 1 { throw "no" } [cleanup_mark()] }"#,
            );
            pass(c);
            assert_eq!(marks(c), [("Marrow".to_owned(), Some(1))]);
            let open = |c| warning::open_of_kinds(c, &[WarningKind::AutomationFailed]).unwrap();
            assert_eq!(open(c).len(), 1);
            pass(c);
            assert_eq!(open(c).len(), 1);
        });
    }

    #[test]
    fn an_automation_saved_during_the_pass_is_not_blamed_for_its_old_code() {
        with(|c| {
            held_show(c);
            save(
                c,
                "bad",
                &["title.enumerated"],
                r#"fn run(event) { throw "no" }"#,
            );
            let steps = EnumerateSteps::read(c).unwrap();
            let id = title_ids(c).unwrap().remove(0);
            let runs = enumerate(c, &steps, &id, &want::all_placeable(), NOW)
                .unwrap()
                .runs;
            assert_eq!(runs.len(), 1);
            save(c, "bad", &["title.enumerated"], "fn run(event) { [] }");
            assert!(steps.note(c, runs).unwrap().is_empty());
            assert!(
                automation::last_runs(c)
                    .unwrap()
                    .values()
                    .all(|run| run.error.is_none())
            );
        });
    }

    #[test]
    fn a_title_removed_during_the_pass_is_passed_over() {
        with(|c| {
            let id = held_show(c);
            save(
                c,
                "all",
                &["title.enumerated"],
                "fn run(event) { [cleanup_mark()] }",
            );
            let steps = EnumerateSteps::read(c).unwrap();
            want::remove_title(c, &id, "a").unwrap();
            assert!(
                enumerate(c, &steps, &id, &want::all_placeable(), NOW)
                    .unwrap()
                    .runs
                    .is_empty()
            );
        });
    }

    /// The test on the page says what the pass would do: a season each, and nothing where one is
    /// marked or nothing is held.
    #[test]
    fn a_test_marks_what_the_pass_would() {
        with(|c| {
            let id = held_show(c);
            marked(c, &id, Some(2), NOW);
            let code = "fn run(event) { [cleanup_mark()] }";
            save(c, "all", &["season.enumerated"], code);
            let one = automation::all(c).unwrap().remove(0).1;
            let samples = automation::samples_of(c, Trigger::SeasonEnumerated, &id).unwrap();
            let marks: Vec<usize> = (bowerbird_automations::test(&one, samples).unwrap().iter())
                .map(|outcome| outcome.actions.len())
                .collect();
            assert_eq!(marks, [1, 0, 0]);
            let film = film(c);
            let samples = automation::samples_of(c, Trigger::SeasonEnumerated, &film).unwrap();
            assert!(samples.is_empty());
        });
    }

    #[test]
    fn with_no_want_nothing_is_wanted() {
        with(|c| {
            let id = show(c);
            assert_eq!(title_facts(c, &id).held.wanted, Some(true));
            let want = want::of_title(c, &id).unwrap().unwrap();
            c.execute("DELETE FROM want WHERE id = ?1", [&want.id])
                .unwrap();
            let facts = title_facts(c, &id);
            assert_eq!(
                (facts.held.wanted, facts.new_episodes),
                (Some(false), Some(false))
            );
        });
    }
}
