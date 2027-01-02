//! The test events that come with Bowerbird: a film and a show, and the named cases of each
//! trigger.

use std::collections::{BTreeMap, BTreeSet};

use bowerbird_core::condition::{HeldFile, HeldValues, SeasonValues, SeasonYear, TitleValues};
use bowerbird_core::{Kind, Tag, TagOrigin};
use bowerbird_script::ScriptError;
use schemars::JsonSchema;
use serde::Serialize;

use crate::automation_config::{Automation, Trigger};
use crate::event::{AutomationEvent, ReleaseValues};
use crate::run::{Action, compile, done_to, run};

/// One test event.
#[derive(Debug, Clone, PartialEq)]
pub struct Sample {
    pub kind: Kind,
    pub name: String,
    pub year: Option<u16>,
    /// What sets it apart, as `Ended`, `Season pack, 140 GB` or [`held_words`].
    pub detail: String,
    pub event: AutomationEvent,
    /// The Title's, which a run changes.
    pub tags: BTreeMap<Tag, TagOrigin>,
    /// It has a file and no mark yet.
    pub can_mark: bool,
}

/// What an automation would do at one event. Nothing was done.
#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
pub struct SampleOutcome {
    pub kind: Kind,
    pub name: String,
    pub year: Option<u16>,
    /// The one the event is about; null for the film or the whole show.
    pub season: Option<u32>,
    pub detail: String,
    /// Its event is of what is held, and no player lists it: no condition on plays holds.
    pub plays_unknown: bool,
    pub trigger: Trigger,
    /// Empty when it would change, send and leave out nothing.
    pub actions: Vec<Action>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<ScriptError>,
}

struct Facts {
    kind: Kind,
    name: &'static str,
    year: u16,
    genre: &'static [&'static str],
    made_by: &'static str,
    status: &'static str,
    rating: f64,
    votes: u32,
    seasons: &'static [u16],
    detail: &'static str,
    release: (&'static str, f64, u8),
    /// Wanted, played, days since the last play and since it was added.
    held: (bool, bool, Option<u32>, u32),
    /// Every episode listed; 1 for a film.
    total: u32,
}

const FACTS: [Facts; 4] = [
    Facts {
        kind: Kind::Film,
        name: "Toy Story",
        year: 1995,
        genre: &["Animation", "Family", "Comedy"],
        made_by: "Pixar",
        status: "",
        rating: 8.0,
        votes: 19_000,
        seasons: &[],
        detail: "",
        release: ("Toy.Story.1995.1080p.BluRay.x264-GROUP", 9.0, 1),
        held: (false, true, Some(200), 700),
        total: 1,
    },
    Facts {
        kind: Kind::Film,
        name: "Dune: Part Two",
        year: 2024,
        genre: &["Science Fiction", "Adventure"],
        made_by: "Legendary Pictures",
        status: "",
        rating: 8.1,
        votes: 7_000,
        seasons: &[],
        detail: "2160p",
        release: ("Dune.Part.Two.2024.2160p.UHD.BluRay.REMUX-GROUP", 62.0, 1),
        held: (true, false, None, 30),
        total: 1,
    },
    Facts {
        kind: Kind::Show,
        name: "Friends",
        year: 1994,
        genre: &["Comedy", "Drama"],
        made_by: "NBC",
        status: "ended",
        rating: 8.4,
        votes: 8_000,
        seasons: &[1994, 1995, 1996, 1997, 1998, 1999, 2000, 2001, 2002, 2003],
        detail: "Ended",
        release: ("Friends.S01.1080p.BluRay.x264-GROUP", 140.0, 24),
        held: (false, true, Some(20), 900),
        total: 236,
    },
    Facts {
        kind: Kind::Show,
        name: "Severance",
        year: 2022,
        genre: &["Drama", "Mystery", "Sci-Fi & Fantasy"],
        made_by: "Apple TV+",
        status: "continuing",
        rating: 8.4,
        votes: 2_000,
        seasons: &[2022, 2025],
        detail: "Ongoing",
        release: ("Severance.S02E01.2160p.WEB-DL.H.265-GROUP", 5.0, 1),
        held: (true, true, Some(2), 5),
        total: 19,
    },
];

/// A season of one of [`FACTS`]'s shows: its show, number, whether it is ongoing, its episodes
/// in the Library and in all, its GB, and as `Facts::held`.
type SeasonFacts = (
    &'static str,
    u32,
    bool,
    (u32, u32),
    f64,
    (bool, bool, Option<u32>, u32),
);

