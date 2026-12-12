//! The smallest Matroska file a header reader accepts: EBML header, Info with a duration,
//! and one video track with its picture size. No frames, so nothing plays it.

use std::time::Duration;

pub fn tiny(duration: Duration, width: u32, height: u32) -> Vec<u8> {
    tagged(duration, width, height, "", &[])
}

/// `tiny` with a segment title (none when empty) and global `Tags` such as
/// `("IMDB", "tt0095016")`, as a tagger writes them.
pub fn tagged(
    duration: Duration,
    width: u32,
    height: u32,
    title: &str,
    tags: &[(&str, &str)],
) -> Vec<u8> {
    let header = [
        uint(0x4286, 1),            // EBMLVersion
        uint(0x42F7, 1),            // EBMLReadVersion
        uint(0x42F2, 4),            // EBMLMaxIDLength
        uint(0x42F3, 8),            // EBMLMaxSizeLength
        string(0x4282, "matroska"), // DocType
        uint(0x4287, 4),            // DocTypeVersion
        uint(0x4285, 2),            // DocTypeReadVersion
    ];
    let mut info = vec![
        uint(0x2AD7B1, 1_000_000), // TimestampScale: milliseconds
        element(0x4489, &(duration.as_millis() as f64).to_be_bytes()), // Duration
        string(0x4D80, "bowerbird-stubs"), // MuxingApp
        string(0x5741, "bowerbird-stubs"), // WritingApp
    ];
    if !title.is_empty() {
        info.push(string(0x7BA9, title)); // Title
    }
    let video = [
        uint(0xB0, u64::from(width)),  // PixelWidth
        uint(0xBA, u64::from(height)), // PixelHeight
    ];
    let track = [
        uint(0xD7, 1),                   // TrackNumber
        uint(0x73C5, 1),                 // TrackUID
        uint(0x83, 1),                   // TrackType: video
        string(0x86, "V_MPEG4/ISO/AVC"), // CodecID
        element(0xE0, &video.concat()),  // Video
    ];
    let tracks = element(0xAE, &track.concat()); // TrackEntry
    let mut segment = vec![
        element(0x1549A966, &info.concat()), // Info
        element(0x1654AE6B, &tracks),        // Tracks
    ];
    if !tags.is_empty() {
        let simple: Vec<Vec<u8>> = tags
            .iter()
            .map(|(name, value)| {
                // SimpleTag: TagName, TagString
                element(
                    0x67C8,
                    &[string(0x45A3, name), string(0x4487, value)].concat(),
                )
            })
            .collect();
        let tag = element(0x7373, &simple.concat()); // Tag
        segment.push(element(0x1254C367, &tag)); // Tags
    }
    [
        element(0x1A45DFA3, &header.concat()),
        element(0x18538067, &segment.concat()),
    ]
    .concat()
}

/// The id as written (its length marker included), then the size as a variable-length
/// integer, then the body.
fn element(id: u32, body: &[u8]) -> Vec<u8> {
    let id_bytes = id.to_be_bytes();
    let first = id_bytes.iter().position(|&b| b != 0).unwrap_or(3);
    let mut out = id_bytes[first..].to_vec();
    let size = body.len() as u64;
    // The shortest length whose all-ones value (reserved for "unknown") stays above size.
    let length = (1..=8u32)
        .find(|&n| size < (1u64 << (7 * n)) - 1)
        .unwrap_or(8);
    let marked = size | (1u64 << (7 * length));
    out.extend_from_slice(&marked.to_be_bytes()[(8 - length as usize)..]);
    out.extend_from_slice(body);
    out
}

fn uint(id: u32, value: u64) -> Vec<u8> {
    let bytes = value.to_be_bytes();
    let first = bytes.iter().position(|&b| b != 0).unwrap_or(7);
    element(id, &bytes[first..])
}

fn string(id: u32, value: &str) -> Vec<u8> {
    element(id, value.as_bytes())
}
