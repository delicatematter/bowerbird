//! MPEG-TS and Blu-ray's M2TS: the program tables for a video stream and Dolby Vision, the
//! stream's sequence header and frames for the picture and color, and the first and last clock
//! reference for the duration.

use std::time::Duration;

use bowerbird_core::plugin::Container;

use crate::color::color;
use crate::first_frame::FrameColor;
use crate::sequence_header::{self, Codec};

/// Read from the start: the tables repeat every 100 ms, a sequence header at least every
/// few seconds, which at Blu-ray rates is a few MiB.
pub(crate) const HEAD: u64 = 8 << 20;
/// Read from the end, for the last clock reference.
pub(crate) const TAIL: u64 = 1 << 20;

const PACKET: usize = 188;
const SYNC: u8 = 0x47;
/// Packets in a row that must start with the sync byte before the layout is believed.
const SYNCED: usize = 5;
/// The program clock runs at 27 MHz and wraps after 2^33 ticks of its 90 kHz base.
const CLOCK_HZ: u64 = 27_000_000;
const CLOCK_WRAP: u64 = (1 << 33) * 300;
const ELEMENTARY_STREAM_MAX: usize = 4 << 20;

/// What `head` and `tail` (empty when `head` is the whole file) say. `Err` is why it is no
/// transport stream.
pub(crate) fn read(head: &[u8], tail: &[u8]) -> Result<Container, String> {
    let (stride, start) = layout(head).ok_or("no transport stream packets")?;
    let head_packets: Vec<Packet<'_>> = packets(head, stride, start).collect();
    let pmt_pid = head_packets
        .iter()
        .filter(|p| p.pid == 0)
        .find_map(|p| pat(p.section()?))
        .ok_or("no program association table")?;
    let program = head_packets
        .iter()
        .filter(|p| p.pid == pmt_pid)
        .find_map(|p| pmt(p.section()?))
        .ok_or("no program map table")?;
    let first_clock = head_packets
        .iter()
        .find_map(|p| p.clock(program.pcr_pid, program.video));
    let tail_packets: Vec<Packet<'_>> = match tail {
        [] => head_packets.clone(),
        tail => match tail_start(tail, stride) {
            Some(start) => packets(tail, stride, start).collect(),
            // A file just past HEAD leaves a tail too short to sync.
            None => head_packets.clone(),
        },
    };
    let last_clock = tail_packets
        .iter()
        .rev()
        .find_map(|p| p.clock(program.pcr_pid, program.video));
    // Only the first and last clock: a recording whose clock jumps is mis-measured (a
    // backward jump reads as about 26 h). Rare enough not to scan every packet.
    let duration = match (first_clock, last_clock) {
        (Some(first), Some(last)) => {
            let ticks = if last >= first {
                last - first
            } else {
                last + CLOCK_WRAP - first
            };
            Some(Duration::from_nanos(ticks * 1000 / (CLOCK_HZ / 1_000_000)))
                .filter(|d| !d.is_zero())
        }
        _ => None,
    };
    let Some(video) = program.video else {
        return Ok(Container {
            duration,
            ..Container::default()
        });
    };
    let codec = video.codec.ok_or_else(|| {
        format!(
            "its video stream (type {:#04x}) is not one Bowerbird can size",
            video.stream_type
        )
    })?;
    let stream = elementary_stream(&head_packets, video.pid);
    let header = sequence_header::first(codec, sequence_header::annex_b(&stream))
        .ok_or("no sequence header for the video stream")?;
    // Every unit of the head: a capture may start mid-picture, before its first whole frame.
    let frame = match codec {
        Codec::Hevc => FrameColor::of(sequence_header::annex_b(&stream)),
        // #2415: AV1 and H.264 frames.
        _ => FrameColor::default(),
    };
    Ok(Container {
        duration,
        picture: Some(header.picture),
        // A transport stream states no transfer of its own.
        color: color(
            None,
            program.dolby_vision.as_ref().map(|r| &r[..]),
            header.color,
            frame,
        ),
        ..Container::default()
    })
}

/// The packet stride (188, or 192 for M2TS) and where the first packet's sync byte is.
fn layout(head: &[u8]) -> Option<(usize, usize)> {
    [PACKET, PACKET + 4]
        .into_iter()
        .find_map(|stride| synced(head, stride, 0..stride.min(head.len())).map(|at| (stride, at)))
}

/// Where packets start in `tail`, which begins at an arbitrary byte.
fn tail_start(tail: &[u8], stride: usize) -> Option<usize> {
    synced(tail, stride, 0..stride.min(tail.len()))
}

fn synced(data: &[u8], stride: usize, starts: std::ops::Range<usize>) -> Option<usize> {
    starts
        .into_iter()
        .find(|&start| (0..SYNCED).all(|n| data.get(start + n * stride) == Some(&SYNC)))
}

