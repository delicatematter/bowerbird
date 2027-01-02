//! Matroska and MP4 heads built byte by byte, for tests that read a video's color: muxers
//! write a Dolby Vision record only when one comes in.

pub use crate::process::audio_frame::build as audio_frame;
pub use crate::process::first_frame::FrameColor;
// Public so the `testing` feature's lib build does not flag builders only unit tests call.
pub use crate::process::sequence_header::build as sequence_header;
use crate::process::sequence_header::build::{
    Hevc, alternative_transfer, dolby_vision_rpu, hdr10_plus, hvcc, idr_slice,
};

/// One video track.
#[derive(Debug, Clone, Copy)]
pub struct Video {
    pub seconds: u32,
    pub width: u16,
    pub height: u16,
    /// ITU-T H.273 transfer characteristics: 1 BT.709, 16 PQ, 18 HLG. `None` writes no
    /// Colour element or `colr` box.
    pub transfer: Option<u16>,
    /// A Dolby Vision profile 8 record with this base-layer compatibility id: 1 HDR10,
    /// 2 SDR, 4 HLG; 0 no compatible base.
    pub dolby_vision: Option<u8>,
    /// The HEVC sequence header the track's configuration record carries: Matroska's
    /// CodecPrivate, MP4's `hvcC`. `None` writes no record.
    pub hevc: Option<Hevc>,
    /// What the first frame carries besides its slice, written only with an `hevc` record:
    /// a Matroska Cluster after another track's block, an MP4 `mdat` after `moov`.
    pub frame: FrameColor,
}

impl Video {
    /// A 4K film of two hours with no color in its headers.
    pub fn uhd() -> Self {
        Self {
            seconds: 2 * 3600,
            width: 3840,
            height: 2160,
            transfer: None,
            dolby_vision: None,
            hevc: None,
            frame: FrameColor::default(),
        }
    }
}

/// The first frame's units in order: the SEI, a slice of `slice` bytes, then the RPU last as
/// encoders write it.
pub fn frame_units(frame: FrameColor, slice: usize) -> Vec<Vec<u8>> {
    let mut units = Vec::new();
    if let Some(transfer) = frame.alternative_transfer {
        units.push(alternative_transfer(transfer));
    }
    if frame.hdr10_plus {
        units.push(hdr10_plus());
    }
    units.push(idr_slice(slice));
    if frame.dolby_vision {
        units.push(dolby_vision_rpu());
    }
    units
}

/// The first frame's units, each after a 4-byte length as `hvcc` states.
fn frame(frame: FrameColor) -> Vec<u8> {
    frame_units(frame, 600)
        .into_iter()
        .flat_map(|unit| {
            let length = u32::try_from(unit.len()).unwrap_or(u32::MAX);
            [length.to_be_bytes().to_vec(), unit].concat()
        })
        .collect()
}

fn record(compatibility: u8) -> Vec<u8> {
    // Version 1.0, profile 8, level 6, RPU and base layer present.
    let mut record = vec![1, 0, 8 << 1, (6 << 3) | 0b101, compatibility << 4];
    record.resize(24, 0);
    record
}

fn element(id: &[u8], body: &[u8]) -> Vec<u8> {
    let mut bytes = id.to_vec();
    // An 8-byte size.
    bytes.push(0x01);
    bytes.extend_from_slice(&(body.len() as u64).to_be_bytes()[1..]);
    bytes.extend_from_slice(body);
    bytes
}

/// EBML header, then a Segment of Info and Tracks.
pub fn matroska(video: Video) -> Vec<u8> {
    matroska_tracks(video, None, &[])
}

/// An audio or subtitle track as a muxer writes it; each `None` writes no element or box.
#[derive(Debug, Clone, Default)]
pub struct Track {
    pub subtitles: bool,
    /// Matroska's CodecID, or MP4's sample entry kind.
    pub codec: &'static str,
    /// Boxes in an MP4 sample entry after its own fields: `dac3`, `esds`.
    pub config: Vec<u8>,
    /// Matroska's `Language`, MP4's `mdhd` code.
    pub language: Option<&'static str>,
    pub channels: Option<u8>,
    /// Matroska's `FlagDefault`, MP4's `tkhd` enabled flag.
    pub default: Option<bool>,
    pub forced: Option<bool>,
    /// Matroska's `FlagHearingImpaired` and `FlagCommentary`.
    pub hearing_impaired: Option<bool>,
    pub commentary: Option<bool>,
    pub name: Option<&'static str>,
    /// The first frame: a Matroska SimpleBlock in the first Cluster, MP4's first sample.
    pub frame: Vec<u8>,
}

