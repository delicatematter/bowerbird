//! The Rules every Release passes whatever its Profile: is it the right film or show, can
//! it download, is it watchable. The Profile only says which qualities are wanted.

use bowerbird_core::plugin::{Candidate, Decision};
use bowerbird_core::title::comparable;
use bowerbird_core::{
    ExternalIds, HardcodedSubs, Modifier, ParsedRelease, Title, language_words, languages_words,
};

/// Ids the Indexer attaches decide when they agree with the Title's or contradict them; one
/// agreement outweighs any contradiction.
/// Otherwise the name must be one of `Title::release_names` and the year one the Title has.
/// A name without a year passes: some Indexers strip it.
pub(crate) fn title_match(candidate: &Candidate<'_>) -> Decision {
    match compare_ids(&candidate.release.ids, &candidate.title.ids) {
        Some(Err(contradiction)) => Decision::reject(contradiction),
        Some(Ok(agreed)) => Decision::accept(agreed),
        None => match fits(candidate.parsed, candidate.title) {
            Err(reason) => Decision::reject(reason),
            Ok(accepted) => Decision::accept(accepted),
        },
    }
}

/// A Release that fits the Title by name and also fits another known Title of the Kind
/// could be either, and is taken for neither (#1459). A pick names the Title, so it
/// overrules this Rule and not `title_match` (#1564). A Title with no year contests no
/// Release that names one: it would block every Release of its same-named Titles while it
/// needs a match.
pub(crate) fn same_named(candidate: &Candidate<'_>) -> Decision {
    let title = candidate.title;
    if compare_ids(&candidate.release.ids, &title.ids).is_some() {
        return Decision::accept("an id settles it");
    }
    if fits(candidate.parsed, title).is_err() {
        return Decision::accept("not this name");
    }
    let named_year = candidate.parsed.year.is_some();
    let also = (candidate.same_named.iter())
        .filter(
            |other| match compare_ids(&candidate.release.ids, &other.ids) {
                Some(agreed) => agreed.is_ok(),
                None => {
                    !(named_year && other.year.is_none()) && fits(candidate.parsed, other).is_ok()
                }
            },
        )
        .count();
    if also == 0 {
        return Decision::accept("no other Title of this name");
    }
    let kind = if title.kind.is_show() {
        "shows"
    } else {
        "films"
    };
    Decision::reject(format!("fits {} {kind} of this name", also + 1))
}

