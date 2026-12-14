//! How a Quality and a size are written for people, in every reason the engine stores
//! and answers. `ui/src/words.ts` writes the typed data the same way.

use crate::parsed_release::{Audio, Codec, Hdr, Modifier, Quality, Source};
use crate::size::{Rate, Size};

/// `Blu-ray 2160p remux`, or `quality unknown` without a source, resolution or modifier.
pub fn quality_lead(quality: &Quality) -> String {
    let lead: Vec<&str> = [
        quality.source.map(source),
        quality.resolution.map(|r| r.as_str()),
        quality.modifier.map(modifier),
    ]
    .into_iter()
    .flatten()
    .collect();
    if lead.is_empty() {
        "quality unknown".to_owned()
    } else {
        lead.join(" ")
    }
}

/// `Blu-ray 2160p remux, HEVC, HDR10, TrueHD, 65.8 GB`; `quality unknown, 12.0 GB` without
/// a source, resolution or modifier.
pub fn quality(quality: &Quality) -> String {
    let words: Vec<String> = [
        Some(quality_lead(quality)),
        quality.codec.map(|c| codec(c).to_owned()),
        quality.hdr.map(|h| hdr(h).to_owned()),
        quality.audio.map(|a| audio(a).to_owned()),
        quality.size.map(size),
    ]
    .into_iter()
    .flatten()
    .collect();
    words.join(", ")
}

const GB: u64 = 1_000_000_000;
const MB: u64 = 1_000_000;
const KB: u64 = 1_000;

/// Decimal, as disks are sold: `65.8 GB` from 1 GB up, `658.2 MB` below.
pub fn size(bytes: u64) -> String {
    in_unit(bytes, unit(bytes))
}

/// Measured bytes per hour, rounded to write beside a Level's ends: one decimal in its own
/// unit, or as many places as an end has, and away from an end it misses, so `2.234GB/h`
/// beside `max 2.23GB/h` reads `2.24GB/h`, never `2.23GB/h` (#844).
pub fn per_hour(bytes: u64, (min, max): (Option<Rate>, Option<Rate>)) -> Rate {
    let (min, max) = (min.map(Rate::bytes), max.map(Rate::bytes));
    let step = [min, max]
        .into_iter()
        .flatten()
        .filter(|&end| end > 0)
        .map(place)
        .fold(unit(bytes).0 / 10, u64::min)
        .max(1);
    // Judging allows one byte of slack, so a figure within it of an end is inside.
    let shown = if max.is_some_and(|max| bytes > max.saturating_add(1)) {
        bytes.div_ceil(step).saturating_mul(step)
    } else if min.is_some_and(|min| bytes.saturating_add(1) < min) {
        bytes / step * step
    } else {
        let near = bytes.saturating_add(step / 2) / step * step;
        let near = min.map_or(near, |min| near.max(min));
        max.map_or(near, |max| near.min(max))
    };
    Rate::per_hour(Size::from_bytes(shown))
}

/// The largest power of ten that divides `bytes`, which is more than 0.
fn place(bytes: u64) -> u64 {
    let mut place = 1u64;
    while let Some(next) = place.checked_mul(10)
        && bytes.is_multiple_of(next)
    {
        place = next;
    }
    place
}

/// Two sizes in the unit of the larger, so they compare at a glance: `0.7 GB` and
/// `65.8 GB`, not `658.2 MB` and `65.8 GB`.
pub fn sizes(a: u64, b: u64) -> (String, String) {
    let unit = unit(a.max(b));
    (in_unit(a, unit), in_unit(b, unit))
}

fn unit(bytes: u64) -> (u64, &'static str) {
    match bytes {
        GB.. => (GB, "GB"),
        MB.. => (MB, "MB"),
        KB.. => (KB, "KB"),
        _ => (1, "B"),
    }
}

fn in_unit(bytes: u64, (scale, name): (u64, &str)) -> String {
    if scale == 1 {
        return format!("{bytes} B");
    }
    #[allow(
        clippy::cast_precision_loss,
        reason = "one decimal of a size is all a person reads"
    )]
    let value = bytes as f64 / scale as f64;
    format!("{value:.1} {name}")
}

fn source(source: Source) -> &'static str {
    match source {
        Source::Cam => "CAM",
        Source::Telesync => "telesync",
        Source::Telecine => "telecine",
        Source::Workprint => "workprint",
        Source::Dvd => "DVD",
        Source::Tv => "TV",
        Source::WebDl => "WEB-DL",
        Source::WebRip => "WEBRip",
        Source::BluRay => "Blu-ray",
    }
}

