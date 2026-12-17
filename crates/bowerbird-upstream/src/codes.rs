//! TheTVDB's words, as its API and Skyhook pass them on, read into the Classifier's.

use bowerbird_metadata_types::metadata::ShowType;

/// ISO 3166-1 alpha-3, lowercase as TheTVDB sends it, to alpha-2, which the Classifier reads.
/// Only the countries most shows come from: any other is left out, never guessed.
pub fn country(code: &str) -> Option<&'static str> {
    Some(match code {
        "usa" => "US",
        "gbr" => "GB",
        "can" => "CA",
        "aus" => "AU",
        "nzl" => "NZ",
        "irl" => "IE",
        "jpn" => "JP",
        "kor" => "KR",
        "chn" => "CN",
        "twn" => "TW",
        "hkg" => "HK",
        "ind" => "IN",
        "fra" => "FR",
        "deu" => "DE",
        "esp" => "ES",
        "ita" => "IT",
        "nld" => "NL",
        "bel" => "BE",
        "swe" => "SE",
        "nor" => "NO",
        "dnk" => "DK",
        "fin" => "FI",
        "isl" => "IS",
        "pol" => "PL",
        "rus" => "RU",
        "tur" => "TR",
        "bra" => "BR",
        "mex" => "MX",
        "arg" => "AR",
        "col" => "CO",
        "isr" => "IL",
        "zaf" => "ZA",
        _ => return None,
    })
}

/// TheTVDB has no show type, only genres; these name one. None for the rest: a scripted show
/// is never told.
pub fn show_type(genres: &[String]) -> Option<ShowType> {
    let has = |name: &str| genres.iter().any(|genre| genre == name);
    if has("Talk Show") {
        Some(ShowType::TalkShow)
    } else if has("News") {
        Some(ShowType::News)
    } else if has("Mini-Series") {
        Some(ShowType::Miniseries)
    } else if has("Reality") {
        Some(ShowType::Reality)
    } else if has("Documentary") {
        Some(ShowType::Documentary)
    } else {
        None
    }
}
