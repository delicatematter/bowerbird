//! The relay's answer format: `TitleMetadata` as protobuf (`proto/title.proto`). The upstream
//! mappings target `TitleMetadata`, never these types, so the encoding can change alone.

use bowerbird_metadata_types::date;
use bowerbird_metadata_types::metadata::{
    EpisodeOrder, EpisodeOrderName, OrderedEpisode, PartMetadata, Rating, ReleaseDates, ShowStatus,
    ShowType, TitleFacts, TitleMetadata,
};
use bowerbird_metadata_types::title::{ExternalIds, Kind};
use prost::Message as _;

/// The types `title.proto` compiles to.
pub mod proto {
    include!(concat!(env!("OUT_DIR"), "/bowerbird.relay.rs"));
}

/// The relay's own paths, whose answers are this format, as `/about` lists them. A prefix
/// ending in `/` takes an id after it.
pub const OWN_FILM_PATHS: [&str; 3] = ["/search/film", "/film/tmdb/", "/film/imdb/"];
pub const OWN_SHOW_PATHS: [&str; 4] = ["/search/show", "/show/tvdb/", "/show/tmdb/", "/show/imdb/"];

/// The longest search text the relay takes, in characters, once [`spelled`].
pub const MAX_SEARCH: usize = 200;

/// A search's one spelling, which the relay keys its cache by: words split on any space,
/// joined by one, in lower case. Both upstreams search without regard to case or spacing.
pub fn spelled(text: &str) -> String {
    text.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

/// An answer that is not a relay Title or Titles.
#[derive(Debug, thiserror::Error)]
pub enum FormatError {
    #[error("not the relay's format: {0}")]
    Decode(#[from] prost::DecodeError),
    #[error("a Title with no known kind")]
    NoKind,
    #[error("an episode order whose lists differ in length")]
    UnevenOrder,
}

/// A film or a show, as the relay serves it.
pub fn encode(title: &TitleMetadata) -> Vec<u8> {
    proto::Title::from(title).encode_to_vec()
}

/// A search's results, as the relay serves them.
pub fn encode_search(titles: &[TitleMetadata]) -> Vec<u8> {
    proto::Titles {
        titles: titles.iter().map(proto::Title::from).collect(),
    }
    .encode_to_vec()
}

/// A film or a show from the relay.
pub fn decode(bytes: &[u8]) -> Result<TitleMetadata, FormatError> {
    TitleMetadata::try_from(proto::Title::decode(bytes)?)
}

/// A search's results from the relay.
pub fn decode_search(bytes: &[u8]) -> Result<Vec<TitleMetadata>, FormatError> {
    let found = proto::Titles::decode(bytes)?;
    found
        .titles
        .into_iter()
        .map(TitleMetadata::try_from)
        .collect()
}

impl From<&TitleMetadata> for proto::Title {
    fn from(title: &TitleMetadata) -> Self {
        let kind = match title.kind {
            Kind::Film => proto::Kind::Film,
            Kind::Show => proto::Kind::Show,
        };
        let status = match title.status {
            None => proto::ShowStatus::Unknown,
            Some(ShowStatus::Continuing) => proto::ShowStatus::Continuing,
            Some(ShowStatus::Ended) => proto::ShowStatus::Ended,
        };
        Self {
            kind: kind.into(),
            name: title.name.clone(),
            year: title.year.map(u32::from),
            ids: Some(proto::ExternalIds {
                tmdb_id: title.ids.tmdb_id,
                imdb_id: title.ids.imdb_id.clone(),
                tvdb_id: title.ids.tvdb_id,
            }),
            parts: title.parts.iter().map(part).collect(),
            poster: title.poster.clone(),
            aliases: title.aliases.clone(),
            original_name: title.original_name.clone(),
            overview: title.overview.clone(),
            status: status.into(),
            facts: Some(facts(&title.facts)),
            orders: title.orders.iter().map(order).collect(),
        }
    }
}

fn part(part: &PartMetadata) -> proto::Part {
    // Every mapping sets dates through `date::day`, so each reads as a day number; a raw
    // date string would be dropped here. A four-digit year's day number fits an i32.
    let day = |text: &Option<String>| {
        let days = text.as_deref().map(date::days)?;
        debug_assert!(days.is_some(), "a date not set through date::day: {text:?}");
        i32::try_from(days?).ok()
    };
    let dates = &part.release_dates;
    proto::Part {
        season: part.season,
        number: part.number,
        name: part.name.clone(),
        dates: Some(proto::Dates {
            cinema: day(&dates.cinema),
            digital: day(&dates.digital),
            physical: day(&dates.physical),
            air: day(&dates.air),
        }),
        running_minutes: part.running_minutes,
        absolute: part.absolute,
        tvdb_id: part.tvdb_id,
    }
}

fn facts(facts: &TitleFacts) -> proto::Facts {
    let show_type = match facts.show_type {
        None => proto::ShowType::Unknown,
        Some(ShowType::Scripted) => proto::ShowType::Scripted,
        Some(ShowType::Miniseries) => proto::ShowType::Miniseries,
        Some(ShowType::TalkShow) => proto::ShowType::TalkShow,
        Some(ShowType::News) => proto::ShowType::News,
        Some(ShowType::Reality) => proto::ShowType::Reality,
        Some(ShowType::Documentary) => proto::ShowType::Documentary,
    };
    proto::Facts {
        genres: facts.genres.clone(),
        keywords: facts.keywords.clone(),
        studios: facts.studios.clone(),
        original_language: facts.original_language.clone(),
        countries: facts.countries.clone(),
        show_type: show_type.into(),
        rating: facts.rating.map(|rating| u32::from(rating.tenths())),
        votes: facts.votes,
        name_languages: facts.name_languages,
    }
}

fn order(order: &EpisodeOrder) -> proto::Order {
    let name = match order.order {
        EpisodeOrderName::Dvd => proto::OrderName::Dvd,
        EpisodeOrderName::Absolute => proto::OrderName::Absolute,
        EpisodeOrderName::Alternate => proto::OrderName::Alternate,
        EpisodeOrderName::Regional => proto::OrderName::Regional,
        EpisodeOrderName::AlternateDvd => proto::OrderName::AlternateDvd,
        EpisodeOrderName::AlternateTwo => proto::OrderName::AlternateTwo,
    };
    let episodes = &order.episodes;
    proto::Order {
        name: name.into(),
        tvdb_ids: episodes.iter().map(|episode| episode.tvdb_id).collect(),
        seasons: episodes.iter().map(|episode| episode.season).collect(),
        numbers: episodes.iter().map(|episode| episode.number).collect(),
    }
}

impl TryFrom<proto::Title> for TitleMetadata {
    type Error = FormatError;

    fn try_from(title: proto::Title) -> Result<Self, FormatError> {
        let kind = match proto::Kind::try_from(title.kind) {
            Ok(proto::Kind::Film) => Kind::Film,
            Ok(proto::Kind::Show) => Kind::Show,
            Ok(proto::Kind::Unknown) | Err(_) => return Err(FormatError::NoKind),
        };
        let status = match proto::ShowStatus::try_from(title.status) {
            Ok(proto::ShowStatus::Continuing) => Some(ShowStatus::Continuing),
            Ok(proto::ShowStatus::Ended) => Some(ShowStatus::Ended),
            Ok(proto::ShowStatus::Unknown) | Err(_) => None,
        };
        let ids = title.ids.unwrap_or_default();
        let mut orders = Vec::with_capacity(title.orders.len());
        for listed in title.orders {
            // An order a newer relay names is skipped, as an unknown field is.
            if let Some(order) = episode_order(listed)? {
                orders.push(order);
            }
        }
        Ok(Self {
            kind,
            name: title.name,
            // A year past u16 is no year.
            year: title.year.and_then(|year| u16::try_from(year).ok()),
            ids: ExternalIds {
                tmdb_id: ids.tmdb_id,
                imdb_id: ids.imdb_id,
                tvdb_id: ids.tvdb_id,
            },
            parts: title.parts.into_iter().map(part_metadata).collect(),
            poster: title.poster,
            aliases: title.aliases,
            original_name: title.original_name,
            overview: title.overview,
            status,
            facts: title_facts(title.facts.unwrap_or_default()),
            orders,
        })
    }
}

/// 0000-01-01 and 9999-12-31 as day numbers.
const FIRST_DAY: i64 = -719_528;
const LAST_DAY: i64 = 2_932_896;

fn part_metadata(part: proto::Part) -> PartMetadata {
    let dates = part.dates.unwrap_or_default();
    // A day outside years 0000-9999 is no date, as `date::day` never makes one.
    let day = |days: Option<i32>| {
        days.map(i64::from)
            .filter(|days| (FIRST_DAY..=LAST_DAY).contains(days))
            .map(date::date)
    };
    PartMetadata {
        season: part.season,
        number: part.number,
        name: part.name,
        release_dates: ReleaseDates {
            cinema: day(dates.cinema),
            digital: day(dates.digital),
            physical: day(dates.physical),
            air: day(dates.air),
        },
        running_minutes: part.running_minutes,
        absolute: part.absolute,
        tvdb_id: part.tvdb_id,
    }
}

fn title_facts(facts: proto::Facts) -> TitleFacts {
    let show_type = match proto::ShowType::try_from(facts.show_type) {
        Ok(proto::ShowType::Scripted) => Some(ShowType::Scripted),
        Ok(proto::ShowType::Miniseries) => Some(ShowType::Miniseries),
        Ok(proto::ShowType::TalkShow) => Some(ShowType::TalkShow),
        Ok(proto::ShowType::News) => Some(ShowType::News),
        Ok(proto::ShowType::Reality) => Some(ShowType::Reality),
        Ok(proto::ShowType::Documentary) => Some(ShowType::Documentary),
        Ok(proto::ShowType::Unknown) | Err(_) => None,
    };
    TitleFacts {
        genres: facts.genres,
        keywords: facts.keywords,
        studios: facts.studios,
        original_language: facts.original_language,
        countries: facts.countries,
        show_type,
        rating: facts
            .rating
            .and_then(|tenths| u8::try_from(tenths).ok())
            .and_then(Rating::from_tenths),
        votes: facts.votes,
        name_languages: facts.name_languages,
    }
}

fn episode_order(order: proto::Order) -> Result<Option<EpisodeOrder>, FormatError> {
    let name = match proto::OrderName::try_from(order.name) {
        Ok(proto::OrderName::Dvd) => EpisodeOrderName::Dvd,
        Ok(proto::OrderName::Absolute) => EpisodeOrderName::Absolute,
        Ok(proto::OrderName::Alternate) => EpisodeOrderName::Alternate,
        Ok(proto::OrderName::Regional) => EpisodeOrderName::Regional,
        Ok(proto::OrderName::AlternateDvd) => EpisodeOrderName::AlternateDvd,
        Ok(proto::OrderName::AlternateTwo) => EpisodeOrderName::AlternateTwo,
        Ok(proto::OrderName::Unknown) | Err(_) => return Ok(None),
    };
    let count = order.tvdb_ids.len();
    if order.seasons.len() != count || order.numbers.len() != count {
        return Err(FormatError::UnevenOrder);
    }
    let episodes = order
        .tvdb_ids
        .into_iter()
        .zip(order.seasons)
        .zip(order.numbers)
        .map(|((tvdb_id, season), number)| OrderedEpisode {
            tvdb_id,
            season,
            number,
        })
        .collect();
    Ok(Some(EpisodeOrder {
        order: name,
        episodes,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn day_bounds_are_four_digit_years() {
        assert_eq!(date::days("0000-01-01"), Some(FIRST_DAY));
        assert_eq!(date::days("9999-12-31"), Some(LAST_DAY));
    }
}
