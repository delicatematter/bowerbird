use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::id::{ProfileId, TitleId};
use crate::plugin::{Rating, ShowStatus, ShowType};
use crate::tag::Tag;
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

/// How a show's Parts are searched and matched, from its Tags.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Numbering {
    /// Season and number; several missing Parts of a season are searched as one pack.
    Seasons,
    /// Tag `daily`: each Part alone, by its air date.
    AirDate,
    /// Tag `anime`: a single Part's query and a file's bare number carry the Absolute number.
    Absolute,
}

impl Numbering {
    /// `daily` before `anime`; a film is always `Seasons`.
    pub fn of(kind: Kind, tags: &[Tag]) -> Self {
        [Self::AirDate, Self::Absolute]
            .into_iter()
            .find(|numbering| kind.is_show() && numbering.tag().is_some_and(|t| tags.contains(&t)))
            .unwrap_or(Self::Seasons)
    }

    /// The Tag that gives a show this numbering.
    pub fn tag(self) -> Option<Tag> {
        match self {
            Self::AirDate => Tag::new("daily"),
            Self::Absolute => Tag::new("anime"),
            Self::Seasons => None,
        }
    }
}

const DAY: i64 = 86_400;

/// How long TMDB's terms let its data be kept, Unix seconds: six months, never fewer than
/// 180 days (#2108, section 3). A Title's stored metadata older than this is Expired.
pub const METADATA_LIMIT: i64 = 180 * DAY;

/// From this age a Metadata source's text is looked up again or dropped: five months,
/// leaving a month before [`METADATA_LIMIT`].
pub const METADATA_REFRESH_AGE: i64 = 150 * DAY;

/// The fields of a [`Title`] by which a Metadata source describes it, as serialized. Its
/// id, Kind, name, year and ids name it and stay; these go from any copy kept past
/// [`METADATA_REFRESH_AGE`] (#2149, #2150).
pub const DESCRIBED: [&str; 6] = [
    "poster",
    "aliases",
    "show_type",
    "status",
    "genre",
    "rating",
];

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Title {
    pub id: TitleId,
    pub kind: Kind,
    pub name: String,
    pub year: Option<u16>,
    /// Empty until a metadata source matches the Title.
    pub ids: ExternalIds,
    /// An image URL from the metadata source.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub poster: Option<String>,
    /// Other names the metadata source knows it by: the original title and alternative
    /// titles. A Release under any of them is the Title's.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub aliases: Vec<String>,
    /// What it is looked for and upgraded with. A Want sets it and it stays after the Want
    /// is gone; `None` for a Title only adopted from disk, which is never upgraded.
    pub profile_id: Option<ProfileId>,
    /// Its held files are never replaced, and the Library's `adopted_profile` passes it by.
    /// A person's has no Profile; an Import's keeps one when the source holds the item but
    /// does not upgrade it, so its missing Parts are still fetched.
    pub never_upgrade: bool,
    /// Taken out of the Library: hidden from lists, and a scan does not take its files in.
    pub removed: bool,
    /// Several of the metadata source's Titles fit its name and the source's first does not
    /// settle it: nothing matches it on its own until someone picks one.
    pub needs_pick: bool,
    /// The Classifier's, with what people added and without what they removed.
    pub tags: Vec<Tag>,
    /// See ShowType; as of the last match or refresh.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub show_type: Option<ShowType>,
    /// A show's, as of the last match or refresh; absent when the source does not say.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<ShowStatus>,
    /// Set when a search placed it at its match; absent when it was only looked up by id.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub namesakes: Option<Namesakes>,
    /// The source's first genre, as it words it; as of the last match or refresh.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub genre: Option<String>,
    /// As of the last match or refresh; absent when the source gives none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rating: Option<Rating>,
}

/// Where the metadata source placed a Title among the results sharing its Kind, name and
/// year. A folder Bowerbird makes for any but the first carries the Title's id.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Namesakes {
    /// 1 for the source's first.
    pub place: u32,
    /// How many share the name and year, this one included.
    pub of: u32,
}

impl Namesakes {
    pub fn is_first(self) -> bool {
        self.place == 1
    }
}

impl Title {
    pub fn numbering(&self) -> Numbering {
        Numbering::of(self.kind, &self.tags)
    }

    /// The name a site's name search finds: without its trailing year or country.
    pub fn bare_name(&self) -> &str {
        split_qualifier(&self.name).map_or(self.name.as_str(), |(bare, _)| bare)
    }

    /// Every name a Release of this Title may give, as [`comparable`] writes them: its
    /// name and Aliases, each also without a trailing year or country.
    pub fn release_names(&self) -> Vec<String> {
        release_names(std::iter::once(&self.name).chain(&self.aliases))
    }

    /// Whether a Release naming `year` can be this Title: its year or the one its name
    /// (not an Alias) carries in brackets. With neither, any year.
    pub fn has_year(&self, year: u16) -> bool {
        let named = split_qualifier(&self.name).and_then(|(_, year)| year);
        match (self.year, named) {
            (None, None) => true,
            (wanted, named) => wanted == Some(year) || named == Some(year),
        }
    }
}