#[derive(Debug, Clone, Copy)]
struct Packet<'a> {
    pid: u16,
    unit_start: bool,
    /// The 27 MHz program clock reference in the adaptation field.
    pcr: Option<u64>,
    payload: &'a [u8],
}

fn packets(data: &[u8], stride: usize, start: usize) -> impl Iterator<Item = Packet<'_>> {
    let rest = data.get(start..).unwrap_or_default();
    rest.chunks(stride).filter_map(|chunk| {
        let packet = chunk.get(..PACKET)?;
        if packet.first() != Some(&SYNC) {
            return None;
        }
        Packet::parse(packet)
    })
}

impl<'a> Packet<'a> {
    fn parse(packet: &'a [u8]) -> Option<Self> {
        let (b1, b2, b3) = (*packet.get(1)?, *packet.get(2)?, *packet.get(3)?);
        let pid = (u16::from(b1 & 0x1F) << 8) | u16::from(b2);
        let control = (b3 >> 4) & 3;
        let mut payload_at = 4;
        let mut pcr = None;
        if control & 2 != 0 {
            let length = usize::from(*packet.get(4)?);
            let field = packet.get(5..5 + length)?;
            if field.first().is_some_and(|flags| flags & 0x10 != 0) {
                pcr = field.get(1..7).map(|b| {
                    let base = (u64::from(b[0]) << 25)
                        | (u64::from(b[1]) << 17)
                        | (u64::from(b[2]) << 9)
                        | (u64::from(b[3]) << 1)
                        | (u64::from(b[4]) >> 7);
                    let extension = (u64::from(b[4] & 1) << 8) | u64::from(b[5]);
                    base * 300 + extension
                });
            }
            payload_at = 5 + length;
        }
        let payload = if control & 1 != 0 {
            packet.get(payload_at..).unwrap_or_default()
        } else {
            &[]
        };
        Some(Self {
            pid,
            unit_start: b1 & 0x40 != 0,
            pcr,
            payload,
        })
    }

    /// A table section that starts in this packet; one spanning packets is not read.
    fn section(&self) -> Option<&'a [u8]> {
        if !self.unit_start {
            return None;
        }
        let pointer = usize::from(*self.payload.first()?);
        self.payload.get(1 + pointer..)
    }

    /// A clock on the 27 MHz scale: the PCR on `pcr_pid`, or else a PES start's PTS on
    /// the video stream.
    fn clock(&self, pcr_pid: u16, video: Option<Video>) -> Option<u64> {
        if self.pid == pcr_pid
            && let Some(pcr) = self.pcr
        {
            return Some(pcr);
        }
        let video = video?;
        if self.pid != video.pid || !self.unit_start || pcr_pid != 0x1FFF {
            return None;
        }
        let pes = self.payload;
        if pes.get(..3) != Some(&[0, 0, 1]) || pes.get(7)? & 0x80 == 0 {
            return None;
        }
        let b = pes.get(9..14)?;
        let pts = (u64::from((b[0] >> 1) & 7) << 30)
            | (u64::from(b[1]) << 22)
            | (u64::from(b[2] >> 1) << 15)
            | (u64::from(b[3]) << 7)
            | u64::from(b[4] >> 1);
        Some(pts * 300)
    }
}

/// The first program's PMT pid.
fn pat(section: &[u8]) -> Option<u16> {
    if *section.first()? != 0 {
        return None;
    }
    let entries = section_body(section, 8)?;
    entries.as_chunks::<4>().0.iter().find_map(|entry| {
        let program = u16::from_be_bytes([entry[0], entry[1]]);
        (program != 0).then(|| (u16::from(entry[2] & 0x1F) << 8) | u16::from(entry[3]))
    })
}

#[derive(Debug, Clone, Copy)]
struct Program {
    pcr_pid: u16,
    video: Option<Video>,
    /// A Dolby Vision descriptor's fields laid out as a configuration record's first five
    /// bytes.
    dolby_vision: Option<[u8; 5]>,
}

#[derive(Debug, Clone, Copy)]
struct Video {
    pid: u16,
    stream_type: u8,
    codec: Option<Codec>,
}

