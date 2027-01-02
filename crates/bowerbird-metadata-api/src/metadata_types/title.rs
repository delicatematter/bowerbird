//! A Title's Kind and outside ids, and the name forms a source's answer is read into.

use serde::de::Error as _;
use serde::{Deserialize, Deserializer, Serialize};

use crate::metadata_types::language::Language;
use crate::text_enum;

text_enum! {
    /// `film` or `show`.
    // A show's Tags `daily` and `anime` set how it is numbered.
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

/// Trackers search by these.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, Serialize)]
#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
pub struct ExternalIds {
    pub tmdb_id: Option<u64>,
    /// With the `tt` prefix.
    pub imdb_id: Option<String>,
    /// For shows.
    pub tvdb_id: Option<u64>,
}

/// [`ExternalIds`] before each is read.
#[derive(Deserialize)]
struct GivenIds {
    tmdb_id: Option<u64>,
    imdb_id: Option<String>,
    tvdb_id: Option<u64>,
}

/// Each id is read to its one stored form or left out, whatever a remote service sent: a later use can put one in a path. Not `serde(from)`, which would put
/// [`GivenIds`] in the schema.
impl<'de> Deserialize<'de> for ExternalIds {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let given = GivenIds::deserialize(deserializer)?;
        Ok(Self::read(
            given.tmdb_id,
            given.imdb_id.as_deref(),
            given.tvdb_id,
        ))
    }
}

/// The largest number an id holds: ten digits. TMDB, TheTVDB and IMDb have at most eight.
const MAX_ID: u64 = 9_999_999_999;

impl ExternalIds {
    /// The ids a remote service gave; one in no form [`number_id`] or [`imdb_id`] reads is
    /// left out.
    pub fn read(tmdb_id: Option<u64>, imdb: Option<&str>, tvdb_id: Option<u64>) -> Self {
        Self {
            tmdb_id: tmdb_id.and_then(number_id),
            imdb_id: imdb.and_then(imdb_id),
            tvdb_id: tvdb_id.and_then(number_id),
        }
    }

    /// The ids of Plex's `Guid` entries, as `tmdb://603`; its own `plex://` ones are left out.
    pub fn from_guids<'a>(guids: impl IntoIterator<Item = &'a str>) -> Self {
        let mut ids = Self::default();
        for guid in guids {
            match guid.split_once("://") {
                Some(("tmdb", id)) => ids.tmdb_id = id.parse().ok().and_then(number_id),
                Some(("imdb", id)) => ids.imdb_id = imdb_id(id),
                Some(("tvdb", id)) => ids.tvdb_id = id.parse().ok().and_then(number_id),
                _ => {}
            }
        }
        ids
    }

    /// The ids a caller gave: one [`Self::read`] would leave out is refused, so a typo never
    /// makes a Title without it.
    pub fn checked(
        tmdb_id: Option<u64>,
        imdb: Option<&str>,
        tvdb_id: Option<u64>,
    ) -> Result<Self, String> {
        let ids = Self::read(tmdb_id, imdb, tvdb_id);
        let number = |name: &str| format!("{name}: a number from 1 to {MAX_ID}");
        if ids.tmdb_id != tmdb_id {
            return Err(number("tmdb_id"));
        }
        if ids.tvdb_id != tvdb_id {
            return Err(number("tvdb_id"));
        }
        if ids.imdb_id.is_some() != imdb.is_some() {
            return Err("imdb_id: an IMDb id, like tt0903747".to_owned());
        }
        Ok(ids)
    }

    /// [`Self::checked`], for `#[serde(deserialize_with)]` on an operation's input.
    pub fn asked<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let GivenIds {
            tmdb_id,
            imdb_id,
            tvdb_id,
        } = GivenIds::deserialize(deserializer)?;
        Self::checked(tmdb_id, imdb_id.as_deref(), tvdb_id).map_err(D::Error::custom)
    }

    /// [`Self::asked`] where the ids may be left out.
    pub fn asked_if_any<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Option<Self>, D::Error> {
        #[derive(Deserialize)]
        struct Asked(#[serde(deserialize_with = "ExternalIds::asked")] ExternalIds);
        Ok(Option::<Asked>::deserialize(deserializer)?.map(|Asked(ids)| ids))
    }

    pub fn is_empty(&self) -> bool {
        self.tmdb_id.is_none() && self.imdb_id.is_none() && self.tvdb_id.is_none()
    }

    /// Whether two of one Kind are the same film or show: the first id both carry decides alone,
    /// TMDB's, then IMDb's, then TheTVDB's. `None` when they carry no id of the same source.
    pub fn same_title(&self, other: &Self) -> Option<bool> {
        fn same<T: PartialEq>(a: Option<&T>, b: Option<&T>) -> Option<bool> {
            Some(a? == b?)
        }
        same(self.tmdb_id.as_ref(), other.tmdb_id.as_ref())
            .or_else(|| same(self.imdb_id.as_ref(), other.imdb_id.as_ref()))
            .or_else(|| same(self.tvdb_id.as_ref(), other.tvdb_id.as_ref()))
    }
}