/// [`Title::release_names`] from a name and its Aliases alone.
pub fn release_names<'a>(names: impl IntoIterator<Item = &'a String>) -> Vec<String> {
    let mut found = Vec::new();
    for name in names {
        let bare = split_qualifier(name).map(|(bare, _)| bare);
        for name in std::iter::once(name.as_str()).chain(bare) {
            let name = comparable(name);
            if !found.contains(&name) {
                found.push(name);
            }
        }
    }
    found
}

/// A name without the trailing " (2021)" or " (US)" a source adds to tell same-named
/// Titles apart, and the year if it was one. `None` when it has neither.
pub fn split_qualifier(name: &str) -> Option<(&str, Option<u16>)> {
    let (bare, inside) = name.strip_suffix(')')?.rsplit_once(" (")?;
    let year = if inside.len() == 4 && inside.bytes().all(|b| b.is_ascii_digit()) {
        Some(inside.parse().ok()?)
    } else if inside.len() == 2 && inside.bytes().all(|b| b.is_ascii_uppercase()) {
        None
    } else {
        return None;
    };
    Some((bare.trim_end(), year))
}

/// `name` without a trailing " (2018)" that repeats `year`, to sit beside the year.
pub fn without_year(name: &str, year: Option<u16>) -> &str {
    match split_qualifier(name) {
        Some((bare, Some(named))) if Some(named) == year => bare,
        _ => name,
    }
}

/// "Heat (1995)": the year once, though the source's name may carry it already.
pub fn name_and_year(name: &str, year: Option<u16>) -> String {
    match year {
        Some(year) => format!("{} ({year})", without_year(name, Some(year))),
        None => name.to_owned(),
    }
}

/// A Title's ids in outside databases. Indexers search by them, so a match does not
/// hang on how a name is spelled.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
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

/// [`comparable`] of [`without_year`].
pub fn comparable_without_year(name: &str, year: Option<u16>) -> String {
    comparable(without_year(name, year))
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
/// mostly other scripts and spellings that differ only in punctuation.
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
    use super::{
        Kind, Numbering, comparable, comparable_without_year, name_and_year, split_qualifier,
    };
    use crate::plugin::TitleFacts;
    use crate::tag::{Tag, classify};

    #[test]
    fn numbering_follows_the_tags_not_the_kind() {
        let classified = |kind| {
            let tags: Vec<Tag> = classify(kind, Some(2020), &TitleFacts::default())
                .into_iter()
                .collect();
            Numbering::of(kind, &tags)
        };
        assert_eq!(classified(Kind::Show), Numbering::Seasons);
        assert_eq!(classified(Kind::Film), Numbering::Seasons);

        let tags = |words: &[&str]| words.iter().filter_map(|w| Tag::new(w)).collect::<Vec<_>>();
        assert_eq!(
            Numbering::of(Kind::Show, &tags(&["anime", "daily"])),
            Numbering::AirDate
        );
        assert_eq!(
            Numbering::of(Kind::Film, &tags(&["daily", "anime"])),
            Numbering::Seasons
        );
    }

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
    fn a_trailing_year_or_country_is_a_qualifier() {
        assert_eq!(
            split_qualifier("Copper Street (US)"),
            Some(("Copper Street", None))
        );
        assert_eq!(
            split_qualifier("Copper Street (2021)"),
            Some(("Copper Street", Some(2021)))
        );
        for name in [
            "Copper Street",
            "Copper Street (Uncut)",
            "Copper (US) Street",
        ] {
            assert_eq!(split_qualifier(name), None, "{name}");
        }
    }

    #[test]
    fn a_name_and_year_shows_the_year_once() {
        let cases = [
            ("Quiet Harbor (2018)", Some(2018), "Quiet Harbor (2018)"),
            ("Quiet Harbor", Some(2018), "Quiet Harbor (2018)"),
            (
                "Quiet Harbor (2015)",
                Some(2018),
                "Quiet Harbor (2015) (2018)",
            ),
            ("Quiet Harbor (US)", Some(2018), "Quiet Harbor (US) (2018)"),
            ("Quiet Harbor (2018)", None, "Quiet Harbor (2018)"),
        ];
        for (name, year, said) in cases {
            assert_eq!(name_and_year(name, year), said, "{name}");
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

    #[test]
    fn comparable_without_its_own_year() {
        let bare = comparable("Quiet Harbor");
        assert_eq!(
            comparable_without_year("Quiet Harbor (2018)", Some(2018)),
            bare
        );
        assert_eq!(comparable_without_year("Quiet Harbor", Some(2018)), bare);
        assert_ne!(
            comparable_without_year("Quiet Harbor (2018)", Some(2019)),
            bare
        );
        assert_ne!(comparable_without_year("Quiet Harbor (2018)", None), bare);
    }
}