fn pmt(section: &[u8]) -> Option<Program> {
    if *section.first()? != 2 {
        return None;
    }
    let body = section_body(section, 8)?;
    let pcr_pid = (u16::from(*body.first()? & 0x1F) << 8) | u16::from(*body.get(1)?);
    let info_length = (usize::from(*body.get(2)? & 0x0F) << 8) | usize::from(*body.get(3)?);
    let mut dolby_vision = body
        .get(4..4 + info_length)
        .and_then(dolby_vision_descriptor);
    let mut streams = body.get(4 + info_length..)?;
    let mut video = None;
    // Every stream's descriptors: a dual-layer disc may describe Dolby Vision on its second.
    while let [stream_type, p1, p2, l1, l2, rest @ ..] = streams {
        let length = es_info_length(*l1, *l2);
        dolby_vision = dolby_vision.or_else(|| dolby_vision_descriptor(rest.get(..length)?));
        streams = rest.get(length..).unwrap_or_default();
        let codec = match stream_type {
            0x01 | 0x02 => Some(Codec::Mpeg2),
            0x1B => Some(Codec::H264),
            0x24 => Some(Codec::Hevc),
            0xEA => Some(Codec::Vc1),
            // MPEG-4 Visual, MVC, AVS, Dirac: video, but not sized here.
            0x10 | 0x20 | 0x42 | 0xD1 => None,
            _ => continue,
        };
        video = video.or(Some(Video {
            pid: (u16::from(p1 & 0x1F) << 8) | u16::from(*p2),
            stream_type: *stream_type,
            codec,
        }));
    }
    Some(Program {
        pcr_pid,
        video,
        dolby_vision,
    })
}

/// The `DOVI_video_stream_descriptor` (tag `0xB0`) among `descriptors`.
fn dolby_vision_descriptor(mut descriptors: &[u8]) -> Option<[u8; 5]> {
    while let [tag, length, rest @ ..] = descriptors {
        let body = rest.get(..usize::from(*length))?;
        descriptors = rest.get(body.len()..).unwrap_or_default();
        if *tag != 0xB0 {
            continue;
        }
        // Without a base layer in this stream, a 13-bit dependency pid comes first.
        let base_layer = body.get(3)? & 1 != 0;
        // ffmpeg reads a descriptor too short for this byte as compatibility 0.
        let compatibility = body
            .get(if base_layer { 4 } else { 6 })
            .copied()
            .unwrap_or(0);
        let [major, minor, profile, flags] = *body.first_chunk::<4>()?;
        return Some([major, minor, profile, flags, compatibility]);
    }
    None
}

fn es_info_length(high: u8, low: u8) -> usize {
    (usize::from(high & 0x0F) << 8) | usize::from(low)
}

/// A long-form section's contents after its `header` bytes, without the CRC; cut short
/// where the packet ends.
fn section_body(section: &[u8], header: usize) -> Option<&[u8]> {
    let length = (usize::from(*section.get(1)? & 0x0F) << 8) | usize::from(*section.get(2)?);
    let end = (3 + length).checked_sub(4)?.min(section.len());
    section.get(header..end)
}

