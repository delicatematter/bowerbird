//! What each field of a TMDB or TheTVDB answer does when it is missing, `null`, empty or of
//! another type, over made-up answers built here. A field costs only what it says: the rest of
//! the Title reads as before. A value of another type is refused or reads as missing, never as
//! something else.
#![allow(clippy::unwrap_used, reason = "test helpers; a failure should be loud")]

use bowerbird_core::Kind;
use bowerbird_core::plugin::TitleMetadata;
use bowerbird_metadata_api::{tmdb, tvdb};
use serde_json::{Error, Value, json};

/// What a field holds, for the values tried in its place.
#[derive(Clone, Copy, PartialEq)]
enum Holds {
    Text,
    Number,
    /// A number whose 0 means unknown.
    Minutes,
    List,
    Object,
}
use Holds::{List, Minutes, Number, Object, Text};

/// JSON pointers to a field and to those read in its place, what it holds, and what the Title
/// loses without them.
type Field = (&'static [&'static str], Holds, fn(&mut TitleMetadata));

struct Format {
    answer: Value,
    read: fn(&Value) -> Result<TitleMetadata, Error>,
    /// TheTVDB sends `null` for an empty list. TMDB sends `[]`, so its `null` may be refused.
    null_lists: bool,
    /// Fields another one stands in for, or read only to ask for more: alone, each costs nothing.
    costs_nothing: &'static [&'static str],
    fields: &'static [Field],
}

impl Format {
    fn check(&self) {
        let whole = (self.read)(&self.answer).unwrap();
        for (at, holds, loses) in self.fields {
            let mut without = whole.clone();
            loses(&mut without);
            // A field read from the wrong key is empty in both.
            let costs = !matches!(at, [one] if self.costs_nothing.contains(one));
            assert_eq!(whole != without, costs, "{at:?} is read into the title");
            let with = |value: Option<Value>| {
                let mut answer = self.answer.clone();
                for pointer in *at {
                    put(&mut answer, pointer, value.clone());
                }
                (self.read)(&answer)
            };
            let missing = with(None).unwrap_or_else(|error| panic!("{at:?} missing: {error}"));
            assert_eq!(missing, without, "{at:?} missing");

            let mut same = Vec::new();
            let mut same_or_refused = vec![json!(true), json!([true]), json!({"made": "up"})];
            match holds {
                List if !self.null_lists => same_or_refused.push(Value::Null),
                _ => same.push(Value::Null),
            }
            match holds {
                Text => same.push(json!("")),
                Minutes => same.push(json!(0)),
                List => same.push(json!([])),
                Object => same_or_refused.push(json!({})),
                Number => {}
            }
            if *holds != Text {
                same_or_refused.push(json!("a word"));
                same_or_refused.push(json!(-1));
            }
            for value in same {
                let read = with(Some(value.clone()));
                let read = read.unwrap_or_else(|error| panic!("{at:?} as {value}: {error}"));
                assert_eq!(read, without, "{at:?} as {value}");
            }
            for value in same_or_refused {
                if let Ok(read) = with(Some(value.clone())) {
                    assert_eq!(read, without, "{at:?} as {value}");
                }
            }
        }
    }
}

/// Puts `value` at `pointer`, or takes the field out.
fn put(answer: &mut Value, pointer: &str, value: Option<Value>) {
    let (parent, name) = pointer.rsplit_once('/').unwrap();
    let parent = answer.pointer_mut(parent).unwrap().as_object_mut().unwrap();
    assert!(parent.contains_key(name), "{pointer} is in the answer");
    match value {
        Some(value) => parent.insert(name.to_owned(), value),
        None => parent.remove(name),
    };
}

fn tmdb_film() -> Value {
    json!({
        "id": 9_300_001, "title": "The Ochre Dog", "original_title": "Le Chien d'ocre",
        "original_language": "fr", "release_date": "2014-05-02", "imdb_id": "tt99300001",
        "poster_path": "/ochre-dog.jpg", "overview": "A dog waits.", "runtime": 104,
        "genres": [{"id": 1, "name": "Drama"}], "vote_average": 7.4, "vote_count": 812,
        "production_companies": [{"id": 1, "name": "Films Exemple"}],
        "production_countries": [{"iso_3166_1": "FR", "name": "France"}],
        "keywords": {"keywords": [{"id": 1, "name": "dog"}]},
        "external_ids": {"imdb_id": "tt99300001"},
        "alternative_titles": {"titles": [{"iso_3166_1": "DE", "title": "Der Ockerhund", "type": ""}]},
        "translations": {"translations": [{"iso_639_1": "hu", "data": {"title": "Az okkersárga kutya"}}]},
        "release_dates": {"results": [{"iso_3166_1": "FR", "release_dates": [
            {"release_date": "2014-05-01T00:00:00.000Z", "type": 3},
            {"release_date": "2014-09-01T00:00:00.000Z", "type": 4},
            {"release_date": "2014-10-01T00:00:00.000Z", "type": 5},
        ]}]},
    })
}