const SEASONS: [SeasonFacts; 4] = [
    (
        "Friends",
        1,
        false,
        (24, 24),
        140.0,
        (false, true, Some(412), 900),
    ),
    (
        "Friends",
        10,
        false,
        (18, 18),
        105.0,
        (false, true, Some(20), 900),
    ),
    (
        "Severance",
        1,
        false,
        (9, 9),
        45.0,
        (false, false, None, 400),
    ),
    ("Severance", 2, true, (1, 10), 5.0, (true, true, Some(2), 5)),
];

fn held(
    of: (bool, bool, Option<u32>, u32),
    (episodes, total): (u32, u32),
    size_gb: f64,
) -> HeldValues {
    let (wanted, played, days_since_played, days_since_added) = of;
    let count = |here: bool| Some(if here { episodes } else { 0 });
    HeldValues {
        wanted: Some(wanted),
        episodes_in_library: Some(episodes),
        episodes_total: Some(total),
        episodes_played: count(played),
        episodes_unplayed: count(!played),
        days_since_played,
        days_since_added: Some(days_since_added),
        size_gb: Some(size_gb),
    }
}

/// What `event` is about, as it is held.
fn held_of(event: &AutomationEvent) -> &HeldValues {
    (event.season.as_ref()).map_or(&event.title.held, |season| &season.held)
}

/// How far what `event` is about came, when it was added, its last play and its size: `Finished
/// airing, added 400 days ago, never played, 45 GB`. Nothing of the plays where no player lists it.
pub fn held_words(event: &AutomationEvent) -> String {
    let held = held_of(event);
    let came = match &event.season {
        Some(season) if season.ongoing => "ongoing",
        Some(_) => "finished airing",
        None => event.title.status.as_deref().unwrap_or_default(),
    };
    let ago = |days: u32| match days {
        0 => "today".to_owned(),
        1 => "1 day ago".to_owned(),
        days => format!("{days} days ago"),
    };
    let added =
        (held.days_since_added).map_or_else(String::new, |days| format!("added {}", ago(days)));
    let size = (held.size_gb.filter(|size| *size > 0.0))
        .map_or_else(String::new, |size| format!("{size} GB"));
    let play = match (held.episodes_played, held.days_since_played) {
        (None, _) => String::new(),
        (Some(0), _) => "never played".to_owned(),
        (Some(_), None) => "played".to_owned(),
        (Some(_), Some(days)) => format!("last play {}", ago(days)),
    };
    let said = [came, &added, &play, &size].into_iter();
    let said = said.filter(|one| !one.is_empty());
    let said = said.collect::<Vec<_>>().join(", ");
    let mut letters = said.chars();
    (letters.next()).map_or_else(String::new, |first| {
        first.to_uppercase().chain(letters).collect()
    })
}

fn has_release(trigger: Trigger) -> bool {
    matches!(
        trigger,
        Trigger::TitleMatched
            | Trigger::TitleDownloadStarted
            | Trigger::TitleDownloadStalled
            | Trigger::TitlePlaced
    )
}

/// A made-up Release of a Title, and what it holds, where `trigger` has one: a film, or a show's
/// first season.
pub fn release_like(
    trigger: Trigger,
    kind: Kind,
    name: &str,
    year: Option<u16>,
) -> Option<(ReleaseValues, String)> {
    let plain = name.replace(['\'', '\u{2019}'], "");
    let mut words: Vec<&str> = (plain.split(|c: char| !c.is_alphanumeric()))
        .filter(|word| !word.is_empty())
        .collect();
    let year = year.map(|year| year.to_string());
    let (size_gb, episodes, holds) = if kind.is_show() {
        words.push("S01");
        (40.0, 10, "season pack, 40 GB")
    } else {
        words.extend(year.as_deref());
        (9.0, 1, "9 GB")
    };
    let release = ReleaseValues {
        name: format!("{}.1080p.BluRay.x264-GROUP", words.join(".")),
        size_gb,
        tracker: "example".into(),
        episodes,
    };
    has_release(trigger).then(|| (release, holds.to_owned()))
}

/// The test events of each of `triggers`.
pub fn samples(triggers: &BTreeSet<Trigger>) -> Vec<Sample> {
    triggers.iter().flat_map(|one| samples_at(*one)).collect()
}

