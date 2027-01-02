//! The audio languages a Release names, and the ISO 639 codes metadata sources give them by.

use crate::text_enum;

text_enum! {
    pub enum Language ("language") {
        /// The film's or show's own, whatever it is.
        Original = "original",
        Afrikaans = "afrikaans",
        Albanian = "albanian",
        Arabic = "arabic",
        Bengali = "bengali",
        Bulgarian = "bulgarian",
        Catalan = "catalan",
        Chinese = "chinese",
        Croatian = "croatian",
        Czech = "czech",
        Danish = "danish",
        Dutch = "dutch",
        English = "english",
        Estonian = "estonian",
        Finnish = "finnish",
        Flemish = "flemish",
        French = "french",
        Georgian = "georgian",
        German = "german",
        Greek = "greek",
        Hebrew = "hebrew",
        Hindi = "hindi",
        Hungarian = "hungarian",
        Icelandic = "icelandic",
        Indonesian = "indonesian",
        Irish = "irish",
        Italian = "italian",
        Japanese = "japanese",
        Kannada = "kannada",
        Korean = "korean",
        Latvian = "latvian",
        Lithuanian = "lithuanian",
        Malayalam = "malayalam",
        Marathi = "marathi",
        Mongolian = "mongolian",
        Norwegian = "norwegian",
        Persian = "persian",
        Polish = "polish",
        Portuguese = "portuguese",
        PortugueseBr = "portuguese_br",
        Romanian = "romanian",
        Romansh = "romansh",
        Russian = "russian",
        Serbian = "serbian",
        Slovak = "slovak",
        Spanish = "spanish",
        SpanishLatino = "spanish_latino",
        Swedish = "swedish",
        Tagalog = "tagalog",
        Tamil = "tamil",
        Telugu = "telugu",
        Thai = "thai",
        Turkish = "turkish",
        Ukrainian = "ukrainian",
        Urdu = "urdu",
        Vietnamese = "vietnamese",
        /// Some language but English; no name states it.
        NotEnglish = "not_english",
    }
}

/// The ISO 639 codes the metadata sources name each Language by, ISO 639-1 first. TMDB sends
/// two letters, TheTVDB three (ISO 639-2, either form). A regional Language has none: core's
/// `language::base` maps it.
pub const CODES: &[(Language, &[&str])] = {
    use Language as L;
    &[
        (L::Afrikaans, &["af", "afr"]),
        (L::Albanian, &["sq", "sqi", "alb"]),
        (L::Arabic, &["ar", "ara"]),
        (L::Bengali, &["bn", "ben"]),
        (L::Bulgarian, &["bg", "bul"]),
        (L::Catalan, &["ca", "cat"]),
        // TMDB sends `cn` for Cantonese.
        (L::Chinese, &["zh", "cn", "zho", "chi"]),
        (L::Croatian, &["hr", "hrv"]),
        (L::Czech, &["cs", "ces", "cze"]),
        (L::Danish, &["da", "dan"]),
        (L::Dutch, &["nl", "nld", "dut"]),
        (L::English, &["en", "eng"]),
        (L::Estonian, &["et", "est"]),
        (L::Finnish, &["fi", "fin"]),
        (L::French, &["fr", "fra", "fre"]),
        (L::Georgian, &["ka", "kat", "geo"]),
        (L::German, &["de", "deu", "ger"]),
        (L::Greek, &["el", "ell", "gre"]),
        (L::Hebrew, &["he", "heb"]),
        (L::Hindi, &["hi", "hin"]),
        (L::Hungarian, &["hu", "hun"]),
        (L::Icelandic, &["is", "isl", "ice"]),
        (L::Indonesian, &["id", "ind"]),
        (L::Irish, &["ga", "gle"]),
        (L::Italian, &["it", "ita"]),
        (L::Japanese, &["ja", "jpn"]),
        (L::Kannada, &["kn", "kan"]),
        (L::Korean, &["ko", "kor"]),
        (L::Latvian, &["lv", "lav"]),
        (L::Lithuanian, &["lt", "lit"]),
        (L::Malayalam, &["ml", "mal"]),
        (L::Marathi, &["mr", "mar"]),
        (L::Mongolian, &["mn", "mon"]),
        (L::Norwegian, &["no", "nb", "nn", "nor", "nob", "nno"]),
        (L::Persian, &["fa", "fas", "per"]),
        (L::Polish, &["pl", "pol"]),
        (L::Portuguese, &["pt", "por"]),
        (L::Romanian, &["ro", "ron", "rum"]),
        (L::Romansh, &["rm", "roh"]),
        (L::Russian, &["ru", "rus"]),
        (L::Serbian, &["sr", "srp"]),
        (L::Slovak, &["sk", "slk", "slo"]),
        (L::Spanish, &["es", "spa"]),
        (L::Swedish, &["sv", "swe"]),
        (L::Tagalog, &["tl", "tgl"]),
        (L::Tamil, &["ta", "tam"]),
        (L::Telugu, &["te", "tel"]),
        (L::Thai, &["th", "tha"]),
        (L::Turkish, &["tr", "tur"]),
        (L::Ukrainian, &["uk", "ukr"]),
        (L::Urdu, &["ur", "urd"]),
        (L::Vietnamese, &["vi", "vie"]),
    ]
};

