# Hand-written Sonarr and Radarr answers

Written by hand in the shape of Sonarr 4's and Radarr 5's v3 API. Titles, ids, paths and times are invented; links and keys are made up.

Not recorded: every kind kept follows a real grab through an indexer and a download client, and no agent may start a download. The fields follow the answers of Sonarr's and Radarr's API:

| Field read | What the answer holds |
| --- | --- |
| `id`, `sourceTitle`, `quality.quality.name`, `date`, `downloadId`, `eventType`, `data` | On every history record |
| `episode`, `series`, `movie` | Only when the call asks `includeSeries`, `includeEpisode`, `includeMovie` |
| `eventType` | `grabbed`, `downloadFolderImported`, `downloadFailed`, `episodeFileDeleted`, `movieFileDeleted` |
| `data.indexer`, `data.nzbInfoUrl`, `data.downloadUrl`, `data.guid` | On a grab. `nzbInfoUrl` is the release's page |
| `data.releaseSource`, `data.customFormatScore` | On a grab, as text. The source is `Unknown`, `Rss`, `Search`, `UserInvokedSearch`, `InteractiveSearch` or `ReleasePush` |
| `data.size` | On a grab, the release's size; on an import or a deleted file, the file's |
| `data.reason` | On a deleted file; `Upgrade` when a better one took its place |
| `movieFile.qualityCutoffNotMet` in `/api/v3/movie` | Judged by the film's quality profile. Sonarr's episode file has the same field |
| `date` | `yyyy-MM-ddTHH:mm:ssZ`: whole seconds, UTC |

| File | Call |
| --- | --- |
| `<source>/system/status.json` | `/api/v3/system/status` |
| `<source>/history-<n>.json` | `/api/v3/history/since`, the `n`th answer: `grabbed`, `downloadFolderImported`, `downloadFailed`, a file deleted for `Upgrade`, and what Compare keeps nothing of (a rename, a delete by hand). The second repeats the first's newest records, as a read from a minute before does. Sonarr's third is a record with no `date`, which no build writes |
| `<source>/tag.json`, `qualityprofile.json` | `/api/v3/tag`, `/api/v3/qualityprofile`: none, except one Radarr quality profile with upgrades off, which Quiet Field and Salt Road take |
| `radarr/movie-<n>.json` | `/api/v3/movie`: three monitored films, then a fourth. The third holds a file whose cutoff is met and one whose cutoff is not; in the fourth the first file is gone and the second is replaced by one that meets it. `radarr/history-3.json` and `history-4.json` are empty |
| `sonarr/series.json` | `/api/v3/series`: none |
