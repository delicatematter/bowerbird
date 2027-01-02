//! The Rules every Release passes whatever its Profile: is it the right film or show, can
//! it download, is it watchable. The Profile only says which qualities are wanted.

use bowerbird_core::plugin::{Candidate, Decision, NameChecks};
use bowerbird_core::title::{comparable, release_names, split_qualifier};
use bowerbird_core::{
    ExternalIds, HardcodedSubs, Languages, Modifier, ParsedRelease, Title, language_words,
    languages_words,
};

/// Why a Release whose Tracker id agrees is refused by its name (`matching.refuse_unrelated_name`).
pub const NAME_NOT_THE_TITLES: &str = "id agrees, name is none of the title's";

/// Why a film matched by an alternative title alone, with no id, is refused
/// (`matching.refuse_names_in_other_languages`).
pub const ALIAS_WITHOUT_YEAR: &str = "alternative title, no year in name";

/// Ids the Tracker attaches decide when they contradict the Title's; one agreement outweighs
/// any contradiction. An agreeing id is refused still when the name is none of the Title's
/// (`names_the_title`): Trackers have tagged one film with another's id.
/// Otherwise the name must be one of the Title's counted names and the year one the Title
/// has. A name without a year passes: some Trackers strip it.
pub(crate) fn title_match(candidate: &Candidate<'_>) -> Decision {
    let checks = candidate.names;
    match compare_ids(&candidate.release.ids, &candidate.title.ids) {
        Some(Err(contradiction)) => Decision::reject(contradiction),
        Some(Ok(_))
            if checks.refuse_unrelated_name
                && !names_the_title(
                    candidate.parsed,
                    &counted(candidate.title, candidate.languages, checks),
                ) =>
        {
            Decision::reject(NAME_NOT_THE_TITLES)
        }
        Some(Ok(agreed)) => Decision::accept(agreed),
        None => match fits(
            candidate.parsed,
            candidate.title,
            candidate.languages,
            checks,
        ) {
            Err(reason) => Decision::reject(reason),
            Ok(accepted) => Decision::accept(accepted),
        },
    }
}

/// A Release that fits the Title by name and also fits another known Title of the Kind
/// could be either, and is taken for neither. A pick names the Title, so it
/// overrules this Rule. A Title with no year contests no
/// Release that names one: it would block every Release of its same-named Titles while it
/// needs a match. Nor does one by the year of its premiere against a Title of that year.
pub(crate) fn same_named(candidate: &Candidate<'_>) -> Decision {
    let title = candidate.title;
    let (languages, checks) = (candidate.languages, candidate.names);
    if compare_ids(&candidate.release.ids, &title.ids).is_some() {
        return Decision::accept("an id settles it");
    }
    if fits(candidate.parsed, title, languages, checks).is_err() {
        return Decision::accept("not this name");
    }
    let named_year = candidate.parsed.year.is_some();
    let premiere = |of: &Title| {
        candidate
            .parsed
            .year
            .is_some_and(|year| of.premiered_in(year))
    };
    let also = (candidate.same_named.iter())
        .filter(
            |other| match compare_ids(&candidate.release.ids, &other.ids) {
                Some(agreed) => agreed.is_ok(),
                None => {
                    !(named_year && other.year.is_none())
                        && (premiere(title) || !premiere(other))
                        && fits(candidate.parsed, other, &languages.for_title(other), checks)
                            .is_ok()
                }
            },
        )
        .count();
    if also == 0 {
        return Decision::accept("no other title of this name");
    }
    let kind = if title.kind.is_show() {
        "shows"
    } else {
        "films"
    };
    Decision::reject(format!("fits {} {kind} of this name", also + 1))
}

/// The Title's names a Release may carry: under `matching.refuse_names_in_other_languages` an Alias or
/// translation only in a language `Languages::counts_name` takes.
fn counted<'a>(title: &'a Title, languages: &Languages, checks: NameChecks) -> Vec<&'a String> {
    title.names_counted(|language| {
        !checks.refuse_names_in_other_languages || languages.counts_name(language)
    })
}

/// The name and year alone: `Ok` with the accept reason, `Err` with the reject reason.
/// Under `matching.refuse_names_in_other_languages` a film named by an Alias alone needs its year: one
/// wrong Alias at a source would otherwise let another film through.
fn fits(
    parsed: &ParsedRelease,
    title: &Title,
    languages: &Languages,
    checks: NameChecks,
) -> Result<String, String> {
    let wanted = &title.name;
    let own = release_names(std::iter::once(wanted));
    let names = release_names(counted(title, languages, checks));
    let named =
        |names: &[String]| (parsed.titles.iter()).find(|title| names.contains(&comparable(title)));
    let (found, by_alias) = match (named(&own), named(&names)) {
        (Some(found), _) => (found, false),
        (None, Some(found)) => (found, true),
        (None, None) => {
            let named = parsed.title().unwrap_or("nothing");
            return Err(format!("names {named:?}, not {wanted:?}"));
        }
    };
    if by_alias
        && checks.refuse_names_in_other_languages
        && !title.kind.is_show()
        && parsed.year.is_none()
    {
        return Err(ALIAS_WITHOUT_YEAR.to_owned());
    }
    // The source was asked about its own name alone, so an Alias never takes that year.
    if !by_alias && parsed.year.is_some_and(|named| title.premiered_in(named)) {
        return Ok(format!("title {found:?} and year of its premiere"));
    }
    match (parsed.year, title.year) {
        (Some(named), Some(year)) if !title.has_year(named) => {
            Err(format!("year {named}, not {year}"))
        }
        (Some(named), None) if !title.has_year(named) => {
            Err(format!("year {named}, not {wanted:?}'s"))
        }
        (None, _) => Ok(format!("title {found:?}, no year in name")),
        (Some(_), None) => Ok(format!("title {found:?}, no year wanted")),
        _ => Ok(format!("title {found:?} and year match")),
    }
}