fn samples_at(trigger: Trigger) -> Vec<Sample> {
    let with_release = has_release(trigger);
    let made = FACTS.iter().map(|facts| {
        let (release_name, size_gb, episodes) = facts.release;
        let texts = |texts: &[&str]| texts.iter().map(|&text| text.to_owned()).collect();
        let show = facts.kind.is_show();
        let by = |here: bool| {
            Some(if here {
                texts(&[facts.made_by])
            } else {
                Vec::new()
            })
        };
        let title = TitleValues {
            name: facts.name.into(),
            kind: facts.kind.as_str().into(),
            year: facts.year.into(),
            decade: format!("{}s", facts.year / 10 * 10),
            genre: Some(texts(facts.genre)),
            keyword: Some(Vec::new()),
            studio: by(!show),
            network: by(show),
            original_language: Some("english".into()),
            country: Some(texts(&["US"])),
            show_type: Some(if show { "scripted" } else { "" }.into()),
            status: Some(facts.status.into()),
            rating: facts.rating.into(),
            votes: facts.votes.into(),
            list: Vec::new(),
            tags: Vec::new(),
            seasons: (1..)
                .zip(facts.seasons)
                .map(|(number, year)| SeasonYear {
                    number,
                    year: Some(*year),
                })
                .collect(),
            // One an episode, as placed.
            files: (1..=if trigger == Trigger::TitlePlaced || trigger.is_enumerated() {
                episodes
            } else {
                0
            })
                .map(|n| HeldFile {
                    name: release_name.replace(".S01.", &format!(".S01E{n:02}.")) + ".mkv",
                    size_gb: size_gb / f64::from(episodes),
                })
                .collect(),
            new_episodes: (trigger.is_enumerated() && show).then_some(facts.status != "ended"),
            held: if trigger.is_enumerated() {
                held(facts.held, (episodes.into(), facts.total), size_gb)
            } else {
                HeldValues::default()
            },
        };
        let release = with_release.then(|| ReleaseValues {
            name: release_name.into(),
            size_gb,
            tracker: "example".into(),
            episodes: episodes.into(),
        });
        let holds = match (show, episodes) {
            (false, _) => facts.detail,
            (true, 1) => "Episode",
            (true, _) => "Season pack",
        };
        let detail = match (with_release, holds) {
            // Its status or file is not known yet.
            _ if trigger == Trigger::TitleRequested => String::new(),
            (false, _) => facts.detail.to_owned(),
            (true, "") => format!("{size_gb} GB"),
            (true, holds) => format!("{holds}, {size_gb} GB"),
        };
        let event = AutomationEvent::new(trigger, title, release);
        Sample {
            kind: facts.kind,
            name: facts.name.into(),
            year: Some(facts.year),
            detail: if trigger.is_enumerated() {
                held_words(&event)
            } else {
                detail
            },
            event,
            tags: BTreeMap::new(),
            can_mark: true,
        }
    });
    if trigger != Trigger::SeasonEnumerated {
        return made.collect();
    }
    let seasons = made.flat_map(|sample| {
        let of_it = SEASONS.iter().filter(|season| season.0 == sample.name);
        let of_it: Vec<_> = of_it
            .map(|&(_, number, ongoing, episodes, size_gb, of)| {
                let event = sample.event.clone().of_season(SeasonValues {
                    number,
                    ongoing,
                    held: held(of, episodes, size_gb),
                });
                Sample {
                    detail: held_words(&event),
                    event,
                    ..sample.clone()
                }
            })
            .collect();
        of_it
    });
    seasons.collect()
}

/// Runs it for each of `events`; the error is code that cannot run at all.
pub fn test(
    automation: &Automation,
    events: Vec<Sample>,
) -> Result<Vec<SampleOutcome>, ScriptError> {
    let script = compile(automation)?;
    let outcomes = events.into_iter().map(|sample| {
        let mut tags = sample.tags;
        let done = run(&script, automation, &sample.event)
            .map(|actions| done_to(&mut tags, sample.can_mark, actions));
        SampleOutcome {
            kind: sample.kind,
            name: sample.name,
            year: sample.year,
            plays_unknown: sample.event.trigger.is_enumerated()
                && held_of(&sample.event).episodes_played.is_none(),
            season: sample.event.season.map(|season| season.number),
            detail: sample.detail,
            trigger: sample.event.trigger,
            error: done.as_ref().err().cloned(),
            actions: done.unwrap_or_default(),
        }
    });
    Ok(outcomes.collect())
}
