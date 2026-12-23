//! Quality and revision.

use std::sync::LazyLock;

use bowerbird_core::{Audio, Codec, Hdr, HdrFrom, Modifier, Quality, Resolution, Revision, Source};
use regex::Regex;

use crate::parser::group::Blanked;
use crate::parser::name::regex;

/// A source tag as written; several map to one `Source` with different defaults.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tag {
    BluRay,
    BluRayRip,
    WebDl,
    WebRip,
    Hdtv,
    /// `HD TV` spelled apart: HD, so 720p when no resolution is given.
    HdTvSpaced,
    SdTv,
    DvdR,
    Dvd,
    Regional,
    Screener,
    Telesync,
    Telecine,
    Cam,
    Workprint,
}

/// Whole words in any case. A space stands for what names put there: a dot, a dash, a space or
/// nothing.
fn words(pattern: &str) -> Regex {
    regex(&format!(r"(?i)\b(?:{})\b", pattern.replace(' ', "[-. ]?")))
}

/// The sizes, in GB, that Blu-ray discs are pressed in. A name gives one for a whole disc.
const PRESSED_GB: &str = "(?:25|50|66|100)";

static TAGS: LazyLock<Vec<(Regex, Tag)>> = LazyLock::new(|| {
    let blu_ray = format!(
        r"m?blu ray(?:\d{{3,4}}p)?|hd dvd|bd(?:\d{{3,4}}p|(?:re)?mux|iso| {PRESSED_GB})?|uhd(?:2?bd|remux)|br disk"
    );
    vec![
        (words("(?:hd-?)?cam(?:rip)?|(?:hq|new)cam"), Tag::Cam),
        (words("(?:hd)?ts(?:rip)?|hd-ts"), Tag::Telesync),
        // `PDVD` is a pre-DVD: a cinema recording sold on a disc.
        (words("telesynch?|pdvd"), Tag::Telesync),
        (words("(?:hd-?)?tc|telecine"), Tag::Telecine),
        (words("wp|workprint"), Tag::Workprint),
        (words("(?:dvd)?scr(?:eener)?"), Tag::Screener),
        // A DVD region: `R5` is the early Russian disc.
        (words("r[0-9]|regional"), Tag::Regional),
        (words("tvrip|[ps]dtv|sd tv|dsr"), Tag::SdTv),
        (regex(r"(?i)\bws[-. ]dsr\b"), Tag::SdTv),
        (words("hdtv"), Tag::Hdtv),
        (regex(r"(?i)\bhd[-. ]tv\b"), Tag::HdTvSpaced),
        (words("dvd(?:rip)?|xvidvd"), Tag::Dvd),
        // A blank disc or its layers, a count before it (`2xDVD9`), `M` for a music DVD.
        (words(r"\d?x?m?dvd-?[r59]"), Tag::DvdR),
        // Italian names say `Mux` for a file put together from a web or disc source.
        (words("web rip|webmux"), Tag::WebRip),
        (words("web dl(?:mux)?|webhd"), Tag::WebDl),
        // German names join the service and the picture: `NetflixUHD`, `AmazonSD`.
        (
            words("(?:amazon|disney|hbomax|itunes|maxdome|netflix)hd|amazonsd|netflixuhd"),
            Tag::WebDl,
        ),
        // `BDLight` is the French small encode.
        (
            words("bd rip|bdlight|brrip|hd dvdrip|uhdbdrip"),
            Tag::BluRayRip,
        ),
        // `mBluRay` is a small encode, `UHD2BD` a 1080p one of a 4K disc. Libraries another
        // program named hold `BR-DISK`.
        (words(&blu_ray), Tag::BluRay),
    ]
});

/// A bare `WEB` is too common a word to trust everywhere; see `bare_web`.
static BARE_WEB: LazyLock<Regex> = LazyLock::new(|| regex(r"(?i)\bweb\b"));
static AFTER_WEB: LazyLock<Regex> =
    LazyLock::new(|| regex(r"(?i)^[-. ](?:\d{3,4}[pi]|[xh][-. ]?26[456]|avc|hevc|dd(?:pa?)?\d)"));
static BEFORE_WEB: LazyLock<Regex> = LazyLock::new(|| regex(r"(?i)\d{3,4}[pi][-. ]$"));

static HEIGHT: LazyLock<Regex> = LazyLock::new(|| {
    regex(r"(?i)(?:^|[^0-9])(360|480|540|576|720|960|1080|1440|2160)([pi])(?:[^a-z0-9]|$)|\bfhd\b")
});
static DIMENSIONS: LazyLock<Regex> =
    LazyLock::new(|| regex(r"(?i)\b(640|848|1280|1920|3840|4096)x\d{3,4}\b"));