/// As [`matroska`], its video track lasting `frame_nanos` a frame, then `tracks`.
pub fn matroska_tracks(video: Video, frame_nanos: Option<u64>, tracks: &[Track]) -> Vec<u8> {
    let millis = f64::from(video.seconds) * 1000.0;
    let info = element(
        &[0x15, 0x49, 0xA9, 0x66],
        &element(&[0x44, 0x89], &millis.to_be_bytes()),
    );
    let mut settings = [
        element(&[0xB0], &video.width.to_be_bytes()),
        element(&[0xBA], &video.height.to_be_bytes()),
    ]
    .concat();
    if let Some(transfer) = video.transfer {
        let transfer = element(&[0x55, 0xBA], &transfer.to_be_bytes());
        settings.extend(element(&[0x55, 0xB0], &transfer));
    }
    let mut entry = [element(&[0xD7], &[1]), element(&[0x83], &[1])].concat();
    if let Some(sps) = video.hevc {
        entry.extend(element(&[0x86], b"V_MPEGH/ISO/HEVC"));
        entry.extend(element(&[0x63, 0xA2], &hvcc(sps)));
    }
    entry.extend(element(&[0xE0], &settings));
    if let Some(compatibility) = video.dolby_vision {
        let mapping = [
            element(&[0x41, 0xE7], b"dvcC"),
            element(&[0x41, 0xED], &record(compatibility)),
        ]
        .concat();
        entry.extend(element(&[0x41, 0xE4], &mapping));
    }
    if let Some(nanos) = frame_nanos {
        entry.extend(element(&[0x23, 0xE3, 0x83], &nanos.to_be_bytes()));
    }
    let mut entries = element(&[0xAE], &entry);
    for (number, track) in (2u16..).zip(tracks) {
        entries.extend(element(&[0xAE], &matroska_entry(number, track)));
    }
    // A one-byte track number in a block reaches 126.
    let framed = (2u8..=126).zip(tracks);
    let tracks = element(&[0x16, 0x54, 0xAE, 0x6B], &entries);
    let mut segment = [info, tracks].concat();
    let framed = framed.filter(|(_, track)| !track.frame.is_empty());
    if video.hevc.is_some() || framed.clone().next().is_some() {
        // Other tracks' blocks first, then track 1's in a BlockGroup: track, timestamp, flags.
        let mut cluster = element(&[0xE7], &[0]);
        if framed.clone().next().is_none() {
            cluster.extend(element(&[0xA3], &[0x82, 0, 0, 0x80, 0xFF, 0xF1]));
        }
        for (number, track) in framed {
            let header = [0x80 | number, 0, 0, 0x80];
            cluster.extend(element(&[0xA3], &[&header[..], &track.frame].concat()));
        }
        if video.hevc.is_some() {
            let block = element(
                &[0xA1],
                &[[0x81, 0, 0, 0].as_slice(), &frame(video.frame)].concat(),
            );
            cluster.extend(element(&[0xA0], &block));
        }
        segment.extend(element(&[0x1F, 0x43, 0xB6, 0x75], &cluster));
    }
    [
        element(
            &[0x1A, 0x45, 0xDF, 0xA3],
            &element(&[0x42, 0x82], b"matroska"),
        ),
        element(&[0x18, 0x53, 0x80, 0x67], &segment),
    ]
    .concat()
}

