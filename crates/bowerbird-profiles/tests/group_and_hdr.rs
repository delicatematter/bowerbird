//! Release names read through the public parse; made up.

use bowerbird_core::plugin::Parser;
use bowerbird_core::{
    Audio, Codec, HardcodedSubs, Hdr, ParsedRelease, Resolution, Revision, Source,
};
use bowerbird_profiles::parser::{FilmParser, ShowParser};

fn film(name: &str) -> ParsedRelease {
    FilmParser.parse(name)
}

fn show(name: &str) -> ParsedRelease {
    ShowParser.parse(name)
}

/// #2248: a clean web film from a group whose name ends in SUBS was refused as burned-in.
#[test]
fn a_web_film_from_a_group_ending_in_subs_has_no_burned_in_subtitles() {
    let parsed = film("Quiet.Harbor.2021.1080p.WEB-DL.DDP5.1.H.264-NORDSUBS");
    assert_eq!(parsed.hardcoded_subs, None);
    assert_eq!(parsed.group.as_deref(), Some("NORDSUBS"));
    let parsed = film("Quiet.Harbor.2021.1080p.WEB-DL.DDP5.1.H.264-NORDSUBS.mkv");
    assert_eq!(
        parsed.hardcoded_subs, None,
        "a file name with its extension"
    );
}

/// #2248: the leading bracket of an anime name is its group.
#[test]
fn an_anime_episode_from_a_fansub_group_ending_in_subs_has_no_burned_in_subtitles() {
    let parsed = show("[KiteSubs] Sky Lantern - 05 (1080p) [ABCD1234].mkv");
    assert_eq!(parsed.hardcoded_subs, None);
    assert_eq!(parsed.group.as_deref(), Some("KiteSubs"));
    assert_eq!(parsed.absolute_numbers, [5]);
}

/// #2248: a group named for a quality word sets no flag; the group is still recorded.
#[test]
fn a_group_named_for_a_quality_word_sets_no_flag() {
    let plain = "Quiet.Harbor.2021.1080p.WEB-DL.H.264";
    let dv = film(&format!("{plain}-DV"));
    assert_eq!((dv.quality.hdr, dv.group.as_deref()), (None, Some("DV")));
    assert_eq!(film(&format!("{plain}-HDR")).quality.hdr, None);
    assert_eq!(film(&format!("{plain}-DoVi")).quality.hdr, None);
    assert_eq!(
        film(&format!("{plain}-PROPER")).revision,
        Revision::default()
    );
    assert_eq!(
        film(&format!("{plain}-REPACK")).revision,
        Revision::default()
    );
    assert_eq!(film(&format!("{plain}-DTS")).quality.audio, None);
    assert_eq!(
        film(&format!("{plain}-HEVC")).quality.codec,
        Some(Codec::H264)
    );

    let web = film("Quiet.Harbor.2021.WEB.H.264-BLURAY");
    assert_eq!(
        (web.quality.source, web.quality.resolution),
        (Some(Source::WebDl), Some(Resolution::P480)),
        "a web name with no resolution"
    );
    let episode = show("Quiet.Harbor.S01E02.1080p.WEB-DL.H.264-PROPER");
    assert_eq!(episode.revision, Revision::default());
}

/// #2248: the same words before the group still read.
#[test]
fn flags_before_the_group_still_read() {
    assert_eq!(
        film("Quiet.Harbor.2021.1080p.HC.WEB-DL.H.264-GRP").hardcoded_subs,
        Some(HardcodedSubs::Generic)
    );
    assert_eq!(
        film("Quiet.Harbor.2021.SUBBED.1080p.WEB-DL.H.264-GRP").hardcoded_subs,
        Some(HardcodedSubs::Generic)
    );
    assert_eq!(
        film("Quiet.Harbor.2021.KORSUB.1080p.WEB-DL.H.264-GRP").hardcoded_subs,
        Some(HardcodedSubs::Tagged("KORSUB".to_owned()))
    );
    let parsed = film("Quiet.Harbor.2021.2160p.WEB-DL.DV.HDR.DTS-HD.MA.5.1.H.265.PROPER-DV");
    assert_eq!(parsed.quality.hdr, Some(Hdr::DolbyVisionHdr10));
    assert_eq!(parsed.quality.audio, Some(Audio::DtsHd));
    assert_eq!(parsed.revision.version, 2);
    let repack = film("Quiet.Harbor.2021.1080p.WEB-DL.H.264-REPACK-GRP");
    assert_eq!(
        (repack.revision.repack, repack.group.as_deref()),
        (true, Some("GRP"))
    );
}