static UHD_HINT: LazyLock<Regex> = LazyLock::new(|| regex(r"(?i)\b(?:4k|uhd)\b"));

static REMUX: LazyLock<Regex> = LazyLock::new(|| regex(r"(?i)(?:\b|bd|uhd)remux"));
static RAW_HD: LazyLock<Regex> = LazyLock::new(|| regex(r"(?i)\braw[-. ]?hd\b"));
static MPEG2: LazyLock<Regex> = LazyLock::new(|| regex(r"(?i)\bmpeg[-. ]?2\b"));

static DISC_MEDIUM: LazyLock<Regex> = LazyLock::new(|| words("bd|blu ray|hd dvd"));
/// Joined to other letters too, as in `mBluRay`. Without `BD`: anime names say `BD` and
/// `Complete` for every episode, not for a disc.
static SOLD_AS: LazyLock<Regex> = LazyLock::new(|| regex(r"(?i)(?:blu[-. ]?ray|hd[-. ]?dvd)"));
static BLU_RAY: LazyLock<Regex> = LazyLock::new(|| regex(r"(?i)blu-?ray"));
static DVD: LazyLock<Regex> = LazyLock::new(|| words("dvd"));
static ENDS_IN_HD: LazyLock<Regex> = LazyLock::new(|| regex(r"(?i)hd[-. ]$"));

/// Video as a disc stores it. An encode names its encoder or its standard: `x264`, `H.264`.
static DISC_VIDEO: LazyLock<Regex> = LazyLock::new(|| words("mpeg 2|vc 1|avc|mvc|hevc"));
static DISC_FILES: LazyLock<Regex> = LazyLock::new(|| words("iso|bdmv"));
static WHOLE: LazyLock<Regex> = LazyLock::new(|| words("complete|dis[ck]"));
/// The medium and that it is whole, in one tag.
static WHOLE_DISC: LazyLock<Regex> = LazyLock::new(|| {
    words(&format!(
        "full blu ray|3d bd|br disk|(?:uhd|bd) (?:iso|{PRESSED_GB})"
    ))
});
/// An encoder, a file format, a height or a remux: none is a whole disc.
static NOT_WHOLE: LazyLock<Regex> =
    LazyLock::new(|| words("[hx] 26[456]|(?:bd)?remux|720p|bdrip|d3g|mkv|wmv|xvid|divx|av1"));
static HEVC: LazyLock<Regex> = LazyLock::new(|| words("hevc"));
static P1080: LazyLock<Regex> = LazyLock::new(|| regex(r"(?i)1080p"));

static GERMAN: LazyLock<Regex> = LazyLock::new(|| regex(r"(?i)german"));
/// `DL` is two audio languages, `ML` more.
static MORE_AUDIO: LazyLock<Regex> = LazyLock::new(|| words("dl|ml"));
static FOUR_DIGITS: LazyLock<Regex> = LazyLock::new(|| regex(r"\d{4}"));

/// Full 3D (`3D`, `BD3D`, the disc's `MVC` codec) and the half or full side-by-side and
/// over-under (top-and-bottom) forms.
static THREE_D: LazyLock<Regex> = LazyLock::new(|| {
    regex(r"(?i)\b(?:(?:bd)?3d|mvc|(?:half|full)[-. ]?(?:sbs|ou|tab))\b|\b[HF]-?(?:SBS|OU|TAB)\b")
});
/// A bare `SBS` or `OU` counts only in capitals and only for a film: `Fou` is a title word,
/// and `SBS` is also a TV network.
static THREE_D_BARE: LazyLock<Regex> = LazyLock::new(|| regex(r"\b(?:SBS|OU)\b"));
/// `UPSCALED`, `UPSCALE`, `AI.Upscaled` and `AI-Enhanced`. A bare `Enhanced` names an edition.
static UPSCALED: LazyLock<Regex> =
    LazyLock::new(|| regex(r"(?i)\bupscaled?\b|\bai[-. ]enhanced\b"));
/// A bare `Ai` or `AI`, as KC names an upscale: `BluRay 2160p Ai MULTi` (#2935).
static BARE_AI: LazyLock<Regex> = LazyLock::new(|| regex(r"\b(?:Ai|AI)\b"));

