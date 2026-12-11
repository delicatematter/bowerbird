# UI

### No router, component or state library
**Chose:** React alone: a few lines over `history.pushState` for routes, a `useLoad` hook per page, plain CSS with the brand colours as variables in `style.css`.
**Over:** react-router, a data-fetching library, a component kit.
**Because:** the pages are a handful of routes that each read one or two operations; the libraries would outweigh the code they replace and pin us to their upgrade cadence.
**Revisit if:** pages start sharing cached data or need nested layouts and loaders.

### The Library pages through `title_list`, no virtualised grid
**Chose:** 60 Titles per request with "Show more", and `content-visibility: auto` on each card.
**Over:** loading every Title and virtualising the grid; the `before` cursor `job_list` and `event_list` page with.
**Because:** a scan adopts hundreds of films at once; paging keeps the first paint one small query, and the browser skips layout for off-screen cards without a windowing library. Offset and `total`, not a cursor: the order is by name, so a cursor would carry (name, year, id), and "Show more" needs the total.
**Revisit if:** someone scrolls past a few thousand cards and it drags; offset paging is fine while the list stays in the thousands.

### Words a person reads, not the vocabulary
**Chose:** labels in `ui/src/words.ts`: film, show, season, episode, "In library"; code and JSON keep Title, Part and the state names.
**Over:** showing the vocabulary's terms and state names as they are.
**Because:** people know these words: Title and Part are model words. One file keeps every label in one place.
