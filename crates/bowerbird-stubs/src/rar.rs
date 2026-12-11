//! Stored (uncompressed) RAR 4 sets, as scene releases pack video: what the Stubs hand
//! out and what Unpack's tests read. Only the blocks a reader needs; no end block.

/// One file in the set. `encrypted` sets the password flag over plain bytes: enough for a
/// reader to refuse it.
pub struct RarMember<'a> {
    pub name: &'a str,
    pub bytes: &'a [u8],
    pub encrypted: bool,
}

const SIGNATURE: &[u8] = b"Rar!\x1a\x07\x00";
const MAIN_HEAD: u8 = 0x73;
const FILE_HEAD: u8 = 0x74;
const MHD_VOLUME: u16 = 0x0001;
const MHD_FIRSTVOLUME: u16 = 0x0100;
const FHD_SPLIT_BEFORE: u16 = 0x0001;
const FHD_SPLIT_AFTER: u16 = 0x0002;
const FHD_PASSWORD: u16 = 0x0004;
const LONG_BLOCK: u16 = 0x8000;
/// 2025-01-01 00:00 in MS-DOS form.
const DOS_TIME: u32 = 0x5A21_0000;

/// The set's volumes in order, each holding at most `volume_bytes` of member data; a
/// member that does not fit continues in the next volume.
pub fn stored(members: &[RarMember<'_>], volume_bytes: usize) -> Vec<Vec<u8>> {
    let volume_bytes = volume_bytes.max(1);
    // Per volume: (member, start, end) of each piece.
    let mut volumes: Vec<Vec<(usize, usize, usize)>> = vec![Vec::new()];
    let mut room = volume_bytes;
    for (index, member) in members.iter().enumerate() {
        let mut start = 0;
        loop {
            if room == 0 {
                volumes.push(Vec::new());
                room = volume_bytes;
            }
            let end = member.bytes.len().min(start + room);
            if let Some(volume) = volumes.last_mut() {
                volume.push((index, start, end));
            }
            room -= end - start;
            start = end;
            if start == member.bytes.len() {
                break;
            }
        }
    }
    let multi = volumes.len() > 1;
    volumes
        .iter()
        .enumerate()
        .map(|(number, pieces)| {
            let mut flags = 0;
            if multi {
                flags |= MHD_VOLUME;
                if number == 0 {
                    flags |= MHD_FIRSTVOLUME;
                }
            }
            let mut out = SIGNATURE.to_vec();
            out.extend(block(MAIN_HEAD, flags, &[0; 6]));
            for &(index, start, end) in pieces {
                let member = &members[index];
                out.extend(file_block(member, start, end));
                out.extend_from_slice(&member.bytes[start..end]);
            }
            out
        })
        .collect()
}

fn file_block(member: &RarMember<'_>, start: usize, end: usize) -> Vec<u8> {
    let total = member.bytes.len();
    let mut flags = LONG_BLOCK;
    if start > 0 {
        flags |= FHD_SPLIT_BEFORE;
    }
    if end < total {
        flags |= FHD_SPLIT_AFTER;
    }
    if member.encrypted {
        flags |= FHD_PASSWORD;
    }
    // The last piece carries the whole file's CRC, as WinRAR writes it.
    let crc = if end < total {
        crc32(&member.bytes[start..end])
    } else {
        crc32(member.bytes)
    };
    let name = member.name.replace('/', "\\");
    let mut body = Vec::new();
    body.extend(((end - start) as u32).to_le_bytes()); // packed size
    body.extend((total as u32).to_le_bytes()); // unpacked size
    body.push(2); // host OS: Windows
    body.extend(crc.to_le_bytes());
    body.extend(DOS_TIME.to_le_bytes());
    body.push(29); // unpack version 2.9
    body.push(0x30); // method: store
    body.extend((name.len() as u16).to_le_bytes());
    body.extend(0x20u32.to_le_bytes()); // attributes: archive
    body.extend(name.as_bytes());
    block(FILE_HEAD, flags, &body)
}

/// CRC (low 16 bits of the CRC-32 of what follows it), type, flags, size, body.
fn block(kind: u8, flags: u16, body: &[u8]) -> Vec<u8> {
    let size = (7 + body.len()) as u16;
    let mut rest = vec![kind];
    rest.extend(flags.to_le_bytes());
    rest.extend(size.to_le_bytes());
    rest.extend_from_slice(body);
    let mut out = ((crc32(&rest) & 0xffff) as u16).to_le_bytes().to_vec();
    out.extend(rest);
    out
}

fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = !0u32;
    for &byte in bytes {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            crc = if crc & 1 == 1 {
                (crc >> 1) ^ 0xEDB8_8320
            } else {
                crc >> 1
            };
        }
    }
    !crc
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crc32_check_value() {
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926, "the CRC-32 check value");
    }
}