/// `v2` right after a number, as fansubs mark an episode, or alone in a bracket.
static EPISODE_VERSION: LazyLock<Regex> = LazyLock::new(|| regex(r"(?i)\d[-. ]?v(\d)[-. ]"));
static BRACKET_VERSION: LazyLock<Regex> = LazyLock::new(|| regex(r"(?i)\[v(\d)\]"));
static PROPER: LazyLock<Regex> = LazyLock::new(|| regex(r"(?i)\bproper\b"));
/// A repack, with its count when it is not the first: `REPACK2`.
static REPACK: LazyLock<Regex> = LazyLock::new(|| words(r"(?:repack|rerip)(\d)?"));

static CODECS: LazyLock<Vec<(Regex, Codec)>> = LazyLock::new(|| {
    [
        (r"(?i)\b(?:[xh][-. ]?264|avc)\b", Codec::H264),
        (r"(?i)\b(?:[xh][-. ]?265|hevc)\b", Codec::H265),
        (r"(?i)\b(?:[xh][-. ]?266|vvc)\b", Codec::H266),
        (r"(?i)\bav1\b", Codec::Av1),
        (r"(?i)\bx-?vid(?:hd)?\b", Codec::Xvid),
        (r"(?i)\bdivx\b", Codec::Divx),
        (r"(?i)\bmpeg[-. ]?2\b", Codec::Mpeg2),
        (r"(?i)\bvc[-. ]?1\b", Codec::Vc1),
    ]
    .into_iter()
    .map(|(pattern, codec)| (regex(pattern), codec))
    .collect()
});

static DOLBY_VISION: LazyLock<Regex> =
    LazyLock::new(|| regex(r"(?i)\b(?:dv|dovi|dolby[-. ]?vision)\b"));

/// HDR10+ wins wherever the name states it: a name stating HDR10 and HDR10+ holds HDR10+
/// (BEHAVIORS 2.1, #2886).
static HDR10_PLUS: LazyLock<Regex> = LazyLock::new(|| regex(r"(?i)\bhdr10(?:\+|[-. ]?plus|p\b)"));

/// The other HDR bases; the first named wins.
static HDR_BASES: LazyLock<Vec<(Regex, Hdr)>> = LazyLock::new(|| {
    [
        (r"(?i)\bhdr(?:10)?\b", Hdr::Hdr10),
        (r"(?i)\bhlg\b", Hdr::Hlg),
    ]
    .into_iter()
    .map(|(pattern, hdr)| (regex(pattern), hdr))
    .collect()
});

static AUDIOS: LazyLock<Vec<(Regex, Audio)>> = LazyLock::new(|| {
    [
        (r"(?i)\btrue[-. ]?hd\b", Audio::TrueHd),
        (r"(?i)\bdts[-. ]?x\b", Audio::DtsX),
        (r"(?i)\bdts[-. ]?(?:hd(?:[-. ]?ma)?|ma)\b", Audio::DtsHd),
        (r"(?i)\bdts\b", Audio::Dts),
        // `DDPA` is E-AC-3 with Atmos; Atmos is not told apart.
        (r"(?i)\b(?:e-?ac-?3|ddpa?(?:\d|\b)|dd\+)", Audio::Eac3),
        (r"(?i)\b(?:ac-?3|dd(?:\d|\b))", Audio::Ac3),
        (r"(?i)\baac(?:\d|\b)", Audio::Aac),
        (r"(?i)\bflac(?:\d|\b)", Audio::Flac),
        (r"(?i)\bopus\b", Audio::Opus),
        (r"(?i)\bmp3\b", Audio::Mp3),
    ]
    .into_iter()
    .map(|(pattern, audio)| (regex(pattern), audio))
    .collect()
});

static SDR: LazyLock<Regex> = LazyLock::new(|| regex(r"(?i)\bsdr\b"));

pub(crate) fn quality(name: &Blanked) -> Quality {
    let name = name.as_str();
    let quality = Quality {
        codec: codec(name),
        audio: first(&AUDIOS, name),
        ..picture(name)
    };
    let (hdr, hdr_from) = hdr(name, &quality);
    Quality {
        hdr,
        hdr_from,
        ..quality
    }
}

/// What the name states wins. A 2160p disc Release silent on HDR holds HDR10, the format's
/// base (BEHAVIORS 2.1, #2562).
fn hdr(name: &str, picture: &Quality) -> (Option<Hdr>, Option<HdrFrom>) {
    if let Some(stated) = Hdr::of(DOLBY_VISION.is_match(name), hdr_base(name)) {
        return (Some(stated), Some(HdrFrom::Name));
    }
    let disc =
        picture.source == Some(Source::BluRay) && picture.resolution == Some(Resolution::P2160);
    if disc && !SDR.is_match(name) {
        return (Some(Hdr::Hdr10), Some(HdrFrom::Source));
    }
    (None, None)
}