/// The video's payload with PES headers removed, from the head only.
fn elementary_stream(packets: &[Packet<'_>], pid: u16) -> Vec<u8> {
    let mut stream = Vec::new();
    for packet in packets.iter().filter(|p| p.pid == pid) {
        let mut payload = packet.payload;
        if packet.unit_start && payload.get(..3) == Some(&[0, 0, 1]) {
            let header = payload
                .get(8)
                .map_or(payload.len(), |l| 9 + usize::from(*l));
            payload = payload.get(header..).unwrap_or_default();
        }
        stream.extend_from_slice(payload);
        if stream.len() >= ELEMENTARY_STREAM_MAX {
            break;
        }
    }
    stream
}

/// Builds tiny transport streams for tests.
#[cfg(test)]
pub(crate) mod build {
    use super::{PACKET, SYNC};

    const PMT_PID: u16 = 0x100;
    const VIDEO_PID: u16 = 0x1011;

    fn packet(pid: u16, unit_start: bool, pcr: Option<u64>, payload: &[u8]) -> Vec<u8> {
        // Always an adaptation field: its stuffing fills the packet.
        let mut out = vec![
            SYNC,
            (u8::from(unit_start) << 6) | (pid >> 8) as u8,
            pid as u8,
            0x30,
        ];
        let mut field = vec![0];
        if let Some(pcr) = pcr {
            let (base, extension) = (pcr / 300, pcr % 300);
            field[0] = 0x10;
            field.extend_from_slice(&[
                (base >> 25) as u8,
                (base >> 17) as u8,
                (base >> 9) as u8,
                (base >> 1) as u8,
                ((base & 1) << 7) as u8 | 0x7E | (extension >> 8) as u8,
                extension as u8,
            ]);
        }
        let room = PACKET - 5 - field.len();
        let payload = &payload[..payload.len().min(room)];
        field.extend(std::iter::repeat_n(0xFF, room - payload.len()));
        out.push(field.len() as u8);
        out.extend(field);
        out.extend_from_slice(payload);
        out
    }

    fn section(table_id: u8, body: &[u8]) -> Vec<u8> {
        let length = 5 + body.len() + 4;
        let mut out = vec![
            0,
            table_id,
            0xB0 | (length >> 8) as u8,
            length as u8,
            0,
            1,
            0xC1,
            0,
            0,
        ];
        out.extend_from_slice(body);
        out.extend_from_slice(&[0, 0, 0, 0]);
        out
    }

    /// A transport stream of `seconds` with one video stream of `stream_type` whose first
    /// PES holds `sequence_header`; 192-byte M2TS packets when `m2ts`.
    pub(crate) fn ts(seconds: u64, stream_type: u8, sequence_header: &[u8], m2ts: bool) -> Vec<u8> {
        described(seconds, stream_type, sequence_header, m2ts, &[])
    }

    /// As [`ts`], the video stream's entry in the program map carrying `descriptors`.
    pub(crate) fn described(
        seconds: u64,
        stream_type: u8,
        sequence_header: &[u8],
        m2ts: bool,
        descriptors: &[u8],
    ) -> Vec<u8> {
        let pat = section(0, &[0, 1, 0xE0 | (PMT_PID >> 8) as u8, PMT_PID as u8]);
        let pmt = section(
            2,
            &[
                0xE0 | (VIDEO_PID >> 8) as u8,
                VIDEO_PID as u8,
                0xF0,
                0,
                0x81,
                0xE0 | 0x11,
                0x00,
                0xF0,
                0,
                stream_type,
                0xE0 | (VIDEO_PID >> 8) as u8,
                VIDEO_PID as u8,
                0xF0,
                descriptors.len() as u8,
            ]
            .into_iter()
            .chain(descriptors.iter().copied())
            .collect::<Vec<u8>>(),
        );
        let mut pes = vec![0, 0, 1, 0xE0, 0, 0, 0x80, 0x80, 5, 0x21, 0, 1, 0, 1];
        pes.extend_from_slice(sequence_header);
        let start = 900_000 * 300;
        // The PES runs on into the next three packets: the first's clock leaves 176 bytes,
        // the others 182.
        let (head, rest) = pes.split_at(pes.len().min(PACKET - 12));
        let mut rest = rest.chunks(PACKET - 6);
        let mut next = || rest.next().unwrap_or(&[0; 100][..]);
        let packets = [
            packet(0, true, None, &pat),
            packet(PMT_PID, true, None, &pmt),
            packet(VIDEO_PID, true, Some(start), head),
            packet(VIDEO_PID, false, None, next()),
            packet(VIDEO_PID, false, None, next()),
            packet(VIDEO_PID, false, None, next()),
            packet(
                VIDEO_PID,
                false,
                Some(start + seconds * 27_000_000),
                &[0; 10],
            ),
        ];
        let mut out = Vec::new();
        for packet in packets {
            if m2ts {
                out.extend_from_slice(&[0, 0, 0, 0]);
            }
            out.extend(packet);
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use bowerbird_core::plugin::Picture;

    use super::*;
    use crate::sequence_header::build as header;

    #[test]
    fn reads_duration_and_picture() {
        let cases = [
            (
                build::ts(2820, 0x1B, &header::h264(1920, 1080), false),
                (1920, 1080),
            ),
            (
                build::ts(2820, 0x1B, &header::h264(1280, 720), true),
                (1280, 720),
            ),
            (
                build::ts(2820, 0x24, &header::hevc(3840, 2160), true),
                (3840, 2160),
            ),
            (
                build::ts(2820, 0x02, &header::mpeg2(720, 576), false),
                (720, 576),
            ),
        ];
        for (stream, (width, height)) in cases {
            let container = read(&stream, &[]).unwrap();
            assert_eq!(
                container.duration,
                Some(Duration::from_secs(2820)),
                "{width}x{height}"
            );
            assert_eq!(container.picture, Some(Picture { width, height }));
        }
    }

    #[test]
    fn the_last_clock_comes_from_the_tail() {
        let stream = build::ts(6000, 0x1B, &header::h264(1920, 1080), true);
        // The tail starts mid-packet, as a seek to the end does.
        let tail = &stream[stream.len() - 192 * 5 - 37..];
        let container = read(&stream[..192 * 5], tail).unwrap();
        assert_eq!(container.duration, Some(Duration::from_secs(6000)));
    }

    #[test]
    fn refuses_what_it_cannot_read_and_never_panics() {
        let stream = build::ts(60, 0x1B, &header::h264(1920, 1080), false);
        for end in 0..stream.len() {
            let _ = read(&stream[..end], &[]);
            let _ = read(&stream[..end], &stream[end..]);
        }
        assert_eq!(
            read(b"not a transport stream", &[]),
            Err("no transport stream packets".to_owned())
        );
        let vc1_less = build::ts(60, 0xEA, &[], false);
        assert_eq!(
            read(&vc1_less, &[]),
            Err("no sequence header for the video stream".to_owned())
        );
        let mpeg4 = build::ts(60, 0x10, &[], false);
        assert!(
            read(&mpeg4, &[]).unwrap_err().contains("0x10"),
            "MPEG-4 Visual"
        );
    }
}