/// The name and year alone: `Ok` with the accept reason, `Err` with the reject reason.
fn fits(parsed: &ParsedRelease, title: &Title) -> Result<String, String> {
    let wanted = &title.name;
    let names = title.release_names();
    let Some(found) = (parsed.titles.iter()).find(|title| names.contains(&comparable(title)))
    else {
        let named = parsed.title().unwrap_or("nothing");
        return Err(format!("names {named:?}, not {wanted:?}"));
    };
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

/// `Some(Ok)` naming the id the Release and the Title share, `Some(Err)` naming one they
/// disagree on, `None` when no id is on both. An agreement wins over a disagreement (#2902).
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
    match languages.place(language) {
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

/// Placement refuses a disc image while `engine.place_unchecked` is off, so Decide does not
/// fetch one (5.4). A pick may not take it either.
pub(crate) fn reject_disc(candidate: &Candidate<'_>) -> Decision {
    let disc = candidate.parsed.quality.modifier == Some(Modifier::Disc);
    match (disc, candidate.place_unchecked) {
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
    use bowerbird_core::id::{IndexerId, ReleaseId, TitleId};
    use bowerbird_core::plugin::Verdict;
    use bowerbird_core::{DownloadLink, Kind, Language, Languages, Release};

    use super::*;
    use crate::ChainDecision;

    const GIB: u64 = 1024 * 1024 * 1024;

    fn release(name: &str, bytes: u64, ids: ExternalIds) -> Release {
        Release {
            id: ReleaseId::of(&IndexerId::new("test"), name),
            indexer_id: IndexerId::new("test"),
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
            category: None,
        }
    }

    fn title(kind: Kind, name: &str, year: u16, aliases: &[&str], ids: ExternalIds) -> Title {
        Title {
            id: TitleId::generate(),
            kind,
            name: name.to_owned(),
            year: Some(year),
            ids,
            poster: None,
            aliases: aliases.iter().map(|a| (*a).to_owned()).collect(),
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
        }
    }

    /// `rule`'s verdict and reason, with `engine.languages` at its default.
    fn verdict(rule: &str, title: &Title, release: &Release) -> (Verdict, String) {
        verdict_in(&[Language::Original], rule, title, release)
    }

    fn verdict_in(
        order: &[Language],
        rule: &str,
        title: &Title,
        release: &Release,
    ) -> (Verdict, String) {
        let parsed = bowerbird_parser::for_kind(title.kind).parse_release(release);
        let decision = ChainDecision::of(&Candidate {
            release,
            parsed: &parsed,
            title,
            same_named: &[],
            languages: &Languages::new(order, title),
            place_unchecked: false,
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
            // An id on both sides decides, whatever the name.
            (
                "[G] Other Name - 28 (1080p)",
                ids(None, Some(267_440), None),
                Accept,
            ),
            (
                "[G] Other Name - 28 (1080p)",
                ids(None, None, Some("tt2560140")),
                Accept,
            ),
            (
                "[G] Attack on Titan - 28 (1080p)",
                ids(Some(99), None, None),
                Reject,
            ),
            // #2902: one equal id outweighs a different one beside it.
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

    /// #2902: A Tracker gave a show its own's imdb id and a tmdb id from elsewhere.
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

    /// The wrong-film case (docs/wrong-file.md): Radarr took this film for Paper Harbor
    /// A wrong translated title could pass this film off as Paper Harbor. Its Tracker's ids are the
    /// film's own; with none, the name is none of Paper Harbor's.
    #[test]
    fn quill_and_lantern_is_refused_for_nora_quill_paper_harbor() {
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
            ids(568_563, "tt9184886"),
        );
        let name = "Quill and Lantern 2018 1080p BluRay x264-iFT";
        let tagged = release(name, 11_600_000_000, ids(426_563, "tt1255919"));
        assert_eq!(
            verdict("title_match", &paper_harbor, &tagged),
            (Verdict::Reject, "tmdb id 426563, not 568563".to_owned())
        );
        let bare = release(name, 11_600_000_000, ExternalIds::default());
        assert_eq!(
            verdict("title_match", &paper_harbor, &bare),
            (
                Verdict::Reject,
                r#"names "Quill and Lantern", not "Nora Quill: Paper Harbor""#.to_owned()
            )
        );
    }

    /// #1449: a regional variant of the Title's own language is kept; a country Tag spelled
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

    /// #1516: only the list's languages are taken. A lone `HUN` on an HD Release is
    /// Hungarian too. With no language Tag on the film, `ENG` is no original (#2049).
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
            assert_eq!(
                verdict_in(order, "languages", &film, &release),
                (want, why.to_owned()),
                "{order:?} {name}"
            );
        }
    }

    /// A Release in the Title's own language is in the original (#1449).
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

    /// #2887: a disc image is refused while `engine.place_unchecked` is off, and passes
    /// once it is on. A codec word reads as an encode.
    /// Mutation: `reject_disc` reads no setting: every disc is refused with it on.
    #[test]
    fn a_disc_image_is_refused_while_place_unchecked_is_off() {
        let film = title(Kind::Film, "Obsession", 2025, &[], ExternalIds::default());
        let disc_of = |name: &str, place_unchecked: bool| {
            let release = release(name, 70 * GIB, ExternalIds::default());
            let parsed = bowerbird_parser::for_kind(Kind::Film).parse_release(&release);
            reject_disc(&Candidate {
                release: &release,
                parsed: &parsed,
                title: &film,
                same_named: &[],
                languages: &Languages::default(),
                place_unchecked,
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

    /// #1082: a release may leave out the year or country a source adds in brackets, but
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

    /// #1459: two shows of one name, a remake among them, or one told apart by country. An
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
            let parsed = bowerbird_parser::for_kind(Kind::Show).parse(name);
            let decision = matched(&Candidate {
                release: &release,
                parsed: &parsed,
                title: wanted,
                same_named: std::slice::from_ref(*other),
                languages: &Languages::default(),
                place_unchecked: false,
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
            let parsed = bowerbird_parser::for_kind(Kind::Show).parse(name);
            let decision = matched(&Candidate {
                release: &release,
                parsed: &parsed,
                title: &remake,
                same_named: std::slice::from_ref(&undated),
                languages: &Languages::default(),
                place_unchecked: false,
            });
            assert_eq!(decision.verdict, expected, "{name}: {}", decision.reason);
        }
    }
}