fn hdr_base(name: &str) -> Option<Hdr> {
    if HDR10_PLUS.is_match(name) {
        return Some(Hdr::Hdr10Plus);
    }
    first(&HDR_BASES, name)
}

/// The match starting first; of two starting together the longer, so `DD+` is not `DD`.
fn first<T: Copy>(patterns: &[(Regex, T)], name: &str) -> Option<T> {
    patterns
        .iter()
        .filter_map(|(pattern, value)| pattern.find(name).map(|m| (m.start(), m.len(), *value)))
        .min_by_key(|(start, len, _)| (*start, std::cmp::Reverse(*len)))
        .map(|(_, _, value)| value)
}

/// Source, resolution, modifier and interlacing.
fn picture(name: &str) -> Quality {
    let name = name.replace('_', " ");
    let name = name.trim();
    let (resolution, interlaced) = resolution(name);
    let mut quality = source(name, resolution);
    // A source that overrides the height (RAW-HD, an XviD Blu-ray) drops its `i` too.
    quality.interlaced = interlaced && quality.resolution == resolution;
    quality
}

/// Source and modifier, and the resolution where the source implies one.
fn source(name: &str, resolution: Option<Resolution>) -> Quality {
    let kept = kept_from_disc(name);
    let remux = kept == Some(Modifier::Remux) || REMUX.is_match(name);
    let disc = kept == Some(Modifier::Disc);
    let quality = |source, resolution, modifier| Quality {
        source: Some(source),
        resolution,
        modifier,
        ..Quality::default()
    };

    if RAW_HD.is_match(name) && !disc {
        return quality(Source::Tv, Some(Resolution::P1080), Some(Modifier::Raw));
    }

    let Some(tag) = last_tag(name) else {
        return match (resolution, remux) {
            (Some(Resolution::P2160 | Resolution::P1080), true) => {
                quality(Source::BluRay, resolution, Some(Modifier::Remux))
            }
            (Some(_), true) => quality(Source::BluRay, resolution, None),
            _ => Quality {
                resolution,
                ..Quality::default()
            },
        };
    };

    let lower = name.to_ascii_lowercase();
    match tag {
        Tag::BluRay if disc => quality(Source::BluRay, resolution, Some(Modifier::Disc)),
        Tag::BluRay => {
            let sd = codec(name).is_some_and(|c| matches!(c, Codec::Xvid | Codec::Divx));
            match resolution {
                _ if sd => quality(Source::BluRay, Some(Resolution::P480), None),
                Some(Resolution::P2160 | Resolution::P1080) if remux => {
                    quality(Source::BluRay, resolution, Some(Modifier::Remux))
                }
                Some(r) => quality(Source::BluRay, Some(r), None),
                None if remux => quality(
                    Source::BluRay,
                    Some(Resolution::P1080),
                    Some(Modifier::Remux),
                ),
                None => quality(Source::BluRay, Some(Resolution::P720), None),
            }
        }
        Tag::BluRayRip => quality(Source::BluRay, resolution.or(Some(Resolution::P480)), None),
        Tag::WebDl => {
            let anime_bracket =
                lower.contains("[webdl]") || lower.contains("[web]") || lower.contains("(web");
            let default = if anime_bracket {
                Resolution::P720
            } else {
                Resolution::P480
            };
            quality(Source::WebDl, resolution.or(Some(default)), None)
        }
        Tag::WebRip => quality(Source::WebRip, resolution.or(Some(Resolution::P480)), None),
        Tag::Hdtv if MPEG2.is_match(name) => {
            quality(Source::Tv, Some(Resolution::P1080), Some(Modifier::Raw))
        }
        Tag::Hdtv => {
            let default = if lower.contains("[hdtv]") {
                Resolution::P720
            } else {
                Resolution::P480
            };
            quality(Source::Tv, resolution.or(Some(default)), None)
        }
        Tag::HdTvSpaced => quality(Source::Tv, resolution.or(Some(Resolution::P720)), None),
        Tag::SdTv => {
            let hr = lower.contains("hr.ws") || lower.contains("hr ws") || lower.contains("hr-ws");
            let default = if hr {
                Resolution::P720
            } else {
                Resolution::P480
            };
            quality(Source::Tv, resolution.or(Some(default)), None)
        }
        Tag::DvdR => quality(Source::Dvd, Some(Resolution::P480), Some(Modifier::Disc)),
        Tag::Dvd => quality(Source::Dvd, Some(Resolution::P480), None),
        Tag::Regional => quality(
            Source::Dvd,
            Some(Resolution::P480),
            Some(Modifier::Regional),
        ),
        Tag::Screener => quality(
            Source::Dvd,
            Some(Resolution::P480),
            Some(Modifier::Screener),
        ),
        Tag::Telesync => quality(Source::Telesync, resolution, None),
        Tag::Telecine => quality(Source::Telecine, resolution, None),
        Tag::Cam => quality(Source::Cam, resolution, None),
        Tag::Workprint => quality(Source::Workprint, resolution, None),
    }
}

