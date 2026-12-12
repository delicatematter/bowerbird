//! A catalogue of any size, made from a seed: the same seed and sizes always give the same
//! films, shows, ids and dates, so a rehearsal can be run again and its library tree
//! written to match.

use std::collections::HashSet;

use jiff::civil::Date;

use crate::catalogue::{
    Catalogue, Episode, Facts, Film, Monitoring, RadarrFilm, Season, Show, SonarrShow, add_days,
};
use crate::magnet::{Misbehaviour, Pack};

/// The sizes and seed of a generated catalogue.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GeneratedCatalogue {
    pub seed: u64,
    pub films: u32,
    pub shows: u32,
    /// The most seasons a show has; each has between one and this many. The first show
    /// runs at least 20, so a long show page is always there.
    pub seasons: u32,
    /// The most episodes in a season; each has between half this and this many.
    pub episodes: u32,
}

impl Default for GeneratedCatalogue {
    /// A large library: many films, many shows and many episodes.
    fn default() -> Self {
        Self {
            seed: 1,
            films: 500,
            shows: 150,
            seasons: 7,
            episodes: 13,
        }
    }
}

/// A way a Release goes wrong, as the hand-written catalogue has one film of each.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Trouble {
    Misbehaving(Misbehaviour),
    /// Every Release behind a password nobody has.
    Encrypted,
}

impl Trouble {
    const ALL: [Self; 6] = [
        Self::Misbehaving(Misbehaviour::Stall),
        Self::Misbehaving(Misbehaviour::NoSeeds),
        Self::Misbehaving(Misbehaviour::Error),
        Self::Misbehaving(Misbehaviour::Sample),
        Self::Misbehaving(Misbehaviour::Reject),
        Self::Encrypted,
    ];

    /// The word a driver picks it by: the Release group's, lowercased, or `encrypted`.
    pub fn word(self) -> String {
        match self {
            Self::Misbehaving(misbehaviour) => misbehaviour.group().to_lowercase(),
            Self::Encrypted => "encrypted".to_owned(),
        }
    }
}

/// A wanted film that goes wrong: out, not on disk, monitored in Radarr with no file, so a
/// Takeover makes it a Want under `HD-1080p`, where its bad Release ranks first.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Troubled {
    pub trouble: Trouble,
    pub tmdb_id: u64,
    pub title: &'static str,
    pub year: i16,
}

/// Radarr's `HD-1080p`: a 4K Profile would take a clean 2160p Release over the bad 1080p one.
const TROUBLED_PROFILE: u64 = 4;

/// SplitMix64: tiny, and the same numbers on every platform and release, which a crate's
/// generator does not promise.
pub(crate) struct Rng(u64);

impl Rng {
    pub(crate) fn new(seed: u64, stream: u64) -> Self {
        Self(seed ^ stream.wrapping_mul(0xA076_1D64_78BD_642F))
    }

    pub(crate) fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// In `0..n`; 0 when `n` is 0.
    pub(crate) fn below(&mut self, n: u64) -> u64 {
        if n == 0 { 0 } else { self.next() % n }
    }

    /// In `low..=high`.
    pub(crate) fn between(&mut self, low: u64, high: u64) -> u64 {
        low + self.below(high.saturating_sub(low) + 1)
    }

    /// True `percent` times in a hundred.
    pub(crate) fn chance(&mut self, percent: u64) -> bool {
        self.below(100) < percent
    }

    pub(crate) fn pick<'a, T>(&mut self, items: &'a [T]) -> &'a T {
        &items[self.below(items.len() as u64) as usize]
    }
}

const ADJECTIVES: &[&str] = &[
    "Silent", "Crimson", "Hollow", "Last", "Burning", "Quiet", "Golden", "Broken", "Wild",
    "Distant", "Northern", "Electric", "Frozen", "Little", "Secret", "Lonely", "Bright", "Iron",
    "Paper", "Glass", "Velvet", "Midnight", "Savage", "Gentle", "Lost", "Endless",
];

