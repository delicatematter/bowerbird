//! Codec names shared by the containers that borrow Video for Windows' and WAVE's codes.

use std::collections::HashMap;
use std::sync::LazyLock;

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

/// The whole-word runs that state each kind in a track's name, lowercase. The UI reads the same
/// file to drop a name its kinds already say (`KIND_WORDS` in `ui/src/words.ts`).
#[allow(
    clippy::expect_used,
    reason = "the file is compiled in; the tests read it, so a broken one fails the build's tests"
)]
static KIND_WORDS: LazyLock<HashMap<String, Vec<Vec<String>>>> = LazyLock::new(|| {
    serde_json::from_str(include_str!("track_kind_words.json"))
        .expect("track_kind_words.json is a map of kind to word runs")
});

fn runs(kind: &str) -> &'static [Vec<String>] {
    KIND_WORDS.get(kind).map_or(&[], Vec::as_slice)
}

/// Each track's kinds its name states where its container's flag does not: the whole words
/// of [`KIND_WORDS`], such as `Forced`, `SDH` or `hearing impaired`, in any case.
pub(crate) fn kinds_from_names(tracks: &mut Tracks) {
    for track in &mut tracks.audio {
        let words = words(track.name.as_deref());
        set_if_named(&mut track.commentary, &words, runs("commentary"));
    }
    for track in &mut tracks.subtitles {
        let words = words(track.name.as_deref());
        set_if_named(&mut track.forced, &words, runs("forced"));
        set_if_named(
            &mut track.hearing_impaired,
            &words,
            runs("hearing_impaired"),
        );
        set_if_named(&mut track.commentary, &words, runs("commentary"));
    }
}

fn words(name: Option<&str>) -> Vec<String> {
    name.unwrap_or_default()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(str::to_lowercase)
        .collect()
}

fn set_if_named(flag: &mut Option<bool>, words: &[String], named: &[Vec<String>]) {
    if named
        .iter()
        .any(|run| words.windows(run.len()).any(|at| at == run.as_slice()))
    {
        *flag = Some(true);
    }
}

#[cfg(test)]
mod tests {
    use bowerbird_core::plugin::SubtitleTrack;

    use super::*;

    /// #2633: every run in the shared file sets its kind from a track name in any case, so the
    /// UI reading the same file drops exactly the names the reader turned into kinds.
    #[test]
    fn every_kind_word_in_the_shared_file_sets_its_kind() {
        for (kind, phrases) in KIND_WORDS.iter() {
            assert!(!phrases.is_empty(), "{kind} has words");
            for phrase in phrases {
                let mut tracks = Tracks {
                    subtitles: vec![SubtitleTrack {
                        name: Some(format!("English {}", phrase.join(" ").to_uppercase())),
                        ..SubtitleTrack::default()
                    }],
                    ..Tracks::default()
                };
                kinds_from_names(&mut tracks);
                let track = &tracks.subtitles[0];
                let set = match kind.as_str() {
                    "forced" => track.forced,
                    "hearing_impaired" => track.hearing_impaired,
                    "commentary" => track.commentary,
                    other => panic!("an unknown kind {other}"),
                };
                assert_eq!(set, Some(true), "{kind}: {phrase:?}");
            }
        }
        assert_eq!(KIND_WORDS.len(), 3);
    }
}
