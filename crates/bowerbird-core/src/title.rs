use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::id::{ProfileId, TitleId};
use crate::language::Language;
use crate::plugin::{Rating, ShowStatus, ShowType};
use crate::tag::Tag;
pub use bowerbird_metadata_api::metadata_types::title::{
    ExternalIds, Kind, LanguageName, MAX_NAME_CHARS, aliases, clean_name, clean_text, comparable,
    imdb_id, invisible, is_clean_text, language_names, non_empty, number_id, original_name,
    release_spelling, title_name,
};

/// Whether a remote service's own id is ASCII letters, digits, `-` and `_`, at most 64. One
/// that is not is ignored: these go into the paths of later calls.
pub fn is_plain_id(id: &str) -> bool {
    let plain = |byte: u8| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_';
    (1..=64).contains(&id.len()) && id.bytes().all(plain)
}

/// How a show's Parts are searched and matched, from its Tags.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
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

/// How long TMDB's terms let its data be kept, in seconds: six months, never fewer than 181
/// days (section 3). The oldest facts are looked up again from 180 days, so a day is left for it.
pub const METADATA_LIMIT: i64 = 181 * DAY;

/// From this age a Metadata source's text is dropped where nothing looks it up again: five
/// months.
pub const METADATA_UNREFRESHED_LIMIT: i64 = 150 * DAY;

/// The fields of a [`Title`] by which a Metadata source describes it, as serialized. Its
/// id, Kind, name, year and ids name it and stay; these go from an Event past
/// [`METADATA_UNREFRESHED_LIMIT`] and from a Title as `want::forget_described` says.
pub const DESCRIBED: [&str; 9] = [
    "premiere_year",
    "poster",
    "aliases",
    "language_names",
    "show_type",
    "status",
    "genre",
    "rating",
    "original_language",
];

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Title {
    pub id: TitleId,
    pub kind: Kind,
    pub name: String,
    pub year: Option<u16>,
    /// Empty until a metadata source matches the title.
    pub ids: ExternalIds,
    /// An image URL from the metadata source.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub poster: Option<String>,
    /// Other names the metadata source knows it by: the original title and alternative
    /// titles. A release under any of them is the title's.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub aliases: Vec<String>,
    /// The aliases and translations the source tags with a language or country; see
    /// [`Title::names_counted`]. A stored title gains them at its next refresh.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub language_names: Vec<LanguageName>,
    /// What it is looked for and upgraded with. A want sets it and it stays after the want
    /// is gone; `None` for a title only adopted from disk, whose files nothing replaces.
    pub profile_id: Option<ProfileId>,
    /// Locked: no upgrades. A held file is not replaced, and what is missing is still searched
    /// for.
    pub locked: bool,
    /// Taken out of the library: hidden from lists, and a scan does not take its files in.
    pub removed: bool,
    /// Several of the metadata source's titles fit its name and the source's first does not
    /// settle it: nothing matches it on its own until someone picks one.
    pub needs_pick: bool,
    /// What automations and people added, without what people removed.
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
    /// The language it was made in, as of the last match or refresh; absent when the source does
    /// not say, or names one Bowerbird does not know.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub original_language: Option<Language>,
    /// The earlier year a film was first shown in at a festival, when its source knows no other
    /// film of its name with that year. As of the last match or refresh.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub premiere_year: Option<u16>,
}

