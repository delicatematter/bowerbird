//! The fixed films and shows every stub answers from. Real ids, so a Want made against
//! the stubs reads like one made against TMDB; made-up dates past the first air date.

use jiff::civil::Date;
use jiff::{Span, ToSpan as _};

use crate::magnet::{Misbehaviour, Pack};

/// Title, TMDB id, IMDb id, cinema date.
const FILMS: &[(&str, u64, &str, &str)] = &[
    ("Alien", 348, "tt0078748", "1979-05-25"),
    ("Amélie", 194, "tt99021191", "2001-04-25"),
    ("Arrival", 329865, "tt2543164", "2016-11-11"),
    ("Back to the Future", 105, "tt0088763", "1985-07-03"),
    ("Blade Runner 2049", 335984, "tt1856101", "2017-10-06"),
    // A stand-up special, for the Placement script.
    ("Bo Burnham: Inside", 823754, "tt14544192", "2021-05-30"),
    ("Dune", 438631, "tt1160419", "2021-10-22"),
    ("Dune: Part Two", 693134, "tt15239678", "2024-03-01"),
    // Named like the one above: a search has to tell them apart.
    ("Dune", 841, "tt0087182", "1984-12-14"),
    (
        "Everything Everywhere All at Once",
        545611,
        "tt6710474",
        "2022-03-25",
    ),
    ("Fight Club", 550, "tt0137523", "1999-10-15"),
    ("Forrest Gump", 13, "tt0109830", "1994-07-06"),
    ("Get Out", 419430, "tt5052448", "2017-02-24"),
    ("Gladiator", 98, "tt0172495", "2000-05-05"),
    ("Inception", 27205, "tt1375666", "2010-07-16"),
    ("Interstellar", 157336, "tt0816692", "2014-11-07"),
    ("Jurassic Park", 329, "tt0107290", "1993-06-11"),
    ("Mad Max: Fury Road", 76341, "tt1392190", "2015-05-15"),
    ("Oppenheimer", 872585, "tt15398776", "2023-07-21"),
    ("Parasite", 496243, "tt6751668", "2019-05-30"),
    ("Pulp Fiction", 680, "tt0110912", "1994-10-14"),
    (
        "Spider-Man: Into the Spider-Verse",
        324857,
        "tt4633694",
        "2018-12-14",
    ),
    ("Spirited Away", 129, "tt0245429", "2001-07-20"),
    ("The Dark Knight", 155, "tt0468569", "2008-07-18"),
    (
        "The Lord of the Rings: The Fellowship of the Ring",
        120,
        "tt0120737",
        "2001-12-19",
    ),
    ("The Godfather", 238, "tt0068646", "1972-03-24"),
    ("The Matrix", 603, "tt0133093", "1999-03-31"),
    ("The Shawshank Redemption", 278, "tt0111161", "1994-09-23"),
    ("The Social Network", 37799, "tt1285016", "2010-10-01"),
    ("Toy Story", 862, "tt0114709", "1995-11-22"),
    ("Up", 14160, "tt1049413", "2009-05-29"),
    ("WALL·E", 10681, "tt0910970", "2008-06-27"),
    ("Whiplash", 244786, "tt2582802", "2014-10-10"),
];

/// A made-up film out on digital today, whatever day the Stubs start: the Torznab Stub
/// publishes its Releases one by one from the first search for it, so a Want for it
/// collects before it chooses. Title, TMDB id, IMDb id; ids past any real film's.
pub const OUT_TODAY: (&str, u64, &str) = ("Kestrel Point", 1_990_001, "tt9990001");

