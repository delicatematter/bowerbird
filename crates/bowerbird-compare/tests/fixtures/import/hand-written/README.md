# Hand-written Sonarr and Radarr answers

Written by hand in the shape of Sonarr 4's and Radarr 7's v3 API, keeping only the fields import reads. Titles are public-domain films or invented; every id is invented.

| File | Call | Awkward cases |
| --- | --- | --- |
| `<source>/tag.json` | `/api/v3/tag` | `[]`: no tags in use |
| `<source>/qualityprofile.json` | `/api/v3/qualityprofile` | Radarr 4K with 1080p, 1080p alone, 4K discs only, everything, one unused; Sonarr 720p/1080p, 4K web and discs, everything; groups allowed as a whole |
| `<source>/autotagging.json` | `/api/v3/autotagging` | Radarr one rule that adds no tag; Sonarr none |
| `radarr/movie.json` | `/api/v3/movie` | 16 films under four root folders; one title in two years; 3 with year 0; one without `imdbId`, one with `""`; no `movieFile` key without a file; of the files, one only its `quality` tells a remux of, two with a `sceneName` and one with a quality no table holds |
| `sonarr/series.json` | `/api/v3/series` | 8 shows: one `daily`, one `anime`, the rest `standard`; 30 `continuing`, 224 `ended`, the rest with no `status`; one `tmdbId: 0` with seasons numbered by year and `monitorNewItems: none`; one without `imdbId` |
| `sonarr/episode_<id>.json`, `episodefile_<id>.json` | `?seriesId=<id>` | 30 a monitored season with no episode monitored; 89 the same with none held, a season not aired yet and an episode of a season the series does not list; 189 episodes chosen one by one; 238 specials, four missing; 224 unmonitored, two-episode files, two of them with `qualityCutoffNotMet` (`EpisodeFileResourceMapper.ToResource`), one a remux by its `quality` |
| `<source>/history_<kind>.json` | `/api/v3/history?eventType=<kind>`: 1 grabbed, 3 imported | Radarr two pages of grabs, the second in `history_1_2.json`; a grab with nothing but its date; an import with no `downloadId`. Sonarr a pack with a grab for each episode |
