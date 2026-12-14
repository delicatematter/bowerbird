Re-packed, not scene-made: written with RAR 7.11 for Linux from a few KB of zeros, in the layout scene releases ship. The real scene sets seen for #527 were tens of volumes of 15 to 50 MB, too large to keep, and RAR 7 cannot write the RAR 4 format most of them use, so these are RAR 5. Every member is stored (`-m0`), as scene archives are.

| File | What it is | Command, from a folder holding the members |
|---|---|---|
| `film.rar` | `Film.2021.mkv`, 2048 zero bytes | `rar a -m0 -tsm- -tsc- -tsa- film.rar Film.2021.mkv` |
| `film-sample-nfo.rar` | `Film.2021.mkv`, `Sample/film-sample.mkv` (512 zero bytes), `film.nfo` | `rar a -m0 -tsm- -tsc- -tsa- film-sample-nfo.rar Film.2021.mkv Sample/film-sample.mkv film.nfo` |
| `film-encrypted.rar` | `Film.2021.mkv`, encrypted with a password | `rar a -m0 -tsm- -tsc- -tsa- -p<password> film-encrypted.rar Film.2021.mkv` |
| `volumes/1.rar` ... `3.rar` | `Film.2021.mkv` split into 1 KiB volumes; tests rename them | `rar a -m0 -tsm- -tsc- -tsa- -v1k film.rar Film.2021.mkv`, then `film.partN.rar` renamed `N.rar` |