fn modifier(modifier: Modifier) -> &'static str {
    match modifier {
        Modifier::Remux => "remux",
        Modifier::Disc => "disc",
        Modifier::Raw => "raw",
        Modifier::Screener => "screener",
        Modifier::Regional => "regional",
    }
}

fn codec(codec: Codec) -> &'static str {
    match codec {
        Codec::Xvid => "XviD",
        Codec::Divx => "DivX",
        Codec::Mpeg2 => "MPEG-2",
        Codec::Vc1 => "VC-1",
        Codec::H264 => "H.264",
        Codec::H265 => "HEVC",
        Codec::H266 => "VVC",
        Codec::Av1 => "AV1",
    }
}

fn hdr(hdr: Hdr) -> &'static str {
    match hdr {
        Hdr::Hdr10 => "HDR10",
        Hdr::Hdr10Plus => "HDR10+",
        Hdr::DolbyVision => "Dolby Vision",
        Hdr::Hlg => "HLG",
    }
}

fn audio(audio: Audio) -> &'static str {
    match audio {
        Audio::Aac => "AAC",
        Audio::Ac3 => "AC-3",
        Audio::Eac3 => "E-AC-3",
        Audio::Dts => "DTS",
        Audio::DtsHd => "DTS-HD",
        Audio::DtsX => "DTS:X",
        Audio::TrueHd => "TrueHD",
        Audio::Flac => "FLAC",
        Audio::Opus => "Opus",
        Audio::Mp3 => "MP3",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parsed_release::Resolution;

    #[test]
    fn a_measured_rate_reads_on_the_side_of_the_range_it_is_on() {
        let rate = |text: &str| text.parse::<Rate>().ok();
        let band = (rate("1.5GB/h"), rate("2.23GB/h"));
        let shown = |bytes, ends| per_hour(bytes, ends).to_string();
        assert_eq!(shown(2_234_000_000, band), "2.24GB/h");
        assert_eq!(shown(2_240_000_000, band), "2.24GB/h");
        assert_eq!(shown(1_130_000_000, (rate("1.14GB/h"), None)), "1.13GB/h");
        assert_eq!(shown(2_230_000_000, band), "2.23GB/h");
        assert_eq!(shown(2_230_000_001, band), "2.23GB/h");
        assert_eq!(shown(2_226_000_000, band), "2.23GB/h");
        assert_eq!(shown(1_499_000_000, band), "1.49GB/h");
        assert_eq!(shown(28_040_000_000, (None, rate("28GB/h"))), "28.1GB/h");
        assert_eq!(shown(699_950_000, (rate("700MB/h"), None)), "699.9MB/h");
        assert_eq!(shown(17_530_000_000, (None, None)), "17.5GB/h");
        assert_eq!(shown(525_040_000, (None, None)), "525MB/h");
        assert_eq!(shown(512, (None, None)), "512B/h");
    }

    #[test]
    fn a_quality_reads_as_people_write_it() {
        let remux = Quality {
            source: Some(Source::BluRay),
            resolution: Some(Resolution::P2160),
            modifier: Some(Modifier::Remux),
            codec: Some(Codec::H265),
            hdr: Some(Hdr::Hdr10),
            audio: Some(Audio::TrueHd),
            size: Some(65_820_373_811),
        };
        assert_eq!(
            quality(&remux),
            "Blu-ray 2160p remux, HEVC, HDR10, TrueHD, 65.8 GB"
        );
        let web = Quality {
            source: Some(Source::WebDl),
            resolution: Some(Resolution::P1080),
            size: Some(658_200_000),
            ..Quality::default()
        };
        assert_eq!(quality(&web), "WEB-DL 1080p, 658.2 MB");
        assert_eq!(quality(&Quality::default()), "quality unknown");
        let unknown = Quality {
            size: Some(12_000_000_000),
            ..Quality::default()
        };
        assert_eq!(quality(&unknown), "quality unknown, 12.0 GB");
    }

    #[test]
    fn sizes_compared_share_a_unit() {
        assert_eq!(size(65_820_373_811), "65.8 GB");
        assert_eq!(size(1_000_000_000), "1.0 GB");
        assert_eq!(size(512), "512 B");
        assert_eq!(
            sizes(658_200_000, 65_820_400_000),
            ("0.7 GB".to_owned(), "65.8 GB".to_owned())
        );
    }
}