/// A Matroska head as muxers write one: a 4K video track of `codec` with CodecPrivate
/// `private`, then a Cluster whose first element after its timestamp is the track's first
/// frame, `frame`, in a SimpleBlock.
pub fn matroska_track(codec: &str, private: &[u8], frame: &[u8]) -> Vec<u8> {
    let info = element(
        &[0x15, 0x49, 0xA9, 0x66],
        &element(&[0x44, 0x89], &7_200_000.0f64.to_be_bytes()),
    );
    let settings = [
        element(&[0xB0], &3840u16.to_be_bytes()),
        element(&[0xBA], &2160u16.to_be_bytes()),
    ]
    .concat();
    let entry = [
        element(&[0xD7], &[1]),
        element(&[0x83], &[1]),
        element(&[0x86], codec.as_bytes()),
        element(&[0x63, 0xA2], private),
        element(&[0xE0], &settings),
    ]
    .concat();
    let tracks = element(&[0x16, 0x54, 0xAE, 0x6B], &element(&[0xAE], &entry));
    // Track 1, timestamp 0, a keyframe.
    let block = element(&[0xA3], &[&[0x81, 0, 0, 0x80][..], frame].concat());
    let cluster = element(
        &[0x1F, 0x43, 0xB6, 0x75],
        &[element(&[0xE7], &[0]), block].concat(),
    );
    [
        element(
            &[0x1A, 0x45, 0xDF, 0xA3],
            &element(&[0x42, 0x82], b"matroska"),
        ),
        element(&[0x18, 0x53, 0x80, 0x67], &[info, tracks, cluster].concat()),
    ]
    .concat()
}

/// `matroska` as a download that stopped part way leaves it: its Segment states twice the
/// size that is there, and opens with a SeekHead naming Tags in the part that is not.
pub fn cut_short_matroska(mut matroska: Vec<u8>) -> Vec<u8> {
    let segment = [0x18, 0x53, 0x80, 0x67, 0x01];
    if let Some(at) = matroska.windows(5).position(|w| w == segment) {
        let tags_at = matroska.len() as u64 * 3 / 2;
        let seek = [
            element(&[0x53, 0xAB], &[0x12, 0x54, 0xC3, 0x67]),
            element(&[0x53, 0xAC], &tags_at.to_be_bytes()),
        ]
        .concat();
        let seek_head = element(&[0x11, 0x4D, 0x9B, 0x74], &element(&[0x4D, 0xBB], &seek));
        matroska.splice(at + 12..at + 12, seek_head);
        let size = (matroska.len() as u64 * 2).to_be_bytes();
        matroska[at + 5..at + 12].copy_from_slice(&size[1..]);
    }
    matroska
}

/// `ftyp`, then a `moov` of `mvhd` and one HEVC track, then with an `hevc` record an
/// `mdat` of the first frame.
pub fn mp4(video: Video) -> Vec<u8> {
    let Some(sps) = video.hevc else {
        let ftyp = mp4_box(b"ftyp", b"isom\0\0\x02\0isom");
        return [ftyp, moov(video, b"hvc1", &[], None, None)].concat();
    };
    mp4_with(
        video,
        b"hvc1",
        &mp4_box(b"hvcC", &hvcc(sps)),
        &frame(video.frame),
    )
}

/// A 4K MP4 whose one video track's sample entry is `entry` holding `boxes`, and whose first
/// sample is `frame`.
pub fn mp4_track(entry: &[u8; 4], boxes: &[u8], frame: &[u8]) -> Vec<u8> {
    mp4_with(Video::uhd(), entry, boxes, frame)
}

/// The box `kind` holding `body`.
pub fn mp4_box(kind: &[u8; 4], body: &[u8]) -> Vec<u8> {
    let size = u32::try_from(body.len() + 8).unwrap_or(u32::MAX);
    [&size.to_be_bytes()[..], kind, body].concat()
}

fn mp4_with(video: Video, entry: &[u8; 4], boxes: &[u8], frame: &[u8]) -> Vec<u8> {
    let ftyp = mp4_box(b"ftyp", b"isom\0\0\x02\0isom");
    // The tables' sizes do not change with the offset they hold.
    let offset = ftyp.len() + moov(video, entry, boxes, Some((0, 0)), None).len() + 8;
    let size = u32::try_from(frame.len()).unwrap_or(u32::MAX);
    let first = (u32::try_from(offset).unwrap_or(u32::MAX), size);
    [
        ftyp,
        moov(video, entry, boxes, Some(first), None),
        mp4_box(b"mdat", frame),
    ]
    .concat()
}