/// What the Classifier reads: genres, studio or network, original language, country of
/// origin and keywords, as TMDB words them. Titles not listed have none.
const FACTS: &[(&str, Facts)] = &[
    (
        "Bo Burnham: Inside",
        Facts {
            genres: &["Comedy", "Music"],
            studio: "Netflix",
            language: "en",
            country: "US",
            keywords: &["stand-up comedy", "musical"],
        },
    ),
    (
        "The Godfather",
        Facts {
            genres: &["Drama", "Crime"],
            studio: "Paramount Pictures",
            language: "en",
            country: "US",
            keywords: &["mafia"],
        },
    ),
    (
        "Dune",
        Facts {
            genres: &["Science Fiction", "Adventure"],
            studio: "Legendary Pictures",
            language: "en",
            country: "US",
            keywords: &["based on novel or book"],
        },
    ),
    (
        "Amélie",
        Facts {
            genres: &["Comedy", "Romance"],
            studio: "UGC",
            language: "fr",
            country: "FR",
            keywords: &[],
        },
    ),
    (
        "Parasite",
        Facts {
            genres: &["Comedy", "Thriller", "Drama"],
            studio: "Barunson E&A",
            language: "ko",
            country: "KR",
            keywords: &[],
        },
    ),
    (
        "Spirited Away",
        Facts {
            genres: &["Animation", "Family", "Fantasy"],
            studio: "Studio Ghibli",
            language: "ja",
            country: "JP",
            keywords: &["anime"],
        },
    ),
    (
        "Toy Story",
        Facts {
            genres: &["Animation", "Family", "Comedy"],
            studio: "Pixar",
            language: "en",
            country: "US",
            keywords: &[],
        },
    ),
    (
        "Breaking Bad",
        Facts {
            genres: &["Drama", "Crime"],
            studio: "AMC",
            language: "en",
            country: "US",
            keywords: &[],
        },
    ),
    (
        "Severance",
        Facts {
            genres: &["Drama", "Mystery", "Sci-Fi & Fantasy"],
            studio: "Apple TV+",
            language: "en",
            country: "US",
            keywords: &[],
        },
    ),
    (
        "Attack on Titan",
        Facts {
            genres: &["Animation", "Action & Adventure"],
            studio: "MBS",
            language: "ja",
            country: "JP",
            keywords: &["anime"],
        },
    ),
];

#[derive(Debug, Clone, Copy, Default)]
pub struct Facts {
    pub genres: &'static [&'static str],
    pub studio: &'static str,
    pub language: &'static str,
    pub country: &'static str,
    pub keywords: &'static [&'static str],
}

fn facts(name: &str) -> Facts {
    FACTS
        .iter()
        .find(|(title, _)| *title == name)
        .map(|(_, facts)| *facts)
        .unwrap_or_default()
}

/// Films with one more Release, best of the lot for the built-in Profiles, that the torrent
/// client stub mistreats: the Playground shows recovery from each without setup.
const MISBEHAVING: &[(&str, Misbehaviour)] = &[
    ("Gladiator", Misbehaviour::Stall),
    ("Inception", Misbehaviour::Error),
    ("Interstellar", Misbehaviour::Sample),
    ("Pulp Fiction", Misbehaviour::NoSeeds),
    ("Whiplash", Misbehaviour::Reject),
];

/// Films whose every Release comes packed, so Unpack has work: Alien in a stored RAR set,
/// Arrival behind a password.
const PACKED: &[(&str, Pack)] = &[("Alien", Pack::Rar), ("Arrival", Pack::EncryptedRar)];

/// Episode names by show and season; the rest are "Episode N".
const EPISODE_NAMES: &[(&str, u32, &[&str])] = &[(
    "Breaking Bad",
    1,
    &[
        "Pilot",
        "Cat's in the Bag...",
        "...And the Bag's in the River",
        "Cancer Man",
        "Gray Matter",
        "Crazy Handful of Nothin'",
        "A No-Rough-Stuff-Type Deal",
    ],
)];

/// Name, TMDB id, TVDB id, IMDb id, first air date, episodes per season, and whether the
/// last season is airing now.
type ShowRow = (
    &'static str,
    u64,
    u64,
    &'static str,
    &'static str,
    &'static [u32],
    bool,
);

