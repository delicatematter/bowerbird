# Hand-written TMDB answers

The four files here are written by hand, not recorded. They follow TMDB's documented answer shape. No API key existed when they were made (#59). The recorded answers are in `recorded/`. Tests still use these for the invented second result, the four-country release dates and a search that finds nothing.

| File | Call | What it covers |
| --- | --- | --- |
| `search_movie_dune_2021.json` | `/3/search/movie` | One film and an invented second result (id 900001) |
| `movie_438631.json` | `/3/movie/438631` | Release dates in four countries, for the earliest-date rule |
| `find_tt1160419.json` | `/3/find/tt1160419` | A lookup by IMDb id |
| `search_movie_none.json` | `/3/search/movie` | A search that finds nothing |
