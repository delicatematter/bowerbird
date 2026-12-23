Recorded: the heads of two real video samples (#527), cut where the frames start, with the Segment or RIFF size rewritten to the cut length so a reader takes each as a whole file. Nothing else is changed. Tests that need another running time or picture rewrite those fields in memory.

| File | From | What it holds |
|---|---|---|
| `sample-1m00s-1280x720.mkv` | the sample of a 720p HDTV episode, muxed by mkvmerge 19.1.1 | EBML header, SeekHead, Void, Info (Duration 60576 ms, a 4-byte float), Tracks (H.264 1280x720, AC-3), Void |
| `sample-1m04s-576x432.avi` | the sample of an SD XviD encode of a short film, muxed by Nandub | `hdrl` (XviD 576x432, 1157 frames at 18000/1001, MP3), `INFO`, `JUNK` |