const SHOWS: &[ShowRow] = &[
    (
        "Breaking Bad",
        1396,
        81189,
        "tt99090374",
        "2008-01-20",
        &[7, 13, 13, 13, 16],
        false,
    ),
    (
        "Game of Thrones",
        1399,
        121361,
        "tt0944947",
        "2011-04-17",
        &[10, 10, 10, 10, 10, 10, 7, 6],
        false,
    ),
    (
        "Stranger Things",
        66732,
        305288,
        "tt4574334",
        "2016-07-15",
        &[8, 9, 8, 9],
        false,
    ),
    (
        "The Mandalorian",
        82856,
        361753,
        "tt8111088",
        "2019-11-12",
        &[8, 8, 8],
        false,
    ),
    // Two shows of one name: a show folder without a year fits both. Seasons stop early.
    (
        "The Office",
        2316,
        73244,
        "tt99038667",
        "2005-03-24",
        &[6, 22],
        false,
    ),
    (
        "The Office",
        2996,
        78107,
        "tt0290978",
        "2001-07-09",
        &[6, 6],
        false,
    ),
    // Its last season is made up: half aired, half still to come.
    (
        "Severance",
        95396,
        371980,
        "tt99112807",
        "2022-02-18",
        &[9, 10, 8],
        true,
    ),
];

/// Shows whose Releases are numbered across seasons (`Name - 28`), as anime trackers name
/// them. Real ids; the seasons stop early.
const ANIME: &[ShowRow] = &[(
    "Attack on Titan",
    1429,
    267440,
    "tt2560140",
    "2013-04-07",
    &[25, 12, 22],
    false,
)];

/// A show's alternative titles, as TMDB lists them and some trackers name Releases.
const ALIASES: &[(&str, &[&str])] = &[("Attack on Titan", &["Shingeki no Kyojin"])];

/// How far before the stubs started the airing season's first episode aired. With
/// weekly episodes, four of eight are out.
const AIRING_STARTED_DAYS_AGO: i64 = 24;

#[derive(Debug, Clone)]
pub struct Film {
    pub tmdb_id: u64,
    pub imdb_id: &'static str,
    pub title: &'static str,
    pub cinema: Date,
    pub misbehaving: Option<Misbehaviour>,
    /// How every one of its Releases arrives.
    pub pack: Pack,
    pub facts: Facts,
    /// In the library tree a generated catalogue writes.
    pub on_disk: bool,
    /// Out on digital today: see [`OUT_TODAY`].
    pub out_today: bool,
}

impl Film {
    /// Three months after the cinema, as most films go.
    pub fn digital(&self) -> Date {
        add_days(self.cinema, 90)
    }

    pub fn year(&self) -> i16 {
        self.cinema.year()
    }
}

#[derive(Debug, Clone)]
pub struct Show {
    pub tmdb_id: u64,
    pub tvdb_id: u64,
    pub imdb_id: &'static str,
    pub name: &'static str,
    pub aliases: &'static [&'static str],
    pub first_air: Date,
    pub airing: bool,
    /// Its Releases carry absolute numbers, not `S01E01`.
    pub anime: bool,
    pub seasons: Vec<Season>,
    pub facts: Facts,
}

impl Show {
    pub fn year(&self) -> i16 {
        self.first_air.year()
    }

    pub fn season(&self, number: u32) -> Option<&Season> {
        self.seasons.iter().find(|season| season.number == number)
    }
}

#[derive(Debug, Clone)]
pub struct Season {
    pub number: u32,
    pub episodes: Vec<Episode>,
}

impl Season {
    /// Every episode has aired by `today`: what a season pack needs.
    pub fn complete(&self, today: Date) -> bool {
        self.episodes.iter().all(|episode| episode.air <= today)
    }
}

#[derive(Debug, Clone)]
pub struct Episode {
    pub season: u32,
    pub number: u32,
    pub name: String,
    pub air: Date,
    /// In the library tree a generated catalogue writes.
    pub on_disk: bool,
}

