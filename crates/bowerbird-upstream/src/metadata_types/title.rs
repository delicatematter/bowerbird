//! A Title's Kind and outside ids, and the name forms a source's answer is read into.

use serde::{Deserialize, Serialize};

use crate::metadata_types::language::Language;
use crate::text_enum;

text_enum! {
    /// `film` or `show` (Sonarr's `series` is refused). A show's Tags `daily` and `anime` set
    /// how it is numbered: see `Numbering`.
    pub enum Kind ("kind") {
        Film = "film",
        Show = "show" (not "series"),
    }
}

impl Kind {
    /// A show: a Title whose Parts are episodes, announced over time.
    pub fn is_show(self) -> bool {
        self == Self::Show
    }
}

/// A Title's ids in outside databases. Indexers search by them, so a match does not
/// hang on how a name is spelled.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
pub struct ExternalIds {
    pub tmdb_id: Option<u64>,
    /// With the `tt` prefix.
    pub imdb_id: Option<String>,
    /// TheTVDB's, for shows: the id television Indexers search by.
    pub tvdb_id: Option<u64>,
}

impl ExternalIds {
    pub fn is_empty(&self) -> bool {
        self.tmdb_id.is_none() && self.imdb_id.is_none() && self.tvdb_id.is_none()
    }

    /// Both carry an id of the same source and the two differ: another film or show.
    pub fn conflicts(&self, other: &Self) -> bool {
        fn differ<T: PartialEq>(a: Option<&T>, b: Option<&T>) -> bool {
            matches!((a, b), (Some(a), Some(b)) if a != b)
        }
        differ(self.tmdb_id.as_ref(), other.tmdb_id.as_ref())
            || differ(self.imdb_id.as_ref(), other.imdb_id.as_ref())
            || differ(self.tvdb_id.as_ref(), other.tvdb_id.as_ref())
    }

    /// Both carry the same id of some source.
    pub fn shares_any(&self, other: &Self) -> bool {
        fn same<T: PartialEq>(a: Option<&T>, b: Option<&T>) -> bool {
            matches!((a, b), (Some(a), Some(b)) if a == b)
        }
        same(self.tmdb_id.as_ref(), other.tmdb_id.as_ref())
            || same(self.imdb_id.as_ref(), other.imdb_id.as_ref())
            || same(self.tvdb_id.as_ref(), other.tvdb_id.as_ref())
    }
}

/// `tt` and seven or more digits. Indexers drop the prefix or the zero padding; `0` means
/// unknown.
pub fn imdb_id(raw: &str) -> Option<String> {
    let digits = raw.trim().trim_start_matches("tt");
    if digits.is_empty() || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    let number: u64 = digits.parse().ok()?;
    (number > 0).then(|| format!("tt{number:07}"))
}

/// Letters and digits, lowercased, Latin letters folded to ASCII the way release names
/// spell them (`Amélie` as `amelie`, `Straße` as `strasse`, `&` as `and`). The one form every name
/// comparison uses, so the store, match and `title_match` cannot disagree about
/// `Spider-Man: No Way Home`.
pub fn comparable(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    for c in name.chars().flat_map(char::to_lowercase) {
        spell(c, &mut out);
    }
    out.make_ascii_lowercase();
    out
}

