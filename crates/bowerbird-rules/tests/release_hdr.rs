//! BEHAVIORS.md 2.1 (#2562): a 2160p disc Release whose name states no HDR reads HDR10,
//! the disc format's base. Names made up.

use bowerbird_core::plugin::Parser;
use bowerbird_core::{Hdr, HdrFrom};
use bowerbird_rules::parser::{FilmParser, ShowParser};

fn hdr(name: &str) -> (Option<Hdr>, Option<HdrFrom>) {
    let quality = FilmParser.parse(name).quality;
    (quality.hdr, quality.hdr_from)
}

/// Mutation: the source reading removed: each name reads no HDR.
#[test]
fn a_2160p_blu_ray_name_silent_on_hdr_reads_hdr10_from_its_source() {
    let from_source = (Some(Hdr::Hdr10), Some(HdrFrom::Source));
    for name in [
        "Glass.Orchard.2019.2160p.BluRay.x265-GRP",
        "Glass.Orchard.2019.2160p.UHD.BluRay.REMUX.HEVC.TrueHD.7.1-GRP",
        "Glass.Orchard.2019.COMPLETE.UHD.BLURAY-GRP",
        "Glass.Orchard.2019.2160p.BDRip.x265-GRP",
    ] {
        assert_eq!(hdr(name), from_source, "{name}");
    }
    let season = ShowParser
        .parse("Cinder.Coast.S01.2160p.BluRay.REMUX.HEVC-GRP")
        .quality;
    assert_eq!((season.hdr, season.hdr_from), from_source);
}

#[test]
fn the_same_name_with_dv_reads_dolby_vision_from_its_name() {
    assert_eq!(
        hdr("Glass.Orchard.2019.2160p.BluRay.DV.x265-GRP"),
        (Some(Hdr::DolbyVision), Some(HdrFrom::Name))
    );
    assert_eq!(
        hdr("Glass.Orchard.2019.2160p.BluRay.HDR10Plus.x265-GRP"),
        (Some(Hdr::Hdr10Plus), Some(HdrFrom::Name))
    );
}

/// Mutation: the source reading taking any 2160p: this fails.
#[test]
fn a_2160p_web_dl_name_silent_on_hdr_reads_sdr() {
    assert_eq!(
        hdr("Glass.Orchard.2019.2160p.WEB-DL.DDP5.1.x265-GRP"),
        (None, None)
    );
}

/// Mutation: the source reading taking any Blu-ray: this fails.
#[test]
fn a_1080p_blu_ray_name_silent_on_hdr_reads_sdr() {
    assert_eq!(
        hdr("Glass.Orchard.2019.1080p.BluRay.x264-GRP"),
        (None, None)
    );
}

/// Mutation: `SDR` not read: this reads HDR10.
#[test]
fn a_2160p_blu_ray_name_stating_sdr_reads_sdr() {
    assert_eq!(
        hdr("Glass.Orchard.2019.2160p.BluRay.SDR.x265-GRP"),
        (None, None)
    );
}

/// BEHAVIORS 8.1: a file's name proves only the HDR it states.
///
/// Mutation: `Quality::as_file` keeping a source reading: the first file reads HDR10.
#[test]
fn a_file_named_as_a_2160p_blu_ray_silent_on_hdr_reads_none() {
    let silent = FilmParser
        .parse_file("Glass.Orchard.2019.2160p.BluRay.x265-GRP.mkv")
        .quality;
    assert_eq!(silent.hdr, None);
    let stated = FilmParser
        .parse_file("Glass.Orchard.2019.2160p.BluRay.HDR.x265-GRP.mkv")
        .quality;
    assert_eq!(stated.hdr, Some(Hdr::Hdr10));
}

/// #2583: a disc image's headers are never read, so its name's source reading stands, as
/// for the Release.
///
/// Mutation: `Quality::as_file` dropping a disc image's source reading: both read none.
#[test]
fn a_disc_image_named_as_a_2160p_blu_ray_silent_on_hdr_reads_hdr10_from_its_source() {
    for path in [
        "Glass Orchard (2019)/Glass.Orchard.2019.COMPLETE.UHD.BLURAY-GRP.iso",
        "Glass.Orchard.2019.2160p.BluRay-GRP/BDMV/STREAM/00000.m2ts",
    ] {
        let quality = FilmParser.parse_file(path).quality;
        assert_eq!(
            (quality.hdr, quality.hdr_from),
            (Some(Hdr::Hdr10), Some(HdrFrom::Source)),
            "{path}"
        );
    }
}

/// Mutation: `HDR10P` dropped from the HDR10+ pattern: the Dolby Vision rows read
/// `dolby_vision`, the web row reads no HDR.
#[test]
fn an_hdr10p_name_reads_hdr10_plus() {
    let dv_plus = (Some(Hdr::DolbyVisionHdr10Plus), Some(HdrFrom::Name));
    for name in [
        "Glass Orchard 2019 Hybrid 2160p UHD BluRay DTS-HD MA 5 1 DV HDR10P x265-GRP",
        "The Odyssey 2026 UHD BluRay 2160p DTS-HD MA 5 1 DV HDR10P HEVC HYBRID REMUX-FraMeSToR",
        "Obsession 2025 HYBRID 2160p MA WEB-DL DDP5 1 Atmos DV HDR10P H 265-BYNDR",
    ] {
        assert_eq!(hdr(name), dv_plus, "{name}");
    }
    let show = ShowParser
        .parse("Silo 2023 S03 2160p WEBRip DV HDR10P DDPA 5 1 x265-cTurtle")
        .quality;
    assert_eq!((show.hdr, show.hdr_from), dv_plus);
    assert_eq!(
        hdr("Film.2023.2160p.WEB-DL.HDR10P.H.265-FLUX"),
        (Some(Hdr::Hdr10Plus), Some(HdrFrom::Name))
    );
}

/// Mutation: `first` alone picks the base: HDR10 named first wins.
#[test]
fn hdr10_plus_named_after_hdr10_still_reads_hdr10_plus() {
    assert_eq!(
        hdr("Film 2026 2160p WEB-DL DDP5 1 Atmos DV HDR10 HDR10+ H 265-GRP"),
        (Some(Hdr::DolbyVisionHdr10Plus), Some(HdrFrom::Name))
    );
    assert_eq!(
        hdr("Film 2026 2160p WEB-DL HDR HDR10Plus H 265-GRP"),
        (Some(Hdr::Hdr10Plus), Some(HdrFrom::Name))
    );
}

/// #2935: an upscale reads HDR only from its name. Mutation: `mark_upscaled` keeping the
/// source reading: the first name reads HDR10.
#[test]
fn an_upscaled_2160p_blu_ray_silent_on_hdr_reads_no_hdr() {
    assert_eq!(
        hdr("American History X 1998 UNCUT BluRay 2160p Ai MULTi DTS-HD MA 7 1 DD H265-KC"),
        (None, None)
    );
    assert_eq!(
        hdr("Glass.Orchard.2019.2160p.UPSCALED.BluRay.HDR10.x265-GRP"),
        (Some(Hdr::Hdr10), Some(HdrFrom::Name))
    );
}