/// Whether a parsed name is one of `names` loosely enough for a Tracker id to vouch for
/// the rest: the same words in any order as a whole name or as one part of it split at a
/// colon or dash, or a whole name inside it. Case, punctuation, articles and "and" do not
/// count. A shared word alone is not enough: "Quill" is not "Nora Quill: Paper Harbor".
/// A Release whose name reads as no title passes: nothing contradicts the id.
fn names_the_title(parsed: &ParsedRelease, names: &[&String]) -> bool {
    let mut forms: Vec<Vec<String>> = Vec::new();
    let mut wholes: Vec<Vec<String>> = Vec::new();
    for name in names {
        let bare = split_qualifier(name).map(|(bare, _)| bare);
        for name in std::iter::once(name.as_str()).chain(bare) {
            wholes.push(name_words(name));
            forms.push(sorted(name_words(name)));
            forms.extend(parts(name).map(|part| sorted(name_words(part))));
        }
    }
    forms.retain(|form| !form.is_empty());
    wholes.retain(|whole| !whole.is_empty());
    let read: Vec<Vec<String>> = (parsed.titles.iter())
        .map(|title| name_words(title))
        .filter(|read| !read.is_empty())
        .collect();
    read.is_empty()
        || read.iter().any(|read| {
            forms.contains(&sorted(read.clone()))
                || (wholes.iter()).any(|whole| read.windows(whole.len()).any(|run| run == whole))
        })
}

/// A name's parts split at a colon or at a dash between words: "Avengers: Infinity War"
/// is "Avengers" and "Infinity War".
fn parts(name: &str) -> impl Iterator<Item = &str> {
    name.split([':', '\u{2013}', '\u{2014}'])
        .flat_map(|part| part.split(" - "))
        .map(str::trim)
}

/// The words of a name as [`comparable`] spells each, without articles, "and" or "&".
pub fn name_words(name: &str) -> Vec<String> {
    let joined: String = (name.chars())
        .filter(|c| !matches!(c, '\'' | '\u{2019}' | '`'))
        .collect();
    (joined.split(|c: char| !c.is_alphanumeric()))
        .map(comparable)
        .filter(|word| !word.is_empty() && !matches!(word.as_str(), "the" | "a" | "an" | "and"))
        .collect()
}

fn sorted(mut words: Vec<String>) -> Vec<String> {
    words.sort_unstable();
    words
}

/// `Some(Ok)` naming the id the Release and the Title share, `Some(Err)` naming one they
/// disagree on, `None` when no id is on both. An agreement wins over a disagreement.
fn compare_ids(release: &ExternalIds, title: &ExternalIds) -> Option<Result<String, String>> {
    let imdb = |id: &Option<String>| {
        id.as_deref()
            .and_then(|id| id.trim_start_matches("tt").parse::<u64>().ok())
    };
    let pairs = [
        ("tmdb", release.tmdb_id, title.tmdb_id),
        ("tvdb", release.tvdb_id, title.tvdb_id),
        ("imdb", imdb(&release.imdb_id), imdb(&title.imdb_id)),
    ];
    let mut disagreed = None;
    for (source, found, wanted) in pairs {
        let (Some(found), Some(wanted)) = (found, wanted) else {
            continue;
        };
        if found == wanted {
            return Some(Ok(format!("{source} id {found} matches")));
        }
        disagreed.get_or_insert_with(|| format!("{source} id {found}, not {wanted}"));
    }
    disagreed.map(Err)
}

/// No seeders never finishes; a slow one is the stall limit's call. Unknown seeders pass:
/// Usenet has none.
pub(crate) fn min_seeders(candidate: &Candidate<'_>) -> Decision {
    match candidate.release.seeders {
        None => Decision::accept("seeders unknown"),
        Some(0) => Decision::reject("0 seeders"),
        Some(seeders) => Decision::accept(format!("{seeders} seeders")),
    }
}

/// Only a Release in a language on `engine.languages` is taken.
pub(crate) fn languages(candidate: &Candidate<'_>) -> Decision {
    let languages = candidate.languages;
    let stated = &candidate.parsed.languages;
    let language = languages.of(stated);
    match languages.points(language) {
        Some(_) => Decision::accept(format!("{} audio", language_words(language))),
        None => {
            let audio = languages_words(&languages.audio(stated));
            Decision::reject(format!("{audio} audio, not in languages"))
        }
    }
}

pub(crate) fn reject_hardcoded_subs(candidate: &Candidate<'_>) -> Decision {
    match &candidate.parsed.hardcoded_subs {
        Some(HardcodedSubs::Generic) => Decision::reject("hardcoded subtitles"),
        Some(HardcodedSubs::Tagged(tag)) => {
            Decision::reject(format!("hardcoded subtitles ({tag})"))
        }
        None => Decision::accept("no hardcoded subtitles"),
    }
}

