Synthetic input through a real muxer: no real AVI film at 1080p was at hand, so ffmpeg wrote one from a black picture, one frame a minute for 112 minutes, and its head was cut before the `movi` list with the RIFF size rewritten to the cut length.

| File | What it is |
|---|---|
| `film-1h52m-1920x800.avi` | `hdrl` (MPEG-4 Part 2 1920x800, 112 frames of 60 s each, `odml`), `JUNK` |

Written with ffmpeg 9.1:

```bash
ffmpeg -f lavfi -i color=c=black:size=1920x800:rate=1/60:duration=6720 \
  -c:v mpeg4 -fflags +bitexact -flags +bitexact film.avi
```