/// `boxes`: the codec's, after `colr`. `first`: the first sample's offset and size, written as
/// `stco` and `stsz`.
/// `frame_units`: each frame's length at 24000 a second, as `mdhd` and `stts` state it.
fn moov(
    video: Video,
    kind: &[u8; 4],
    boxes: &[u8],
    first: Option<(u32, u32)>,
    frame_units: Option<u32>,
) -> Vec<u8> {
    let mut mvhd = vec![0; 100];
    mvhd[12..16].copy_from_slice(&1000u32.to_be_bytes());
    mvhd[16..20].copy_from_slice(&(video.seconds * 1000).to_be_bytes());
    let mut tkhd = vec![0; 84];
    tkhd[76..80].copy_from_slice(&(u32::from(video.width) << 16).to_be_bytes());
    tkhd[80..84].copy_from_slice(&(u32::from(video.height) << 16).to_be_bytes());
    let mut hdlr = vec![0; 25];
    hdlr[8..12].copy_from_slice(b"vide");
    let mut entry = vec![0; 78];
    entry[24..26].copy_from_slice(&video.width.to_be_bytes());
    entry[26..28].copy_from_slice(&video.height.to_be_bytes());
    if let Some(transfer) = video.transfer {
        let colr = [
            &b"nclx"[..],
            &9u16.to_be_bytes(),
            &transfer.to_be_bytes(),
            &9u16.to_be_bytes(),
            &[0x80],
        ]
        .concat();
        entry.extend(mp4_box(b"colr", &colr));
    }
    entry.extend_from_slice(boxes);
    if let Some(compatibility) = video.dolby_vision {
        entry.extend(mp4_box(b"dvcC", &record(compatibility)));
    }
    let stsd = [&[0, 0, 0, 0, 0, 0, 0, 1][..], &mp4_box(kind, &entry)].concat();
    let mut tables = mp4_box(b"stsd", &stsd);
    if let Some((offset, size)) = first {
        let stsz = [[0; 4], [0; 4], 1u32.to_be_bytes(), size.to_be_bytes()].concat();
        let stco = [[0; 4], 1u32.to_be_bytes(), offset.to_be_bytes()].concat();
        tables.extend(mp4_box(b"stsz", &stsz));
        tables.extend(mp4_box(b"stco", &stco));
    }
    let mut mdhd = Vec::new();
    if let Some(units) = frame_units {
        let mut body = vec![0; 24];
        body[12..16].copy_from_slice(&24_000u32.to_be_bytes());
        mdhd = mp4_box(b"mdhd", &body);
        let stts = [
            [0; 4],
            1u32.to_be_bytes(),
            100u32.to_be_bytes(),
            units.to_be_bytes(),
        ];
        tables.extend(mp4_box(b"stts", &stts.concat()));
    }
    let stbl = mp4_box(b"stbl", &tables);
    let mdia = [mdhd, mp4_box(b"hdlr", &hdlr), mp4_box(b"minf", &stbl)].concat();
    let trak = [mp4_box(b"tkhd", &tkhd), mp4_box(b"mdia", &mdia)].concat();
    mp4_box(
        b"moov",
        &[mp4_box(b"mvhd", &mvhd), mp4_box(b"trak", &trak)].concat(),
    )
}

fn matroska_entry(number: u16, track: &Track) -> Vec<u8> {
    let kind = if track.subtitles { 17 } else { 2 };
    let mut entry = [
        element(&[0xD7], &number.to_be_bytes()),
        element(&[0x83], &[kind]),
        element(&[0x86], track.codec.as_bytes()),
    ]
    .concat();
    if let Some(language) = track.language {
        entry.extend(element(&[0x22, 0xB5, 0x9C], language.as_bytes()));
    }
    if let Some(default) = track.default {
        entry.extend(element(&[0x88], &[u8::from(default)]));
    }
    if let Some(forced) = track.forced {
        entry.extend(element(&[0x55, 0xAA], &[u8::from(forced)]));
    }
    if let Some(flag) = track.hearing_impaired {
        entry.extend(element(&[0x55, 0xAB], &[u8::from(flag)]));
    }
    if let Some(flag) = track.commentary {
        entry.extend(element(&[0x55, 0xAF], &[u8::from(flag)]));
    }
    if let Some(name) = track.name {
        entry.extend(element(&[0x53, 0x6E], name.as_bytes()));
    }
    if let Some(channels) = track.channels {
        entry.extend(element(&[0xE1], &element(&[0x9F], &[channels])));
    }
    entry
}