/// Where the metadata source placed a title among the results sharing its kind, name and
/// year. A folder Bowerbird makes for any but the first carries the title's id.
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
    /// A new id, with kind, name and year only; the rest is empty, for a struct update to fill.
    pub fn new(kind: Kind, name: impl Into<String>, year: Option<u16>) -> Self {
        Self {
            id: TitleId::generate(),
            kind,
            name: name.into(),
            year,
            ids: ExternalIds::default(),
            poster: None,
            aliases: Vec::new(),
            language_names: Vec::new(),
            profile_id: None,
            locked: false,
            removed: false,
            needs_pick: false,
            tags: Vec::new(),
            show_type: None,
            status: None,
            namesakes: None,
            genre: None,
            rating: None,
            original_language: None,
            premiere_year: None,
        }
    }

    pub fn numbering(&self) -> Numbering {
        Numbering::of(self.kind, &self.tags)
    }

    /// The name a site's name search finds: without its trailing year or country.
    pub fn bare_name(&self) -> &str {
        bare(&self.name)
    }

    /// Every name a Release of this Title may give, as [`comparable`] writes them: its
    /// name and Aliases, each also without a trailing year or country.
    pub fn release_names(&self) -> Vec<String> {
        release_names(std::iter::once(&self.name).chain(&self.aliases))
    }

    /// Its name, then each Alias and translation `counts` takes by language
    /// (`Languages::counts_name`). An Alias the source tagged with no language counts.
    pub fn names_counted(&self, counts: impl Fn(Option<Language>) -> bool) -> Vec<&String> {
        let tagged = |alias: &str| {
            let key = comparable(alias);
            (self.language_names.iter()).filter(move |named| comparable(&named.name) == key)
        };
        let aliases = (self.aliases.iter()).filter(|alias| {
            let mut tags = tagged(alias).peekable();
            tags.peek().is_none() || tags.any(|named| counts(named.language))
        });
        let translations = (self.language_names.iter())
            .filter(|named| counts(named.language))
            .map(|named| &named.name);
        std::iter::once(&self.name)
            .chain(aliases)
            .chain(translations)
            .collect()
    }

    /// The other name its Releases go by, most of all an anime's: its first in the original
    /// language, else its first Alias the source tags with no language.
    pub fn other_name(&self) -> Option<&str> {
        let own = comparable(self.bare_name());
        let other = |name: &String| comparable(bare(name)) != own;
        let original = (self.language_names.iter())
            .filter(|named| named.language.is_some() && named.language == self.original_language)
            .map(|named| &named.name)
            .find(|name| other(name));
        let untagged =
            || (self.names_counted(|_| false).into_iter().skip(1)).find(|name| other(name));
        original.or_else(untagged).map(|name| bare(name))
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

    /// Whether `year` is this film's only as the year of its premiere.
    pub fn premiered_in(&self, year: u16) -> bool {
        self.premiere_year == Some(year) && !self.has_year(year)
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

fn bare(name: &str) -> &str {
    split_qualifier(name).map_or(name, |(bare, _)| bare)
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

/// [`comparable`] of [`without_year`].
pub fn comparable_without_year(name: &str, year: Option<u16>) -> String {
    comparable(without_year(name, year))
}

#[cfg(test)]
mod tests {
    use super::{
        Kind, LanguageName, Numbering, Title, comparable, comparable_without_year, name_and_year,
        split_qualifier,
    };
    use crate::Language;
    use crate::tag::Tag;

    #[test]
    fn the_other_name_is_the_original_languages_first_then_an_untagged_alias() {
        let named = |name: &str, code: &str| LanguageName {
            name: name.into(),
            language: Language::from_code(code),
        };
        let title = Title {
            aliases: ["Copper Street 2021", "Lantern", "Kurai Toro", "KT"]
                .map(Into::into)
                .into(),
            language_names: vec![
                named("Lantern", "en"),
                named("Copper Street", "ja"),
                named("Kurai Toro (2021)", "ja"),
            ],
            original_language: Language::from_code("ja"),
            ..Title::new(Kind::Show, "Copper Street (2021)", None)
        };
        assert_eq!(title.other_name(), Some("Kurai Toro"));
        let title = Title {
            original_language: Language::from_code("ko"),
            aliases: ["Copper Street", "Lantern", "KT"].map(Into::into).into(),
            ..title
        };
        assert_eq!(title.other_name(), Some("KT"), "no name in Korean");
        let title = Title {
            aliases: vec!["Copper Street".into(), "Lantern".into()],
            ..title
        };
        assert_eq!(title.other_name(), None, "its own, and an English one");
    }

    #[test]
    fn numbering_follows_the_tags_not_the_kind() {
        let tags = |words: &[&str]| words.iter().filter_map(|w| Tag::new(w)).collect::<Vec<_>>();
        assert_eq!(
            Numbering::of(Kind::Show, &tags(&["show"])),
            Numbering::Seasons
        );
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