/// `text` starts with a source tag: `BluRay`, `WEB-DL`, `HD-TV`, `Remux`.
pub(crate) fn names_source(text: &str) -> bool {
    let at_start = |pattern: &Regex| pattern.find(text).is_some_and(|m| m.start() == 0);
    TAGS.iter().any(|(pattern, _)| at_start(pattern)) || at_start(&REMUX)
}

/// The tag ending last wins: titles come first and can hold tag-like words.
fn last_tag(name: &str) -> Option<Tag> {
    let mut best: Option<(usize, usize, Tag)> = None;
    for (pattern, tag) in TAGS.iter() {
        for m in pattern.find_iter(name) {
            let candidate = (m.end(), m.len(), *tag);
            if best.is_none_or(|(end, len, _)| (m.end(), m.len()) > (end, len)) {
                best = Some(candidate);
            }
        }
    }
    for m in BARE_WEB.find_iter(name) {
        if bare_web(name, m.start(), m.end()) && best.is_none_or(|(end, _, _)| m.end() > end) {
            best = Some((m.end(), m.len(), Tag::WebDl));
        }
    }
    best.map(|(_, _, tag)| tag)
}

/// Trusts a bare `WEB` when it is capitalized as a tag, bracketed, or next to a resolution or codec.
fn bare_web(name: &str, start: usize, end: usize) -> bool {
    &name[start..end] == "WEB"
        || name[..start].ends_with(['[', '('])
        || AFTER_WEB.is_match(&name[end..])
        || BEFORE_WEB.is_match(&name[..start])
}

/// The resolution, and whether the height that gave it is interlaced (`1080i`).
fn resolution(name: &str) -> (Option<Resolution>, bool) {
    let height = HEIGHT.captures(name).map(|c| {
        let at = c.get(0).map_or(0, |m| m.start());
        let resolution = match c.get(1).map(|m| m.as_str()) {
            Some("360" | "480" | "540") => Resolution::P480,
            Some("576") => Resolution::P576,
            Some("720" | "960") => Resolution::P720,
            Some("2160") => Resolution::P2160,
            _ => Resolution::P1080,
        };
        let interlaced = c
            .get(2)
            .is_some_and(|m| m.as_str().eq_ignore_ascii_case("i"));
        (at, resolution, interlaced)
    });
    let dimensions = DIMENSIONS.captures(name).map(|c| {
        let at = c.get(0).map_or(0, |m| m.start());
        let resolution = match c.get(1).map(|m| m.as_str()) {
            Some("640" | "848") => Resolution::P480,
            Some("1280") => Resolution::P720,
            Some("1920") => Resolution::P1080,
            _ => Resolution::P2160,
        };
        (at, resolution, false)
    });
    let first = match (height, dimensions) {
        (Some(h), Some(d)) => Some(if d.0 < h.0 { d } else { h }),
        (h, d) => h.or(d),
    };
    match first {
        Some((_, resolution, interlaced)) => (Some(resolution), interlaced),
        None => (UHD_HINT.is_match(name).then_some(Resolution::P2160), false),
    }
}

/// What a name without the word Remux says it kept of the disc: all of it, its video, or nothing.
///
/// A whole disc names its medium and says it is whole, by a word or by the video format a disc
/// stores, and nothing in the name says encode or remux.
fn kept_from_disc(name: &str) -> Option<Modifier> {
    if let Some(german) = GERMAN.find(name) {
        // German groups name a remux by the disc's video format, so there it marks no whole
        // disc: `Film.1999.German.1080p.BluRay.AVC`. Nor does any name with `DL` or `ML`.
        let (before, tags) = (&name[..german.start()], &name[german.end()..]);
        let remux =
            FOUR_DIGITS.is_match(before) && DISC_VIDEO.is_match(tags) && !is_hevc_encode(name);
        if remux && BLU_RAY.is_match(name) {
            return Some(Modifier::Remux);
        }
        if remux || MORE_AUDIO.is_match(tags) {
            return None;
        }
    }
    (says_whole(name) && !says_not_whole(name)).then_some(Modifier::Disc)
}

