Recorded: the heads of real files downloaded for #527, cut where the frames start. Each keeps everything before the first Cluster or `movi` list, and its Segment or RIFF size is rewritten to the cut length, so a reader takes it as a whole file. Nothing else is changed.

| File | From | What it holds |
|---|---|---|
| `episode-21m14s-1280x720.mkv` | a scene 720p HDTV episode, muxed by mkvmerge 19.1.1 | EBML header, SeekHead, Void, Info (Duration a 4-byte float), Tracks (H.264 1280x720, AC-3), Void. The SeekHead's Cues entry points past the cut. |
| `film-10m20s-576x432.avi` | a scene SD XviD rip of a short film, muxed by Nandub | `hdrl` (`avih`, XviD 576x432 at 18000/1001, MP3, `odml`), `INFO`, `JUNK`. 11165 frames. |
