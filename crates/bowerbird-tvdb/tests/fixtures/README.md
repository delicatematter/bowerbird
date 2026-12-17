# Made-up TheTVDB answers

Bowerbird's tests have no key, so each file is synthetic. The shapes follow TheTVDB's API v4 description (`swagger.yml`, version 4.9.0) where the live API agreed with it, and the live API where it did not (checked 2026-12-15). Every show, name, id and date is made up. `src/testing.rs` serves them back to the client.

| File | Call | Shape |
| --- | --- | --- |
| `login.json` | `POST /login` with the made-up key | the bearer token |
| `login_refused.json` | `POST /login` with any other key | 401 |
| `unauthorized.json` | any call without the token | 401 |
| `search_harbor_lights.json` | `/search?query=harbor lights&type=series` | an anime known by its English translation, and a namesake with `null` lists |
| `search_unknown.json` | `/search` for any other name | no show |
| `remoteid_700001.json`, `remoteid_tt9000001.json` | `/search/remoteid/{id}` | the show by its TMDB and IMDb id |
| `remoteid_unknown.json` | `/search/remoteid/{id}` for any other id | nothing |
| `series_slug_harbor-lights.json` | `/series/slug/harbor-lights` | the base record of show 900001; any other slug gets `not_found.json` |
| `series_900001_extended.json` | `/series/900001/extended?meta=translations&short=true` | seasons in the aired, DVD, alternate, regional and an unknown order; in `translations`, the English name followed by an English alias (`isAlias`), and the English overview |
| `series_900001_episodes_official_eng_page_{0,1}.json` | `/series/900001/episodes/official/eng?page=N` | the aired order over two pages, with a special, a name with a leading space, a `TBA` name and a `null` one; the show's fields and `episodes` side by side in `data`, as a language in the path gives them |
| `series_900001_episodes_dvd_page_0.json`, `..._alternate_page_0.json` | `/series/900001/episodes/{dvd,alternate}?page=0` | the same episode ids in other seasons and numbers |
| `series_900001_episodes_regional_page_0.json` | `/series/900001/episodes/regional?page=0` | an order a season names that lists no episode |
| `not_found.json` | an unknown show or order | 404 |

`links.next` is documented for paged lists only; the episode pages carry it as the search does.