fn read_tmdb_film(answer: &Value) -> Result<TitleMetadata, Error> {
    Ok(serde_json::from_value::<tmdb::Movie>(answer.clone())?.into_metadata())
}

#[test]
fn a_tmdb_film_loses_only_what_a_field_holds() {
    let format = Format {
        answer: tmdb_film(),
        read: read_tmdb_film,
        null_lists: false,
        costs_nothing: &["/release_date", "/imdb_id", "/external_ids"],
        fields: &[
            (&["/original_title"], Text, |t| {
                t.original_name = None;
                t.aliases.remove(0);
                t.language_names.remove(0);
            }),
            (&["/original_language"], Text, |t| {
                t.facts.original_language = None;
                t.language_names[0].language = None;
            }),
            (&["/alternative_titles"], Object, |t| {
                t.aliases.remove(1);
                t.language_names.remove(1);
            }),
            (&["/alternative_titles/titles"], List, |t| {
                t.aliases.remove(1);
                t.language_names.remove(1);
            }),
            (&["/translations"], Object, |t| {
                t.language_names.remove(2);
            }),
            (&["/translations/translations"], List, |t| {
                t.language_names.remove(2);
            }),
            // The countries' cinema dates come first.
            (&["/release_date"], Text, |_| {}),
            (&["/release_dates"], Object, |t| {
                let dates = &mut t.parts[0].release_dates;
                dates.cinema = Some("2014-05-02".to_owned());
                (dates.digital, dates.physical) = (None, None);
            }),
            (
                &[
                    "/release_date",
                    "/release_dates/results/0/release_dates/0/release_date",
                ],
                Text,
                |t| {
                    t.year = None;
                    t.parts[0].release_dates.cinema = None;
                },
            ),
            (&["/imdb_id"], Text, |_| {}),
            (&["/external_ids"], Object, |_| {}),
            (&["/imdb_id", "/external_ids/imdb_id"], Text, |t| {
                t.ids.imdb_id = None;
            }),
            (&["/poster_path"], Text, |t| t.poster = None),
            (&["/overview"], Text, |t| t.overview = None),
            (&["/runtime"], Minutes, |t| {
                t.parts[0].running_minutes = None
            }),
            (&["/genres"], List, |t| t.facts.genres.clear()),
            (&["/keywords"], Object, |t| t.facts.keywords.clear()),
            (&["/keywords/keywords"], List, |t| t.facts.keywords.clear()),
            (&["/production_companies"], List, |t| {
                t.facts.studios.clear()
            }),
            (&["/production_countries"], List, |t| {
                t.facts.countries.clear()
            }),
            (&["/vote_average"], Number, |t| t.facts.rating = None),
            (&["/vote_count"], Number, |t| {
                (t.facts.rating, t.facts.votes) = (None, None);
            }),
        ],
    };
    format.check();
}

/// The show's record under `show`, the seasons appended to it under `seasons`.
fn tmdb_show() -> Value {
    json!({
        "show": {
            "id": 9_400_001, "name": "Lantern Street", "original_name": "Calle del Farol",
            "original_language": "es", "first_air_date": "2011-02-03", "status": "Ended",
            "type": "Miniseries", "poster_path": "/lantern-street.jpg", "overview": "A street at night.",
            "genres": [{"id": 1, "name": "Crime"}], "vote_average": 6.5, "vote_count": 90,
            "networks": [{"id": 1, "name": "Canal Ejemplo"}], "origin_country": ["ES"],
            "keywords": {"results": [{"id": 1, "name": "lantern"}]},
            "external_ids": {"imdb_id": "tt99400001", "tvdb_id": 9_700_001},
            "alternative_titles": {"results": [{"iso_3166_1": "DE", "title": "Laternenweg", "type": ""}]},
            "translations": {"translations": [{"iso_639_1": "hu", "data": {"name": "Lámpás utca"}}]},
            "seasons": [{"season_number": 0}, {"season_number": 1}],
        },
        "seasons": [
            {"episodes": [{"season_number": 0, "episode_number": 1, "name": "Before Dark",
                "air_date": "2011-01-20", "runtime": 12}]},
            {"episodes": [
                {"season_number": 1, "episode_number": 1, "name": "Dusk", "air_date": "2011-02-03", "runtime": 50},
                {"season_number": 1, "episode_number": 2, "name": "Midnight", "air_date": "2011-02-10", "runtime": 52},
            ]},
        ],
    })
}

