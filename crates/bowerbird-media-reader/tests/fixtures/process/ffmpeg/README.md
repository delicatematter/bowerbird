Synthetic input through a real muxer: container heads written by ffmpeg from generated picture and sound, cut where the frames start. Nothing may follow the last element the reader needs: a test expects every shorter cut to fail.

| File | What it is |
|---|---|
| `hevc-3840x1608-head.mkv` | Everything before the first Cluster: EBML header, SeekHead, Void, Info, Tracks (HEVC 10-bit 3840x1608; AC-3 5.1 "Surround"; four ASS subtitles), Tags |
| `hevc-1920x1080-head.mp4` | `ftyp` and `moov` (HEVC 10-bit `hev1` 1920x1080, then AAC), without `free` and `mdat` |
| `tagged-1280x720-head.mkv` | Not generated: the first 2.2 s of the recorded episode's video (`../recorded/`), remuxed with tags. Everything before the first Cluster: Info (title `Die Hard`, 2.211 s), Tracks (H.264 1280x720), Tags (`DATE_RELEASED` 1988, `IMDB`, `TMDB` `movie/562`). The SeekHead's Cues entry points past the cut. |

Rebuilt with ffmpeg 9.1, x265 4.4 (build 224) and bash, from this directory:

```bash
export LC_ALL=C
printf '1\n00:00:00,000 --> 00:00:01,000\nTest\n' > sub.srt
ffmpeg -y -f lavfi -i testsrc=size=3840x1608:rate=24:duration=1 \
  -f lavfi -i sine=frequency=440:sample_rate=48000:duration=1 -i sub.srt \
  -map 0:v -map 1:a -map 2 -map 2 -map 2 -map 2 \
  -c:v libx265 -preset ultrafast -pix_fmt yuv420p10le -c:a ac3 -ac 6 -c:s ass \
  -metadata:s:a:0 title=Surround -metadata:s:a:0 language=eng \
  -metadata:s:s:0 title=SDH -metadata:s:s:0 language=eng \
  -metadata:s:s:1 "title=Latin America" -metadata:s:s:1 language=spa \
  -metadata:s:s:2 title=Canadian -metadata:s:s:2 language=fre \
  -metadata:s:s:3 language=dut -fflags +bitexact film.mkv
ffmpeg -y -f lavfi -i testsrc=size=1920x1080:rate=24000/1001:duration=1 \
  -f lavfi -i sine=frequency=440:sample_rate=48000:duration=1 \
  -c:v libx265 -preset ultrafast -pix_fmt yuv420p10le -tag:v hev1 -c:a aac \
  -movflags +faststart -fflags +bitexact film.mp4
# The first Cluster id; the `free` box that follows `moov`.
head -c "$(grep -obUa $'\x1f\x43\xb6\x75' film.mkv | head -1 | cut -d: -f1)" film.mkv > hevc-3840x1608-head.mkv
head -c "$(($(grep -obUa free film.mp4 | head -1 | cut -d: -f1) - 4))" film.mp4 > hevc-1920x1080-head.mp4
rm sub.srt film.mkv film.mp4
```

`tagged-1280x720-head.mkv`, from the downloaded episode (not kept):

```bash
ffmpeg -i episode.mkv -map 0:v -c copy -t 2 -map_metadata -1 -metadata 'title=Die Hard' \
  -metadata DATE_RELEASED=1988 -metadata IMDB=tt0095016 -metadata TMDB=movie/562 \
  -fflags +bitexact tagged.mkv
```

Then it is cut before the first Cluster and its Segment size rewritten to the cut length, as the recorded heads are (`../recorded/README.md`).
