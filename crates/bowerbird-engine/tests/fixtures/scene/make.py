"""Writes the scene-shaped Releases in this folder (see README.md).

Usage, from this folder: uv run python -I make.py
"""

import shutil
import struct
import subprocess
import sys
import tempfile
import zlib
from pathlib import Path

HERE = Path(__file__).resolve().parent
VOLUME = 4_000  # bytes, like `rar -v4000b`; scene volumes are 15 to 100 MB
MTIME = (2019, 6, 1, 12, 0, 0)
UNIX_MTIME = 1559390400  # the same moment, UTC

SUBS = {
    "eng": "1\n00:00:01,000 --> 00:00:03,000\nThe lamps are lit.\n\n"
    "2\n00:00:04,000 --> 00:00:06,000\nThen we wait for the tide.\n",
    "fre": "1\n00:00:01,000 --> 00:00:03,000\nLes lampes sont allumées.\n\n"
    "2\n00:00:04,000 --> 00:00:06,000\nPuis on attend la marée.\n",
}


def encode(out: Path, size: str, seconds: int, sample: bool) -> None:
    """Bit-exact, so a rerun writes the same bytes. One frame a minute and one second of
    silence fit a full running time in a few KB; the audio track is there, as in a real film."""
    rate = "24" if sample else "1/60"
    sound = f"sine=frequency=440:sample_rate=48000:duration={seconds}" if sample else (
        "anullsrc=r=48000:cl=mono:d=1"
    )
    audio = [
        "-f", "lavfi", "-i", sound,
        "-c:a", "aac", "-b:a", "24k", "-ac", "1", "-flags:a", "+bitexact",
    ]
    subprocess.run(
        [
            "ffmpeg", "-hide_banner", "-loglevel", "error", "-y",
            "-f", "lavfi", "-i", f"smptehdbars=size={size}:rate={rate}:duration={seconds}",
            *audio,
            "-c:v", "libx264", "-preset", "veryslow", "-tune", "stillimage", "-crf", "30",
            "-pix_fmt", "yuv420p", "-threads", "1", "-flags:v", "+bitexact",
            "-map_metadata", "-1", "-fflags", "+bitexact",
            str(out),
        ],
        check=True,
    )


def crc(data: bytes) -> int:
    return zlib.crc32(data) & 0xFFFFFFFF


# RAR 4: the layout of WinRAR's stored volumes in libarchive's test suite.

RAR4_MARK = b"Rar!\x1a\x07\x00"


def rar4_block(kind: int, flags: int, body: bytes) -> bytes:
    head = struct.pack("<BHH", kind, flags, 7 + len(body)) + body
    return struct.pack("<H", crc(head) & 0xFFFF) + head


