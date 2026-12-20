//! AVI's RIFF headers: `avih`, each stream's `strh`, `strf` and `strn`, and OpenDML's `dmlh`.

use std::time::Duration;

use bowerbird_core::Codec;
use bowerbird_core::plugin::{
    AudioTrack, Container, Picture, SubtitleTrack, Tracks, VideoTrack, track_name,
};

use crate::process::color::{StreamColor, color, eight_bit_fourcc};
use crate::process::tracks::{fourcc_codec, frame_rate, keep, wave_codec};

/// How much of the file's start is read: `hdrl` sits there, before the frames.
pub(crate) const HEAD: u64 = 1 << 20;

/// Where the first RIFF chunk says it ends; `None` when this is no AVI file. An OpenDML
/// file over 1 GB carries the rest in later chunks, so this is a floor.
pub(crate) fn declared_end(head: &[u8]) -> Option<u64> {
    if head.get(..4) != Some(b"RIFF") || head.get(8..12) != Some(b"AVI ") {
        return None;
    }
    le32(head, 4).map(|size| u64::from(size) + 8)
}

/// What `head`, the file's first bytes, say. `Err` is why it is no AVI file.
pub(crate) fn read(head: &[u8]) -> Result<Container, String> {
    if head.get(..4) != Some(b"RIFF") || head.get(8..12) != Some(b"AVI ") {
        return Err("no RIFF AVI header".to_owned());
    }
    let body = head.get(12..).unwrap_or_default();
    let hdrl = chunks(body)
        .find_map(|(id, data)| list(id, data, b"hdrl"))
        .ok_or("no hdrl header list")?;
    let mut main = None;
    let mut video = None;
    let mut grand_frames = 0;
    let mut tracks = Tracks::default();
    for (id, data) in chunks(hdrl) {
        match &id {
            b"avih" => main = MainHeader::parse(data),
            b"LIST" => {
                if let Some(strl) = list(id, data, b"strl") {
                    match VideoStream::parse(strl) {
                        Some(stream) if video.is_none() => video = Some(stream),
                        Some(_) => {}
                        None => other_stream(strl, &mut tracks),
                    }
                } else if let Some(odml) = list(id, data, b"odml") {
                    for (id, data) in chunks(odml) {
                        if &id == b"dmlh" {
                            grand_frames = le32(data, 0).unwrap_or(0);
                        }
                    }
                }
            }
            _ => {}
        }
    }
    let main = main.ok_or("no avih header")?;
    // avih counts only the first RIFF of an OpenDML file over 1 GB; dmlh and strh the whole.
    let frames = [
        main.total_frames,
        grand_frames,
        video.map_or(0, |v| v.length),
    ]
    .into_iter()
    .max()
    .unwrap_or(0);
    let frame_seconds = match video {
        Some(v) if v.scale > 0 && v.rate > 0 => f64::from(v.scale) / f64::from(v.rate),
        _ => f64::from(main.microseconds_per_frame) / 1e6,
    };
    let duration = Duration::try_from_secs_f64(f64::from(frames) * frame_seconds)
        .ok()
        .filter(|d| !d.is_zero());
    let picture = video.map(|v| match v.picture {
        Some(picture) => picture,
        None => Picture {
            width: main.width,
            height: main.height,
        },
    });
    let stream = match video {
        Some(v) if v.eight_bits => StreamColor::EIGHT_BITS,
        _ => StreamColor::default(),
    };
    tracks.video = video.map(|v| VideoTrack {
        codec: v.codec,
        bit_depth: stream.bits,
        frame_rate: frame_rate(u64::from(v.scale), u64::from(v.rate)),
    });
    Ok(Container {
        duration,
        picture,
        color: color(None, None, stream, None),
        tracks,
        ..Container::default()
    })
}

struct MainHeader {
    microseconds_per_frame: u32,
    total_frames: u32,
    width: u32,
    height: u32,
}

impl MainHeader {
    fn parse(data: &[u8]) -> Option<Self> {
        Some(Self {
            microseconds_per_frame: le32(data, 0)?,
            total_frames: le32(data, 16)?,
            width: le32(data, 32)?,
            height: le32(data, 36)?,
        })
    }
}

#[derive(Clone, Copy)]
struct VideoStream {
    scale: u32,
    rate: u32,
    length: u32,
    /// From `strf`'s BITMAPINFOHEADER; `None` leaves avih's.
    picture: Option<Picture>,
    /// Its codec, which `strf` names, carries no more than 8 bits.
    eight_bits: bool,
    codec: Option<Codec>,
}

impl VideoStream {
    /// `None` for a stream that is not video.
    fn parse(strl: &[u8]) -> Option<Self> {
        let mut found = None;
        for (id, data) in chunks(strl) {
            match &id {
                b"strh" => {
                    if data.get(..4) != Some(b"vids") {
                        return None;
                    }
                    found = Some(Self {
                        scale: le32(data, 20)?,
                        rate: le32(data, 24)?,
                        length: le32(data, 32)?,
                        picture: None,
                        eight_bits: false,
                        codec: None,
                    });
                }
                b"strf" => {
                    let width = le32(data, 4).map(|w| (w as i32).unsigned_abs());
                    // Negative for a top-down bitmap.
                    let height = le32(data, 8).map(|h| (h as i32).unsigned_abs());
                    if let Some(stream) = &mut found {
                        stream.eight_bits = data.get(16..20).is_some_and(eight_bit_fourcc);
                        stream.codec = data.get(16..20).and_then(fourcc_codec);
                    }
                    if let (Some(stream), Some(width), Some(height)) = (&mut found, width, height)
                        && width > 0
                        && height > 0
                    {
                        stream.picture = Some(Picture { width, height });
                    }
                }
                _ => {}
            }
        }
        found
    }
}