/// #2248: a hyphen inside a word is no group, so nothing is blanked.
#[test]
fn a_hyphen_inside_a_word_is_no_group() {
    let parsed = film("Quiet.Harbor.2021.1080p.Blu-ray.DTS-HD.MA.5.1.H-264");
    assert_eq!(parsed.quality.source, Some(Source::BluRay));
    assert_eq!(parsed.quality.audio, Some(Audio::DtsHd));
    assert_eq!(parsed.quality.codec, Some(Codec::H264));
    let parsed = film("Night-Shift.2019.1080p.WEB-DL.DDP5.1.H.264");
    assert_eq!(parsed.group, None);
    assert_eq!(parsed.quality.source, Some(Source::WebDl));
    let renamed = show("Quiet Harbor S01E01 720p-BluRay");
    assert_eq!(renamed.quality.source, Some(Source::BluRay));
    let renamed = show("Quiet Harbor - S01E01 - Pilot [HDTV]");
    assert_eq!(renamed.quality.source, Some(Source::Tv));
    let parsed = film("Quiet.Harbor.2021.2160p.WEB-DL.Dolby-Vision.E-AC-3");
    assert_eq!(parsed.quality.hdr, Some(Hdr::DolbyVision));
    assert_eq!(parsed.quality.audio, Some(Audio::Eac3));
    let disc = film("Quiet Harbor (2021) [BR-DISK].mkv");
    assert_eq!(disc.quality.source, Some(Source::BluRay));
}

/// #2249: Dolby Vision and the HDR base under it are two facts; the order they are named in
/// does not matter.
#[test]
fn dolby_vision_and_its_hdr_base_read_apart() {
    let cases = [
        ("DV", Some(Hdr::DolbyVision)),
        ("DV.HDR", Some(Hdr::DolbyVisionHdr10)),
        ("DV.HDR10", Some(Hdr::DolbyVisionHdr10)),
        ("HDR.DV", Some(Hdr::DolbyVisionHdr10)),
        ("DoVi.HDR10+", Some(Hdr::DolbyVisionHdr10Plus)),
        ("HDR10", Some(Hdr::Hdr10)),
        ("HLG", Some(Hdr::Hlg)),
        ("SDR", None),
    ];
    for (words, hdr) in cases {
        let name = format!("Quiet.Harbor.2021.2160p.WEB-DL.DDP5.1.{words}.H.265-GRP");
        assert_eq!(film(&name).quality.hdr, hdr, "{name}");
    }
}

/// #2249: of two 4K season packs, one holds Dolby Vision alone and one Dolby Vision over
/// HDR10; they read, serve and are written differently.
#[test]
fn a_dolby_vision_season_pack_with_and_without_an_hdr10_base() {
    let alone = show("Quiet.Harbor.S02.2160p.WEB-DL.DDP5.1.DV.H.265-GRP");
    let based = show("Quiet.Harbor.S02.2160p.WEB-DL.DDP5.1.HDR.DV.H.265-GRP");
    assert!(alone.is_season_pack() && based.is_season_pack());
    assert_eq!(alone.quality.hdr, Some(Hdr::DolbyVision));
    assert_eq!(based.quality.hdr, Some(Hdr::DolbyVisionHdr10));
    let served =
        |p: &ParsedRelease| serde_json::to_value(p).unwrap_or_default()["quality"]["hdr"].clone();
    assert_eq!(served(&alone), "dolby_vision");
    assert_eq!(served(&based), "dolby_vision_hdr10");
    assert_eq!(
        alone.quality.to_string(),
        "WEB-DL 2160p, HEVC, Dolby Vision, E-AC-3"
    );
    assert_eq!(
        based.quality.to_string(),
        "WEB-DL 2160p, HEVC, Dolby Vision + HDR10, E-AC-3"
    );
}

/// #2761: a three-letter language code before the group is a language, not part of the group.
#[test]
fn a_language_code_before_the_group_is_a_language() {
    use bowerbird_core::Language as L;
    for (name, group, languages) in [
        (
            "Paper.Boats.1988.1080p.Bluray.x264.DTS-HD.2.0.JPN-HUN-69",
            None,
            vec![L::Japanese, L::Hungarian],
        ),
        (
            "Some.Film.2000.1080p.BluRay.x264.DTS-HUN-RLS",
            Some("RLS"),
            vec![L::Hungarian],
        ),
        (
            "Some.Film.2000.1080p.BluRay.x264.JPN-HUN-RLS",
            Some("RLS"),
            vec![L::Japanese, L::Hungarian],
        ),
        (
            "Some.Film.2000.1080p.BluRay.x264.DTS.HUN-RLS",
            Some("RLS"),
            vec![L::Hungarian],
        ),
    ] {
        let parsed = film(name);
        assert_eq!(parsed.group.as_deref(), group, "{name}");
        assert_eq!(parsed.languages, languages, "{name}");
    }
}
