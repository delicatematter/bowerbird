//! #2364: three misreads, by names of real shapes; the names are made up.

use bowerbird_core::plugin::Parser;
use bowerbird_core::{Audio, ParsedRelease, Resolution, Source};
use bowerbird_profiles::parser::{FilmParser, ShowParser};

fn film(name: &str) -> ParsedRelease {
    FilmParser.parse(name)
}

fn show(name: &str) -> ParsedRelease {
    ShowParser.parse(name)
}

#[test]
fn ddpa_reads_as_e_ac_3() {
    let parsed = film("Quiet.Harbor.2021.1080p.WEB-DL.DDPA5.1.H.264-GRP");
    assert_eq!(parsed.quality.audio, Some(Audio::Eac3));
    assert_eq!(parsed.group.as_deref(), Some("GRP"));
    let episode = show("Quiet.Harbor.S01E02.1080p.WEB.DDPA5.1.H.264-GRP");
    assert_eq!(episode.quality.audio, Some(Audio::Eac3));
    assert_eq!(episode.quality.source, Some(Source::WebDl));
}

#[test]
fn ddp_and_dd_read_as_before() {
    let ddp = film("Quiet.Harbor.2021.1080p.WEB-DL.DDP5.1.H.264-GRP");
    assert_eq!(ddp.quality.audio, Some(Audio::Eac3));
    let dd = film("Quiet.Harbor.2021.1080p.WEB-DL.DD5.1.H.264-GRP");
    assert_eq!(dd.quality.audio, Some(Audio::Ac3));
}

#[test]
fn a_group_with_an_ampersand_reads_whole() {
    let parsed = film("Quiet.Harbor.2021.1080p.BluRay.DTS.HUN-K&L");
    assert_eq!(parsed.group.as_deref(), Some("K&L"));
    assert_eq!(parsed.quality.audio, Some(Audio::Dts));
    let episode = show("Quiet.Harbor.S01E02.1080p.WEB-DL.DDP5.1.H.264-K&L");
    assert_eq!(episode.group.as_deref(), Some("K&L"));
}

#[test]
fn names_without_a_group_ampersand_read_as_before() {
    let parsed = film("Quiet.Harbor.2021.1080p.BluRay.DTS.HUN-GRP");
    assert_eq!(parsed.group.as_deref(), Some("GRP"));
    let titled = film("Salt & Ember 2021 1080p WEB-DL H 264-GRP");
    assert_eq!(titled.title(), Some("Salt & Ember"));
    assert_eq!(titled.group.as_deref(), Some("GRP"));
}

#[test]
fn a_1080i_release_reads_1080_and_interlaced() {
    let parsed = film("Quiet.Harbor.2021.1080i.HDTV.DD5.1.H.264-GRP");
    assert_eq!(parsed.quality.resolution, Some(Resolution::P1080));
    assert!(parsed.quality.interlaced);
    let served = serde_json::to_value(&parsed).expect("serializes");
    assert_eq!(served["quality"]["interlaced"], true);
    let episode = show("Quiet.Harbor.S01E02.1080i.HDTV.DD5.1.MPEG2-GRP");
    assert_eq!(episode.quality.resolution, Some(Resolution::P1080));
    assert!(episode.quality.interlaced);
}

#[test]
fn a_1080p_release_reads_as_before() {
    let parsed = film("Quiet.Harbor.2021.1080p.HDTV.DD5.1.H.264-GRP");
    assert_eq!(parsed.quality.resolution, Some(Resolution::P1080));
    assert!(!parsed.quality.interlaced);
    let sized = film("Quiet.Harbor.2021.1920x1080.WEB-DL.H.264-GRP");
    assert!(!sized.quality.interlaced);
}

#[test]
fn a_source_that_overrides_the_height_drops_interlaced() {
    let parsed = film("Quiet.Harbor.2021.1080i.BluRay.XviD-GRP");
    assert_eq!(parsed.quality.resolution, Some(Resolution::P480));
    assert!(!parsed.quality.interlaced);
}
