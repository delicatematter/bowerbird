//! The audio languages a Release names, and the ISO 639 codes metadata sources give them by.

use crate::text_enum;

text_enum! {
    /// An audio language a release names.
    pub enum Language ("language") {
        /// The film's or show's own language, whatever it is.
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
        /// Some language but English: a Tracker Category that names none (#1795). No name
        /// states it.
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

    /// The ISO 639-1 code of the Language any of its codes names.
    pub fn two_letter(code: &str) -> Option<&'static str> {
        coded(code).and_then(|(_, codes)| codes.first().copied())
    }
}