fn read_tmdb_show(answer: &Value) -> Result<TitleMetadata, Error> {
    let show: tmdb::Show = serde_json::from_value(answer["show"].clone())?;
    let seasons: Vec<tmdb::Season> = serde_json::from_value(answer["seasons"].clone())?;
    Ok(show.into_metadata(Kind::Show, seasons))
}

#[test]
fn a_tmdb_show_loses_only_what_a_field_holds() {
    let format = Format {
        answer: tmdb_show(),
        read: read_tmdb_show,
        null_lists: false,
        costs_nothing: &["/show/seasons"],
        fields: &[
            (&["/show/original_name"], Text, |t| {
                t.original_name = None;
                t.aliases.remove(0);
                t.language_names.remove(0);
            }),
            (&["/show/original_language"], Text, |t| {
                t.facts.original_language = None;
                t.language_names[0].language = None;
            }),
            (&["/show/alternative_titles"], Object, |t| {
                t.aliases.remove(1);
                t.language_names.remove(1);
            }),
            (&["/show/alternative_titles/results"], List, |t| {
                t.aliases.remove(1);
                t.language_names.remove(1);
            }),
            (&["/show/translations"], Object, |t| {
                t.language_names.remove(2);
            }),
            (&["/show/first_air_date"], Text, |t| t.year = None),
            (&["/show/poster_path"], Text, |t| t.poster = None),
            (&["/show/overview"], Text, |t| t.overview = None),
            (&["/show/external_ids"], Object, |t| {
                (t.ids.imdb_id, t.ids.tvdb_id) = (None, None);
            }),
            (&["/show/external_ids/imdb_id"], Text, |t| {
                t.ids.imdb_id = None
            }),
            (&["/show/external_ids/tvdb_id"], Number, |t| {
                t.ids.tvdb_id = None
            }),
            (&["/show/status"], Text, |t| t.status = None),
            (&["/show/type"], Text, |t| t.facts.show_type = None),
            (&["/show/genres"], List, |t| t.facts.genres.clear()),
            (&["/show/keywords"], Object, |t| t.facts.keywords.clear()),
            (&["/show/networks"], List, |t| t.facts.studios.clear()),
            (&["/show/origin_country"], List, |t| {
                t.facts.countries.clear()
            }),
            // Read only for which seasons to ask for.
            (&["/show/seasons"], List, |_| {}),
            // A season announced with no episode yet.
            (&["/seasons/1/episodes"], List, |t| t.parts.truncate(1)),
            (&["/seasons/1/episodes/0/name"], Text, |t| {
                t.parts[1].name = None
            }),
            (&["/seasons/1/episodes/0/air_date"], Text, |t| {
                t.parts[1].release_dates.air = None;
            }),
            (&["/seasons/1/episodes/0/runtime"], Minutes, |t| {
                t.parts[1].running_minutes = None;
            }),
        ],
    };
    format.check();
}