/// A pick still takes it.
pub(crate) fn reject_3d(candidate: &Candidate<'_>) -> Decision {
    if candidate.parsed.quality.three_d {
        Decision::reject("3D")
    } else {
        Decision::accept("not 3D")
    }
}

/// Placement refuses a disc image while `storage.allow_unchecked_files` is off, so Decide does not
/// fetch one (5.4). A pick may not take it either.
pub(crate) fn reject_disc(candidate: &Candidate<'_>) -> Decision {
    let disc = candidate.parsed.quality.modifier == Some(Modifier::Disc);
    match (disc, candidate.allow_unchecked_files) {
        (true, false) => Decision::reject("disc image, not placed"),
        (true, true) => Decision::accept("disc image, placed unchecked"),
        (false, _) => Decision::accept("not a disc image"),
    }
}

/// Why a pack of extras is refused, by this Rule and by Decide's reading of its Parts.
pub const EXTRAS_REFUSED: &str = "extras, names no episode";

/// A pack of extras holds no episode, so it fills no Want.
pub(crate) fn reject_extras(candidate: &Candidate<'_>) -> Decision {
    if candidate.parsed.extras {
        Decision::reject(EXTRAS_REFUSED)
    } else {
        Decision::accept("not extras")
    }
}

#[cfg(test)]
mod tests {
    use bowerbird_core::id::{ReleaseId, TitleId, TrackerId};
    use bowerbird_core::plugin::Verdict;
    use bowerbird_core::{DownloadLink, Kind, Language, Languages, Release};

    use bowerbird_core::LanguagePoints;

    use super::*;
    use crate::ChainDecision;

    const GIB: u64 = 1024 * 1024 * 1024;

    fn release(name: &str, bytes: u64, ids: ExternalIds) -> Release {
        Release {
            id: ReleaseId::of(&TrackerId::new("test"), name),
            tracker_id: TrackerId::new("test"),
            name: name.to_owned(),
            link: DownloadLink::marked("", &bowerbird_core::Access::default()),
            bytes: Some(bytes),
            seeders: None,
            peers: None,
            published_at: None,
            ids,
            info_url: None,
            info_hash: None,
            category_language: None,
            added_dub: None,
            category: None,
            site_id: None,
        }
    }

    fn title(kind: Kind, name: &str, year: u16, aliases: &[&str], ids: ExternalIds) -> Title {
        Title {
            id: TitleId::generate(),
            ids,
            aliases: aliases.iter().map(|a| (*a).to_owned()).collect(),
            ..Title::new(kind, name, Some(year))
        }
    }

    /// `rule`'s verdict and reason, with `engine.languages` at its default.
    fn verdict(rule: &str, title: &Title, release: &Release) -> (Verdict, String) {
        verdict_in(&[Language::Original.into()], rule, title, release)
    }

    fn verdict_in(
        listed: &[LanguagePoints],
        rule: &str,
        title: &Title,
        release: &Release,
    ) -> (Verdict, String) {
        let parsed = crate::parser::for_kind(title.kind).parse_release(release);
        let decision = ChainDecision::of(&Candidate {
            release,
            parsed: &parsed,
            title,
            same_named: &[],
            languages: &Languages::new(listed, title),
            allow_unchecked_files: false,
            names: NameChecks::default(),
        });
        let rule = decision.rules.iter().find(|r| r.rule == rule).unwrap();
        (rule.decision.verdict, rule.decision.reason.clone())
    }

    #[test]
    fn a_release_matches_by_name_alias_or_id() {
        use Verdict::{Accept, Reject};
        let ids = |tmdb: Option<u64>, tvdb: Option<u64>, imdb: Option<&str>| ExternalIds {
            tmdb_id: tmdb,
            tvdb_id: tvdb,
            imdb_id: imdb.map(str::to_owned),
        };
        let none = ExternalIds::default();
        let show = title(
            Kind::Show,
            "Attack on Titan",
            2013,
            &["Shingeki no Kyojin"],
            ids(Some(1429), Some(267_440), Some("tt2560140")),
        );
        // Release name, its ids, verdict.
        let cases: &[(&str, ExternalIds, Verdict)] = &[
            ("[G] Attack on Titan - 28 (1080p)", none.clone(), Accept),
            ("[G] Shingeki no Kyojin - 28 (1080p)", none.clone(), Accept),
            (
                "Shingeki.no.Kyojin.S02E03.1080p.WEB-DL-G",
                none.clone(),
                Accept,
            ),
            ("[G] Titans Attack - 28 (1080p)", none.clone(), Reject),
            // An id on both sides decides, with a name of the Title's.
            (
                "[G] Shingeki no Kyojin - 28 (1080p)",
                ids(None, Some(267_440), None),
                Accept,
            ),
            (
                "[G] Other Name - 28 (1080p)",
                ids(None, None, Some("tt2560140")),
                Reject,
            ),
            (
                "[G] Attack on Titan - 28 (1080p)",
                ids(Some(99), None, None),
                Reject,
            ),
            // One equal id outweighs a different one beside it.
            (
                "[G] Attack on Titan - 28 (1080p)",
                ids(Some(1429), Some(1), None),
                Accept,
            ),
        ];
        for (name, release_ids, expected) in cases {
            let release = release(name, GIB, release_ids.clone());
            let (verdict, reason) = verdict("title_match", &show, &release);
            assert_eq!(verdict, *expected, "{name}: {reason}");
        }
        let aliases = ["Sen to Chihiro no Kamikakushi"];
        let film = title(Kind::Film, "Spirited Away", 2001, &aliases, none.clone());
        let name = "Sen.to.Chihiro.no.Kamikakushi.2001.1080p.BluRay-G";
        let release_named = |name| release(name, GIB, none.clone());
        let (verdict_of, reason) = verdict("title_match", &film, &release_named(name));
        assert_eq!(verdict_of, Accept, "the original title: {reason}");
        let amelie = title(Kind::Film, "Amélie", 2001, &[], none.clone());
        let name = "Amelie.2001.1080p.BluRay-G";
        let (verdict_of, reason) = verdict("title_match", &amelie, &release_named(name));
        assert_eq!(verdict_of, Accept, "without the accent: {reason}");
    }