fn coded(code: &str) -> Option<&'static (Language, &'static [&'static str])> {
    CODES.iter().find(|(_, codes)| codes.contains(&code))
}

impl Language {
    /// The Language an ISO 639 code names, two letters or three.
    pub fn from_code(code: &str) -> Option<Self> {
        coded(code).map(|(language, _)| *language)
    }

    /// The Language `raw` names, by its code or its English name.
    pub fn named(raw: &str) -> Option<Self> {
        let raw = raw.to_lowercase();
        Self::from_code(&raw).or_else(|| raw.parse().ok())
    }

    /// The ISO 639-1 code of the Language any of its codes names.
    pub fn two_letter(code: &str) -> Option<&'static str> {
        coded(code).and_then(|(_, codes)| codes.first().copied())
    }
}

/// The Languages spoken in a country, by its ISO 3166-1 code: TMDB tags an alternative title
/// by country. Empty for a country whose languages Bowerbird names none of.
pub fn of_country(code: &str) -> &'static [Language] {
    use Language as L;
    const SPANISH: &[Language] = &[L::Spanish];
    match code.to_ascii_uppercase().as_str() {
        "US" | "GB" | "AU" | "NZ" => &[L::English],
        "IE" => &[L::English, L::Irish],
        "CA" => &[L::English, L::French],
        "ZA" => &[L::English, L::Afrikaans],
        "SG" => &[L::English, L::Chinese],
        "PH" => &[L::Tagalog, L::English],
        "PK" => &[L::Urdu, L::English],
        "IN" => &[
            L::Hindi,
            L::English,
            L::Tamil,
            L::Telugu,
            L::Malayalam,
            L::Kannada,
            L::Marathi,
            L::Bengali,
        ],
        "ES" | "MX" | "AR" | "BO" | "CL" | "CO" | "CR" | "CU" | "DO" | "EC" | "SV" | "GT"
        | "HN" | "NI" | "PA" | "PY" | "PE" | "PR" | "UY" | "VE" => SPANISH,
        "AD" => &[L::Catalan],
        "AL" | "XK" => &[L::Albanian],
        "BG" => &[L::Bulgarian],
        "BR" | "PT" | "AO" | "MZ" => &[L::Portuguese],
        "CN" | "TW" | "HK" | "MO" => &[L::Chinese],
        "HR" => &[L::Croatian],
        "CZ" => &[L::Czech],
        "DK" => &[L::Danish],
        "NL" => &[L::Dutch],
        "BE" => &[L::Dutch, L::French, L::German],
        "EE" => &[L::Estonian],
        "FI" => &[L::Finnish, L::Swedish],
        "FR" | "MC" => &[L::French],
        "LU" => &[L::French, L::German],
        "CH" => &[L::German, L::French, L::Italian, L::Romansh],
        "DE" | "AT" | "LI" => &[L::German],
        "GE" => &[L::Georgian],
        "GR" | "CY" => &[L::Greek],
        "IL" => &[L::Hebrew],
        "BD" => &[L::Bengali],
        "HU" => &[L::Hungarian],
        "IS" => &[L::Icelandic],
        "ID" => &[L::Indonesian],
        "IT" | "SM" | "VA" => &[L::Italian],
        "JP" => &[L::Japanese],
        "KR" => &[L::Korean],
        "LV" => &[L::Latvian],
        "LT" => &[L::Lithuanian],
        "MN" => &[L::Mongolian],
        "NO" => &[L::Norwegian],
        "IR" | "AF" => &[L::Persian],
        "PL" => &[L::Polish],
        "RO" | "MD" => &[L::Romanian],
        "RU" | "BY" | "KZ" => &[L::Russian],
        "RS" | "ME" => &[L::Serbian],
        "BA" => &[L::Serbian, L::Croatian],
        "SK" => &[L::Slovak],
        "SE" => &[L::Swedish],
        "TH" => &[L::Thai],
        "TR" => &[L::Turkish],
        "UA" => &[L::Ukrainian],
        "VN" => &[L::Vietnamese],
        "EG" | "SA" | "AE" | "MA" | "DZ" | "TN" | "JO" | "LB" | "IQ" | "SY" | "KW" | "QA"
        | "BH" | "OM" | "YE" | "LY" | "SD" => &[L::Arabic],
        _ => &[],
    }
}
