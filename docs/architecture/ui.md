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

### A new Want's Scope is previewed in the browser
**Chose:** `title_lookup` fetches the show's episodes without storing anything; the browser counts which fall in the chosen Scope. An existing Want previews with `want_rescope`'s plan.
**Over:** a `plan` on `want_add`, or adding the Want paused and re-scoping it.
**Because:** the episodes exist only after match, so a plan on `want_add` would have to match too; a paused Want left behind by a closed tab is litter, and the worker could match it first. Counting a Selection over known episodes is a few lines; `future` cannot change the count before saving.
**Revisit if:** the Scope rules grow beyond Selection membership (e.g. a Part's state decides), when the browser's count would drift from the store's.

### Posters load from TMDB's image host
**Chose:** store the poster's full URL on the Title; the browser fetches it from `image.tmdb.org`.
**Over:** proxying or caching images through Bowerbird.
**Because:** no image storage, no bandwidth through the binary; TMDB serves them from a CDN. The browser falls back to the initials placeholder when there is none or it fails.
**Revisit if:** the UI must work offline, or the browser should not reach a third party.

### Words a person reads, not the vocabulary
**Chose:** labels in `ui/src/words.ts`: film, show, season, episode, "In library"; code and JSON keep Title, Part and the state names.
**Over:** showing the vocabulary's terms and state names as they are.
**Because:** people know these words: Title and Part are model words. One file keeps every label in one place.