/// As [`mp4`] with no first frame, its video track lasting `frame_units` of 24000 a frame,
/// then `tracks`; their frames in an `mdat` after `moov`.
pub fn mp4_tracks(video: Video, frame_units: Option<u32>, tracks: &[Track]) -> Vec<u8> {
    let ftyp = mp4_box(b"ftyp", b"isom\0\0\x02\0isom");
    let moov_with = |offsets: &[u32]| {
        let mut moov = moov(video, b"hvc1", &[], None, frame_units);
        for (track, offset) in tracks.iter().zip(offsets) {
            moov.extend(mp4_trak(track, *offset));
        }
        let size = u32::try_from(moov.len()).unwrap_or(u32::MAX);
        moov[..4].copy_from_slice(&size.to_be_bytes());
        moov
    };
    // The tables' sizes do not change with the offsets they hold.
    let mut at = ftyp.len() + moov_with(&vec![0; tracks.len()]).len() + 8;
    let mut offsets = Vec::new();
    for track in tracks {
        offsets.push(u32::try_from(at).unwrap_or(u32::MAX));
        at += track.frame.len();
    }
    let frames: Vec<u8> = tracks
        .iter()
        .flat_map(|track| track.frame.clone())
        .collect();
    let mut file = [ftyp, moov_with(&offsets)].concat();
    if !frames.is_empty() {
        file.extend(mp4_box(b"mdat", &frames));
    }
    file
}

/// `offset`: where its frame starts, written with its size as `stco` and `stsz`.
fn mp4_trak(track: &Track, offset: u32) -> Vec<u8> {
    let mut tkhd = vec![0; 84];
    tkhd[3] = track.default.map_or(0, u8::from);
    let mut mdhd = vec![0; 24];
    mdhd[12..16].copy_from_slice(&48_000u32.to_be_bytes());
    if let Some(language) = track.language {
        let packed = language.bytes().take(3).fold(0u16, |packed, letter| {
            (packed << 5) | u16::from(letter - 0x60)
        });
        mdhd[20..22].copy_from_slice(&packed.to_be_bytes());
    }
    let mut hdlr = vec![0; 25];
    hdlr[8..12].copy_from_slice(if track.subtitles { b"sbtl" } else { b"soun" });
    let mut entry = vec![0; 28];
    entry[16..18].copy_from_slice(&u16::from(track.channels.unwrap_or(0)).to_be_bytes());
    if track.subtitles && track.forced == Some(true) {
        entry[8..12].copy_from_slice(&0x8000_0000u32.to_be_bytes());
    }
    entry.extend_from_slice(&track.config);
    let kind: [u8; 4] = track.codec.as_bytes().try_into().unwrap_or(*b"????");
    let stsd = [&[0, 0, 0, 0, 0, 0, 0, 1][..], &mp4_box(&kind, &entry)].concat();
    let mut tables = mp4_box(b"stsd", &stsd);
    if !track.frame.is_empty() {
        let size = u32::try_from(track.frame.len()).unwrap_or(u32::MAX);
        let stsz = [[0; 4], [0; 4], 1u32.to_be_bytes(), size.to_be_bytes()].concat();
        let stco = [[0; 4], 1u32.to_be_bytes(), offset.to_be_bytes()].concat();
        tables.extend(mp4_box(b"stsz", &stsz));
        tables.extend(mp4_box(b"stco", &stco));
    }
    let minf = mp4_box(b"stbl", &tables);
    let mdia = [
        mp4_box(b"mdhd", &mdhd),
        mp4_box(b"hdlr", &hdlr),
        mp4_box(b"minf", &minf),
    ]
    .concat();
    let mut trak = [mp4_box(b"tkhd", &tkhd), mp4_box(b"mdia", &mdia)].concat();
    if let Some(name) = track.name {
        trak.extend(mp4_box(b"udta", &mp4_box(b"name", name.as_bytes())));
    }
    mp4_box(b"trak", &trak)
}
