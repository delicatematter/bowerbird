//! How a Quality and a size are written for people, in every reason the engine stores
//! and answers. `ui/src/words.ts` writes the typed data the same way.

use crate::parsed_release::{Audio, Codec, Hdr, Modifier, Quality, Source};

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

/// Measured bytes per hour of running time: `17.5 GB/h`, `525.0 MB/h`.
pub fn per_hour(bytes_per_hour: u64) -> String {
    format!("{}/h", size(bytes_per_hour))
}

/// A Profile Level's size as saved: `2.22 GB/h`, `28 GB/h`. Rounded, a file could read as
/// inside a range it is outside (#828).
pub fn gb_per_hour(gb: f64) -> String {
    format!("{gb} GB/h")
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
    fn a_level_size_reads_as_saved() {
        assert_eq!(gb_per_hour(2.22), "2.22 GB/h");
        assert_eq!(gb_per_hour(28.0), "28 GB/h");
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