/// A TMDB or TheTVDB id; `0` means unknown.
pub fn number_id(id: u64) -> Option<u64> {
    (1..=MAX_ID).contains(&id).then_some(id)
}

/// `tt` and seven or more digits. Read from the forms people and sites write: `tt1160419`,
/// `1160419`, `imdb:tt1160419` and an IMDb link, in any case. Trackers drop the prefix or the
/// zero padding; `0` means unknown.
pub fn imdb_id(raw: &str) -> Option<String> {
    let lower = raw.trim().to_ascii_lowercase();
    let id = (lower.strip_prefix("imdb:").map(str::trim_start))
        .or_else(|| imdb_link(&lower))
        .unwrap_or(&lower);
    let digits = id.strip_prefix("tt").unwrap_or(id);
    if digits.is_empty() || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    let number = number_id(digits.parse().ok()?)?;
    Some(format!("tt{number:07}"))
}

/// The id in `https://www.imdb.com/title/tt1160419/?ref_=x`.
fn imdb_link(lower: &str) -> Option<&str> {
    let address = (lower.strip_prefix("https://"))
        .or_else(|| lower.strip_prefix("http://"))
        .unwrap_or(lower);
    let host = address.strip_prefix("www.").or(address.strip_prefix("m."));
    let id = host.unwrap_or(address).strip_prefix("imdb.com/title/")?;
    id.split(['/', '?', '#']).next()
}

/// The most characters a name holds.
pub const MAX_NAME_CHARS: usize = 1_000;

/// Zero-width, text-direction and other format characters.
pub fn invisible(c: char) -> bool {
    matches!(c, '\u{ad}' | '\u{61c}' | '\u{180e}' | '\u{200b}'..='\u{200f}'
        | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}'
        | '\u{fff9}'..='\u{fffb}' | '\u{e0000}'..='\u{e007f}')
}

/// A name as a person reads it: one line, with nothing that hides or turns the text around it.
pub fn clean_name(name: &str) -> String {
    clean(name, char::is_control).trim().to_owned()
}

/// Longer text as a person reads it: [`clean_name`], its lines and spaces kept.
pub fn clean_text(text: &str) -> String {
    clean(text, unseen_control)
}

/// Whether [`clean_text`] changes `text`.
pub fn is_clean_text(text: &str) -> bool {
    !text.contains(|c| unseen_control(c) || invisible(c))
}

fn unseen_control(c: char) -> bool {
    c.is_control() && !matches!(c, '\n' | '\r' | '\t')
}

fn clean(text: &str, spaced: fn(char) -> bool) -> String {
    (text.chars())
        .map(|c| if spaced(c) { ' ' } else { c })
        .filter(|c| !invisible(*c))
        .collect()
}

