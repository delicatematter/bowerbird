Made here, not downloaded: three made-up Releases laid out as scene Releases are. Each holds a real H.264 video in stored RAR volumes, a sample, an nfo, an sfv and a `Subs` archive. `scene_releases.rs` runs each through Unpack, Verify and the Placer.

| Folder | Archive | Volumes | Video |
|---|---|---|---|
| `Copper.Meadow.2019.720p.BluRay.x264-PLOVER` | RAR 4 | `.rar`, `.r00`, `.r01` | film, 1280x720, 117 min |
| `Quiet.Orchard.S02E03.1080p.WEB.H264-PLOVER` | RAR 4 | `.part01.rar`, `.part02.rar` | episode, 1920x1080, 22 min |
| `Tin.Lighthouse.2016.1080p.BluRay.x264-PLOVER` | RAR 5 | `.part01.rar` to `.part04.rar` | film, 1920x800, 101 min |

Each folder also holds `Sample/<name>-sample.mkv` (2 s at 24 fps, with an AAC tone), `<name>.nfo`, `<name>.sfv` and `Subs/<name>.subs.rar` (an English and a French `.srt`, in the set's RAR version).

To make them again, from this folder: `uv run python -I make.py`. It needs ffmpeg (9.1 made these). With the same ffmpeg and x264 build the output is bit-exact; another version may write different bytes, and the video sizes in `scene_releases.rs` change with it.

How they were made:

- **Video.** ffmpeg encodes SMPTE bars with libx264 into Matroska. The film or episode has one frame a minute and one second of silent audio, so a full running time fits in a few KB and a video has the audio track Verify asks for.
- **Archives.** `make.py` writes them itself. No free tool writes RAR: `rar` is not installed, and RAR 7 cannot write RAR 4 anyway. Every member is stored (`-m0`), as in scene archives. Volumes are 4000 bytes; real ones are 15 to 100 MB.
- **RAR 4 layout.** Copied field by field from the WinRAR-made stored volumes in libarchive's test suite (`test_rar_multivolume_uncompressed_files`, bundled with rar-reader). Main header flags: volume, first volume, and new numbering for `.partNN`. Each piece carries the CRC of its own bytes; the last piece carries the whole file's.
- **RAR 5 layout.** Copied from the RAR 7.11 volumes in `bowerbird-files/tests/fixtures/process/rar`. The one difference: no quick-open locator.

How they were checked:

- The macOS system libarchive (`/usr/lib/libarchive.2.dylib`, 3.7.4) reads every set, all volumes together. What it extracts is the encoded video: ffprobe reads the same picture and running time.
- `bsdtar -t` lists every archive, and `bsdtar -x` extracts each `Subs` archive.

What they do not prove:

- That the `rar` tool writes these exact bytes. A header field real RAR writes and `make.py` leaves out would go unnoticed. Examples: extended times, a recovery record, a quick-open locator (#527).
- That Unpack handles scene-sized volumes (#527).
- That Unpack handles members over 4 GiB or compressed sets (#1511).
