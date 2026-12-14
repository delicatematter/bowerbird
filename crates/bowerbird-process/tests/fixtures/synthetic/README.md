Synthetic, not recorded: written once by the generator of the deleted Stubs crate (#436), not by a real muxer or archiver. #447 replaces them with headers written by a real muxer and real scene archives.

| File | What it is |
|---|---|
| `film-1h52m-720x304.avi` | AVI header, 6720 s, 720x304 |
| `film-1h52m-1920x800.mkv` | Matroska header, 6720 s, 1920x800 |
| `die-hard-tagged.mkv` | Matroska, 7920 s, 1920x1080, title "Die Hard", tags `DATE_RELEASED`, `IMDB`, `TMDB` |
| `film.rar` | stored RAR 5, one member `Film.2021.mkv` |
| `film-sample-nfo.rar` | stored RAR 5: `Film.2021.mkv`, `Sample/film-sample.mkv`, `film.nfo` |
| `film-encrypted.rar` | stored RAR 5, `Film.2021.mkv` encrypted |
| `volumes/00.rar` ... `02.rar` | `Film.2021.mkv` split into 20-byte volumes; tests rename them |

Every video member holds `a video's bytes, split across volumes by a tiny volume size`.
