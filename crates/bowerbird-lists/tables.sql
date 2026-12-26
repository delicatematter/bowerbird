-- The Titles a Radarr or Sonarr kept its lists from adding, as setup read them: no List asks for
-- one here. `id` is a film's TMDB id or a show's TheTVDB id.
CREATE TABLE IF NOT EXISTS list_barred (
    kind TEXT NOT NULL,
    id INTEGER NOT NULL,
    PRIMARY KEY (kind, id)
) STRICT;