/// An audio or subtitle stream: `strh` names its kind, a WAVEFORMATEX in `strf` its codec
/// and channels, `strn` its name. AVI states no language or default.
fn other_stream(strl: &[u8], tracks: &mut Tracks) {
    let mut kind = None;
    let mut format = None;
    let mut name = None;
    for (id, data) in chunks(strl) {
        match &id {
            b"strh" => kind = data.get(..4),
            b"strf" => format = Some(data),
            b"strn" => name = track_name(&String::from_utf8_lossy(data)),
            _ => {}
        }
    }
    match kind {
        Some(b"auds") => {
            let le16 = |at: usize| {
                let bytes = format?.get(at..at + 2)?;
                Some(u16::from_le_bytes([bytes[0], bytes[1]]))
            };
            keep(
                &mut tracks.audio,
                AudioTrack {
                    codec: le16(0).and_then(wave_codec),
                    channels: le16(2)
                        .and_then(|n| u8::try_from(n).ok())
                        .filter(|n| *n > 0),
                    name,
                    ..AudioTrack::default()
                },
            );
        }
        // DivX's XSUB, whose format is not named here.
        Some(b"txts") => keep(
            &mut tracks.subtitles,
            SubtitleTrack {
                name,
                ..SubtitleTrack::default()
            },
        ),
        _ => {}
    }
}

/// A `LIST` chunk's contents when its type is `kind`.
fn list<'a>(id: [u8; 4], data: &'a [u8], kind: &[u8; 4]) -> Option<&'a [u8]> {
    (&id == b"LIST" && data.get(..4) == Some(kind)).then(|| data.get(4..).unwrap_or_default())
}

/// RIFF chunks, each cut short where `data` ends: the head of a file ends mid-chunk.
fn chunks(mut data: &[u8]) -> impl Iterator<Item = ([u8; 4], &[u8])> {
    std::iter::from_fn(move || {
        let id: [u8; 4] = data.get(..4)?.try_into().ok()?;
        let size = usize::try_from(le32(data, 4)?).ok()?;
        let rest = data.get(8..)?;
        let body = rest.get(..size).unwrap_or(rest);
        // A chunk is padded to an even size.
        data = rest
            .get(size.saturating_add(size & 1)..)
            .unwrap_or_default();
        Some((id, body))
    })
}

fn le32(data: &[u8], at: usize) -> Option<u32> {
    let bytes = data.get(at..at.checked_add(4)?)?;
    Some(u32::from_le_bytes(bytes.try_into().ok()?))
}

#[cfg(test)]
mod tests {
    use super::*;

    const FILM: &[u8] =
        include_bytes!("../../tests/fixtures/process/recorded/film-10m20s-576x432.avi");

    #[test]
    fn reads_duration_and_picture() {
        let container = read(FILM).unwrap();
        // 11165 frames at 18000/1001 a second.
        assert_eq!(
            container.duration,
            Duration::try_from_secs_f64(11165.0 * 1001.0 / 18000.0).ok()
        );
        assert_eq!(
            container.picture,
            Some(Picture {
                width: 576,
                height: 432
            })
        );
    }

    /// #2494: an Xvid stream carries 8 bits, which no HDR is; an H.264 one may carry more.
    ///
    /// Mutation: the FourCC read at 12 of `strf`: the Xvid film reads not known.
    #[test]
    fn an_mpeg4_part_2_avi_reads_not_hdr() {
        use bowerbird_core::plugin::Color;
        assert_eq!(
            read(FILM).unwrap().color,
            Some(Color {
                dolby_vision: false,
                hdr: None,
                silent: false,
            })
        );
        let mut h264 = FILM.to_vec();
        let strf = h264.windows(4).position(|w| w == b"strf").unwrap() + 8;
        assert_eq!(&h264[strf + 16..strf + 20], b"XVID");
        h264[strf + 16..strf + 20].copy_from_slice(b"H264");
        assert_eq!(read(&h264).unwrap().color, None);
    }

    #[test]
    fn truncated_or_hostile_headers_never_panic() {
        let whole = FILM.to_vec();
        for end in 0..whole.len() {
            let _ = read(&whole[..end]);
        }
        let mut huge = whole.clone();
        // A chunk claiming 4 GB.
        huge[16..20].copy_from_slice(&u32::MAX.to_le_bytes());
        let _ = read(&huge);
        assert_eq!(
            read(b"RIFF\0\0\0\0WAVEfmt "),
            Err("no RIFF AVI header".to_owned())
        );
        assert_eq!(
            read(b"RIFF\0\0\0\0AVI JUNK\0\0\0\0"),
            Err("no hdrl header list".to_owned())
        );
    }
}