/// Built once at start, so the airing season's dates stay put while the stubs run.
#[derive(Debug, Clone)]
pub struct Catalogue {
    pub today: Date,
    pub films: Vec<Film>,
    pub shows: Vec<Show>,
    /// What the Radarr Stub lists.
    pub radarr: Vec<RadarrFilm>,
    /// What the Sonarr Stub lists; its series id is the place here, from 1.
    pub sonarr: Vec<SonarrShow>,
}

#[derive(Debug, Clone)]
pub struct RadarrFilm {
    pub tmdb_id: u64,
    pub has_file: bool,
    pub monitored: bool,
    pub profile: u64,
}

#[derive(Debug, Clone)]
pub struct SonarrShow {
    pub tmdb_id: u64,
    pub monitoring: Monitoring,
    pub profile: u64,
}

/// How Sonarr follows a show.
#[derive(Debug, Clone, Copy)]
pub enum Monitoring {
    /// Every season and new ones.
    All,
    /// One season, nothing new.
    Season(u32),
    /// Episodes not aired yet, and new seasons.
    Future,
    None,
}

/// Radarr's films: on disk, missing, and one left unmonitored. TMDB id, has a file,
/// monitored, quality profile id.
const RADARR: &[(u64, bool, bool, u64)] = &[
    (603, true, true, 4),    // The Matrix
    (550, true, true, 5),    // Fight Club
    (862, false, true, 4),   // Toy Story
    (14160, false, true, 4), // Up
    (13, false, false, 1),   // Forrest Gump
];

/// Sonarr's shows, by TMDB id, with its quality profile id.
const SONARR: &[(u64, Monitoring, u64)] = &[
    (1396, Monitoring::All, 4),       // Breaking Bad
    (1399, Monitoring::Season(1), 4), // Game of Thrones
    (95396, Monitoring::Future, 5),   // Severance, half its last season still to air
    (66732, Monitoring::None, 1),     // Stranger Things
];