    /// A Tracker gave a show its own imdb id and a tmdb id from elsewhere.
    #[test]
    fn night_garden_an_equal_imdb_id_outweighs_a_different_tmdb_id() {
        let ids = |tmdb: Option<u64>, imdb: Option<&str>| ExternalIds {
            tmdb_id: tmdb,
            tvdb_id: None,
            imdb_id: imdb.map(str::to_owned),
        };
        let show = title(
            Kind::Show,
            "Nora Quill's Night Garden",
            2023,
            &[],
            ids(Some(940_012), Some("tt99400012")),
        );
        let name = "Nora Quills Night Garden S01E01 1080p HDTV H264-GRP";
        let mixed = release(name, GIB, ids(Some(940_361), Some("tt99400012")));
        assert_eq!(
            verdict("title_match", &show, &mixed),
            (Verdict::Accept, "imdb id 99400012 matches".to_owned())
        );
        let tmdb_only = release(name, GIB, ids(Some(940_361), None));
        assert_eq!(
            verdict("title_match", &show, &tmdb_only),
            (Verdict::Reject, "tmdb id 940361, not 940012".to_owned())
        );
    }

    /// The example of BEHAVIORS.md 4.2: a wrong translated title could pass Quill and Lantern
    /// off as Paper Harbor. Its own ids refuse it, and with none its name does.
    #[test]
    fn quill_and_lantern_is_refused_for_paper_harbor() {
        let ids = |tmdb: u64, imdb: &str| ExternalIds {
            tmdb_id: Some(tmdb),
            tvdb_id: None,
            imdb_id: Some(imdb.to_owned()),
        };
        let paper_harbor = title(
            Kind::Film,
            "Nora Quill: Paper Harbor",
            2018,
            &[],
            ids(900_001, "tt9000001"),
        );
        let name = "Quill and Lantern 2018 1080p BluRay x264-GROUP";
        let tagged = release(name, 9_000_000_000, ids(900_002, "tt9000002"));
        assert_eq!(
            verdict("title_match", &paper_harbor, &tagged),
            (Verdict::Reject, "tmdb id 900002, not 900001".to_owned())
        );
        let bare = release(name, 9_000_000_000, ExternalIds::default());
        assert_eq!(
            verdict("title_match", &paper_harbor, &bare),
            (
                Verdict::Reject,
                r#"names "Quill and Lantern", not "Nora Quill: Paper Harbor""#.to_owned()
            )
        );
    }

    /// A regional variant of the Title's own language is kept; a country Tag spelled
    /// like a language code is no language.
    #[test]
    fn the_titles_own_language_includes_its_regional_variants() {
        use Verdict::{Accept, Reject};
        let none = ExternalIds::default();
        let mut film = title(Kind::Film, "Made Up Film", 2023, &[], none.clone());
        for (tags, name, want) in [
            (
                &["portuguese", "br"][..],
                "Made.Up.Film.2023.PT-BR.1080p.WEB-DL-GRP",
                Accept,
            ),
            (
                &["spanish", "mx"],
                "Made.Up.Film.2023.LATINO.1080p.WEB-DL-GRP",
                Accept,
            ),
            (
                &["korean", "kr", "de"],
                "Made.Up.Film.2023.GERMAN.1080p.WEB-DL-GRP",
                Reject,
            ),
        ] {
            film.tags = tags
                .iter()
                .filter_map(|t| bowerbird_core::Tag::new(t))
                .collect();
            let release = release(name, GIB, none.clone());
            let (verdict, reason) = verdict("languages", &film, &release);
            assert_eq!(verdict, want, "{name}: {reason}");
        }
    }

