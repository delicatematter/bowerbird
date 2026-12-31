//! How a Quality and a measured Rate are written for people, in every reason the engine stores
//! and answers. `ui/src/words.ts` writes the typed data the same way.

use crate::comparison::{Comparison, Fact, Facts, HdrSeen};
use crate::parsed_release::{Audio, Codec, Hdr, Modifier, Quality, Source};
use crate::size::{Rate, Size, third_digit};

/// The one reason for a refused key, token, or user name and password, whoever refused it.
pub const UNAUTHORIZED: &str = "Unauthorized";

/// `word` with its first letter in capitals: `Cam`.
pub fn capitalized(word: &str) -> String {
    let mut chars = word.chars();
    chars.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(chars).collect()
    })
}

/// `Blu-ray 2160p remux`, `TV 1080i`, or `quality unknown` without a source, resolution or
/// modifier.
pub fn quality_lead(quality: &Quality) -> String {
    let height = quality.resolution.map(|r| {
        if quality.interlaced {
            r.as_str().replace('p', "i")
        } else {
            r.as_str().to_owned()
        }
    });
    let lead: Vec<&str> = [
        quality.source.map(source),
        height.as_deref(),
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

/// `Blu-ray 2160p remux, HEVC, HDR10, TrueHD, 65.8GB`, or `Blu-ray 1080p, 3D, H.264`;
/// `quality unknown, 12GB` without a source, resolution or modifier.
pub fn quality(quality: &Quality) -> String {
    let words: Vec<String> = [
        Some(quality_lead(quality)),
        quality.three_d.then(|| "3D".to_owned()),
        quality.upscaled.then(|| "upscaled".to_owned()),
        quality.codec.map(|c| codec(c).to_owned()),
        quality.hdr.map(|h| hdr(h).to_owned()),
        quality.audio.map(|a| audio(a).to_owned()),
        quality.size.map(|bytes| Size::measured(bytes).to_string()),
    ]
    .into_iter()
    .flatten()
    .collect();
    words.join(", ")
}

/// `200 MB`: measured bytes in a sentence, as the pages write them.
pub fn size(bytes: u64) -> String {
    let text = Size::measured(bytes).to_string();
    let unit = text.find(|c: char| c.is_ascii_alphabetic());
    let (number, unit) = text.split_at(unit.unwrap_or(text.len()));
    format!("{number} {unit}")
}

/// Measured bytes per hour, rounded to write beside a Level's ends: as a measured Size
/// is, or to as many places as an end has, and away from an end it misses, so `2.234GB/h`
/// beside `max 2.23GB/h` reads `2.24GB/h`, never `2.23GB/h`.
pub fn per_hour(bytes: u64, (min, max): (Option<Rate>, Option<Rate>)) -> Rate {
    let (min, max) = (min.map(Rate::bytes), max.map(Rate::bytes));
    let step = [min, max]
        .into_iter()
        .flatten()
        .filter(|&end| end > 0)
        .map(place)
        .fold(third_digit(bytes), u64::min)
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

pub fn codec(codec: Codec) -> &'static str {
    match codec {
        Codec::Xvid => "XviD",
        Codec::Divx => "DivX",
        Codec::Mpeg4Part2 => "MPEG-4",
        Codec::Mpeg1 => "MPEG-1",
        Codec::Mpeg2 => "MPEG-2",
        Codec::Vc1 => "VC-1",
        Codec::H264 => "H.264",
        Codec::H265 => "HEVC",
        Codec::H266 => "VVC",
        Codec::Av1 => "AV1",
        Codec::Vp9 => "VP9",
    }
}

fn hdr(hdr: Hdr) -> &'static str {
    match hdr {
        Hdr::Hdr10 => "HDR10",
        Hdr::Hdr10Plus => "HDR10+",
        Hdr::DolbyVision => "Dolby Vision",
        Hdr::Hlg => "HLG",
        Hdr::DolbyVisionHdr10 => "Dolby Vision + HDR10",
        Hdr::DolbyVisionHdr10Plus => "Dolby Vision + HDR10+",
        Hdr::DolbyVisionHlg => "Dolby Vision + HLG",
    }
}

/// A comparison's one line: `score_up · 0 → 250 · S04E01–E03`. The reason, the
/// deciding row held then Release, and the Parts.
pub fn comparison_line(comparison: &Comparison) -> String {
    let mut line = comparison.reason.to_string();
    if let Some(fact) = comparison.decided {
        let held = fact_cell(fact, &comparison.held);
        let release = fact_cell(fact, &comparison.release);
        line.push_str(&format!(" · {held} → {release}"));
    }
    if let Some(parts) = &comparison.parts {
        line.push_str(&format!(" · {parts}"));
    }
    line
}

/// One side's cell in a comparison's row: `Level 1, 2160p`, `WEB-DL`, `HDR10`, `6.1GB/h`.
pub fn fact_cell(fact: Fact, side: &Facts) -> String {
    const UNKNOWN: &str = "unknown";
    match fact {
        Fact::Level => {
            let level = side
                .level
                .map_or_else(|| "Below".to_owned(), |level| format!("Level {level}"));
            let level = match side.resolution {
                Some(resolution) => format!("{level}, {resolution}"),
                None => level,
            };
            if side.incomplete {
                format!("{level}, incomplete")
            } else {
                level
            }
        }
        Fact::Source => {
            let named = side.source.map_or(UNKNOWN, source);
            if side.upscaled {
                format!("{named} upscaled")
            } else {
                named.to_owned()
            }
        }
        Fact::Hdr => match side.hdr {
            HdrSeen::Sdr => "SDR",
            HdrSeen::Unread => "unread",
            HdrSeen::Hdr(stated) => hdr(stated),
        }
        .to_owned(),
        Fact::Size => {
            let rate = |bytes| per_hour(bytes, (None, None)).to_string();
            match (side.bytes_per_hour, side.bytes_per_hour_up_to) {
                (Some(low), Some(high)) => format!("{}–{}", rate(low), rate(high)),
                (Some(bytes), None) => rate(bytes),
                (None, _) => UNKNOWN.to_owned(),
            }
        }
        Fact::Language => {
            let more = if side.beside_another {
                " and another"
            } else {
                ""
            };
            format!("{}{more}", side.language)
        }
        Fact::Tracker => {
            (side.tracker.as_ref()).map_or_else(|| UNKNOWN.to_owned(), |t| t.to_string())
        }
        Fact::Score => {
            (side.score.as_ref()).map_or_else(|| "Not scored".to_owned(), |s| s.total.to_string())
        }
    }
}

pub fn audio(audio: Audio) -> &'static str {
    match audio {
        Audio::Aac => "AAC",
        Audio::Ac3 => "AC-3",
        Audio::Eac3 => "E-AC-3",
        Audio::Dts => "DTS",
        Audio::DtsHd => "DTS-HD",
        Audio::DtsHdMa => "DTS-HD MA",
        Audio::DtsHdHra => "DTS-HD HRA",
        Audio::DtsExpress => "DTS Express",
        Audio::DtsX => "DTS:X",
        Audio::TrueHd => "TrueHD",
        Audio::Flac => "FLAC",
        Audio::Opus => "Opus",
        Audio::Vorbis => "Vorbis",
        Audio::Mp2 => "MP2",
        Audio::Mp3 => "MP3",
        Audio::Pcm => "PCM",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parsed_release::Resolution;

    #[test]
    fn a_measured_rate_reads_on_the_side_of_the_range_it_is_on() {
        let rate = |text: &str| text.parse::<Rate>().ok();
        let range = (rate("1.5GB/h"), rate("2.23GB/h"));
        let shown = |bytes, ends| per_hour(bytes, ends).to_string();
        assert_eq!(shown(2_234_000_000, range), "2.24GB/h");
        assert_eq!(shown(2_240_000_000, range), "2.24GB/h");
        assert_eq!(shown(1_130_000_000, (rate("1.14GB/h"), None)), "1.13GB/h");
        assert_eq!(shown(2_230_000_000, range), "2.23GB/h");
        assert_eq!(shown(2_230_000_001, range), "2.23GB/h");
        assert_eq!(shown(2_226_000_000, range), "2.23GB/h");
        assert_eq!(shown(1_499_000_000, range), "1.49GB/h");
        assert_eq!(shown(28_040_000_000, (None, rate("28GB/h"))), "28.1GB/h");
        assert_eq!(shown(699_950_000, (rate("700MB/h"), None)), "699MB/h");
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
            hdr_from: None,
            audio: Some(Audio::TrueHd),
            three_d: false,
            upscaled: false,
            interlaced: false,
            size: Some(65_820_373_811),
        };
        assert_eq!(
            quality(&remux),
            "Blu-ray 2160p remux, HEVC, HDR10, TrueHD, 65.8GB"
        );
        let three_d = Quality {
            source: Some(Source::BluRay),
            resolution: Some(Resolution::P1080),
            codec: Some(Codec::H264),
            three_d: true,
            ..Quality::default()
        };
        assert_eq!(quality(&three_d), "Blu-ray 1080p, 3D, H.264");
        let web = Quality {
            source: Some(Source::WebDl),
            resolution: Some(Resolution::P1080),
            size: Some(658_200_000),
            ..Quality::default()
        };
        assert_eq!(quality(&web), "WEB-DL 1080p, 658MB");
        assert_eq!(quality(&Quality::default()), "quality unknown");
        let unknown = Quality {
            size: Some(12_000_000_000),
            ..Quality::default()
        };
        assert_eq!(quality(&unknown), "quality unknown, 12GB");
    }

    /// `ui/scripts/words.test.ts` reads the same cases, so the two writers stay in step.
    #[test]
    fn a_quality_reads_the_same_on_a_page() {
        #[derive(serde::Deserialize)]
        struct Case {
            quality: Quality,
            lead: String,
            words: String,
        }
        let cases: Vec<Case> =
            serde_json::from_str(include_str!("quality-words.cases.json")).unwrap();
        for case in cases {
            assert_eq!(quality_lead(&case.quality), case.lead);
            assert_eq!(quality(&case.quality), case.words);
        }
    }

    /// The shared cases hold every codec and audio, so both writers word each one.
    #[test]
    fn every_codec_and_audio_has_a_word() {
        #[derive(serde::Deserialize)]
        struct Case {
            quality: Quality,
        }
        let cases: Vec<Case> =
            serde_json::from_str(include_str!("quality-words.cases.json")).unwrap();
        for codec in Codec::ALL {
            assert!(
                cases.iter().any(|c| c.quality.codec == Some(*codec)),
                "{codec}"
            );
        }
        for audio in Audio::ALL {
            assert!(
                cases.iter().any(|c| c.quality.audio == Some(*audio)),
                "{audio}"
            );
        }
    }

    /// The page writes a comparison's line and cells from the same cases.
    #[test]
    fn a_comparison_reads_the_same_on_a_page() {
        #[derive(serde::Deserialize)]
        struct Case {
            comparison: Comparison,
            line: String,
            cells: std::collections::BTreeMap<String, [String; 2]>,
        }
        let cases: Vec<Case> =
            serde_json::from_str(include_str!("comparison-line.cases.json")).unwrap();
        for case in cases {
            assert_eq!(comparison_line(&case.comparison), case.line);
            assert_eq!(case.cells.len(), Fact::ALL.len());
            for (fact, [held, release]) in case.cells {
                let fact: Fact = fact.parse().unwrap();
                assert_eq!(fact_cell(fact, &case.comparison.held), held);
                assert_eq!(fact_cell(fact, &case.comparison.release), release);
            }
        }
    }

    /// A Release named `1080i` reads `1080i`, not `1080p`.
    #[test]
    fn an_interlaced_quality_writes_its_height_with_i() {
        let hdtv = Quality {
            source: Some(Source::Tv),
            resolution: Some(Resolution::P1080),
            interlaced: true,
            ..Quality::default()
        };
        assert_eq!(quality_lead(&hdtv), "TV 1080i");
        let progressive = Quality {
            interlaced: false,
            ..hdtv
        };
        assert_eq!(quality_lead(&progressive), "TV 1080p");
    }
}
