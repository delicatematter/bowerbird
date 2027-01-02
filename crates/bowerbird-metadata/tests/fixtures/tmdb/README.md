# Made-up TMDB answers

Every file is synthetic: each name, id, date and number is made up, and no value is taken from an answer TMDB gave. Only the format and the genre words are TMDB's, from its [API reference](https://developer.themoviedb.org/reference/intro/getting-started). A new file is written the same way, never recorded. Films have ids from 9300001, shows from 9400001, and IMDb ids start with `tt99`, far above any real one.

`tests/replay` serves a file by the name it gives the call. What a missing or wrong field does is tested on answers built in `bowerbird-metadata-api`'s `tests/format.rs`. `tests/tmdb_live.rs`, run by hand, compares the format with the real TMDB.

| Files | What they cover |
| --- | --- |
| `*velvet_quarry*`, `*9300001*` | Release dates of every type in four countries; a second result with no votes or poster |
| `*the_glass_orchard*`, `*9300003*` | A remake of the same name; TMDB lists the older film first even for the remake's year |
| `*zoe*`, `*9300004*` | A name with an accent, a French original name, a namesake of another year |
| `*salt_ember*`, `*9300005*` | An `&` in the query, spelled "and" in the answer |
| `movie_9300006.json` | A stand-up special, by its keyword |
| `*the_long_harbor*`, `*9400001*` | 22 seasons and specials over two requests; an episode in the future; a season listed and not served |
| `*tin_compass*`, `*9400002*` | A special before the first season, an episode with no name, unknown running times, a season announced with no episode |
| `*paper_comet*`, `*9400003*` | An anime with a Japanese original name and its romaji among the alternative titles |
| `*nightly*`, `*9400004*` | A canceled talk show, daily, numbered by season |
| `*cold_reactor*`, `*9400005*` | A miniseries, and a second show of the same English name |
| `*the_ledger*`, `*9400006*` | Two shows of one name and one with a country after it; a third only the search with its year lists |
| `*la_casa_del_reloj*`, `*9400007*` | A show asked for by its original name, which is another show's name |
| `*9400008*` | A show with no TVDB or IMDb id and no genre |
| `search_movie_none.json` | A search that finds nothing |