fn says_whole(name: &str) -> bool {
    WHOLE_DISC.is_match(name)
        || (SOLD_AS.is_match(name) && WHOLE.is_match(name))
        || (DISC_MEDIUM.is_match(name) && (DISC_VIDEO.is_match(name) || DISC_FILES.is_match(name)))
}

fn says_not_whole(name: &str) -> bool {
    NOT_WHOLE.is_match(name)
        || is_hevc_encode(name)
        || (DVD.find_iter(name)).any(|dvd| !ENDS_IN_HD.is_match(&name[..dvd.start()]))
}

/// HEVC came with the 2160p disc: at 1080p it is an encode.
fn is_hevc_encode(name: &str) -> bool {
    HEVC.is_match(name) && P1080.is_match(name)
}

pub(crate) fn revision(name: &Blanked) -> Revision {
    let name = name.as_str();
    let digit = |pattern: &Regex| pattern.captures_iter(name).find_map(|c| c.get(1));
    // The version stated first wins.
    let stated: Option<u8> = [&*EPISODE_VERSION, &*BRACKET_VERSION, &*REPACK]
        .into_iter()
        .filter_map(digit)
        .min_by_key(regex::Match::start)
        .and_then(|digit| digit.as_str().parse().ok());
    let repack = REPACK.is_match(name);
    let version = if repack || PROPER.is_match(name) {
        stated.map_or(2, |v| v.saturating_add(1))
    } else {
        stated.unwrap_or(1)
    };
    Revision { version, repack }
}

/// Reads only the tags, so a 2D `Piranha.3D.2010` is not 3D.
pub(crate) fn three_d(tags: &Blanked, film: bool) -> bool {
    let name = tags.as_str().replace('_', " ");
    THREE_D.is_match(&name) || (film && THREE_D_BARE.is_match(&name))
}

/// Reads only the tags, so a title holding the word is not upscaled. An upscale reads no
/// HDR from its source alone: only its name's (BEHAVIORS 2.1, #2935).
pub(crate) fn mark_upscaled(quality: &mut Quality, tags: &Blanked) {
    let tags = tags.as_str().replace('_', " ");
    quality.upscaled = UPSCALED.is_match(&tags) || bare_ai(&tags);
    if quality.upscaled && quality.hdr_from == Some(HdrFrom::Source) {
        quality.hdr = None;
        quality.hdr_from = None;
    }
}

/// A bare `Ai` counts after the resolution or just before it, where no title word stands.
fn bare_ai(tags: &str) -> bool {
    let Some(height) = HEIGHT.captures(tags).and_then(|c| c.get(1).or(c.get(0))) else {
        return false;
    };
    BARE_AI.find_iter(tags).any(|ai| {
        ai.start() > height.start()
            || tags[ai.end()..height.start()]
                .chars()
                .all(|c| matches!(c, '.' | ' ' | '-'))
    })
}

fn codec(name: &str) -> Option<Codec> {
    first(&CODECS, name)
}

#[cfg(test)]
mod tests {
    use bowerbird_core::plugin::Parser;

    use super::*;
    use crate::parser::{FilmParser, ShowParser};

    #[test]
    fn codecs() {
        let cases = [
            ("Movie.2019.1080p.BluRay.x264-GRP", Some(Codec::H264)),
            (
                "Movie.2019.2160p.WEB-DL.DDP5.1.H.265-GRP",
                Some(Codec::H265),
            ),
            ("Movie.2019.2160p.UHD.BluRay.HEVC-GRP", Some(Codec::H265)),
            ("Movie.2026.1080p.WEB.H266-GRP", Some(Codec::H266)),
            ("Movie.2019.1080p.WEB-DL.AV1-GRP", Some(Codec::Av1)),
            ("Movie.2003.DVDRip.XviD-GRP", Some(Codec::Xvid)),
            ("Movie.2006.1080p.HD-DVD.Remux.VC-1.DTS", Some(Codec::Vc1)),
            (
                "Paper.Lanterns.2014.1080i.HDTV.MPEG2.DD5.1-GRP",
                Some(Codec::Mpeg2),
            ),
            ("Movie.2019.1080p.BluRay", None),
        ];
        for (name, expected) in cases {
            assert_eq!(codec(name), expected, "{name}");
        }
    }