const NOUNS: &[&str] = &[
    "River",
    "Harbor",
    "Orchard",
    "Signal",
    "Lantern",
    "Garden",
    "Mirror",
    "Frontier",
    "Kingdom",
    "Station",
    "Echo",
    "Horizon",
    "Machine",
    "Island",
    "Comet",
    "Witness",
    "Archive",
    "Tide",
    "Meadow",
    "Engine",
    "Monarch",
    "Season",
    "Ember",
    "Hunter",
    "Atlas",
    "Lighthouse",
    "Canyon",
    "Parade",
    "Shadow",
    "Promise",
];

/// Accented words, so search and folder names fold them.
const ACCENTED: &[&str] = &[
    "Café",
    "Été",
    "Mañana",
    "Noël",
    "Señorita",
    "Zoë",
    "Crème",
    "Fiancée",
    "Déjà Vu",
    "Château",
    "Smörgåsbord",
    "Über",
];

const PLACES: &[&str] = &[
    "Lisbon",
    "Kyoto",
    "Marseille",
    "Oslo",
    "Tangier",
    "Havana",
    "Reykjavík",
    "Montréal",
    "São Paulo",
    "Kraków",
    "Málaga",
    "Brooklyn",
    "Dakar",
];

const PEOPLE: &[&str] = &[
    "Amélie", "Otto", "Margot", "Ines", "Hugo", "Beatriz", "Felix", "Nadia", "Jonas", "Chloé",
    "Mateo", "Ingrid",
];

const NUMBERS: &[&str] = &[
    "Two", "Three", "Seven", "Nine", "Twelve", "12", "47", "1000",
];

const SEQUELS: &[&str] = &["2", "3", "II", "III", "Part Two", "Returns", "Reloaded"];

const FILM_GENRES: &[&str] = &[
    "Drama",
    "Crime",
    "Thriller",
    "Mystery",
    "Science Fiction",
    "Adventure",
    "Action",
    "Comedy",
    "Romance",
    "Family",
    "Animation",
    "Fantasy",
    "Horror",
    "History",
    "War",
    "Documentary",
    "Music",
];

const SHOW_GENRES: &[&str] = &[
    "Drama",
    "Crime",
    "Mystery",
    "Sci-Fi & Fantasy",
    "Action & Adventure",
    "Comedy",
    "Animation",
    "Family",
    "Documentary",
    "Reality",
    "Kids",
];

const STUDIOS: &[&str] = &[
    "Paramount Pictures",
    "Warner Bros. Pictures",
    "A24",
    "Studio Ghibli",
    "Pixar",
    "Legendary Pictures",
    "Gaumont",
    "StudioCanal",
    "Toho",
    "Neon",
    "Focus Features",
    "Blumhouse Productions",
    "CJ Entertainment",
];

const NETWORKS: &[&str] = &[
    "HBO",
    "AMC",
    "BBC One",
    "Netflix",
    "Apple TV+",
    "FX",
    "Channel 4",
    "NHK",
    "Canal+",
    "Prime Video",
    "ABC",
    "MBS",
];

const KEYWORDS: &[&str] = &[
    "based on novel or book",
    "sequel",
    "remake",
    "biography",
    "heist",
    "coming of age",
    "small town",
    "time travel",
    "road trip",
];

/// Original language and country of origin; English most of the time.
const ORIGINS: &[(&str, &str)] = &[
    ("en", "US"),
    ("en", "US"),
    ("en", "US"),
    ("en", "GB"),
    ("en", "US"),
    ("fr", "FR"),
    ("ja", "JP"),
    ("ko", "KR"),
    ("de", "DE"),
    ("es", "ES"),
    ("sv", "SE"),
    ("it", "IT"),
];

const STANDUP: Facts = Facts {
    genres: &["Comedy"],
    studio: "Netflix",
    language: "en",
    country: "US",
    keywords: &["stand-up comedy"],
};