/// Either kind of Title, for the Indexer, which serves both.
pub enum Entry<'a> {
    Film(&'a Film),
    Show(&'a Show),
}

impl Catalogue {
    pub fn new(today: Date) -> Self {
        let films = FILMS
            .iter()
            .map(|&(title, tmdb_id, imdb_id, cinema)| Film {
                tmdb_id,
                imdb_id,
                title,
                cinema: date(cinema),
                misbehaving: MISBEHAVING
                    .iter()
                    .find(|(name, _)| *name == title)
                    .map(|(_, misbehaviour)| *misbehaviour),
                pack: PACKED
                    .iter()
                    .find(|(name, _)| *name == title)
                    .map_or(Pack::Loose, |&(_, pack)| pack),
                facts: facts(title),
                on_disk: false,
                out_today: false,
            })
            .chain(std::iter::once({
                let (title, tmdb_id, imdb_id) = OUT_TODAY;
                Film {
                    tmdb_id,
                    imdb_id,
                    title,
                    // Digital comes 90 days after the cinema.
                    cinema: add_days(today, -90),
                    misbehaving: None,
                    pack: Pack::Loose,
                    facts: Facts::default(),
                    on_disk: false,
                    out_today: true,
                }
            }))
            .collect();
        let rows = SHOWS.iter().map(|row| (row, false));
        let shows = rows
            .chain(ANIME.iter().map(|row| (row, true)))
            .map(
                |(&(name, tmdb_id, tvdb_id, imdb_id, first_air, counts, airing), anime)| {
                    let first_air = date(first_air);
                    let last = counts.len();
                    let seasons = (1..=last)
                        .zip(counts)
                        .map(|(number, &count)| {
                            let start = if airing && number == last {
                                add_days(today, -AIRING_STARTED_DAYS_AGO)
                            } else {
                                add_days(first_air, 365 * (number as i64 - 1))
                            };
                            season(name, number as u32, count, start)
                        })
                        .collect();
                    let aliases = ALIASES
                        .iter()
                        .find(|(show, _)| *show == name)
                        .map_or(&[][..], |(_, aliases)| *aliases);
                    Show {
                        tmdb_id,
                        tvdb_id,
                        imdb_id,
                        name,
                        aliases,
                        first_air,
                        airing,
                        anime,
                        seasons,
                        facts: facts(name),
                    }
                },
            )
            .collect();
        let radarr = RADARR
            .iter()
            .map(|&(tmdb_id, has_file, monitored, profile)| RadarrFilm {
                tmdb_id,
                has_file,
                monitored,
                profile,
            })
            .collect();
        let sonarr = SONARR
            .iter()
            .map(|&(tmdb_id, monitoring, profile)| SonarrShow {
                tmdb_id,
                monitoring,
                profile,
            })
            .collect();
        Self {
            today,
            films,
            shows,
            radarr,
            sonarr,
        }
    }

    pub fn film(&self, tmdb_id: u64) -> Option<&Film> {
        self.films.iter().find(|film| film.tmdb_id == tmdb_id)
    }

    pub fn show(&self, tmdb_id: u64) -> Option<&Show> {
        self.shows.iter().find(|show| show.tmdb_id == tmdb_id)
    }

    /// Search by name as TMDB does, loosely: every word of the query appears in the
    /// title, case and punctuation aside.
    pub fn search_films(&self, query: &str, year: Option<i16>) -> Vec<&Film> {
        self.films
            .iter()
            .filter(|film| words_match(query, film.title))
            .filter(|film| year.is_none_or(|year| film.year() == year))
            .collect()
    }

    pub fn search_shows(&self, query: &str, year: Option<i16>) -> Vec<&Show> {
        self.shows
            .iter()
            .filter(|show| words_match(query, show.name))
            .filter(|show| year.is_none_or(|year| show.year() == year))
            .collect()
    }

    /// The Title an Indexer query names in free text: the longest title the query
    /// contains, so `Dune Part Two 2024` is not taken for `Dune`; of same-named films, the
    /// one whose year it names.
    pub fn named_in(&self, text: &str) -> Option<Entry<'_>> {
        let text = format!(" {} ", normalize(text));
        let contains = |name: &str| text.contains(&format!(" {} ", normalize(name)));
        let films = self
            .films
            .iter()
            .filter(|film| contains(film.title))
            .map(|film| {
                let year = contains(&film.year().to_string());
                ((film.title.len(), year), Entry::Film(film))
            });
        let shows = self.shows.iter().flat_map(|show| {
            let names = std::iter::once(&show.name).chain(show.aliases);
            names
                .filter(|name| contains(name))
                .map(move |name| ((name.len(), false), Entry::Show(show)))
        });
        films
            .chain(shows)
            // The first of equals: the catalogue lists the better-known film first.
            .min_by_key(|(rank, _)| std::cmp::Reverse(*rank))
            .map(|(_, entry)| entry)
    }
}

fn season(show: &str, number: u32, count: u32, start: Date) -> Season {
    let names = EPISODE_NAMES
        .iter()
        .find(|(name, season, _)| *name == show && *season == number)
        .map_or(&[][..], |(_, _, names)| *names);
    let episodes = (1..=count)
        .map(|episode| Episode {
            season: number,
            number: episode,
            name: names
                .get(episode as usize - 1)
                .map_or_else(|| format!("Episode {episode}"), |name| (*name).to_owned()),
            air: add_days(start, 7 * (i64::from(episode) - 1)),
            on_disk: false,
        })
        .collect();
    Season { number, episodes }
}

#[allow(
    clippy::expect_used,
    reason = "the dates are compile-time constants; every test reads the catalogue"
)]
fn date(text: &str) -> Date {
    text.parse().expect("catalogue date is YYYY-MM-DD")
}

/// Saturates at jiff's range, decades past any date here.
pub fn add_days(date: Date, days: i64) -> Date {
    let span: Span = days.days();
    date.checked_add(span).unwrap_or(date)
}

