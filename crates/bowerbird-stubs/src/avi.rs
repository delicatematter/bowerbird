//! The smallest AVI file a header reader accepts: `avih`, a video and an audio stream
//! header, and an empty `movi`. No frames, so nothing plays it.

use std::time::Duration;

/// At 25 frames a second.
pub fn tiny(duration: Duration, width: u32, height: u32) -> Vec<u8> {
    let frames = u32::try_from(duration.as_secs() * 25).unwrap_or(u32::MAX);
    let avih = chunk(
        b"avih",
        &words(&[40_000, 0, 0, 0, frames, 0, 2, 0, width, height, 0, 0, 0, 0]),
    );
    // fccType, fccHandler, then flags, priority and language, initial frames, scale, rate,
    // start, length.
    let mut strh = b"vidsXVID".to_vec();
    strh.extend_from_slice(&words(&[0, 0, 0, 1, 25, 0, frames, 0, 0, 0, 0, 0]));
    let strf = chunk(b"strf", &words(&[40, width, height, 0, 0, 0, 0, 0, 0, 0]));
    let video = list(b"strl", &[chunk(b"strh", &strh), strf]);
    let mut auds = b"auds\0\0\0\0".to_vec();
    auds.extend_from_slice(&words(&[0, 0, 0, 1, 48_000, 0, 0, 0, 0, 0, 0, 0]));
    let audio = list(b"strl", &[chunk(b"strh", &auds)]);
    let hdrl = list(b"hdrl", &[avih, video, audio]);
    let movi = list(b"movi", &[]);
    let mut body = b"AVI ".to_vec();
    body.extend_from_slice(&hdrl);
    body.extend_from_slice(&movi);
    chunk(b"RIFF", &body)
}

fn chunk(id: &[u8; 4], body: &[u8]) -> Vec<u8> {
    let mut out = id.to_vec();
    let size = u32::try_from(body.len()).unwrap_or(u32::MAX);
    out.extend_from_slice(&size.to_le_bytes());
    out.extend_from_slice(body);
    if body.len() % 2 == 1 {
        out.push(0);
    }
    out
}

fn list(kind: &[u8; 4], children: &[Vec<u8>]) -> Vec<u8> {
    let mut body = kind.to_vec();
    for child in children {
        body.extend_from_slice(child);
    }
    chunk(b"LIST", &body)
}

fn words(values: &[u32]) -> Vec<u8> {
    values.iter().flat_map(|v| v.to_le_bytes()).collect()
}