#[test]
fn a_tmdb_search_row_loses_only_what_a_field_holds() {
    let film = Format {
        answer: json!({"id": 9_300_001, "title": "The Ochre Dog", "original_title": "Le Chien d'ocre",
            "release_date": "2014-05-02", "poster_path": "/ochre-dog.jpg", "vote_count": 812}),
        read: |answer| {
            Ok(serde_json::from_value::<tmdb::SearchResult>(answer.clone())?.into_metadata())
        },
        null_lists: false,
        costs_nothing: &[],
        fields: &[
            (&["/original_title"], Text, |t| {
                t.original_name = None;
                t.aliases.clear();
            }),
            (&["/release_date"], Text, |t| t.year = None),
            (&["/poster_path"], Text, |t| t.poster = None),
            (&["/vote_count"], Number, |t| t.facts.votes = None),
        ],
    };
    film.check();
    let show = Format {
        answer: json!({"id": 9_400_001, "name": "Lantern Street", "original_name": "Calle del Farol",
            "first_air_date": "2011-02-03", "poster_path": "/lantern-street.jpg", "vote_count": 90}),
        read: |answer| {
            let row: tmdb::ShowResult = serde_json::from_value(answer.clone())?;
            Ok(row.into_metadata(Kind::Show))
        },
        null_lists: false,
        costs_nothing: &[],
        fields: &[
            (&["/original_name"], Text, |t| {
                t.original_name = None;
                t.aliases.clear();
            }),
            (&["/first_air_date"], Text, |t| t.year = None),
            (&["/poster_path"], Text, |t| t.poster = None),
            (&["/vote_count"], Number, |t| t.facts.votes = None),
        ],
    };
    show.check();
}

/// The show's record under `series`, its aired and DVD episodes beside it.
fn tvdb_show() -> Value {
    json!({
        "series": {
            "id": 9_700_001, "name": "Calle del Farol", "year": "2011", "firstAired": "2011-02-03",
            "overview": "Una calle.", "image": "https://images.example/lantern-street.jpg",
            "status": {"name": "Ended"}, "originalNetwork": {"name": "Canal Ejemplo"},
            "latestNetwork": {"name": "Ejemplo Dos"}, "genres": [{"name": "Crime"}],
            "aliases": [{"language": "deu", "name": "Laternenweg"}],
            "remoteIds": [{"id": "tt99400001", "sourceName": "IMDB"},
                {"id": "9400001", "sourceName": "TheMovieDB.com"}],
            "averageRuntime": 50, "originalLanguage": "spa", "originalCountry": "esp",
            "seasons": [{"type": {"type": "official"}}, {"type": {"type": "dvd"}}],
            "translations": {
                "nameTranslations": [{"language": "eng", "name": "Lantern Street"}],
                "overviewTranslations": [{"language": "eng", "overview": "A street at night."}],
            },
        },
        "aired": {"episodes": [
            {"id": 97_000_011, "seasonNumber": 1, "number": 1, "name": "Dusk", "aired": "2011-02-03",
                "runtime": 48, "absoluteNumber": 1},
            {"id": 97_000_012, "seasonNumber": 1, "number": 2, "name": "Midnight", "aired": "2011-02-10",
                "runtime": null, "absoluteNumber": 2},
        ]},
        "dvd": {"episodes": [
            {"id": 97_000_012, "seasonNumber": 1, "number": 1},
            {"id": 97_000_011, "seasonNumber": 1, "number": 2},
        ]},
    })
}

fn read_tvdb_show(answer: &Value) -> Result<TitleMetadata, Error> {
    let series: tvdb::Series = serde_json::from_value(answer["series"].clone())?;
    let aired: tvdb::EpisodePage = serde_json::from_value(answer["aired"].clone())?;
    let mut orders = Vec::new();
    for order in series.orders() {
        let page: tvdb::EpisodePage =
            serde_json::from_value(answer[tvdb::season_type(order)].clone())?;
        orders.push((order, page.episodes));
    }
    Ok(series.into_metadata(Kind::Show, aired.episodes, orders))
}