    #[test]
    fn three_d_in_every_common_spelling() {
        let cases = [
            ("Paper.Lanterns.2021.3D.1080p.BluRay.x264-GRP", true),
            (
                "Paper.Lanterns.2021.1080p.3D.BluRay.Half-SBS.x264-GRP",
                true,
            ),
            ("Paper.Lanterns.2021.1080p.BluRay.HSBS.x264-GRP", true),
            ("Paper.Lanterns.2021.1080p.BluRay.H-SBS.x264-GRP", true),
            ("Paper Lanterns 2021 1080p BluRay Half SBS x264-GRP", true),
            ("Paper.Lanterns.2021.1080p.BluRay.Full-SBS.x264-GRP", true),
            ("Paper.Lanterns.2021.1080p.BluRay.SBS.x264-GRP", true),
            ("Paper.Lanterns.2021.1080p.BluRay.Half-OU.x264-GRP", true),
            ("Paper.Lanterns.2021.1080p.BluRay.HOU.x264-GRP", true),
            ("Paper.Lanterns.2021.1080p.BluRay.OU.x264-GRP", true),
            ("Paper.Lanterns.2021.1080p.BluRay.Half-TAB.x264-GRP", true),
            ("Paper_Lanterns_2021_1080p_3D_BluRay_x264-GRP", true),
            (
                "Paper.Lanterns.2021.3D.BD.1080p.AVC.DTS-HD.MA.5.1-GRP",
                true,
            ),
            ("Paper.Lanterns.2021.1080p.BD3D.x264-GRP", true),
            (
                "Paper.Lanterns.2021.1080p.Blu-ray.MVC.DTS-HD.MA.5.1-GRP",
                true,
            ),
            ("Paper.Lanterns.2021.1080p.BluRay.x264-GRP", false),
            ("The.Sbs.Hour.2021.1080p.WEB-DL.H.264-GRP", false),
            ("Ou.Est.Le.Phare.2021.1080p.WEB-DL.H.264-GRP", false),
            ("3Days.Of.Rain.2021.1080p.WEB-DL.H.264-GRP", false),
            (
                "Paper.Lanterns.2021.1080p.BluRay.AC3D.German.x264-GRP",
                false,
            ),
            ("Paper.Lanterns.2021.1080p.WEB-DL.EAC3D.H.264-GRP", false),
            ("Pierrot.le.Fou.1965.1080p.BluRay.x264-GRP", false),
            ("Les.Hou.Freres.2021.1080p.WEB-DL.H.264-GRP", false),
            ("Piranha.3D.2010.1080p.BluRay.x264-GRP", false),
            ("Piranha.3D.2010.1080p.BluRay.Half-SBS.x264-GRP", true),
        ];
        for (name, expected) in cases {
            assert_eq!(FilmParser.parse(name).quality.three_d, expected, "{name}");
        }
        let shows = [
            ("SBS.Inkigayo.E1100.1080p.WEB-DL.H.264-GRP", false),
            ("Paper.Lanterns.S01E01.1080p.SBS.WEB-DL.H.264-GRP", false),
            ("Paper.Lanterns.S01E01.1080p.BluRay.3D.HSBS.x264-GRP", true),
        ];
        for (name, expected) in shows {
            assert_eq!(ShowParser.parse(name).quality.three_d, expected, "{name}");
        }
    }

    #[test]
    fn a_whole_disc_needs_its_medium_and_no_sign_of_another() {
        for (name, source, modifier) in [
            (
                "Film.2021.COMPLETE.1080p.mBluRay-GRP",
                Source::BluRay,
                Some(Modifier::Disc),
            ),
            ("[GRP] Show [BD 1080p][Complete]", Source::BluRay, None),
            ("Film.2021.HD-DVD.DVD.VC-1-GRP", Source::Dvd, None),
        ] {
            let quality = FilmParser.parse(name).quality;
            assert_eq!(
                (quality.source, quality.modifier),
                (Some(source), modifier),
                "{name}"
            );
        }
    }

    #[test]
    fn a_v_and_a_digit_are_a_version_only_after_a_number_or_alone_in_a_bracket() {
        for (name, version) in [
            ("[GRP] Show - 12v3 [1080p]", 3),
            ("[GRP] Show - 12 [v3] [1080p]", 3),
            ("[GRP] Show - 12v10 [1080p]", 1),
            ("Show.S01E01.1080p.WEB-DL.OV2.H.264-GRP", 1),
        ] {
            assert_eq!(ShowParser.parse(name).revision.version, version, "{name}");
        }
    }