    /// Only the list's languages are taken. A lone `HUN` on an HD Release is
    /// Hungarian too. With no language Tag on the film, `ENG` is no original.
    #[test]
    fn only_a_release_in_a_listed_language_is_taken() {
        use Language::{Hungarian, Original};
        use Verdict::{Accept, Reject};
        let none = ExternalIds::default();
        let film = title(Kind::Film, "Made Up Film", 2023, &[], none.clone());
        let plain = "Made.Up.Film.2023.1080p.BluRay.x264-GRP";
        let hun = "Made.Up.Film.2023.1080p.BluRay.x264.HuN-GRP";
        let hun_eng = "Made.Up.Film.2023.720p.BluRay.x264.HUN.ENG-GRP";
        let multi = "Made.Up.Film.2023.MULTi.VFF.1080p.BluRay.x264-GRP";
        for (order, name, want, why) in [
            (&[Original][..], plain, Accept, "Original audio"),
            (
                &[Original],
                hun,
                Reject,
                "Hungarian audio, not in languages",
            ),
            (
                &[Original],
                hun_eng,
                Reject,
                "Hungarian, English audio, not in languages",
            ),
            (&[Original], multi, Reject, "French audio, not in languages"),
            (&[Original, Hungarian], hun_eng, Accept, "Hungarian audio"),
            (
                &[Hungarian],
                plain,
                Reject,
                "Original audio, not in languages",
            ),
        ] {
            let release = release(name, GIB, none.clone());
            let listed: Vec<LanguagePoints> = order.iter().copied().map(Into::into).collect();
            assert_eq!(
                verdict_in(&listed, "languages", &film, &release),
                (want, why.to_owned()),
                "{order:?} {name}"
            );
        }
    }

    /// A Release in the Title's own language is in the original.
    #[test]
    fn the_titles_own_language_is_the_original() {
        let mut film = title(
            Kind::Film,
            "Quiet Harbor",
            2019,
            &[],
            ExternalIds::default(),
        );
        film.tags = bowerbird_core::Tag::new("korean").into_iter().collect();
        let named = |name: &str| release(name, GIB, ExternalIds::default());
        let korean = named("Quiet.Harbor.2019.KOREAN.1080p.BluRay.x264-GRP");
        let german = named("Quiet.Harbor.2019.GERMAN.1080p.BluRay.x264-GRP");
        assert_eq!(verdict("languages", &film, &korean).0, Verdict::Accept);
        assert_eq!(verdict("languages", &film, &german).0, Verdict::Reject);
    }

    /// A disc image is refused while `storage.allow_unchecked_files` is off, and passes
    /// once it is on. A codec word reads as an encode.
    #[test]
    fn a_disc_image_is_refused_while_allow_unchecked_files_is_off() {
        let film = title(Kind::Film, "Obsession", 2025, &[], ExternalIds::default());
        let disc_of = |name: &str, allow_unchecked_files: bool| {
            let release = release(name, 70 * GIB, ExternalIds::default());
            let parsed = crate::parser::for_kind(Kind::Film).parse_release(&release);
            reject_disc(&Candidate {
                release: &release,
                parsed: &parsed,
                title: &film,
                same_named: &[],
                languages: &Languages::default(),
                allow_unchecked_files,
                names: NameChecks::default(),
            })
        };
        for name in [
            "Obsession 2025 COMPLETE UHD BLURAY-SURCODE",
            "The.Odyssey.2026.COMPLETE.UHD.BLURAY-SURCODE",
            "Obsession 2025 COMPLETE BLURAY-UNTOUCHED",
            "The.Odyssey.2026.BD50.AVC.DTSHD.HUN-TRiNiTY",
        ] {
            assert_eq!(
                disc_of(name, false),
                Decision::reject("disc image, not placed"),
                "{name}"
            );
            assert_eq!(disc_of(name, true).verdict, Verdict::Accept, "{name}");
        }
        for name in [
            "Insomnia.2002.BD25.AVC.x264.DTS-HD.MA.6.1.HUN-Mont",
            "The Odyssey 2026 2160p UHD Blu-ray Remux HDR HEVC DTS-HD MA 5 1-playBD",
        ] {
            assert_eq!(disc_of(name, false).verdict, Verdict::Accept, "{name}");
        }
    }

    /// A release may leave out the year or country a source adds in brackets, but
    /// one it gives must be the Title's.
    #[test]
    fn a_bracketed_year_or_country_is_optional_but_must_agree() {
        use Verdict::{Accept, Reject};
        let none = ExternalIds::default();
        let by_country = title(Kind::Show, "Copper Street (US)", 2021, &[], none.clone());
        let by_year = title(Kind::Show, "Copper Street (2021)", 2021, &[], none.clone());
        let cases: &[(&Title, &str, Verdict)] = &[
            (
                &by_country,
                "Copper.Street.2021.S05E01.720p.HDTV.x264-GRP",
                Accept,
            ),
            (
                &by_country,
                "Copper.Street.US.S05E01.720p.HDTV.x264-GRP",
                Accept,
            ),
            (
                &by_country,
                "Copper.Street.S05E01.720p.HDTV.x264-GRP",
                Accept,
            ),
            (
                &by_country,
                "Copper.Street.2009.S01E01.720p.HDTV.x264-GRP",
                Reject,
            ),
            (
                &by_country,
                "Copper.Street.UK.S05E01.720p.HDTV.x264-GRP",
                Reject,
            ),
            (
                &by_year,
                "Copper.Street.2021.S05E01.720p.HDTV.x264-GRP",
                Accept,
            ),
            (&by_year, "Copper.Street.S05E01.720p.HDTV.x264-GRP", Accept),
            (
                &by_year,
                "Copper.Street.2009.S01E01.720p.HDTV.x264-GRP",
                Reject,
            ),
        ];
        for (title, name, expected) in cases {
            let release = release(name, GIB, none.clone());
            let (verdict, reason) = verdict("title_match", title, &release);
            assert_eq!(verdict, *expected, "{} / {name}: {reason}", title.name);
        }
    }