const ANIME: Facts = Facts {
    genres: &["Animation", "Action & Adventure"],
    studio: "MBS",
    language: "ja",
    country: "JP",
    keywords: &["anime"],
};

/// Quality profile ids the Radarr and Sonarr Stubs know, weighted to `HD-1080p`.
const PROFILES: &[u64] = &[4, 4, 4, 5, 1];

/// Built once when the Stubs start and never dropped, so names are leaked to the
/// `&'static str` the hand-written catalogue uses: a few hundred kilobytes at 500 films.
fn leak(text: String) -> &'static str {
    text.leak()
}

/// A window of `list`, so a Title's facts are a static slice with no allocation per
/// combination.
fn window(rng: &mut Rng, list: &'static [&'static str], most: u64) -> &'static [&'static str] {
    let len = rng.between(1, most) as usize;
    let start = rng.below((list.len() - len + 1) as u64) as usize;
    &list[start..start + len]
}

fn facts(rng: &mut Rng, genres: &'static [&'static str], studios: &[&'static str]) -> Facts {
    let (language, country) = *rng.pick(ORIGINS);
    Facts {
        genres: window(rng, genres, 3),
        studio: rng.pick(studios),
        language,
        country,
        keywords: if rng.chance(30) {
            window(rng, KEYWORDS, 2)
        } else {
            &[]
        },
    }
}

fn article(noun: &str) -> &'static str {
    if noun.starts_with(['A', 'E', 'I', 'O', 'U']) {
        "An"
    } else {
        "A"
    }
}

fn film_name(rng: &mut Rng) -> String {
    let adjective = *rng.pick(ADJECTIVES);
    let noun = *rng.pick(NOUNS);
    let other = *rng.pick(NOUNS);
    match rng.below(14) {
        0 | 1 => format!("The {adjective} {noun}"),
        2 => format!("{} {noun} in {}", article(noun), rng.pick(PLACES)),
        3 => format!("{noun} of the {adjective} {other}"),
        4 => format!("{}: {adjective} {noun}", rng.pick(ACCENTED)),
        5 => format!("{}'s {noun}", rng.pick(PEOPLE)),
        6 => format!("{} {noun}s", rng.pick(NUMBERS)),
        7 => format!("{noun} & {other}"),
        8 => format!("Les {noun}s de {}", rng.pick(PLACES)),
        9 => format!("{} {noun}", rng.pick(PLACES)),
        10 => format!("The {noun}"),
        11 => format!("{adjective} {noun}: {}", rng.pick(PEOPLE)),
        12 => format!("{noun} {}", rng.pick(ACCENTED)),
        _ => format!("{adjective} {noun}"),
    }
}

fn show_name(rng: &mut Rng) -> String {
    let adjective = *rng.pick(ADJECTIVES);
    let noun = *rng.pick(NOUNS);
    match rng.below(8) {
        0 | 1 => format!("The {noun}"),
        2 => format!("{} {noun}", rng.pick(PLACES)),
        3 => format!("{}'s {noun}", rng.pick(PEOPLE)),
        4 => format!("The {adjective} {noun}s"),
        5 => format!("{noun} {}", rng.pick(ACCENTED)),
        _ => format!("{adjective} {noun}"),
    }
}

fn date_in(rng: &mut Rng, year: i16) -> Date {
    let start = Date::new(year, 1, 1).unwrap_or_default();
    add_days(start, rng.below(365) as i64)
}