    /// #2650: the spellings real names use, read after the title and never from the group.
    #[test]
    fn upscaled_in_the_spellings_names_use_and_never_from_the_title() {
        let films = [
            (
                "Hot Tub Time Machine 2010 EXTENDED 2160p UPSCALED BluRay DV HDR10 x265 DTS-HD MA 5 1-RANSOM",
                true,
            ),
            ("Paper.Lanterns.2021.2160p.Upscaled.BluRay.x265-GRP", true),
            ("Paper.Lanterns.2021.2160p.UPSCALE.SDR.x265-GRP", true),
            ("Paper.Lanterns.2021.2160p.AI.Upscale.x265-GRP", true),
            ("Paper_Lanterns_2021_2160p_AI-Upscaled_x265-GRP", true),
            ("Paper.Lanterns.2021.2160p.AI-Enhanced.x265-GRP", true),
            ("Paper.Lanterns.2021.ENHANCED.2160p.WEB-DL.x265-GRP", false),
            ("Paper.Lanterns.2021.2160p.BluRay.x265-GRP", false),
            ("The.Upscale.Life.2021.1080p.WEB-DL.H.264-GRP", false),
            ("Upscaled.2021.1080p.WEB-DL.H.264-GRP", false),
            ("Paper.Lanterns.2021.1080p.WEB-DL.H.264-UPSCALED", false),
        ];
        for (name, expected) in films {
            assert_eq!(FilmParser.parse(name).quality.upscaled, expected, "{name}");
        }
        let shows = [
            (
                "Lantern the Harbor Keeper 1993 S04 1080p DVD UPSCALED DD 2 0 x265-GRP",
                true,
            ),
            ("Upscale.Living.S01E01.1080p.WEB-DL.H.264-GRP", false),
        ];
        for (name, expected) in shows {
            assert_eq!(ShowParser.parse(name).quality.upscaled, expected, "{name}");
        }
    }

    /// #2935: KC marks an upscale with a bare `Ai` after the resolution.
    #[test]
    fn american_history_x_and_armageddon_by_kc_read_as_upscaled_from_a_bare_ai() {
        for name in [
            "American History X 1998 UNCUT BluRay 2160p Ai MULTi DTS-HD MA 7 1 DD H265-KC",
            "Armageddon 1998 BluRay 2160p PROPER Ai DTS-HD MA TrueHD 5 1 H265-KC",
            "Paper.Lanterns.2021.AI.2160p.WEB-DL.x265-GRP",
            "Paper.Lanterns.2021.2160p.AI.Upscale.x265-GRP",
        ] {
            assert!(FilmParser.parse(name).quality.upscaled, "{name}");
        }
        let show = "Cinder.Coast.S01E02.AI.Rising.1080p.WEB-DL.H.264-GRP";
        assert!(!ShowParser.parse(show).quality.upscaled, "{show}");
    }

    /// #2935: a Title's own words are never the tag.
    #[test]
    fn a_i_artificial_intelligence_and_ai_love_you_are_not_upscaled() {
        for name in [
            "A.I. Artificial Intelligence 2001 2160p UHD BluRay REMUX",
            "AI Love You 2022 1080p WEB-DL",
            "Paper.Lanterns.2021.2160p.BluRay.x265-AI",
        ] {
            assert!(!FilmParser.parse(name).quality.upscaled, "{name}");
        }
    }

    #[test]
    fn hdr_and_audio() {
        let cases = [
            (
                "Movie.2019.2160p.UHD.BluRay.REMUX.DV.HDR.HEVC.TrueHD.7.1.Atmos-GRP",
                Some(Hdr::DolbyVisionHdr10),
                Some(Audio::TrueHd),
            ),
            (
                "Movie.2019.2160p.WEB-DL.DDP5.1.HDR10+.H.265-GRP",
                Some(Hdr::Hdr10Plus),
                Some(Audio::Eac3),
            ),
            (
                "Movie.2019.2160p.BluRay.HDR10.x265.DTS-HD.MA.5.1-GRP",
                Some(Hdr::Hdr10),
                Some(Audio::DtsHd),
            ),
            (
                "Movie.2019.1080p.WEB-DL.DD+5.1.H.264-GRP",
                None,
                Some(Audio::Eac3),
            ),
            (
                "Movie.2019.1080p.BluRay.DD5.1.x264-GRP",
                None,
                Some(Audio::Ac3),
            ),
            (
                "Movie.2019.1080p.BluRay.DTS.x264-GRP",
                None,
                Some(Audio::Dts),
            ),
            (
                "Movie.2019.1080p.WEBRip.AAC2.0.x264-GRP",
                None,
                Some(Audio::Aac),
            ),
            ("Movie.2019.1080p.BluRay.x264-GRP", None, None),
        ];
        for (name, hdr, audio) in cases {
            let quality = FilmParser.parse(name).quality;
            assert_eq!((quality.hdr, quality.audio), (hdr, audio), "{name}");
        }
    }
}