    /// `title_match`, then `same_named`: the first reject, else `title_match`'s accept.
    fn matched(candidate: &Candidate<'_>) -> Decision {
        let named = title_match(candidate);
        match same_named(candidate) {
            ambiguous
                if ambiguous.verdict == Verdict::Reject && named.verdict == Verdict::Accept =>
            {
                ambiguous
            }
            _ => named,
        }
    }

    /// A premiere's year is the film's under its own name alone, and never against a film of
    /// that name whose own year it is. Remakes stay apart by year.
    #[test]
    fn a_film_takes_the_year_of_its_premiere_and_never_a_neighbors() {
        use Verdict::{Accept, Reject};
        let film = |year, premiere_year| Title {
            premiere_year,
            ..title(
                Kind::Film,
                "Lantern Bay",
                year,
                &["Harbor Lamp"],
                ExternalIds::default(),
            )
        };
        let festival = film(2026, Some(2025));
        let plain = film(2026, None);
        let neighbor = film(2025, None);
        let both_premiered = film(2027, Some(2025));
        let remade = film(2003, Some(2002));
        let first = film(1969, None);
        let named = |name: &str, year: u16| format!("{name}.{year}.1080p.WEB-DL.H.264-GRP");
        let own = |year| named("Lantern.Bay", year);
        let cases: &[(&str, &Title, &[&Title], String, Verdict)] = &[
            ("its premiere", &festival, &[], own(2025), Accept),
            ("its own year", &festival, &[], own(2026), Accept),
            ("a year before both", &festival, &[], own(2024), Reject),
            ("a year after both", &festival, &[], own(2027), Reject),
            ("no known premiere", &plain, &[], own(2025), Reject),
            (
                "an alias",
                &festival,
                &[],
                named("Harbor.Lamp", 2025),
                Reject,
            ),
            (
                "an alias, own year",
                &festival,
                &[],
                named("Harbor.Lamp", 2026),
                Accept,
            ),
            (
                "another name",
                &festival,
                &[],
                named("Lantern.Bay.Two", 2025),
                Reject,
            ),
            (
                "beside its neighbor",
                &festival,
                &[&neighbor],
                own(2025),
                Reject,
            ),
            (
                "the neighbor's own",
                &neighbor,
                &[&festival],
                own(2025),
                Accept,
            ),
            (
                "own year beside it",
                &festival,
                &[&neighbor],
                own(2026),
                Accept,
            ),
            (
                "the neighbor's, a year on",
                &neighbor,
                &[&festival],
                own(2026),
                Reject,
            ),
            (
                "one premiere year for two",
                &festival,
                &[&both_premiered],
                own(2025),
                Reject,
            ),
            ("the first film's", &remade, &[&first], own(1969), Reject),
            ("the remake's", &first, &[&remade], own(2003), Reject),
            (
                "the remake's premiere",
                &first,
                &[&remade],
                own(2002),
                Reject,
            ),
        ];
        for (case, wanted, others, name, expected) in cases {
            let release = release(name, GIB, ExternalIds::default());
            let parsed = crate::parser::for_kind(Kind::Film).parse(name);
            let same_named: Vec<Title> = others.iter().map(|other| (*other).clone()).collect();
            let decision = matched(&Candidate {
                release: &release,
                parsed: &parsed,
                title: wanted,
                same_named: &same_named,
                languages: &Languages::default(),
                allow_unchecked_files: false,
                names: NameChecks::default(),
            });
            assert_eq!(decision.verdict, *expected, "{case}: {}", decision.reason);
        }
    }

    /// Two shows of one name, a remake among them, or one told apart by country. An
    /// episode naming neither year nor country fits both and is taken for neither.
    #[test]
    fn an_episode_fitting_two_shows_of_one_name_is_refused() {
        use Verdict::{Accept, Reject};
        let none = ExternalIds::default();
        let show = |name: &str, year| title(Kind::Show, name, year, &[], none.clone());
        let remake = show("Copper Street (2021)", 2021);
        let first = show("Copper Street", 1978);
        let american = show("Copper Street (US)", 2021);
        let british = show("Copper Street (UK)", 2019);
        let cases: &[(&Title, &Title, &str, Verdict, &str)] = &[
            (
                &remake,
                &first,
                "Copper.Street.S01E01.720p.HDTV.x264-GRP",
                Reject,
                "fits 2 shows of this name",
            ),
            (
                &remake,
                &first,
                "Copper.Street.2021.S01E01.720p.HDTV.x264-GRP",
                Accept,
                "title \"Copper Street\" and year match",
            ),
            (
                &first,
                &remake,
                "Copper.Street.1978.S01E01.720p.HDTV.x264-GRP",
                Accept,
                "title \"Copper Street\" and year match",
            ),
            (
                &american,
                &british,
                "Copper.Street.S01E01.720p.HDTV.x264-GRP",
                Reject,
                "fits 2 shows of this name",
            ),
            (
                &american,
                &british,
                "Copper.Street.US.S01E01.720p.HDTV.x264-GRP",
                Accept,
                "title \"Copper Street US\", no year in name",
            ),
        ];
        for (wanted, other, name, expected, why) in cases {
            let release = release(name, GIB, none.clone());
            let parsed = crate::parser::for_kind(Kind::Show).parse(name);
            let decision = matched(&Candidate {
                release: &release,
                parsed: &parsed,
                title: wanted,
                same_named: std::slice::from_ref(*other),
                languages: &Languages::default(),
                allow_unchecked_files: false,
                names: NameChecks::default(),
            });
            assert_eq!(
                (decision.verdict, decision.reason.as_str()),
                (*expected, *why),
                "{} / {name}",
                wanted.name
            );
        }
        // A same-named Title with no year contests only a Release that names none.
        let undated = Title {
            year: None,
            ..show("Copper Street", 1978)
        };
        for (name, expected) in [
            ("Copper.Street.2021.S01E01.720p.HDTV.x264-GRP", Accept),
            ("Copper.Street.S01E01.720p.HDTV.x264-GRP", Reject),
        ] {
            let release = release(name, GIB, ExternalIds::default());
            let parsed = crate::parser::for_kind(Kind::Show).parse(name);
            let decision = matched(&Candidate {
                release: &release,
                parsed: &parsed,
                title: &remake,
                same_named: std::slice::from_ref(&undated),
                languages: &Languages::default(),
                allow_unchecked_files: false,
                names: NameChecks::default(),
            });
            assert_eq!(decision.verdict, expected, "{name}: {}", decision.reason);
        }
    }