impl GeneratedCatalogue {
    /// The catalogue as of `today`: what has aired and what is still to come depend on it.
    pub(crate) fn build(&self, today: Date) -> Catalogue {
        let (films, troubled) = self.films(today);
        let shows = self.shows(today);
        let mut rng = Rng::new(self.seed, 4);
        // Radarr knows most films, a few on disk only in its eyes, and leaves some
        // unmonitored; Sonarr likewise for shows.
        let mut radarr = Vec::new();
        for film in &films {
            if rng.chance(95) {
                radarr.push(RadarrFilm {
                    tmdb_id: film.tmdb_id,
                    has_file: film.on_disk || rng.chance(2),
                    monitored: rng.chance(85),
                    profile: *rng.pick(PROFILES),
                });
            }
        }
        // After every draw, so the rest of the catalogue does not shift.
        for troubled in &troubled {
            let wanted = RadarrFilm {
                tmdb_id: troubled.tmdb_id,
                has_file: false,
                monitored: true,
                profile: TROUBLED_PROFILE,
            };
            match radarr.iter_mut().find(|r| r.tmdb_id == troubled.tmdb_id) {
                Some(known) => *known = wanted,
                None => radarr.push(wanted),
            }
        }
        let mut sonarr = Vec::new();
        for show in &shows {
            if rng.chance(92) {
                let monitoring = match rng.below(10) {
                    0 => Monitoring::None,
                    1 => Monitoring::Season(1),
                    2 => Monitoring::Future,
                    _ => Monitoring::All,
                };
                sonarr.push(SonarrShow {
                    tmdb_id: show.tmdb_id,
                    monitoring,
                    profile: *rng.pick(PROFILES),
                });
            }
        }
        Catalogue {
            today,
            films,
            shows,
            radarr,
            sonarr,
        }
    }

    /// One wanted film of each Trouble, whatever the seed, for a driver to pick by its word.
    pub fn troubled(&self, today: Date) -> Vec<Troubled> {
        self.films(today).1
    }

    fn films(&self, today: Date) -> (Vec<Film>, Vec<Troubled>) {
        let mut rng = Rng::new(self.seed, 1);
        let mut taken: HashSet<(String, i16)> = HashSet::new();
        let mut films: Vec<Film> = Vec::with_capacity(self.films as usize);
        let this_year = today.year();
        for index in 0..u64::from(self.films) {
            // A remake shares an earlier film's name; a sequel adds to it.
            let earlier =
                (!films.is_empty()).then(|| films[rng.below(films.len() as u64) as usize].title);
            let (name, year) = loop {
                let name = match (earlier, rng.below(100)) {
                    (Some(earlier), 0..=3) => earlier.to_owned(),
                    (Some(earlier), 4..=6) => format!("{earlier} {}", rng.pick(SEQUELS)),
                    _ => film_name(&mut rng),
                };
                // Mostly recent, a few old, a few not out yet.
                let year = match rng.below(100) {
                    0..=2 => this_year + 1,
                    3..=12 => rng.between(1930, 1969) as i16,
                    _ => rng.between(1970, this_year as u64) as i16,
                };
                if taken.insert((name.clone(), year)) {
                    break (name, year);
                }
            };
            let cinema = match year {
                y if y > this_year => add_days(today, rng.between(30, 300) as i64),
                y if y == this_year => add_days(today, -(rng.between(100, 200) as i64)),
                y => date_in(&mut rng, y),
            };
            let facts = if rng.chance(2) {
                STANDUP
            } else {
                facts(&mut rng, FILM_GENRES, STUDIOS)
            };
            let misbehaving = rng.chance(3).then(|| *rng.pick(&Misbehaviour::ALL));
            // Drawn whether released or not, so the stream, and the catalogue, do not
            // shift with the date.
            let kept = rng.chance(88);
            let released = add_days(cinema, 90) <= today;
            films.push(Film {
                tmdb_id: 2_000_000 + index,
                imdb_id: leak(format!("tt9{:07}", 100_000 + index)),
                title: leak(name),
                cinema,
                misbehaving,
                pack: Pack::Loose,
                facts,
                on_disk: released && kept,
                out_today: false,
            });
        }
        let troubled = trouble(&mut films, today);
        (films, troubled)
    }

