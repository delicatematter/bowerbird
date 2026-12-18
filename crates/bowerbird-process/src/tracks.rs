//! Codec names shared by the containers that borrow Video for Windows' and WAVE's codes.

use bowerbird_core::plugin::{TRACKS_KEPT, Tracks};
use bowerbird_core::{Audio, Codec};

/// The codec a Video for Windows FourCC names; case is ignored. MS MPEG-4 v3 (`DIV3`) is
/// not MPEG-4 part 2.
pub(crate) fn fourcc_codec(fourcc: &[u8]) -> Option<Codec> {
    use Codec as V;
    const CODES: [(&[u8; 4], Codec); 18] = [
        (b"XVID", V::Xvid),
        (b"DIVX", V::Divx),
        (b"DX50", V::Divx),
        (b"FMP4", V::Mpeg4Part2),
        (b"MP4V", V::Mpeg4Part2),
        (b"H264", V::H264),
        (b"X264", V::H264),
        (b"AVC1", V::H264),
        (b"HEVC", V::H265),
        (b"HVC1", V::H265),
        (b"H265", V::H265),
        (b"X265", V::H265),
        (b"WVC1", V::Vc1),
        (b"WMV3", V::Vc1),
        (b"MPG1", V::Mpeg1),
        (b"MPG2", V::Mpeg2),
        (b"AV01", V::Av1),
        (b"VP90", V::Vp9),
    ];
    CODES
        .iter()
        .find(|(code, _)| code.eq_ignore_ascii_case(fourcc))
        .map(|(_, codec)| *codec)
}

/// The codec a WAVE format tag names: AVI's `strf`, Matroska's `A_MS/ACM`.
pub(crate) fn wave_codec(tag: u16) -> Option<Audio> {
    match tag {
        0x0001 | 0x0003 => Some(Audio::Pcm),
        0x0050 => Some(Audio::Mp2),
        0x0055 => Some(Audio::Mp3),
        0x00FF | 0x1600 | 0x1610 | 0x706D => Some(Audio::Aac),
        0x2000 => Some(Audio::Ac3),
        0x2001 => Some(Audio::Dts),
        0xF1AC => Some(Audio::Flac),
        _ => None,
    }
}

/// Frames in 1000 seconds, rounded, for a frame lasting `units` of `per_second`: 23976 for
/// 1001 of 24000. `None` past what a video runs at.
pub(crate) fn frame_rate(units: u64, per_second: u64) -> Option<u32> {
    let per_1000 = u128::from(per_second).checked_mul(1000)?;
    let units = u128::from(units);
    let rate = per_1000.checked_add(units / 2)?.checked_div(units)?;
    u32::try_from(rate)
        .ok()
        .filter(|&rate| (1..=1_000_000).contains(&rate))
}

/// Adds `track` unless [`TRACKS_KEPT`] are kept already.
pub(crate) fn keep<T>(tracks: &mut Vec<T>, track: T) {
    if tracks.len() < TRACKS_KEPT {
        tracks.push(track);
    }
}

/// Each track's kinds its name states where its container's flag does not: the whole word
/// `Forced`, `SDH` or `hearing impaired`, `Commentary`, in any case.
pub(crate) fn kinds_from_names(tracks: &mut Tracks) {
    for track in &mut tracks.audio {
        let words = words(track.name.as_deref());
        set_if_named(&mut track.commentary, &words, &["commentary"]);
    }
    for track in &mut tracks.subtitles {
        let words = words(track.name.as_deref());
        set_if_named(&mut track.forced, &words, &["forced"]);
        set_if_named(&mut track.hearing_impaired, &words, &["sdh"]);
        set_if_named(
            &mut track.hearing_impaired,
            &words,
            &["hearing", "impaired"],
        );
        set_if_named(&mut track.commentary, &words, &["commentary"]);
    }
}

fn words(name: Option<&str>) -> Vec<String> {
    name.unwrap_or_default()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(str::to_lowercase)
        .collect()
}

fn set_if_named(flag: &mut Option<bool>, words: &[String], named: &[&str]) {
    if words.windows(named.len()).any(|run| run == named) {
        *flag = Some(true);
    }
}