/// The words a name search sends for `name`: its letters folded as [`comparable`] folds
/// them, case kept, and no punctuation a release name never holds. An apostrophe goes
/// with no space (`What's` as `Whats`); any other mark between words is one space. A
/// hyphen inside a word stays, as release names keep `9-1-1` and `Spider-Man`. A name of
/// marks alone is sent as it is.
pub fn release_spelling(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    let mut chars = name.chars().peekable();
    let mut after_word = false;
    while let Some(c) = chars.next() {
        let next_word = chars.peek().is_some_and(|next| next.is_alphanumeric());
        if matches!(c, '\'' | '\u{2019}' | '\u{2018}' | '`' | '\u{2bc}') {
            continue;
        }
        if c == '-' && after_word && next_word {
            out.push(c);
            continue;
        }
        let at = out.len();
        // `ascii_spelling` knows lowercase letters only: `Æ` is spelled as `æ`, then raised.
        let spelled = (c.to_lowercase().next())
            .filter(|lower| c.is_uppercase() && ascii_spelling(*lower).is_some());
        if let Some(lower) = spelled {
            spell(lower, &mut out);
            out[at..].make_ascii_uppercase();
        } else {
            spell(c, &mut out);
        }
        after_word = out.len() > at;
        if !after_word && !out.ends_with(' ') && !out.is_empty() {
            out.push(' ');
        }
    }
    let words = out.trim_end_matches([' ', '-']);
    if words.is_empty() {
        return name.to_owned();
    }
    words.to_owned()
}

/// Writes `c` to `out` as release names spell it when it is a letter, digit or `&`;
/// anything else writes nothing.
fn spell(c: char, out: &mut String) {
    if let Some(spelled) = ascii_spelling(c) {
        out.push_str(spelled);
        return;
    }
    // Symbols like '™' have an ASCII decomposition ("TM") but are not part of a name.
    if !c.is_alphanumeric() {
        return;
    }
    let at = out.len();
    let mut onto_ascii = None;
    unicode_normalization::char::decompose_compatible(c, |d| {
        onto_ascii.get_or_insert(d.is_ascii());
        if d.is_ascii_alphanumeric() {
            out.push(d);
        }
    });
    // Only a letter that decomposes onto ASCII loses its marks: stripping them from
    // kana or Cyrillic would make different names equal.
    if onto_ascii != Some(true) {
        out.truncate(at);
        out.push(c);
    }
}

/// `None` for blank text: sources send `""` or spaces for an unknown name, date or id.
pub fn non_empty(text: Option<String>) -> Option<String> {
    text.filter(|text| !text.trim().is_empty())
}

/// The original-language name, unless [`comparable`] takes it for `name`.
pub fn original_name(name: &str, original: Option<&str>) -> Option<String> {
    let original = original?.trim();
    (!original.is_empty() && comparable(original) != comparable(name)).then(|| original.to_owned())
}

/// The names besides `name` a release could carry: Latin script only, as release names
/// are, and one per spelling [`comparable`] tells apart. Sources list dozens per film,
/// mostly other Adapters and spellings that differ only in punctuation.
pub fn aliases(name: &str, others: impl IntoIterator<Item = String>) -> Vec<String> {
    let mut seen = vec![comparable(name)];
    let mut aliases = Vec::new();
    for other in others {
        let other = other.trim().to_owned();
        let key = comparable(&other);
        if key.is_empty() || seen.contains(&key) || !other.chars().all(latin) {
            continue;
        }
        seen.push(key);
        aliases.push(other);
    }
    aliases
}

/// A name a source tags with a language or a country: an alternative title, a translation or
/// the original title. `language` is `None` when the tag names no Language Bowerbird knows.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
pub struct LanguageName {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub language: Option<Language>,
}

/// The names in `tagged` a release could carry, Latin script as [`aliases`] keeps them, each
/// once per language and none that is `name` itself.
pub fn language_names(
    name: &str,
    tagged: impl IntoIterator<Item = (String, Option<Language>)>,
) -> Vec<LanguageName> {
    let own = comparable(name);
    let mut seen: Vec<(String, Option<Language>)> = Vec::new();
    let mut names = Vec::new();
    for (other, language) in tagged {
        let other = other.trim().to_owned();
        let key = comparable(&other);
        if key.is_empty() || key == own || !other.chars().all(latin) {
            continue;
        }
        if seen
            .iter()
            .any(|(seen, was)| *seen == key && *was == language)
        {
            continue;
        }
        seen.push((key, language));
        names.push(LanguageName {
            name: other,
            language,
        });
    }
    names
}

/// Below U+0250: Latin letters with their accents.
fn latin(c: char) -> bool {
    !c.is_alphanumeric() || u32::from(c) < 0x250
}