#[test]
fn a_tvdb_show_loses_only_what_a_field_holds() {
    let format = Format {
        answer: tvdb_show(),
        read: read_tvdb_show,
        null_lists: true,
        costs_nothing: &["/series/year", "/series/overview"],
        fields: &[
            (&["/series/year"], Text, |_| {}),
            (&["/series/year", "/series/firstAired"], Text, |t| {
                t.year = None
            }),
            // The English one comes first.
            (&["/series/overview"], Text, |_| {}),
            (&["/series/translations/overviewTranslations"], List, |t| {
                t.overview = Some("Una calle.".to_owned());
            }),
            (&["/series/image"], Text, |t| t.poster = None),
            (&["/series/status"], Object, |t| t.status = None),
            (&["/series/originalNetwork"], Object, |t| {
                t.facts.studios = vec!["Ejemplo Dos".to_owned()];
            }),
            (
                &["/series/originalNetwork", "/series/latestNetwork"],
                Object,
                |t| t.facts.studios.clear(),
            ),
            (&["/series/genres"], List, |t| t.facts.genres.clear()),
            (&["/series/aliases"], List, |t| {
                t.aliases.remove(1);
                t.language_names.remove(1);
            }),
            (&["/series/remoteIds"], List, |t| {
                (t.ids.imdb_id, t.ids.tmdb_id) = (None, None);
            }),
            (&["/series/averageRuntime"], Minutes, |t| {
                t.parts[1].running_minutes = None;
            }),
            (&["/series/originalLanguage"], Text, |t| {
                t.facts.original_language = None;
                t.language_names[0].language = None;
            }),
            (&["/series/originalCountry"], Text, |t| {
                t.facts.countries.clear()
            }),
            (&["/series/seasons"], List, |t| t.orders.clear()),
            (&["/dvd/episodes"], List, |t| t.orders.clear()),
            (&["/dvd/episodes/0/number"], Number, |t| {
                t.orders[0].episodes.remove(0);
            }),
            (&["/aired/episodes"], List, |t| t.parts.clear()),
            // An episode with no number is left out, not the show.
            (&["/aired/episodes/0/seasonNumber"], Number, |t| {
                t.parts.remove(0);
            }),
            (&["/aired/episodes/0/number"], Number, |t| {
                t.parts.remove(0);
            }),
            (&["/aired/episodes/0/name"], Text, |t| {
                t.parts[0].name = None
            }),
            (&["/aired/episodes/0/aired"], Text, |t| {
                t.parts[0].release_dates.air = None;
            }),
            // The show's own running time stands in.
            (&["/aired/episodes/0/runtime"], Minutes, |t| {
                t.parts[0].running_minutes = Some(50);
            }),
            (&["/aired/episodes/0/absoluteNumber"], Minutes, |t| {
                t.parts[0].absolute = None;
            }),
        ],
    };
    format.check();
}

/// A Title with no id or name could be taken for another one.
#[test]
fn an_answer_with_no_id_or_name_is_refused() {
    type Read = fn(&Value) -> Result<TitleMetadata, Error>;
    let cases: [(Value, Read, [&str; 2]); 3] = [
        (tmdb_film(), read_tmdb_film, ["/id", "/title"]),
        (tmdb_show(), read_tmdb_show, ["/show/id", "/show/name"]),
        (tvdb_show(), read_tvdb_show, ["/series/id", "/series/name"]),
    ];
    for (whole, read, fields) in cases {
        for at in fields {
            for value in [None, Some(Value::Null), Some(json!([]))] {
                let mut answer = whole.clone();
                put(&mut answer, at, value.clone());
                assert!(read(&answer).is_err(), "{at} as {value:?}");
            }
        }
    }
}

#[test]
fn episodes_out_of_order_or_sent_twice_read_the_same() {
    type Read = fn(&Value) -> Result<TitleMetadata, Error>;
    let cases: [(Value, Read, &str, &str); 3] = [
        (tmdb_show(), read_tmdb_show, "seasons", "/seasons"),
        (
            tmdb_show(),
            read_tmdb_show,
            "episodes",
            "/seasons/1/episodes",
        ),
        (tvdb_show(), read_tvdb_show, "aired", "/aired/episodes"),
    ];
    for (whole, read, name, at) in cases {
        let expected = read(&whole).unwrap();
        let mut answer = whole;
        let list = answer.pointer_mut(at).unwrap().as_array_mut().unwrap();
        list.reverse();
        list.push(list[0].clone());
        assert_eq!(read(&answer).unwrap(), expected, "{name}");
    }
}

/// A page read as the last one drops every episode after it.
#[test]
fn a_tvdb_answer_has_a_next_page_only_when_it_names_one() {
    let cases = [
        (json!({"data": 1}), false),
        (json!({"data": 1, "links": null}), false),
        (json!({"data": 1, "links": {}}), false),
        (json!({"data": 1, "links": {"next": null}}), false),
        (json!({"data": 1, "links": {"next": ""}}), false),
        (
            json!({"data": 1, "links": {"next": "https://api.example/?page=1"}}),
            true,
        ),
    ];
    for (answer, next) in cases {
        let page: tvdb::Answer<u8> = serde_json::from_value(answer.clone()).unwrap();
        assert_eq!(page.has_next(), next, "{answer}");
    }
}