def dos_time(y, mo, d, h, mi, s) -> int:
    return ((y - 1980) << 25) | (mo << 21) | (d << 16) | (h << 11) | (mi << 5) | (s // 2)


def rar4_main(flags: int) -> bytes:
    return rar4_block(0x73, flags, bytes(6))


def rar4_file(name: str, piece: bytes, whole: int, piece_crc: int, split: int) -> bytes:
    # LONG_BLOCK and RAR 4's default 4 MB dictionary bits.
    flags = 0x8000 | 0x00C0 | split
    encoded = name.encode()
    body = struct.pack(
        "<IIBIIBBHI",
        len(piece), whole, 3, piece_crc, dos_time(*MTIME), 20, 0x30, len(encoded), 0o100644,
    )
    return rar4_block(0x74, flags, body + encoded) + piece


def rar4_end(volume: int | None, before: bytes, last: bool) -> bytes:
    if volume is None:
        return rar4_block(0x7B, 0x4000, b"")
    # DATACRC and VOLNUMBER, and NEXT_VOLUME on all but the last.
    flags = 0x4000 | 0x0002 | 0x0008 | (0 if last else 0x0001)
    return rar4_block(0x7B, flags, struct.pack("<IH", crc(before), volume))


def rar4_single(members: dict[str, bytes]) -> bytes:
    out = RAR4_MARK + rar4_main(0)
    for name, data in members.items():
        out += rar4_file(name, data, len(data), crc(data), 0)
    return out + rar4_end(None, b"", True)


def rar4_volumes(name: str, data: bytes, new_numbering: bool) -> list[bytes]:
    overhead = len(RAR4_MARK + rar4_main(0) + rar4_file(name, b"", 0, 0, 0)) + 7 + 6
    pieces = split(data, VOLUME - overhead)
    volumes = []
    for i, piece in enumerate(pieces):
        last = i == len(pieces) - 1
        flags = 0x0001 | (0x0010 if new_numbering else 0) | (0x0100 if i == 0 else 0)
        split_flags = (0x0001 if i > 0 else 0) | (0 if last else 0x0002)
        # Every piece but the last carries its own CRC; the last carries the whole file's.
        piece_crc = crc(data) if last else crc(piece)
        out = RAR4_MARK + rar4_main(flags) + rar4_file(name, piece, len(data), piece_crc, split_flags)
        volumes.append(out + rar4_end(i, out, last))
    return volumes


# RAR 5: the layout RAR 7.11 wrote for the RAR 5 volumes in bowerbird_files::process's fixtures.

RAR5_MARK = b"Rar!\x1a\x07\x01\x00"


def vint(n: int) -> bytes:
    out = bytearray()
    while True:
        byte = n & 0x7F
        n >>= 7
        out.append(byte | (0x80 if n else 0))
        if not n:
            return bytes(out)


def rar5_block(kind: int, flags: int, fields: bytes, data: bytes | None = None) -> bytes:
    if data is not None:
        flags |= 0x0002
    body = vint(kind) + vint(flags) + (vint(len(data)) if data is not None else b"") + fields
    head = vint(len(body)) + body
    return struct.pack("<I", crc(head)) + head + (data or b"")


def rar5_main(volume: int | None) -> bytes:
    if volume is None:
        return rar5_block(1, 0, vint(0))
    if volume == 0:
        return rar5_block(1, 0, vint(0x0001))
    return rar5_block(1, 0, vint(0x0003) + vint(volume))


def rar5_file(name: str, piece: bytes, whole: int, piece_crc: int, split: int) -> bytes:
    encoded = name.encode()
    fields = (
        vint(0x0002 | 0x0004)  # mtime and CRC32 present
        + vint(whole)
        + vint(0o100644)
        + struct.pack("<II", UNIX_MTIME, piece_crc)
        + vint(0)  # stored
        + vint(1)  # Unix
        + vint(len(encoded))
        + encoded
    )
    return rar5_block(2, split, fields, piece)


def rar5_end(more: bool) -> bytes:
    return rar5_block(5, 0x0004, vint(0x0001 if more else 0))


def rar5_single(members: dict[str, bytes]) -> bytes:
    out = RAR5_MARK + rar5_main(None)
    for name, data in members.items():
        out += rar5_file(name, data, len(data), crc(data), 0)
    return out + rar5_end(False)


def rar5_volumes(name: str, data: bytes) -> list[bytes]:
    overhead = len(RAR5_MARK + rar5_main(99) + rar5_file(name, bytes(VOLUME), len(data), 0, 0))
    overhead += len(rar5_end(True)) - VOLUME
    pieces = split(data, VOLUME - overhead)
    volumes = []
    for i, piece in enumerate(pieces):
        last = i == len(pieces) - 1
        split_flags = (0x0008 if i > 0 else 0) | (0 if last else 0x0010)
        piece_crc = crc(data) if last else crc(piece)
        volumes.append(
            RAR5_MARK
            + rar5_main(i)
            + rar5_file(name, piece, len(data), piece_crc, split_flags)
            + rar5_end(not last)
        )
    return volumes


def split(data: bytes, size: int) -> list[bytes]:
    return [data[i : i + size] for i in range(0, len(data), size)]


def release(folder: str, stem: str, size: str, seconds: int, rar5: bool, naming: str) -> None:
    """One Release folder: volumes, an sfv, an nfo, `Sample/` and `Subs/`."""
    root = HERE / folder
    if root.exists():
        shutil.rmtree(root)
    (root / "Sample").mkdir(parents=True)
    (root / "Subs").mkdir()
    with tempfile.TemporaryDirectory() as scratch:
        video = Path(scratch) / f"{stem}.mkv"
        encode(video, size, seconds, sample=False)
        encode(root / "Sample" / f"{stem}-sample.mkv", size, 2, sample=True)
        data = video.read_bytes()
    member = f"{stem}.mkv"
    volumes = rar5_volumes(member, data) if rar5 else rar4_volumes(member, data, naming == "part")
    names = []
    for i, volume in enumerate(volumes):
        if naming == "part":
            name = f"{stem}.part{i + 1:02}.rar"
        else:
            name = f"{stem}.rar" if i == 0 else f"{stem}.r{i - 1:02}"
        (root / name).write_bytes(volume)
        names.append(name)
    sfv = "; scene-shaped test Release, made by make.py\n" + "".join(
        f"{name} {crc((root / name).read_bytes()):08x}\n" for name in names
    )
    (root / f"{stem}.sfv").write_text(sfv)
    (root / f"{stem}.nfo").write_text(
        f"{folder}\n\nA made-up Release for Bowerbird's tests.\n"
        f"Video: H.264 {size}, {seconds // 60} min.\n"
    )
    subs = {f"{stem}.{lang}.srt": text.encode() for lang, text in SUBS.items()}
    packed = rar5_single(subs) if rar5 else rar4_single(subs)
    (root / "Subs" / f"{stem}.subs.rar").write_bytes(packed)


def main() -> None:
    if shutil.which("ffmpeg") is None:
        sys.exit("ffmpeg is not on PATH")
    release(
        "Copper.Meadow.2019.720p.BluRay.x264-PLOVER",
        "copper.meadow.2019.720p.bluray.x264-plover",
        "1280x720", 117 * 60, rar5=False, naming="r00",
    )
    release(
        "Quiet.Orchard.S02E03.1080p.WEB.H264-PLOVER",
        "quiet.orchard.s02e03.1080p.web.h264-plover",
        "1920x1080", 22 * 60, rar5=False, naming="part",
    )
    release(
        "Tin.Lighthouse.2016.1080p.BluRay.x264-PLOVER",
        "tin.lighthouse.2016.1080p.bluray.x264-plover",
        "1920x800", 101 * 60, rar5=True, naming="part",
    )


main()
