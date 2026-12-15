//! TheTVDB names countries by three letters; the Classifier reads TMDB's two. Only the
//! countries most shows come from: any other is left out, never guessed.

/// ISO 3166-1 alpha-3, lowercase as TheTVDB sends it, to alpha-2.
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