/// Latin letters with no decomposition, as release names write them.
fn ascii_spelling(c: char) -> Option<&'static str> {
    Some(match c {
        'ß' => "ss",
        'æ' => "ae",
        'œ' => "oe",
        'ø' => "o",
        'ł' => "l",
        'đ' | 'ð' => "d",
        'þ' => "th",
        'ħ' => "h",
        'ı' => "i",
        'ŧ' => "t",
        // Release names spell it out: `Archive.and.Echo` is `Archive & Echo`.
        '&' => "and",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::{Kind, comparable, release_spelling};

    #[test]
    fn series_is_refused_naming_show() {
        let error = serde_json::from_str::<Kind>(r#""series""#).unwrap_err();
        assert_eq!(
            error.to_string(),
            r#"unknown kind "series"; the word here is "show""#
        );
        let error = serde_json::from_str::<Kind>(r#""tv""#).unwrap_err();
        assert_eq!(error.to_string(), r#"unknown kind "tv"; one of film, show"#);
    }

    #[test]
    fn the_removed_kinds_are_refused() {
        assert!(serde_json::from_str::<Kind>(r#""daily_show""#).is_err());
        assert!("anime".parse::<Kind>().is_err());
    }

    #[test]
    fn folds_what_release_names_drop() {
        let same = [
            ("Amélie", "Amelie"),
            ("Léon: The Professional", "Leon.The.Professional"),
            ("Pokémon", "Pokemon"),
            ("Ça", "Ca"),
            ("Straße", "Strasse"),
            ("STRASSE", "Straße"),
            ("Æon Flux", "Aeon Flux"),
            ("Kærlighed", "Kaerlighed"),
            ("Les Misérables", "Les.Miserables"),
            ("Cœur", "Coeur"),
            ("Søren", "Soren"),
            ("Łódź", "Lodz"),
            ("Þór", "Thor"),
            ("İstanbul", "Istanbul"),
            ("Ｓｈｏｇｕｎ", "Shogun"),
            ("Señor", "Senor"),
            ("WALL·E", "WALL-E"),
            ("Foo™", "Foo"),
            ("ℕorth", "North"),
            ("Fast & Furious", "Fast.and.Furious"),
        ];
        for (title, release) in same {
            assert_eq!(
                comparable(title),
                comparable(release),
                "{title} vs {release}"
            );
        }
        let different = [
            ("Amélie", "Amelia"),
            ("Léon", "Leo"),
            ("ガンダム", "カンタム"),
            ("Йо", "Ио"),
            ("Straße", "Strase"),
        ];
        for (a, b) in different {
            assert_ne!(comparable(a), comparable(b), "{a} vs {b}");
        }
    }

    #[test]
    fn comparable_names() {
        assert_eq!(comparable("Spider-Man: No Way Home"), "spidermannowayhome");
        assert_eq!(
            comparable("Spider-Man - No Way Home"),
            comparable("Spider Man: No Way Home")
        );
        assert_eq!(
            comparable("Spider.Man.No.Way.Home"),
            comparable("Spider Man: No Way Home")
        );
    }

    // #2643: names with the words their name search sends.
    #[test]
    fn a_name_is_sent_as_release_names_spell_it() {
        for (name, words) in [
            (
                "Nora Quill: What's in a Lantern?",
                "Nora Quill Whats in a Lantern",
            ),
            (
                "Marvel's Agents of S.H.I.E.L.D.",
                "Marvels Agents of S H I E L D",
            ),
            (
                "Mission: Impossible - Dead Reckoning Part One",
                "Mission Impossible Dead Reckoning Part One",
            ),
            ("WALL·E", "WALL E"),
            ("Love, Death & Robots", "Love Death and Robots"),
            ("9-1-1", "9-1-1"),
            ("Amélie", "Amelie"),
            ("Æon Flux", "AEon Flux"),
            ("?!", "?!"),
        ] {
            assert_eq!(release_spelling(name), words, "{name}");
        }
    }
}
