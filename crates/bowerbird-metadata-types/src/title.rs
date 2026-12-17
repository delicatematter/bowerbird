//! A Title's Kind and outside ids, and the name forms a source's answer is read into.

use serde::{Deserialize, Serialize};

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
    let mut decomposed = Vec::new();
    for c in name.chars().flat_map(char::to_lowercase) {
        if let Some(spelled) = ascii_spelling(c) {
            out.push_str(spelled);
            continue;
        }
        // Symbols like '™' have an ASCII decomposition ("TM") but are not part of a name.
        if !c.is_alphanumeric() {
            continue;
        }
        decomposed.clear();
        unicode_normalization::char::decompose_compatible(c, |d| decomposed.push(d));
        // Only a letter that decomposes onto ASCII loses its marks: stripping them from
        // kana or Cyrillic would make different names equal.
        if decomposed.first().is_some_and(char::is_ascii) {
            out.extend(
                decomposed
                    .iter()
                    .filter(|d| d.is_ascii_alphanumeric())
                    .map(char::to_ascii_lowercase),
            );
        } else {
            out.push(c);
        }
    }
    out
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
    use super::{Kind, comparable};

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
}