    fn shows(&self, today: Date) -> Vec<Show> {
        let mut rng = Rng::new(self.seed, 2);
        let mut taken: HashSet<(String, i16)> = HashSet::new();
        let mut shows: Vec<Show> = Vec::with_capacity(self.shows as usize);
        let this_year = today.year();
        for index in 0..u64::from(self.shows) {
            let long = index == 0;
            let seasons = if long {
                self.seasons.max(20)
            } else {
                rng.between(1, u64::from(self.seasons.max(1))) as u32
            };
            // A show shares an earlier one's name now and then, as The Office does.
            let earlier =
                (!shows.is_empty()).then(|| shows[rng.below(shows.len() as u64) as usize].name);
            let airing = !long && rng.chance(10);
            let (name, first_air) = loop {
                let name = match (earlier, rng.chance(3)) {
                    (Some(earlier), true) => earlier.to_owned(),
                    _ => show_name(&mut rng),
                };
                let earliest = (i64::from(this_year) - i64::from(seasons)).max(1960);
                let latest = i64::from(this_year) - i64::from(seasons) + 1;
                let year = rng.between(
                    (earliest - 20).max(1960) as u64,
                    latest.max(earliest) as u64,
                ) as i16;
                if taken.insert((name.clone(), year)) {
                    break (name, date_in(&mut rng, year));
                }
            };
            let anime = !long && rng.chance(3);
            let mut episode_rng = Rng::new(self.seed, 3 + (index << 8));
            let most = u64::from(self.episodes.max(1));
            let seasons: Vec<Season> = (1..=seasons)
                .map(|number| {
                    let count = if long {
                        22
                    } else {
                        episode_rng.between(most.div_ceil(2), most) as u32
                    };
                    let start = if airing && number == seasons {
                        add_days(today, -24)
                    } else {
                        add_days(first_air, 365 * (i64::from(number) - 1))
                    };
                    let episodes = (1..=count)
                        .map(|episode| {
                            let air = add_days(start, 7 * (i64::from(episode) - 1));
                            Episode {
                                season: number,
                                number: episode,
                                name: episode_name(&mut episode_rng, episode),
                                air,
                                on_disk: air <= today && episode_rng.chance(93),
                            }
                        })
                        .collect();
                    Season { number, episodes }
                })
                .collect();
            // A show not in the library at all.
            let mut seasons = seasons;
            if rng.chance(8) {
                for episode in seasons.iter_mut().flat_map(|s| &mut s.episodes) {
                    episode.on_disk = false;
                }
            }
            shows.push(Show {
                tmdb_id: 3_000_000 + index,
                tvdb_id: 900_000 + index,
                imdb_id: leak(format!("tt8{:07}", 100_000 + index)),
                name: leak(name),
                aliases: &[],
                first_air,
                airing,
                anime,
                seasons,
                facts: if anime {
                    ANIME
                } else {
                    facts(&mut rng, SHOW_GENRES, NETWORKS)
                },
            });
        }
        shows
    }
}

/// Turns the newest films that are out and have a name of their own into one of each
/// Trouble, off disk: a film sharing its name with a remake could be matched to the other.
/// Drawn from no stream, so the rest of the catalogue stays as the seed made it.
fn trouble(films: &mut [Film], today: Date) -> Vec<Troubled> {
    let mut troubles = Trouble::ALL.into_iter();
    let mut troubled = Vec::new();
    for index in (0..films.len()).rev() {
        let film = &films[index];
        let alone = films.iter().filter(|f| f.title == film.title).count() == 1;
        if film.digital() > today || !alone {
            continue;
        }
        let Some(trouble) = troubles.next() else {
            break;
        };
        let film = &mut films[index];
        film.on_disk = false;
        (film.misbehaving, film.pack) = match trouble {
            Trouble::Misbehaving(misbehaviour) => (Some(misbehaviour), Pack::Loose),
            Trouble::Encrypted => (None, Pack::EncryptedRar),
        };
        troubled.push(Troubled {
            trouble,
            tmdb_id: film.tmdb_id,
            title: film.title,
            year: film.year(),
        });
    }
    troubled
}