    const ORIGINAL: LanguagePoints = LanguagePoints::new(Language::Original, 100);

    /// A Title known in `own`, with `tagged` names, and a Release with `ids`, judged by
    /// `title_match` under `checks` and `engine.languages` of `listed`.
    struct Named<'a> {
        title: Title,
        listed: &'a [LanguagePoints],
        checks: NameChecks,
    }

    impl Named<'_> {
        fn new(kind: Kind, name: &str, year: u16, own: &str, ids: ExternalIds) -> Self {
            let mut title = title(kind, name, year, &[], ids);
            title.tags = bowerbird_core::Tag::new(own).into_iter().collect();
            Self {
                title,
                listed: &[ORIGINAL],
                checks: NameChecks::default(),
            }
        }

        fn tagged(mut self, name: &str, language: Language) -> Self {
            self.title.aliases.push(name.to_owned());
            self.title
                .language_names
                .push(bowerbird_core::title::LanguageName {
                    name: name.to_owned(),
                    language: Some(language),
                });
            self
        }

        fn judge(&self, name: &str, ids: &ExternalIds) -> Decision {
            let release = release(name, GIB, ids.clone());
            let parsed = crate::parser::for_kind(self.title.kind).parse_release(&release);
            title_match(&Candidate {
                release: &release,
                parsed: &parsed,
                title: &self.title,
                same_named: &[],
                languages: &Languages::new(self.listed, &self.title),
                allow_unchecked_files: false,
                names: self.checks,
            })
        }
    }

    fn tmdb(id: u64) -> ExternalIds {
        ExternalIds {
            tmdb_id: Some(id),
            ..ExternalIds::default()
        }
    }

    /// "Quill and Lantern" tagged with the id of "Nora Quill: Paper Harbor". An agreeing
    /// id does not take a Release whose name is none of the Title's; the name may be loose.
    #[test]
    fn paper_harbor_is_not_quill_and_lantern_with_its_id() {
        use Verdict::{Accept, Reject};
        let paper_harbor = Named::new(
            Kind::Film,
            "Nora Quill: Paper Harbor",
            2018,
            "english",
            tmdb(900_001),
        );
        let cases = [
            ("Quill and Lantern 2018 1080p BluRay x264-GROUP", Reject),
            ("Quill 2018 1080p WEB-DL-GRP", Reject),
            ("Nora Quill Paper Harbor 2018 1080p WEB-DL-GRP", Accept),
            ("Paper Harbor 2018 1080p WEB-DL-GRP", Accept),
            ("Nora Quill 2018 1080p WEB-DL-GRP", Accept),
            ("Harbor Paper Nora Quill 2018 1080p WEB-DL-GRP", Accept),
        ];
        for (name, expected) in cases {
            let decision = paper_harbor.judge(name, &tmdb(900_001));
            assert_eq!(decision.verdict, expected, "{name}: {}", decision.reason);
            if expected == Reject {
                assert_eq!(decision.reason, NAME_NOT_THE_TITLES, "{name}");
            }
        }
        let off = Named {
            checks: NameChecks {
                refuse_unrelated_name: false,
                ..NameChecks::default()
            },
            ..paper_harbor
        };
        let name = "Quill and Lantern 2018 1080p BluRay x264-GROUP";
        assert_eq!(off.judge(name, &tmdb(900_001)).verdict, Accept, "key off");
    }

    /// A part of the name split at its colon is enough beside an agreeing id; a name
    /// of another film is not. With no id the whole name is needed.
    #[test]
    fn avengers_infinity_war_a_part_of_its_name_is_enough_with_its_id() {
        use Verdict::{Accept, Reject};
        let infinity_war = Named::new(
            Kind::Film,
            "Avengers: Infinity War",
            2018,
            "english",
            tmdb(299_536),
        );
        let iron_man = Named::new(Kind::Film, "Iron Man", 2008, "english", tmdb(1726));
        let cases = [
            (
                &infinity_war,
                "Avengers 2018 1080p BluRay x264-GRP",
                tmdb(299_536),
                Accept,
            ),
            (
                &infinity_war,
                "Infinity War 2018 1080p BluRay x264-GRP",
                tmdb(299_536),
                Accept,
            ),
            (
                &iron_man,
                "Avengers 2008 1080p BluRay x264-GRP",
                tmdb(1726),
                Reject,
            ),
            (
                &infinity_war,
                "Avengers 2018 1080p BluRay x264-GRP",
                ExternalIds::default(),
                Reject,
            ),
        ];
        for (named, name, ids, expected) in cases {
            let decision = named.judge(name, &ids);
            assert_eq!(decision.verdict, expected, "{name}: {}", decision.reason);
        }
    }

    /// The comedian's name before the special's is a whole name inside the Release's.
    #[test]
    fn cold_lasagne_a_whole_name_inside_the_release_name_is_enough_with_its_id() {
        let special = Named::new(
            Kind::Film,
            "Cold Lasagne Hate Myself 1999",
            2019,
            "english",
            tmdb(649_609),
        );
        let name = "James Acaster Cold Lasagne Hate Myself 1999 2020 1080p WEBRip-LAMA";
        let decision = special.judge(name, &tmdb(649_609));
        assert_eq!(decision.verdict, Verdict::Accept, "{}", decision.reason);
    }

    /// A translated title counts in a language on `engine.languages`, not in
    /// another one. With the key off, every one counts as before.
    #[test]
    fn attack_of_the_clones_a_translation_counts_in_a_listed_language_only() {
        use Verdict::{Accept, Reject};
        let hungarian = "Star Wars II. rész - A klónok támadása 2002 2160p UHD BluRay-GRP";
        let spanish = "Star Wars Episodio II El ataque de los clones 2002 1080p BluRay-GRP";
        let clones = Named {
            listed: &[ORIGINAL, LanguagePoints::new(Language::Hungarian, 50)],
            ..Named::new(
                Kind::Film,
                "Star Wars: Episode II - Attack of the Clones",
                2002,
                "english",
                tmdb(1894),
            )
            .tagged(
                "Star Wars II. rész - A klónok támadása",
                Language::Hungarian,
            )
            .tagged(
                "Star Wars: Episodio II - El ataque de los clones",
                Language::Spanish,
            )
        };
        for (name, ids, expected) in [
            (hungarian, tmdb(1894), Accept),
            (spanish, tmdb(1894), Reject),
            (hungarian, ExternalIds::default(), Accept),
            (spanish, ExternalIds::default(), Reject),
        ] {
            let decision = clones.judge(name, &ids);
            assert_eq!(decision.verdict, expected, "{name}: {}", decision.reason);
        }
        let off = Named {
            checks: NameChecks {
                refuse_names_in_other_languages: false,
                ..NameChecks::default()
            },
            ..clones
        };
        for ids in [tmdb(1894), ExternalIds::default()] {
            let decision = off.judge(spanish, &ids);
            assert_eq!(decision.verdict, Accept, "key off: {}", decision.reason);
        }
    }

    /// The source's Spanish title of Paper Harbor is "Quill & Lantern". With no
    /// id, an English film is not named by a Spanish title; a Spanish film is, with its
    /// year. With the key off, both count as before.
    #[test]
    fn with_no_id_an_alternative_title_counts_by_language_and_needs_the_year() {
        use Verdict::{Accept, Reject};
        let none = ExternalIds::default();
        let paper_harbor = Named::new(
            Kind::Film,
            "Nora Quill: Paper Harbor",
            2018,
            "english",
            tmdb(900_001),
        )
        .tagged("Quill & Lantern", Language::Spanish);
        let labyrinth = Named::new(Kind::Film, "Pan's Labyrinth", 2006, "spanish", tmdb(1417))
            .tagged("El laberinto del fauno", Language::Spanish);
        let lantern = "Quill.and.Lantern.2018.1080p.BluRay.x264-GROUP";
        let with_year = "El.Laberinto.Del.Fauno.2006.1080p.BluRay.x264-GRP";
        let no_year = "El.Laberinto.Del.Fauno.1080p.BluRay.x264-GRP";
        let decision = paper_harbor.judge(lantern, &none);
        assert_eq!(decision.verdict, Reject, "{}", decision.reason);
        assert_eq!(labyrinth.judge(with_year, &none).verdict, Accept);
        assert_eq!(
            labyrinth.judge(no_year, &none),
            Decision::reject(ALIAS_WITHOUT_YEAR)
        );
        let main_name = "Pans.Labyrinth.1080p.BluRay.x264-GRP";
        assert_eq!(
            labyrinth.judge(main_name, &none).verdict,
            Accept,
            "its own name"
        );
        let off = NameChecks {
            refuse_names_in_other_languages: false,
            ..NameChecks::default()
        };
        let (paper_harbor, labyrinth) = (
            Named {
                checks: off,
                ..paper_harbor
            },
            Named {
                checks: off,
                ..labyrinth
            },
        );
        assert_eq!(
            paper_harbor.judge(lantern, &none).verdict,
            Accept,
            "key off"
        );
        assert_eq!(labyrinth.judge(no_year, &none).verdict, Accept, "key off");
    }
}