/// Lowercase ASCII words: accents folded, `&` spelled out, punctuation dropped.
pub fn normalize(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        let folded = fold(c);
        if folded.is_ascii_alphanumeric() {
            out.push(folded.to_ascii_lowercase());
        } else if c == '&' {
            // `Archive & Echo` is found as `Archive and Echo`, as TMDB finds it.
            if !out.is_empty() && !out.ends_with(' ') {
                out.push(' ');
            }
            out.push_str("and ");
        } else if (c.is_whitespace() || matches!(c, '.' | '_' | '-' | '·')) && !out.ends_with(' ')
        {
            out.push(' ');
        }
    }
    out.trim().to_owned()
}

fn words_match(query: &str, title: &str) -> bool {
    let title = format!(" {} ", normalize(title));
    let words = normalize(query);
    !words.is_empty()
        && words
            .split(' ')
            .all(|word| title.contains(&format!(" {word} ")))
}

/// The accents the catalogue and typical queries use, either case.
pub fn fold(c: char) -> char {
    match c {
        'À' | 'Á' | 'Â' | 'Ä' | 'Ã' | 'Å' => 'A',
        'È' | 'É' | 'Ê' | 'Ë' => 'E',
        'Ì' | 'Í' | 'Î' | 'Ï' => 'I',
        'Ò' | 'Ó' | 'Ô' | 'Ö' | 'Õ' => 'O',
        'Ù' | 'Ú' | 'Û' | 'Ü' => 'U',
        'Ñ' => 'N',
        'Ç' => 'C',
        'à' | 'á' | 'â' | 'ä' | 'ã' | 'å' => 'a',
        'è' | 'é' | 'ê' | 'ë' => 'e',
        'ì' | 'í' | 'î' | 'ï' => 'i',
        'ò' | 'ó' | 'ô' | 'ö' | 'õ' => 'o',
        'ù' | 'ú' | 'û' | 'ü' => 'u',
        'ñ' => 'n',
        'ç' => 'c',
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn catalogue() -> Catalogue {
        Catalogue::new(date("2026-12-11"))
    }

    #[test]
    fn search_takes_every_word_and_the_year() {
        let catalogue = catalogue();
        let titles = |query: &str, year| -> Vec<&str> {
            let found = catalogue.search_films(query, year);
            found.iter().map(|film| film.title).collect()
        };
        assert_eq!(titles("dune", None), ["Dune", "Dune: Part Two", "Dune"]);
        assert_eq!(titles("Dune", Some(2021)), ["Dune"]);
        assert_eq!(titles("amelie", None), ["Amélie"]);
        assert_eq!(titles("wall-e", None), ["WALL·E"]);
        assert!(titles("", None).is_empty(), "an empty query finds nothing");
    }

    #[test]
    fn free_text_names_the_longest_title() {
        let catalogue = catalogue();
        let named = |text| match catalogue.named_in(text) {
            Some(Entry::Film(film)) => film.title,
            Some(Entry::Show(show)) => show.name,
            None => "",
        };
        assert_eq!(named("Dune 2021"), "Dune");
        assert!(
            matches!(catalogue.named_in("Dune 1984"), Some(Entry::Film(film)) if film.year() == 1984)
        );
        assert!(
            matches!(catalogue.named_in("Dune 2021"), Some(Entry::Film(film)) if film.year() == 2021)
        );
        assert_eq!(named("Dune Part Two 2024"), "Dune: Part Two");
        assert_eq!(named("Severance S03E02"), "Severance");
        assert_eq!(named("Nothing Here"), "");
    }

    #[test]
    fn the_airing_season_is_half_out() {
        let catalogue = catalogue();
        let severance = catalogue.show(95396).unwrap();
        let last = severance.seasons.last().unwrap();
        let out = last
            .episodes
            .iter()
            .filter(|episode| episode.air <= catalogue.today)
            .count();
        assert_eq!((out, last.episodes.len()), (4, 8), "{last:?}");
        assert!(!last.complete(catalogue.today), "no pack for it yet");
        assert!(severance.season(1).unwrap().complete(catalogue.today));
    }
}