fn episode_name(rng: &mut Rng, number: u32) -> String {
    match rng.below(6) {
        0 => format!("Episode {number}"),
        1 => format!("The {}", rng.pick(NOUNS)),
        2 => format!("{} and the {}", rng.pick(PEOPLE), rng.pick(NOUNS)),
        3 => format!("{} {}", rng.pick(ADJECTIVES), rng.pick(NOUNS)),
        4 => format!("{}, Part {}", rng.pick(NOUNS), 1 + number % 2),
        _ => (*rng.pick(PLACES)).to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn today() -> Date {
        "2026-12-11".parse().unwrap()
    }

    #[test]
    fn the_same_seed_gives_the_same_catalogue() {
        let size = GeneratedCatalogue::default();
        let a = size.build(today());
        let b = size.build(today());
        let titles = |c: &Catalogue| -> Vec<(&str, i16)> {
            c.films.iter().map(|f| (f.title, f.year())).collect()
        };
        assert_eq!(titles(&a), titles(&b));
        let other = GeneratedCatalogue { seed: 2, ..size }.build(today());
        assert_ne!(
            titles(&a),
            titles(&other),
            "another seed, another catalogue"
        );
    }

    #[test]
    fn the_default_size() {
        let catalogue = GeneratedCatalogue::default().build(today());
        assert_eq!(catalogue.films.len(), 500);
        assert_eq!(catalogue.shows.len(), 150);
        let episodes: usize = catalogue
            .shows
            .iter()
            .flat_map(|show| &show.seasons)
            .map(|season| season.episodes.len())
            .sum();
        assert!((5_000..7_000).contains(&episodes), "{episodes} episodes");
        assert_eq!(catalogue.shows[0].seasons.len(), 20, "one long show");
        let named: HashSet<(&str, i16)> = catalogue
            .films
            .iter()
            .map(|f| (f.title, f.year()))
            .collect();
        assert_eq!(named.len(), 500, "no two films share a name and year");
        let remade = catalogue
            .films
            .iter()
            .filter(|f| {
                catalogue
                    .films
                    .iter()
                    .any(|o| o.title == f.title && o.year() != f.year())
            })
            .count();
        assert!(remade > 0, "some names come back in other years");
        assert!(
            catalogue.films.iter().any(|f| f.cinema > catalogue.today),
            "some films are not out yet"
        );
        let ids: HashSet<u64> = catalogue.films.iter().map(|f| f.tmdb_id).collect();
        assert_eq!(ids.len(), 500);
    }

    #[test]
    fn every_seed_wants_a_film_of_each_trouble() {
        for seed in 1..=20 {
            let size = GeneratedCatalogue {
                seed,
                ..GeneratedCatalogue::default()
            };
            let catalogue = size.build(today());
            let troubled = size.troubled(today());
            let troubles: Vec<Trouble> = troubled.iter().map(|t| t.trouble).collect();
            assert_eq!(troubles, Trouble::ALL, "seed {seed}");
            for t in &troubled {
                let film = catalogue
                    .films
                    .iter()
                    .find(|f| f.tmdb_id == t.tmdb_id)
                    .unwrap();
                assert!(!film.on_disk && film.digital() <= today(), "{t:?}");
                let radarr = catalogue
                    .radarr
                    .iter()
                    .find(|r| r.tmdb_id == t.tmdb_id)
                    .unwrap();
                assert!(radarr.monitored && !radarr.has_file, "{t:?}");
            }
        }
    }

    #[test]
    fn a_title_with_an_ampersand_is_found_spelled_out() {
        let catalogue = GeneratedCatalogue::default().build(today());
        let film = catalogue
            .films
            .iter()
            .find(|f| f.title.contains(" & "))
            .unwrap();
        let spelled = film.title.replace('&', "and");
        let found = catalogue.search_films(&spelled, Some(film.year()));
        assert!(found.iter().any(|f| f.tmdb_id == film.tmdb_id), "{spelled}");
    }
}
