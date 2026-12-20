Synthetic input through a real muxer: no real AVI film at 1080p was at hand, so ffmpeg wrote one from a black picture, one frame a minute for 112 minutes, with a silent AC-3 track, as Verify refuses a film with no audio (#2915). Its head was cut before the `movi` list with the RIFF size rewritten to the cut length.

| File | What it is |
|---|---|
| `film-1h52m-1920x800.avi` | `hdrl` (MPEG-4 Part 2 1920x800, 112 frames of 60 s each, `odml`; AC-3 stereo), `JUNK` |
| `film-1h52m-1280x720.avi` | The same at 1280x720: a 720p film |

Written with ffmpeg 9.1:

```bash
ffmpeg -f lavfi -i color=c=black:size=1920x800:rate=1/60:duration=6720 \
  -f lavfi -i anullsrc=r=48000:cl=stereo -t 6720 \
  -c:v mpeg4 -c:a ac3 -b:a 96k -fflags +bitexact -flags +bitexact film.avi
```

The 720p file: the same command with `size=1280x720`.
