//! The test events that come with Bowerbird: a film and a show, and the named cases of each
//! trigger.

use std::collections::{BTreeMap, BTreeSet};

use bowerbird_core::condition::{HeldFile, SeasonYear, TitleValues};
use bowerbird_core::{Kind, Tag, TagOrigin};
use bowerbird_script::ScriptError;
use schemars::JsonSchema;
use serde::Serialize;

use crate::automation::{Automation, Trigger};
use crate::event::{AutomationEvent, ReleaseValues};
use crate::run::{Action, compile, done_to, run};

/// One test event.
#[derive(Debug, Clone, PartialEq)]
pub struct Sample {
    pub kind: Kind,
    pub name: String,
    pub year: Option<u16>,
    /// What sets it apart, as `Ended` or `Season pack, 140 GB`.
    pub detail: String,
    pub event: AutomationEvent,
    /// The Title's, which a run changes.
    pub tags: BTreeMap<Tag, TagOrigin>,
}

/// What an Automation would do at one event. Nothing was done.
#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
pub struct SampleOutcome {
    pub kind: Kind,
    pub name: String,
    pub year: Option<u16>,
    pub detail: String,
    pub trigger: Trigger,
    /// Empty when it would change and send nothing.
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
        detail: "Continuing",
        release: ("Severance.S02E01.2160p.WEB-DL.H.265-GROUP", 5.0, 1),
    },
];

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
            files: (1..=if trigger == Trigger::TitlePlaced {
                episodes
            } else {
                0
            })
                .map(|n| HeldFile {
                    name: release_name.replace(".S01.", &format!(".S01E{n:02}.")) + ".mkv",
                    size_gb: size_gb / f64::from(episodes),
                })
                .collect(),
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
        Sample {
            kind: facts.kind,
            name: facts.name.into(),
            year: Some(facts.year),
            detail,
            event: AutomationEvent::new(trigger, title, release),
            tags: BTreeMap::new(),
        }
    });
    made.collect()
}

/// Runs it for each of `events`; the error is code that cannot run at all.
pub fn test(
    automation: &Automation,
    events: Vec<Sample>,
) -> Result<Vec<SampleOutcome>, ScriptError> {
    let script = compile(&automation.source())?;
    let outcomes = events.into_iter().map(|sample| {
        let mut tags = sample.tags;
        let done =
            run(&script, automation, &sample.event).map(|actions| done_to(&mut tags, actions));
        SampleOutcome {
            kind: sample.kind,
            name: sample.name,
            year: sample.year,
            detail: sample.detail,
            trigger: sample.event.trigger,
            error: done.as_ref().err().cloned(),
            actions: done.unwrap_or_default(),
        }
    });
    Ok(outcomes.collect())
}