/// A Title's name as Bowerbird keeps it: [`clean_name`], cut to [`MAX_NAME_CHARS`].
pub fn title_name(name: &str) -> String {
    let mut name = clean_name(name);
    if let Some((end, _)) = name.char_indices().nth(MAX_NAME_CHARS) {
        name.truncate(end);
        name.truncate(name.trim_end().len());
    }
    name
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
    use super::{ExternalIds, Kind, comparable, imdb_id, release_spelling, title_name};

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
    fn the_first_id_both_carry_says_whether_two_are_the_same() {
        let ids = |tmdb_id, imdb: Option<&str>, tvdb_id| ExternalIds {
            tmdb_id,
            imdb_id: imdb.map(str::to_owned),
            tvdb_id,
        };
        let (one, two) = (Some("tt1"), Some("tt2"));
        let title = ids(Some(1), one, Some(1));
        for (case, other, same) in [
            (
                "tmdb wins over imdb",
                ids(Some(2), one, Some(1)),
                Some(false),
            ),
            (
                "tmdb alone is enough",
                ids(Some(1), two, Some(2)),
                Some(true),
            ),
            ("imdb wins over tvdb", ids(None, one, Some(2)), Some(true)),
            ("imdb differs", ids(None, two, Some(1)), Some(false)),
            ("tvdb", ids(None, None, Some(1)), Some(true)),
            ("no id", ids(None, None, None), None),
        ] {
            assert_eq!(title.same_title(&other), same, "{case}");
            assert_eq!(other.same_title(&title), same, "{case}, turned");
        }
        let imdb_alone = ids(None, one, None);
        assert_eq!(imdb_alone.same_title(&ids(Some(1), None, None)), None);
    }

    #[test]
    fn an_imdb_id_reads_from_its_common_forms_to_one() {
        for (raw, id) in [
            ("tt1160419", Some("tt1160419")),
            ("1160419", Some("tt1160419")),
            (" TT1160419\n", Some("tt1160419")),
            ("imdb: tt1160419", Some("tt1160419")),
            ("42", Some("tt0000042")),
            ("tt0000000042", Some("tt0000042")),
            ("9999999999", Some("tt9999999999")),
            (
                "https://www.imdb.com/title/tt1160419/?ref_=x",
                Some("tt1160419"),
            ),
            ("m.imdb.com/title/tt1160419#a", Some("tt1160419")),
            ("10000000000", None),
            ("99999999999999999999999", None),
            ("", None),
            ("tt", None),
            ("0", None),
            ("tttt42", None),
            ("tt-42", None),
            ("tt４２", None),
            ("tt42/../x", None),
            ("https://example.com/title/tt42", None),
        ] {
            assert_eq!(imdb_id(raw).as_deref(), id, "{raw:?}");
        }
    }

    #[test]
    fn a_stored_or_sent_id_that_is_none_reads_as_absent() {
        let read = |ids: &str| serde_json::from_str::<ExternalIds>(ids).unwrap();
        let ids = read(r#"{"tmdb_id": 0, "imdb_id": "../x", "tvdb_id": 7}"#);
        assert_eq!(ids, ExternalIds::read(None, None, Some(7)));
        let ids = read(r#"{"tmdb_id": 10000000000, "imdb_id": "42", "more": 1}"#);
        assert_eq!(ids, ExternalIds::read(None, Some("tt0000042"), None));
        assert!(read("{}").is_empty());
    }

    #[test]
    fn a_long_name_is_cut_on_a_character_and_ends_in_no_space() {
        assert_eq!(title_name(&"é".repeat(1_001)), "é".repeat(1_000));
        let spaced = format!("{} b", "a".repeat(999));
        assert_eq!(title_name(&spaced), "a".repeat(999));
        assert_eq!(title_name("\u{202e}A\r\nB\u{feff} "), "A  B");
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

    // Names with the words their name search sends.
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
