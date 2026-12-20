# UI

The rules every page follows are in [design-language.md](../design-language.md). This file keeps the decisions behind them.

### No router, component or state library
**Chose:** React alone: a few lines over `history.pushState` for routes, a `useLoad` hook per page, plain CSS with its tokens as variables at the top of `style.css`.
**Over:** react-router, a data-fetching library, a component kit.
**Because:** the pages are a handful of routes that each read one or two operations; the libraries would outweigh the code they replace and pin us to their upgrade cadence.
**Revisit if:** pages start sharing cached data or need nested layouts and loaders.

### The Library reads every held Title once, no virtualized grid
**Chose:** `everyHeld` reads 60 Titles by Recently added, then the rest at 500 a request, and draws them as they come; the page draws 60 more cards as its end nears, and `content-visibility: auto` on each card (#2794).
**Over:** a request per filter, sort or name change; loading every Title before the first card; virtualizing the grid.
**Because:** a filter change waited on a server round trip, and Organize read the list twice and again per filter. At about 5,000 Titles the first card shows in 0.3 to 0.8 s; the whole list takes about ten requests and 3 s, most of it building each row (`want::titles`, `held_rates`, `titles_to_place`). The first cards draw from the first request, and every change after the load is in the page.
**Revisit if:** a library reaches tens of thousands of Titles, and the whole read or its memory drags.

### A new Want's Scope is previewed in the browser
**Chose:** `title_lookup` fetches the show's episodes without storing anything; the browser counts which fall in the chosen Scope, with `Scope::includes`' rule that specials join `all` only when asked. An existing Want previews with `want_rescope`'s plan, and reads No change only when the plan's `change` is null: New episodes moves no Part (#2428).
**Over:** a `plan` on `want_add`, or adding the Want paused and re-scoping it.
**Because:** the episodes exist only after match, so a plan on `want_add` would have to match too; a paused Want left behind by a closed tab is litter, and the worker could match it first. Counting a Selection over known episodes is a few lines; `future` cannot change the count before saving.
**Revisit if:** the Scope rules grow beyond Selection membership (e.g. a Part's state decides), when the browser's count would drift from the store's.

### Pages follow the Live stream, and re-read what an Event names
**Chose:** one server-sent events stream; `useLoad` loads a page once, then re-reads it when an Event names something it shows, a Nudge says a Job moved or a Download appeared or changed state (a Title page counts a Part queued or downloading by it), or the stream says `reload`. Download progress comes in the Nudge and goes straight into every bar, shown as the client reported it and how long ago; nothing moves between Nudges. The Live read's `downloads` Nudge only redraws: no page re-reads on it, and the Downloads page draws it over its `download_list` rows, which it re-reads only on an Event or a Job moving. A Media path's scan is served by `media_path_list`'s `scanning`; the `scan` Nudge only starts the re-read, since a page opened after it never saw it. Values are kept per load key, so a page come back to draws at once. A re-read comes 150 ms after the first change and then at most once a second while changes keep coming (`rereader`); components on one key share each read, and one drawn within that second of a read with no change since takes it, so a page asks each question once (#2836).
**Over:** a websocket; patching page data in the browser from Event payloads; polling.
**Because:** the stream only flows one way, and SSE is a plain authenticated GET the browser reconnects and the auth layer already covers. Re-reading the operation keeps the server's logic (counts, states, sort order) in one place; mirroring it in the browser would drift. Activity is the exception: an Event is its own line, so it is prepended as it arrives.
**Revisit if:** re-reads per Event show up in load. At 565 Titles being matched the Library re-reads its page about once a second, each a few milliseconds of server time.

### A Live stream down is quiet, then polls
**Chose:** reconnect with backoff from the last Event seen. While down, every page re-reads every 20 s. The line under the header says "Connecting…" only after 15 s down. A planned restart shows at once: the line counts the server's `restarting` Nudges, then says "Connecting…". It says "Back online" when `system_info` answers (after a countdown, only with a new `started_at`), and goes 1 s later. 60 s without an answer is "Offline". If `system_info` answers while the stream stays down, the line goes and the 20 s re-reads carry on.
**Over:** a connection indicator always on; a dialog for the restart; counting down on the browser's clock.
**Because:** a blip should go unseen, but a restart someone asked for should not. Only `started_at` tells the new process from the old one.

### One Live stream per browser, in a SharedWorker
**Chose:** a SharedWorker (`live-worker.ts`) holds the only stream and passes its messages to every tab of the origin; a browser without SharedWorker (Chrome on Android) opens one per tab. The stream stays open while any tab is signed in, hidden ones included.
**Over:** a stream per tab, closed a minute after the tab is hidden; one leader tab sharing over a BroadcastChannel.
**Because:** browsers allow six HTTP/1.1 connections per host, shared by all tabs, and a stream holds one for good. Six tabs' streams leave calls queued until a hidden tab lets go. One stream leaves five for calls whatever the tab count. The SharedWorker lives as long as any tab and dies with the last, so nobody hands over and nothing leaks; a leader tab needs an election, a handover when it closes, and is throttled when hidden. The SharedWorker's URL carries a content hash, so after an upgrade tabs still on the old bundle keep the old SharedWorker and its stream until they reload: two of six connections, harmless.
**Revisit if:** the server speaks HTTP/2 (no per-host limit), or a browser we care about drops SharedWorker.

### Posters load from the Metadata source's image host
**Chose:** store the poster's full URL on the Title as the source gives it (TheTVDB's or TMDB's image host); the browser fetches it from there.
**Over:** proxying or caching images through Bowerbird.
**Because:** no image storage, no bandwidth through the binary; the image hosts serve them from a CDN. The browser falls back to an empty graphite cover when there is none or it fails; the name drawn on it read as a genre beside the Title's own name (#2023).
**Revisit if:** the UI must work offline, or the browser should not reach a third party.

`ui/scripts/narrow.mjs` fails when a Library card's poster does not load. The app's Content-Security-Policy lets scripts, styles and fonts come only from Bowerbird, since the Session sits in local storage, but images from any https host, since the image hosts are the metadata sources'; `Referrer-Policy: no-referrer` keeps a poster's request from naming the instance.

### Fonts ship in the binary
**Chose:** Inter Tight, Inter and JetBrains Mono from the fontsource packages, the latin subset of each variable font only, in the binary. All three are under the SIL Open Font License 1.1, which allows bundling with any software.
**Over:** a font CDN; the system font stack.
**Because:** the look (#514) is set in these faces, and the UI fetches nothing from another host but posters. Latin only keeps the binary small; other Adapters fall back to the system font per glyph.
**Revisit if:** titles in other Adapters look wrong beside the latin ones; add that subset's file.

### Words on pages

The project (#369): pages read like a control panel, not a narrator. A page shows names, states, numbers, times and actions.

- The same state word everywhere.
- A count says what it counts. A reason is a short phrase with its numbers.
- Wants' head counts the shown state tab and names it unless it is All: "0 Wants · Open" (#2440, `ui/scripts/wants-page.test.ts`).
- A line never ends on a separator (`dotJoined`). Two times side by side each say what they measure: "Stalled for 3 d · reported 26 s ago". `ui/scripts/miss-reasons.test.ts` holds it for a miss.
- A fact that was a sentence becomes a labeled value, a table column or a short reason. When no operation gives the value, the page leaves it out and an issue asks for it.
- Empty states are one short line and one action ([below](#an-empty-list-reads-one-way)). Buttons are a verb and an object.
- Kept as sentences: an error a person must act on, and a destructive action's consequence in one line.
- No operation names. An error shows its message, capitalized, and a link where the page knows the fix; `hint` is for agents. The red box (`ErrorBox`) shows the whole message as text. Only an error beside a control, with no room, shows its kind for an `unavailable` or `internal` one (`errorWords`) and the message behind a question mark. A product decision. An answer with no error body reads its HTTP status (`refused`).

This says what a page shows. How to word it: [writing.md](../conventions/writing.md).

`ui/scripts/copy-check.mjs` runs in CI after the UI build and fails on any string in `ui/src` over twelve words that `ui/scripts/copy-allow.json` does not list with a reason. It also fails on a string of three words or more that reads as prose (a full stop, a joining word, an aside, a verb from a short list): short sentences slipped past the length limit, and narration is mostly short. `--max 5 --list` prints the copy inventory. It also fails on page text naming an operation, on JSX text holding a key such as `media_path` outside a `<code>` (#1655), and on any read of a `hint`. It sees one literal at a time, so a sentence built with `+` or `.join` slips past it. It also holds page text and every tooltip to the writing guide's swap table and tooltip length ([writing.md](../conventions/writing.md#the-check)).

### A moment reads one way
**Chose:** `momentLabel` (`ui/src/words.ts`) and `When` (`ui/src/common.tsx`), which ticks and shows the full time on hover, for every past or coming moment on every page. A past one reads ago for a day ("3 h ago"), then its day and clock ("13 Dec 16:31"). A coming one reads in seconds or minutes within the hour ("in 15 min"), then "today 17:33" or its day and clock. A moment something waits for (a next run, a next search) reads "now" once passed. One fact shows once per page. `ui/scripts/one-moment.test.ts` fails on a page that formats a moment itself.
The one exception is Compare's read-to (`clockLabel`): a position in history, not a moment something happened, so it reads as a clock time (#2906; Rule 5.13).
**Over:** a bare clock time, which read as current for a run eight hours old; "in 23 h"; a bare date.
**Because:** #1887: one search read "searched 23:33" and "22 s ago" on one page, and a last run at "15:16" with no day read as current.
**Revisit if:** a page needs exact times, such as a log; then it shows them in a column, not a second form beside this one.

### A size and a duration read one way
**Chose:** `durationLabel` in `ui/src/words.ts`, the form of the server's `Running::words`: the largest unit and the next ("2 h 11 min", "3 d 4 h"). `spanLabel` reads a served Span through it. A size goes through `sizeLabel` ([vocabulary.md](vocabulary.md), Size), and a served word through `Size::measured`, both in powers of 1,000. `ui/scripts/one-duration-size.test.ts` holds the pages to it. A download reads its whole torrent and a file only itself, so the two differ by what placing skipped (a sample, an .nfo).
**Over:** a Span as served ("2h10m") or minutes alone ("131 min") on a page.
**Because:** #2100: a Profile Check read "2h10m" beside its Levels' "2 h 10 min". A field's value stays as typed (`15m`), since that is what the setting reads; MCP and CLI answers keep raw values.

### An empty list reads one way
**Chose:** `Empty` for every empty list, its line "No" and what it lists ("No wants", "No Tokens"), with at most one action, a button. A filtered list with nothing in it is `NoMatches`: "Nothing matches" and the page's one Clear filters. `FilterChips` offers Clear filters for two chips or more, and only while the list has rows. A search with no answer reads "Nothing found". A list with nothing in it at all shows `Empty` alone: no filter, sort or state tab. The Library keeps its Media path tabs, where Unmatched lives; a Media path's tab is no filter, so an empty one reads `Empty` (#2454); Wants keeps its tabs while a closed Want exists, and its empty Open tab then reads "No open Wants" (#2468). `ui/scripts/empty-lists.test.ts` fails on another literal title for `Empty`, on "Nothing matches" outside `NoMatches`, on two Clear filters on one page, and on a filter beside a list with nothing to filter.
**Over:** each page its own line ("Nothing wanted", "Library empty", "None"); a Clear link beside the chips and a Clear filters button below them.
**Because:** #1891: the pages read four ways, and the Library showed two Clear controls at once. #2204: an empty Wants page offered tabs, a name filter and a sort with nothing to apply them to.

### Settings subpages edit through Fields and one Draft
**Chose:** `ui/src/fields.tsx` draws an input per Field shape, labeled with its whole key (#1805); a nested key sits under its group as YAML nests it, the group and section named in words ("Rate limit", `groupWords`) and so is a choice's value (`choiceWords`: `radarr_metadata` reads "Radarr's metadata service", the stored value unchanged). A name the schema gives a choice (`Field.choice_names`, from a `oneOf` branch's `title`) wins, so a language reads as `language_words` names it in a reason (#2078). A Media path's empty `filesystem` reads its default, Plain; Probe beside it reads the folder's filesystem into the choice (#2946). Every edit of a subpage's own settings waits in one Draft, its Field or Schedule row marked as edited, until Save (top right and bottom, only while something changed) sends one `settings_save`; Enter in a field does the same. Cancel beside it, or Escape in a field, empties the Draft. An item of a list is edited in its own form (below), which holds a Draft of its own with its own Save. Errors show beside their keys, a list row's on its row (#1474). A list drawn as raw JSON lists each refusal inside it below the input, with its key; a group shows its own (#1602). The rest stays as typed. A link away, from the header too, or Back asks once, a Schedule edit included (`schedules-page.test.ts`); a reload asks through the browser. An Adapter's source text stays a plain text area. A key a save restarts for says Restarts beside its input, with `Field.restarts` behind its question mark. An unset group's Edit opens its keys and drafts nothing until one is typed in; its Remove follows its keys, so a second click where Edit was removes nothing (#2200). Every type with two or more keys names its order in `x-order`, the order a person fills them in (#2317).
**Over:** a form per page; saving each field as it changes; serde_json's `preserve_order` for key order, which would change the order of every map Bowerbird writes.
**Because:** the project (#389): everything a field, keys as in YAML, one Save; group names (#842) and choice values (#872) in words, keys whole as in the schema. Built-in Profiles show as rows too: saving one makes a Config Profile of its id. #1302: a restart is the named exception, so the page names it; the reason comes from `settings_get`, so a person and an agent read the same words. A list row's error sits on its row because `settings_save` names the row or its key (`levels.0`), never the list.
**Revisit if:** a key needs an input its shape does not give (a duration typed as `1h`); then a shape, not a page.

### A Field's Origin is one word beside its key
**Chose:** `originMark` (`ui/src/field-marks.ts`) gives each simple Field one word after its key: Default, File or Pinned, with the file's path or the reason behind a question mark. An environment or flag Origin pins its key, so it reads Pinned. A Config item serves no Origins, so a key it leaves out reads Default. A Field serves its `default` wherever Rust has one, as a Profile's `choose_after` does, so the input shows the value in force. A new item holds only its required keys. A disabled input is dashed and groundless. A key never wraps: the key column is the page's widest key and its marks, measured by `useKeyColumn` (`ui/src/key-column.ts`) on the Settings page, and a phone stacks key over control, where the marks may drop under a long key. A Field with a default and no mark holds the word's room unseen. A select is at most 16rem and cuts a long option; in a row it narrows before Reset leaves its line (#2453, `media-path-widths.test.ts`).
**Over:** the Origin as a caption beside the input; a default drawn as placeholder gray; a new item written with every default; a fixed 210px column a long key wrapped in, with its Origin under its last line (#2179).
**Because:** #2008: the caption wrapped under the input and moved it. Placeholder gray read the same as an example and a disabled field, and a placeholder showed `1d12h` where `1h` applied. Defaults written into a new item stop following the default and lose the mark. #2617: a wrapped key read as two keys, and each section's column started at a different x. One column per page costs a measure on every Settings change; a page with one very long key gives its controls less room.

### A refused value is one `FieldError`, under its input
**Chose:** `FieldError` (`ui/src/fields.tsx`) draws every refused value on Settings pages, in dialogs, on sign-in and in a list's typed filters (#2320): under its input, capitalized, the input keeping its width; in a table cell it adds no width, so no column moves; under a Title's tag box it lies over the gap below the chips, so no chip moves (#2461). Each says what the field takes, with its bound ("At most 64 characters"); the server's `ValidationError` too ("an absolute path, like /library/movies"), never "must", held by `a_refusal_says_what_its_field_takes` (#2102). Every form with a required input sets `noValidate`, and sign-in says Required itself. Save shows no count of refusals. `ui/scripts/field-error.test.ts` fails on a refusal drawn anywhere else.
**Over:** each form's own place and case; the browser's bubbles; "N not saved" beside Save.
**Because:** #1886: one refusal read three ways across forms, and the count named the edits "N changed" was already counting. Each refusal shows at its field and Save stops at the first.

### A Config item left out is one `ItemTrouble`
**Chose:** a Config item the running process leaves out reads Ignored, or Not valid YAML when it does not parse, through `ItemTrouble` (`ui/src/common.tsx`) on every row that lists one. It brings its own space before the word. `ui/scripts/item-trouble.test.ts` holds it.
**Over:** each row drawing the pill itself.
**Because:** #2117: four rows each drew the pill flush against the name or state before it, so a Tracker read "Not set upignored".

### Red is a refusal; a state reads with color off
**Chose:** the error tokens (`--red`, `--redhi`, `--red-dim`, `--red-ground`) draw only a refusal, trouble or danger. A Draft's edit, a pressed filter, a Switch that is on (a light track, a dark knob) and the current nav or Settings entry are `--ink`; the focus ring is `--beam`. A download in progress is `--beam`, a wanted frame's edge `--dim`, and a Level's target and a notice's edge (the Notice and a page's own notice line, such as Account's Revoked) `--ink`. Every state also differs from its opposite by shape, fill, weight or a glyph, so it reads with color off: on and pressed are filled, current is edged, focus is a ring, a Kind is its mark's shape, fetching is striped, a target stands taller or is a diamond. Held by `ui/scripts/color-off.test.ts`.
**Over:** red for changed, on and current, fetching, wanted, target and a notice; a lighter shade for pressed; a new accent color, which waits on a theme.
**Because:** #2003: a valid edit read as a fault, and a pressed filter looked like an unpressed one in grayscale. #2085: an on Switch and the current page read as faults. #2112, #2079: with color off the Switch and the kind mark were not drawn at all. #2154: a download in progress, a wanted episode and a saved form read as faults. #2198: with color off a caret drew as a bar, open or closed; the logo vanished; a held frame's number was Canvas on Canvas.
**Revisit if:** the theme gains an accent; on, current and focus may take it, and still need their shape.

### A typed name is made valid as it is typed
**Chose:** every new-name field makes the typed text valid with `typedName`, so only taken is refused.
**Over:** lowercasing and joining only, then refusing what is left beside the field.
**Because:** #1911: the field changed half of `My 1080p (small)` and refused the rest, so the person saw their name edited and still refused. Dropping a bracket loses nothing a file name could keep.
**Revisit if:** names may hold signs the server refuses today; then the server's rule changes first.

### Save and Cancel are one control
**Chose:** `SaveCancel` (`ui/src/save-cancel.tsx`) draws every Save, with Cancel beside it; `ui/scripts/save-cancel.test.ts` fails on a Save button drawn anywhere else. A page's Cancel empties its Draft without asking; a dialog's still asks once when something is unsaved, since Escape and a click beside it close it too. On a `FormPage` Save follows the fields; a tool that is not a field (a Tracker's Remove) goes in its `after` slot, under Save.
**Over:** a Cancel added page by page; a tool between the fields and Save.
**Because:** the project (#1822): a page showed "1 changed" and Save with no way back. One control means no page can draw one without the other. A page's Cancel loses only edits still in view, and asking would make it two clicks. #2199: with Check above it, Save read as part of Check.

### A Secret is one masked field; a required value has an asterisk
**Chose:** the Secret field of [rule 19](../design-language.md). A typed value replaces the Secret. In a list of connections the `Secrets` column (`ui/src/secrets-column.tsx`) names each stored Secret in code text instead of marking it: a wrong shape is refused at save, on its field. A × removes a stored one (`SecretInput`). A password typed to sign in or change it is stored nowhere, so it stays a plain password input. A value the person must give (`mustGive`: the schema's `required`, with no default, not nullable, not pinned) has an asterisk after its key; an emptied required text is refused as missing on both sides.
**Over:** Set, Replace and Remove as separate controls; a mask the length of the value; a state pill or a placeholder such as "32 hex characters" beside the field.
**Because:** a product decision. `secret_list` serves only whether a Secret is set, so a fixed mask needs nothing more from the server, and its length tells nothing.

### A Settings row or group head has one question mark
**Chose:** a state word (Default, File, Pinned, Restarts) starts with a capital. A row's or group head's `?` stands after its state words: it holds the key's help, then each state's, one per line. Without a state word the key's own `?` stays beside the key. `StateMarks` in `ui/src/fields.tsx` draws it; Restarts sits beside the key, not after the input. `ui/scripts/settings-help.test.ts` fails on a second `?` or a lowercase state word on any Settings page, with every state a row or group head can have.
**Over:** a `?` after each of the key, its Origin and its Restarts (`OIDC ? Restarts ?`, `auth.oidc.issuer ? pinned ?`).
**Because:** the project (#2699): two question marks side by side on one line, and a state word in lowercase beside one in capitals.

### An explanation shows only from a question mark
**Chose:** one `Help` (`ui/src/help.tsx`): a question mark after the thing it explains, whose tooltip opens on hover, keyboard focus or a tap, above or below that thing's row (its field, header or table row, else the box of its line, so a button beside the mark stays clear). The tip takes no pointer and closes as the pointer leaves the mark, so a control it covers in the next row stays in reach (#2012). Its text comes from one dictionary, `ui/src/hints.ts`, by id: a setting's whole key, a Config key after its kind (`tracker.site.proxy`, `HintScope` in `help.tsx`), or a short dotted name; an id with no entry draws no mark (#2964). A fact the page holds (an error, a reason the server gave) is passed as `text` instead. `ui/scripts/hints.test.ts` fails on a hint written in a component and on an id no component reaches. A fact shown nowhere else on the page (a Level) is behind the mark too; a film's release dates are shown as a fact instead (#975). The out date shows once on a page, labeled Out (#1907). A file's path and headers are details, not help: the same `Help` drawn as an "i" named "Details of …" (#1890). A mark's name says what it sits beside, row included ("About Hard link on films"). A Media path's mark says what its first placement method is and costs, or why the check failed. The mark stays on the line of what it explains: it never wraps away from it. Hover text without the mark is the browser's `title`, only for the longer form of what is shown (a full time, path, hash or a caller's id behind their name), an icon button's name ("Reset to: 10 per minute"), and the words of the header's Warnings count ("3 open Warnings"). `ui/scripts/help.test.ts` fails on a tooltip or hover handler outside `help.tsx`, and on a `title` that is a sentence or reads an explanation's field (`description`, `reason`, `message`, …).
**Over:** one `Tooltip` for all hover text, explanations included, on any anchor (#563); a hint line under each field; a Field's doc comment as its tooltip, which agents read too.
**Because:** the project (#544, #946): the page stays free of explanation, and an explanation always sits behind a question mark, so a tooltip never appears where no mark promised one. The project (#2964): the hints must be fetched from one dictionary, not hard-coded in components, and a key that says it all needs none; a doc comment written for agents could not drop a self-explanatory key's text, nor say where in Sonarr a value is. The doc comment stays for agents (`described.rs` fails on a key without one). The copy check fails on a hint over 60 characters (#974). A tip's text cannot be selected: a control in reach matters more than copying a tip. The cost: a `title` shows nothing on keyboard focus or touch, which is acceptable only because it repeats in full what the page already shows or names an icon whose `aria-label` says the same.

### A refused value says what its Field takes
**Chose:** one wording from the Field ("a whole number, at least 0", "one of btrfs, xfs, zfs, plain"), served as the Field's `expects`, not kept in `words.ts`. The form shows it beside a changed value once the person has left the field, not on opening a form (#2200). A refusal judged in the browser waits the same way, until its field is left or its form sent (#2433, #2467): a Draft's `tried` is that send, even one `ready` keeps from saving. A Title's tag refuses on the key that passes its length (#2461), and a Level's min over max as its handles cross (#1886). `settings_save` checks every setting and Config item against its Fields before the Rust type parses it and refuses with the same words. A number field is a text input, so "abc" stays as typed. A new value or a reset drops that key's error.
**Over:** serde's message ("invalid type: string, expected u32"); checking only in the browser.
**Because:** #491: a Rust type name tells the operator nothing, and an agent calling `settings_save` gets the words a person sees.

### A refusal of a value as saved goes at any edit of its item
**Chose:** after a refused save, a refusal of a value the person changed stays until that value changes. A refusal of a value still as saved goes at the next edit of its item (#1861).
**Over:** each refusal waiting for its own value to change; every refusal going at any edit.
**Because:** `settings_save` judges an item whole, and a value as saved passed before. Its refusal is about how it relates to an edit, such as a Media path another now lies inside, so the edit may answer it. The cost: a refusal still true, such as an unset Secret, hides until the next save names it again.
**Revisit if:** `settings_save` names the value a refusal relates to.

### An empty input shows a value in its form
**Chose:** every typed Field serves `example`, a value in the form it takes, and its empty input shows it (#1805). A Span, Rate, Percent or Frequency has its shape's; a text or a number takes its key's `#[schemars(example = ...)]`, which agents read in the schema too. `every_typed_key_has_an_example` fails on one without. An Adapter has none: no page edits it.
**Over:** the default, or `unset`, as the placeholder; a hint line under the field.
**Because:** a product decision. A default is shown as the value already; an example is what to type.

### A list is rows; Add and Edit open the thing's own form
A list of things (Compare connections, Jellyfin servers, users) is rows with nothing editable in a row, `Add` at its head, and the row's actions at its end. Add and Edit open the same form: `Dialog` (`ui/src/form.tsx`) for several fields, `FormPage` at its own address for a thing with sections (a Tracker at `/settings/trackers/<id>`); a page that sets single values stays one form.

**Chose:** each form holds its own Draft and saves alone; Cancel, Escape and a click beside a dialog ask once when something is unsaved. A confirmed Remove on any row saves at once.
**Over:** every item drawn as an open form beside the others with one page Save (#491, #842); a dialog per page with its own look; a page per thing, a Media path included.
**Because:** a product decision. A form apart from its list keeps a page to rows a person scans. A dialog is enough for a few fields, and leaves the list in view; a Profile's Levels and its Check need a page's width and an address to link to. A save per form means a half-edited second item never rides along with the first.
**Revisit if:** a thing outgrows its dialog; then it moves to a `FormPage`, not a taller dialog.

### Media paths are a board, a column per Kind
**Chose:** `MediaPaths` draws one column per entry of `RULE_KINDS`, stacked on a narrow screen. A column lists the Media paths with a rule for its Kind as cards, in Config's order, numbered within it; it ends in the Kind's Default card. The Default's own untagged rule, last in its column, is not drawn again as a card. A Media path with no rule that is no Default sits under the board in the red Unsorted tray; dragged onto a column, it opens its editor with one rule of that Kind (#2946). ↑ and ↓ move a card past its neighbor in its column, in the one order (`movedPast`); Change on a Default card picks another in place; both save at once, one after another, and go into the page's unsaved Library item too. Covered is served: a card's from `covered_by`, a Default card's when `takes_untagged` sends its Kind to a Catch-all above it (#2205). A control on a Media path's second card names its column, so no two controls share a name (#1890).
**Over:** one ordered table with a Films and Shows line above it and the Defaults as selects in the fields panel (#2107); sentences (C).
**Because:** a product decision. Where a film goes reads down one column; a third Kind is one more entry in the list. A Media path in two columns shows twice, and a move in one moves it in both, since placing keeps one order (placement.md). #956: arrows work by keyboard and on a phone with no drag code.
**Revisit if:** a Library holds so many Media paths per Kind that a column scrolls past a screen.

### Every page's head is one layout
**Chose:** `PageHead` (`ui/src/page-head.tsx`) draws the head of every list, settings and form page: one summary beside the heading (a count, the client's state, a filter), tabs on the line below. A Title's and a Want's poster head and Sign-in stay apart. `ListHead` draws a list's heading with its `Add` ending the line. A form's key breaks only after a `.` (`FieldKey`), its marks kept on its last line. A list of rows shows column labels only once it has a row, a Profile's Levels included. `ui/scripts/page-heads.test.ts` fails on a page drawing its own head.
**Over:** each page placing its count, tabs and Add itself; a key breaking anywhere, or at `_` too.
**Because:** #2007: the slot beside a heading held a count, a state or nothing; tabs sat on the heading's line on Warnings and under it on Wants; Add floated between headings. A break at `_` still cut a name in two (`delete_removed_` / `files`), and keys stay whole (#1805), so one breaks only between its sections.

### A Settings subpage reads one way
**Chose:** a subpage's one heading is its name in the side list. Every heading under it names what it holds, a list or a group of keys, never "Settings", and no two share a name: Account's user list is Users, its `auth` group Sign-in (#2462). Media paths' and Compare connections' headings carry a help mark, since neither name says what the list holds. A button that changes a value sits right after it, as Account's Edit and Change do. `ui/scripts/settings-layout.test.ts` holds the headings on every subpage, Compare connections' mark, and Account's buttons.
**Over:** a "Settings" heading above a subpage's keys; Account's buttons in one column at a set x (#2007).
**Because:** #2201: inside Settings, the heading said Settings twice. Edit sat 250 px from the name it changes, so it read as a control of its own.

### A page's one `h1` is its name; the browser title follows it
**Chose:** Not found draws its `h1` too. `ui/src/page-name.ts` writes the browser title from the `h1`, then the h1's `data-page` or else the lit header link, then Bowerbird: `Library · Settings · Bowerbird`. The header marks its lit link `aria-current="page"`, the one source of its look. `ui/scripts/page-names.test.ts` walks every route and fails on a missing `h1`, a title two pages share, or a header with no current link.
**Over:** a table of route names beside the headings, a second place a page's name would live.
**Because:** #2198: every tab read "Bowerbird", the current link was marked by look alone, and Not found had no heading.

### A list keeps fixed columns
**Chose:** `ColumnTable` (`ui/src/columns.tsx`) for a list drawn as several tables (a show's seasons) and for one whose cells swing in width row to row (Activity's Feeds, whose state takes the rest, a gap or failure under it): every column a set width but one, which takes the rest, under `table-layout: fixed`. Below 900 px a show's episodes stack instead, since the set columns leave a name no room. `narrow.mjs --widths 1440` measures every `ColumnTable` in Chrome.
**Over:** content-sized columns, each table sized to its own rows; set widths on every list.
**Because:** #2006: Pick Release sat 70 px apart from one season to the next, names were cut beside 800 px of empty row, and Feeds put its state across an empty column. #2459: a set-width state wrapped beside an empty notes column. One table already lines up its own rows, and a set width can cut what a content-sized column would show, so only tables that repeat or cells that swing take them.
**Revisit if:** a set width cuts a value people need: widen that column, not the free one.

### A new Media path goes last
**Chose:** Settings > Storage and onboarding add a Media path at the bottom of the order (`put`), its rule taking films and shows unless the person picks otherwise (#1945).
**Over:** first in the order, which with that rule took every new film and show ahead of the Media paths set up before; first with no rule.
**Because:** order is the only priority (placement.md), so last is the one place where a new Media path takes only what nothing before it takes. Adding one never moves where a Kind goes; ↑ does, when the person chooses it. A first Media path is also the last, so a one-folder Library still takes everything with no rule to write. With no rule, a second folder would take nothing until edited.
**Revisit if:** people mostly add a narrow Media path, such as one for a Tag, that should come before the catch-alls.

### A Schedule edits in its row
**Chose:** each Schedule row holds an `on` Switch and an `Every` box (`15m` as placeholder), under the Schedule's raw name in code. An edit joins the Settings page's Draft, so the one top-right Save, or Enter in the box, sends a `schedule_set` per edited row beside the page's `settings_save`; Escape puts the row back. A cadence that is not a Span of at least `1m` is refused in the row, with `spanError`'s words or `At least 1m`, and nothing is sent (#1807).
**Over:** an Edit dialog per row; a Save per row; a checkbox, which the page rules leave to the Switch (#959).
**Because:** a product decision. One Draft keeps one Save on a page that also holds `trackers.backlog_search`.

### A Tracker opens on its own page
**Chose:** Settings > Trackers is rows (name, state, Adapter, seeding, the Feed's last poll or Off, and a `site.on` Switch that saves at once, #1523); a row opens the Tracker's page at `/settings/trackers/<id>`, and Add Tracker the same page at `/settings/trackers/new`, whose first field picks an Adapter no Tracker uses yet and gives the Tracker that Adapter's id. The page is one Draft in sections, two columns on a wide window. Each top-level Field is a section; `ui/src/tracker-sections.json` places them in columns, and `every_tracker_field_has_one_section_on_its_page` fails on a Field it leaves out. `trackers.backlog_search` is on Settings > Schedules.
**Over:** a `FormPage` drawn from the Field list in order, like a Profile's; a dialog; a settings section on the Trackers page for the backlog search.
**Because:** a product decision. Named sections keep the sign-in, the Adapter, the Rate limit and seeding apart as more settings arrive. The backlog search paces every search, not one Tracker, and the list holds no input but the `site.on` Switch.
**Revisit if:** one section grows taller than the rest of the page together; then it gets a page of its own.

### Adapters are one table under the Trackers
**Chose:** built-in and added Adapters share one table under the Adapters headline of Settings > Trackers, Origin a column (#1820, #2659). The old list address `/settings/adapters` redirects to `/settings/trackers#adapters`; an Adapter's own page stays at `/settings/adapters/<id>`. Remove shows only on an added Adapter no Tracker uses. A Config file the load refused gets a row of its own, so it can still be removed.
**Over:** a Settings > Adapters page of its own; before that, an Adapters section on Settings > Trackers that held only the added ones.
**Because:** a Tracker picks from both, and the issue asks for every Adapter in the same rows. A refused file runs as no Adapter, so `adapter_list` alone would hide it.
**Revisit if:** Adapters gain actions that differ by origin beyond Remove; then the rows split.

### A Duplicate saves, then copies its fixtures
**Chose:** a Duplicate's save writes the item, then keeps each fixture on the copy (#1821). A refused fixture shows on the copy's page. Recent answers on a copy also list the Trackers of its built-in.
**Over:** a server operation that copies an Adapter and its fixtures in one store call; Recent answers from the copy's own Trackers only.
**Because:** a fixture is kept only on a saved Adapter, and both steps already exist as operations. A new copy has no Tracker yet; its built-in's Trackers give the answers it is repaired from.
**Revisit if:** fixtures are refused on copy often enough that a half-copied Adapter misleads.

### A Tracker is tested only on a click
**Chose:** Test in a Tracker page's head reads the saved Tracker's first Feed page (`indexer_test`, `feed: true`) and shows how many Releases it found, or Failed. The state word beside it gives the answer's word, from the re-read after the call. When Bowerbird does not call the Tracker (Off, Not set up, Paused, Sign-in held), or with unsaved edits, Test is disabled.
**Over:** testing when the page opens, as Compare connections do; a result word of its own beside the state word.
**Because:** a Test is a real call at a private site: it spends the quota and can sign in. A result word repeated the state word ("Working Working").
**Revisit if:** `tracker_list` stops reflecting a key's or session's last answer, so the state word no longer carries the result.

### A seeding condition is turned on with a Switch
**Chose:** in a Tracker's Seeding section, `seeding.ratio` and `seeding.seed_time` each have a Switch before their value, and their own question mark.
**Over:** a checkbox per condition.
**Because:** every on/off on every page is the one `Switch` (#959), and `switch.test.ts` fails on a checkbox. A Switch reads the same as `seeding.managed` above it.
**Revisit if:** the project asks for checkboxes here by name.

### The scan lives in the Library
**Chose:** no Settings page of its own for the scan and what no Title holds. The scan sits in the Library head, per Media path tab; what waits for a person is the Library's Unmatched tab, whose head has Scan for all. `/settings/disk` is an unknown address. A Media path's row in Settings > Storage shows no scan.
**Over:** Settings > On disk beside the Library; a redirect from its old address.
**Because:** the project's call (#967): two pages showed one Library. A scan changes what the Library holds, so it belongs on that page. The not-found page links to the Library.

### A removed Title's kept file links to its page
**Chose:** a `removed` row's reason links to the Title it was kept from, whose page offers Add (BEHAVIORS 1.7, #2444).
**Over:** an Add dialog in the row, which needs the Title's name and ids served on every row.
**Because:** `library_adopt` refuses a removed Title, so the row's own actions cannot take the file back; the Title page already offers the Add, with the kept files counted.
**Revisit if:** people miss the link and ask for a button.

### Words a person reads, not the vocabulary
**Chose:** labels in `ui/src/words.ts`: film, show, season, episode, "In Library"; code and JSON keep Title, Part and the state names.
**Over:** showing the vocabulary's terms and state names as they are.
**Because:** people know these words: Part is a model word; film, show, season and episode name a Title's kind. One file keeps every label in one place.

### One case rule on pages
**Chose:** sentence case for every label, state word, heading and sentence: only its first word starts with a capital. A product noun (vocabulary.md, "Case on pages") is a name and keeps its capital anywhere: "Matched 17 Titles", "No Tracker", "Pick Release", "In Library". A plain word is lower case mid-phrase: "3 downloads", "the download client". A Settings key, a field name and a Tag's own value show as they are, in code font. `copy-check.mjs` fails on a product noun in lower case, on a page or in a Rust tooltip (#2009).
**Over:** every noun in lower case mid-phrase, as the issue first asked.
**Because:** most pages already capitalized the product's nouns ("No Media path", "open Warning", "Add Tracker"), and the docs, operations and refusals spell them so. One spelling everywhere is the consistency the project asked for.
**Revisit if:** a page needs a product noun as an everyday word.

### `types.ts` is generated by a Rust test
**Chose:** a test in the binary crate renders every operation's input and output schema (the registry's, built from default settings), and the types the pages read outside an operation (the sign-in routes' answers, Nudges, an error body, `MetadataSettings`), as TypeScript into `ui/src/types.ts`, rewrites the file when it differs and fails; the file is checked in.
**Over:** `json-schema-to-typescript` or another npm generator in the Vite build; hand-written types.
**Because:** CI's `cargo test` already catches a forgotten regeneration, the UI build needs no binary, and no npm dependency joins the lockfile. The generator handles only what schemars emits, and owning it keeps the output readable: one name per `$defs` entry, which is the Rust type's.
**Revisit if:** the schemas start using keywords it does not handle (`allOf`, `prefixItems`), or two Rust types share a name across crates.

### The Library is what is held; `title_list` lists it by default
**Chose:** `title_list` returns only Held Titles (a live media file) unless `held` says otherwise; the Library page reads the default. A Title page opens whether Held or not; a Want's page and its Title's link to each other.
**Over:** listing every Title with an `available` count beside it, filtering in the browser; a default of both.
**Because:** the project's call (#340): something asked for with nothing on disk is not in the Library. An agent asking for the Library should get the Library without knowing a flag. A live file, not an `available` Part, is the test, so a Part gone `needs_help` in an upgrade whose old file stays is still held, and a gone file is not. A Title page that redirected to the Want while nothing was held left the Want with no way to its Title's Tags, Media path and ids (#548).
**Revisit if:** a page needs Held and not Held Titles in one sorted list with paging; then a sort key, not two calls.

### Five top-level pages; the rest under Settings
**Chose:** Library, Wants, Downloads, Activity and Settings in the header, and Warnings while one is open and not dismissed (#1830). Downloads lists what the client holds; its settings stay at `/settings/downloads` (#1868). Every other page at `/settings/<page>`. `/settings` opens its first subpage (`FIRST_SETTINGS`); every other unknown address shows NotFound. In Shadow, Compare takes Activity's place. `/activity` still opens, so links into it work. In Active, `/compare` shows NotFound. `ui/src/nav.ts` is the one UI file that asks the mode. `/settings/<page>?key=<setting key>` scrolls to that field and focuses it.
**Over:** a sidebar or nested router.
**Because:** the project's call (#337): the header holds what people use daily. A person looks for running downloads outside Settings (#1868).
**Revisit if:** a page under Settings becomes a daily one.

### Desktop first; a phone only must not scroll sideways
**Chose:** pages laid out for a desktop window (`main` up to 120rem); at a phone's width a page only has to fit, which `ui/scripts/narrow.mjs` checks at 390 px.
**Over:** designing and polishing each page for 390 px.
**Because:** a product decision.
**Revisit if:** the operator starts using Bowerbird mostly from a phone.

### A list's columns read the same labels at every width
**Chose:** every `.stack` table heads each column with its cells' `data-label`, the word a phone shows beside each value. The name column reads Name; on a phone the name heads the card. `settle()` in `ui/scripts/page.ts` fails any page test that draws a labeled cell under another header or none (#2371). `ui/scripts/column-labels.test.ts` reads the labels in Chrome at 390, 1024 and 1440.
**Over:** labels on a phone only.
**Because:** #1946: Media path rows read Order, Placement and Method at 390 px and had no labels on a desktop.

### Only `main` caps a page's width
**Chose:** `main` stops at `--max` (120rem); a page's content fills it. A cap no wider than a dialog (40rem) is a form's own, as on sign-in. `ui/scripts/page-width.test.ts` fails on a wider cap anywhere else.
**Over:** a cap per page (a Tracker's or Profile's form stopped at 72rem).
**Because:** #1873: at 1920 px a form's own cap left an empty band beside it while the header ran the full width.

### At a phone's width the account and placeholder are whole; long controls collapse
**Chose:** below 40rem the header holds the brand, the account link and Sign out on one row, and the search on a row of its own. At 900 px and below, the navigation takes a row whose entries wrap; it never scrolls sideways (#2209). From 901 px to 75rem the search also takes a row of its own, under the nav, since beside the nav its placeholder no longer fits. The search is never narrower than its placeholder; a long account name gives way, and only once the search is at its least. While typing, the key cap's room goes to the clear mark. The Library's toolbar keeps the name box and sort; the other filters sit behind one Filters button at every width (`FilterBar`, `ui/src/pages/Library.tsx`); the page head's tabs and the active filters' chips stay. Figures joined by " · " in a cell or a Wants card's fact go through `Joined` (`ui/src/common.tsx`): one span, with a no-break space before each dot (#2455). `ui/scripts/phone-width.test.ts` and `ui/scripts/header-search.test.ts` check it in Chrome.
**Over:** hiding the account name; a shorter placeholder; a drawer for the filters; a navigation row that scrolls; a narrower nav at 1024, which still left the placeholder 30 px short.
**Because:** #1931: a phone had no way to the account page, and the placeholder read "Search filr". #2209: at 390 px the scrolling row cut Warnings and hid its count and Settings, with no cue. #2011: eight rows of filters put the first poster at the bottom of the first screen. Loose text in a stacked cell is a flex item, so the cell's gap doubled the space around each dot and a wrapped line could start with one. #2204: at 1024 the placeholder read "Search films and sho", and typed text ran up against the clear mark.

### Settings subpages home each key by prefix, in a JSON file both sides read
**Chose:** `ui/src/settings-homes.json` lists each subpage's setting-key prefixes and Config kinds; a key lives on the page with its longest matching prefix. A Rust test (`settings_homes`) walks every key `settings_get` gives with default settings and every Config kind, and fails on one with no home or a prefix used twice.
**Over:** a list of every key in TypeScript; homing keys by section alone; a test in the UI's toolchain.
**Because:** prefixes put a whole section (`tmdb`) on a page while single `engine` keys go beside what they configure, and a new key under a homed section needs no edit. CI runs `cargo test`, not the UI, so the check lives where it runs; JSON is the one format both read without a parser of our own.
**Revisit if:** a key's page needs more than its prefix says.

### TMDB's notice in words, without their logo
**Chose:** a plain-text notice ("uses the TMDB API but is not endorsed or certified by TMDB") with a link to themoviedb.org, on the Metadata subpage and under the search panel's results. No logo, and nothing fetched at runtime. TheTVDB gets a linked credit in the same two places whenever shows come from `skyhook`: TheTVDB itself with a key, Skyhook (TheTVDB) without.
**Over:** their logo file in the repository; a mark drawn after it.
**Because:** their terms ask for the logo too, but its use rules (approved files only, unaltered) make a redrawn mark an alteration, and a vendored file brings terms of its own into the repository; the notice in words is what is clearly asked and clearly allowed (#330).
**Revisit if:** someone confirms the logo's terms allow shipping their file in the binary; then add it beside the notice.

### Dismissing a Warning is a write, logged as an Event
**Chose:** `warning_dismiss` records who and when on the Warning and logs `warning_dismissed`; the header's Warnings count and the Warnings page read `warning_list` with `dismissed: false`. Raising the Warning again clears it.
**Over:** a Nudge, or hiding it per browser.
**Because:** every other Warning change is an Event, and `warningsChanged` already re-reads on `warning_*`; an Event also leaves who dismissed it in Activity. Per browser would show it again on the next device.
**Revisit if:** dismissals become frequent enough to crowd Activity.

### Dismiss all is one call over every open Warning
**Chose:** `warning_dismiss` without `warning_id` dismisses every open Warning, as `cache_clear` and `refusal_clear` treat a left-out id; `undo: true` restores. Each Warning logs its own Event. The Warnings page lists what the navigation counts (`dismissed: false`) and has a Dismissed filter.
**Over:** a list of ids from the page; a loop of single calls from the page; one Event for the whole batch.
**Because:** the page reads 50 at a time, so its ids would leave the rest behind, and a loop is many writes that can stop halfway. An Event per Warning keeps each one's history and the one shape Activity reads. The cost: a Warning raised between the read and the click is dismissed unseen; the Dismissed filter shows it.
**Revisit if:** the page gets a filter narrower than dismissed or not; then the call takes that filter too.

### A Warning's answers are one component
**Chose:** `WarningAnswers` renders every Warning's answers, in its panel and on the Warnings page's row alike; one that asks first (a Profile, a confirmation) opens in place. A `file_gone` or `file_incomplete` whose Title has an open Want (`WarningDetail.title_want`) links that Want by its state. A kind that takes no answer carries the existing operation a person would run instead, never a second copy of it (#1883).
**Over:** the line linking to the Warning's page for answers that ask first.
**Because:** the same answer took one click on some rows and two on others (#611).

### The search bar answers from what Bowerbird knows at every key, and from the Metadata source after 500 ms
**Chose:** `title_search` with `local: true` at every key, never waiting on the network (about 3.5 ms from key to rows against 563 Titles); the metadata source half a second after the last key, a newer key canceling it. One list: local rows in their order, the metadata answer filling a row it shares in place (same TMDB id, else Kind, name and year) and adding the rest below, so nothing moves under the pointer; the highlighted row is kept by key, not position. The bar never lists the Library: a result Bowerbird has carries `known` (with `held`) and opens its Title, or its Want while nothing is held; a `removed` one reads Removed and opens Add. The results hang from the field and scroll away with it (#1873).
**Over:** `title_list` by name in an "In Bowerbird" group above the source's; a new operation for the local answer; merging in the browser by name alone.
**Because:** the project's call (#346): filters belong on the Library, the header finds titles. A mode on `title_search` keeps one operation and one result shape (`Found`) for both answers, so an agent asks the same way. Ranking (whole name, start, start of a word, by `title::comparable`) lives on the server with the names; the browser only matches rows.
**Revisit if:** the local answer needs more than 8 rows.

### Library filters run in the page, held in the address
**Chose:** name, tab, Tags (all of them), a resolution floor and the rest filter and sort the whole list the page read (`libraryView`, `ui/src/library-filter.ts`), each as `title_list`'s own filter does; a row carries `wants_better` and `warned`, so those filters need no request either (#2794). The page writes them to `/?name=…&media_path=movies&tag=…&quality=1080p` with `history.replaceState`. Wants has `want_list`'s `name` as a `want_list` input.
**Over:** a `title_list` request per filter change; pushing a history entry per filter change; Tags matching any of several.
**Because:** the page holds the whole list (above), and the Live re-read drops a Title that stops matching with no extra code. Replacing the entry lets a reload and Back from a Title return to the same view, without Back stepping through every keystroke. Several Tags narrow, as every other filter does. "At least 1080p" means every file on disk is, since a show half in 720p is not held in 1080p.
**Revisit if:** people want "any of these Tags", or a filter per season of a show.

### Library tabs are the Media paths
**Chose:** Everything, then one tab per Media path in the Library's order, named by its id and showing how many Titles the other filters leave under it, 0 included (#957). A Title is under the Media path `media_path_choice::choose` gives it: where its files are, else its pick, else the first rule it matches. A Title under none is only in Everything (#1125).
**Over:** the store placing them again in SQL, which nothing kept in step with `choose`; a tab per Tag a placement rule names (#787): with rules of several Tags no one Tag stands for a Media path; dropping the Media path filter as #396 did: that filter was where files sit, the tab is where a Title belongs, files or not; a tab only once a Title is under it: an empty Media path would vanish from the row.
**Because:** a product decision. The tabs are the places the person named, in the order they set. At 5,000 Titles, 50,000 Parts and 60,000 files (release build, median of 9) a held page with its counts took 218 ms with SQL placing and takes 62 ms with `choose`.
**Revisit if:** a Library has so many Media paths the row no longer fits, or a page with its counts passes 100 ms.

### The search bar asks `title_search` twice, film and show
**Chose:** two kind-specific `title_search` calls, `film` and `show`, at once.
**Over:** a kind-less search in the metadata crate; a kind toggle beside the field.
**Because:** one field must find both without a choice first; the source's calls are cached and rate-limited server-side, so two per pause cost little.
**Revisit if:** a Metadata source searches both Kinds in one call.

### The add dialog previews the Media path through `title_lookup`
**Chose:** `title_lookup` runs the Classifier on the fetched metadata and the Media path choice on an unsaved Title, whose fresh id is never stored, and serves the Media paths a person may pick in the order offered, each read-only or not (`media_paths`). The dialog lists them as served, the first writable one picked; `want_add` gets `media_path_id` only when the person changed it.
**Over:** adding first and showing them on the Want page; a separate preview operation.
**Because:** a person or agent should see where something lands before asking for it, and lookup already fetches the facts the Classifier reads. The choice reads only the Tags, so an unsaved Title answers the same as a stored one without files or a pick. Sending the Media path only when changed keeps a later Tag edit able to move a Title that has no files yet.
**Revisit if:** the Media path choice reads something only a stored Title has.

### A film's Profile reads in GB for its running time
**Chose:** where a film's running time is known (the add dialog, Want and Title pages), the numbers on its Profile's Level bars read in GB for that time (10.1GB, 22.7GB and 113GB for 151 minutes): the page scales `profile_list`'s `two_hours` sizes, defaults filled in, to its minutes. GB/h stays in Settings > Profiles; a show, whose episodes differ in length, keeps GB/h too.
**Over:** `profile_list` or `title_lookup` serving sizes for a running time.
**Because:** a collector thinks in file sizes (#785). The server already serves the sizes for one running time; scaling them is a multiplication, not a rule, and a second call per dialog, or sizes for every Profile in `title_lookup`, buys nothing.
**Revisit if:** a Level's size stops being linear in the running time.

### Removing states its consequence from a plan
**Chose:** `title_remove` with `plan: true` returns the file count and whether removing deletes them; the page asks with those words.
**Over:** the UI reading `engine.delete_removed_files` through `settings_get`.
**Because:** the operation that acts says what it will do, so an agent gets the same answer and the UI does not mirror what a setting means.
**Revisit if:** removing gains choices per call (delete or keep), when the plan becomes a question.

### A held film's upgrade word comes from `title_get`
**Chose:** beside the Profile, one word from `title_get`'s `wants_better` and `level`: Upgrade or Top; none without a Profile or with nothing looked for.
**Over:** the page judging the file against the Profile's Levels.
**Because:** the judgment is the backlog search's (`CompiledProfile::wants_better`), and a page copy would drift.
**Revisit if:** the page needs the judgment of a Profile the Title does not have.

### A show's page reads its seasons' Parts as they open
**Chose:** `title_get` serves every season's counts and `bytes`, and Parts and their files only when asked: `seasons` reads just those seasons, `held_or_wanted` each season with a Part not `skipped`. The Title page asks `held_or_wanted`, folds two or more seasons served without Parts into one row, and reads a season's Parts when it opens.
**Over:** every Part on every read (440 KB for a show of a thousand episodes); the page asking summaries only and then each open season.
**Because:** an agent's first read stays small, and the page's first paint still needs every held or wanted Part in one call: the Want dialog marks the held ones and a new Download is matched to them. A season holding and wanting nothing is all `skipped`, so the dialog needs none of its Parts.
**Revisit if:** a show holds or wants so many episodes that the `held_or_wanted` read is slow.

### A Want's one state word comes from the server
**Chose:** `WantState` on every Want, `TitleSummary` and `Known`, the first of a fixed list that holds (vocabulary.md, Want states); a show adds its counts by state. Wants sorts by it on the server.
**Over:** each page deriving a word from `progress`.
**Because:** the Wants list, the Want page, the Title page and search said different words for the same Want; and an agent reading `want_list` gets the word a person sees.
**Revisit if:** a state needs a word per Part the list cannot give.

### A Title's page and its Want's page share one head
**Chose:** one head component for both pages, with one row of actions each offered by the same rule on both. A button that opens a panel stays in the row, pressed, while the panel is open. The Unmatched tab's rows keep the same rule, the panel under its own row (#2080). The name's column keeps 48rem, room for six actions; from 901 to 1499 px the facts go under the name instead of beside it. `ui/scripts/title-head-widths.test.ts` measures it in Chrome.
**Over:** a head per page; hiding a panel's button while its panel is open; facts beside the name at every desktop width.
**Because:** #2005: the same actions sat in a column on one page and in a row on the other, a wanted film's Title page lacked Search now and Cancel want, and buttons vanished on a click while the row reflowed. One component puts a new action on both pages. #2197: at 1440 the facts took 36rem first, and Remove… wrapped to a row of its own. Below 1500 px, the facts beside 48rem would cut a Profile's name and bars. #2191: at 1024 the name's column was 178 px, and a 50-character name took six lines.
**Revisit if:** the two pages need actions the other must not offer, or the head offers more than six at once.

### Move to opens with no Media path chosen
**Chose:** Move to… opens a panel under the head, at the page's width. Its Media path select starts on None, and Move stays off until a pick. Until then the panel shows only what holds for every pick: each file and its size. `title_move` itself still plans for the rules' pick when asked without one.
**Over:** opening on the plan's own `to`, the rules' pick or the first other Media path.
**Because:** #2194: the page chose a destination the person never picked, and the plan in the head's middle column wrapped each file path over several lines. An agent calling `title_move` asks for a plan it then reads, so a default there costs nothing.
**Revisit if:** people pick the rules' Media path almost every time.

### A season's switch widens or narrows the Want in one click
**Chose:** a Switch per season on a show's page, on while the Scope takes the season whole. On calls `want_add` naming only that season; off calls `want_rescope` with every other season. The page reads `want_get` for the Want's word and second line.
**Over:** the Add dialog per season, as before; serving `WantDetail` from `title_get`.
**Because:** `want_add` widens to the union and keeps the Want's Profile, so a click needs no dialog. Only a show with no Want, or a canceled one, still opens it, for the Profile: asking again may mean another Profile. `title_get`'s Want lacks the last search and the refusals.
**Revisit if:** `title_get` serves the full `WantDetail`: drop the `want_get` read.

### A season's switch off takes out that season and nothing else
**Chose:** off keeps an `all` Want's seasonless Parts through `seasonless`, and on the newest season turns `future` off. `seasonless` also takes seasonless Parts announced later, which `all` with `future` off did not: a slight widening.
**Over:** a Switch that stays on while new episodes are on; a Scope that excludes a season.
**Because:** a Switch reads what is true: with `future` on, a switched-off newest season would still take its later episodes. "Get new episodes" turns off beside it, so the page shows the change. Excluding a season would be a new Scope form for every reader.
**Revisit if:** people turn off the newest season only to skip its known episodes and keep the next season.

### Adding opens a dialog preselecting the New Want Profile
**Chose:** a search result Bowerbird neither holds nor wants opens a dialog: Profile, for a show its Kind and episodes, the Media path when there are several; Enter adds, Escape cancels. The Profile is the user's New Want Profile, read from `profile_list`; on a Title that has a Profile, that one. On a Title that holds files, a pick other than its Profile reads Sets Profile (#1906). Nothing offers new episodes of an ended show (`offersNewEpisodes`); a saved `future` stays, so a show that returns still takes them.
**Over:** adding in one click with the default Profile and an expander for the rest; the Title page's dialog starting on the New Want Profile too.
**Because:** one click with the default added Wants under the wrong Profile. A pick in the dialog is for that Title only (#1880): the last pick moving the Default made one episode's Profile that user's next. A Title's own Profile wins there because `want_add` replaces it: starting elsewhere would silently change a whole show's Profile to add one episode.
**Revisit if:** people want a Profile per Kind remembered.

### The New Want Profile is on the user row, read through `profile_list`
**Chose:** a `user` column `new_want_profile_set` sets and `want_add` reads, resolved on the server (deleted means `4k-web`) and named by `profile_list`, which every Profile picker already loads.
**Over:** a store table keyed by user (one more place a user's data lives); a field on `/auth/session`'s `user` (read once at sign-in, so stale after Make default, and auth cannot see Profiles to resolve a deleted one); browser storage (per browser, not per person).
**Because:** one value, one row, one resolver. The cost: the store's SQL reaches the auth area's table, whose tables `testing::store` already creates.
**Revisit if:** a second per-user preference appears; then auth should own a preferences read.

### The episode chooser opens at the newest season out
**Chose:** `ScopePicker` lists seasons newest first (`newestFirst`, as the Title page), opens the newest season with an episode out (`title_lookup`'s `out`), folds the seasons before it into one row, and shows each episode's date as the Title page does (`partDateLabel`, from `title_lookup`'s `out_dates`). The folded row opens when a season in it is picked in part.
**Over:** every season a row, oldest first, all folded; scrolling the dialog to the newest.
**Because:** #2029: one episode of a 29-season show meant scrolling past 28 rows, and without dates "last week's" had to be counted. The newest out season is what a person adding one episode most likely wants. A scroll would still leave 28 rows below it.
**Revisit if:** people mostly add an old season of a long show.

### A list of choices adds by a typed pick
**Chose:** a list of choices (`engine.languages`) adds through a box offering the choices not in the list, narrowed as typed. Nothing is added until one is picked.
**Over:** Add appending a row set to the first choice, as other lists append their default.
**Because:** #2029: the first choice is a guess, often one already in the list, and fixing it meant scrolling a select of every language.
**Revisit if:** a choice list's order matters, so an added choice must go somewhere other than the end.

### Want on the Title page sends the whole Scope it means
**Chose:** a season's or episode's Want opens the add dialog with a chosen Selection: every Part not `skipped`, plus the one asked for, whole seasons by number.
**Over:** an operation that adds to a Want's Scope; sending only the season or episode.
**Because:** `want_add` sets the Scope and skips every Part outside it, held ones included, so sending one season would mark the rest of the show Not wanted. The dialog shows the full Selection before anything is saved, and an agent calls the same `want_add`.
**Revisit if:** agents add to Scopes often enough that each building the union becomes a bug source.

### A Title counts held Parts against out ones, specials once wanted
**Chose:** the Library card, its Complete filter, the Title page's head and each season row show held episodes (`parts_available`) of `parts_out_all`, all from the server's `PartCounts`: every episode out (BEHAVIORS.md 6.2: out the day after it airs), wanted or not, and a special once wanted and out, or held. A season row words it as the head does ("4 of 14 episodes in library · 10 missing"); with none out, it says how many it has ("21 specials"). A folded row counts its specials apart from its episodes, and in full: unaired ones too, as a season with none out does.
**Over:** wanted episodes (a Want's Parts in Scope, unreleased ones included); every Part the show has; a season row's own "4 in library · 14 of 20 out".
**Because:** the Library is what is held, so the base is what could be held now: a show held in part reads as part of the show, Want or not. Unaired episodes are not missing yet. Specials sit outside a show by default (BEHAVIORS.md 1.3), so an unwanted, unheld one is not a gap; one the project asked for is, from the day it is out. The Title page's other counts (missing, searching, not out yet) stay the Want's. #1888: one page read four forms, and a folded "10 episodes" seemed to drop its specials. The Complete filter counts in Rust for the reason in [wants.md](wants.md#the-complete-filter-counts-in-rust). A held film counts the same in either base, so the card reads `parts_out_all` for both kinds. A Wants card is the exception: it reads held of its Want's Scope from `progress`, as the Want page does, without the Title's size (#2212). Both count only the Scope's Parts that are out; unaired ones show as upcoming frames and "not out yet", never in the "of" (#2865). A searching or missing Part a Shadow choice holds counts as Shadowed (`parts_shadowed`), not missing: nothing is left to find for it (#2865).
**Revisit if:** the Library is asked to count only what a Want covers.

### A season's strip numbers its frames up to 13
**Chose:** each frame shows its episode number at 12 px, at 4.5:1 on its frame, up to `LABELED_FRAMES` (13); past that, or in a strip under 300 px, the frames go unlabeled and the row's count carries it.
**Over:** "E01" on every frame at 10 px; a smaller font for long seasons.
**Because:** #1888: 20 labels in a 520 px strip were cut to slivers. A typical season of up to 13 still fits at a readable size.
**Revisit if:** the strip gets wider or its frames wrap onto a second row.

### A card's count reads one way, its size drops to fit
**Chose:** every show card reads "7 of 120"; `HeldOf` measures the line and drops the size before the count; with room for neither, the bar alone carries it.
**Over:** the longest of "7 of 120 episodes", "7 of 120", "7/120" that fits; wrapping under the state; an ellipsis.
**Because:** #566: the line never wraps and a number is never cut. #890: a long show's "7/1017" beside "14 of 18" read as two kinds of count on one page.
**Revisit if:** the measuring shows up in the Library's render time with hundreds of cards.

### One Title, one card
**Chose:** `TitleCard` draws a Title as a poster on the Library and on Wants. `want_list` serves each Want's Title as `title_list` counts it (`summary`), Downloads included. Wants puts the Want's facts under the card, outside its link. A full-size `Poster` is drawn only by `TitleCard` and as a Title's or Want's own page head; `title-card.test.ts` fails on any other.
**Over:** Wants' own card, the poster beside its facts (#1913); Wants reading progress from `job_list`'s running Jobs.
**Because:** #1943: one film read differently on the two pages, with no kind mark, genre or rating on Wants. #1955: `job_list` left out a Download queued in the client, which the Want page showed. The cost: `want_list` serves the Title twice, and the card's state word has no question mark on Wants, as on the Library; the Want page has it.
**Revisit if:** a Want's facts outgrow the card's width.

### One type scale; figures in the text's face
**Chose:** eight `--type-*` steps in `style.css`, 12px to 40px, plus `--type-code` (0.87em) for mono inside text; every other font size on a page is one of the eight. A year, count or size is `.figure`: the text's face with tabular digits. Mono is only for keys, ids and file facts (`code`, a path, an episode code, a codec). Years go through `Year` and kinds through `KindMark` or `KindTag` (`ui/src/common.tsx`), whose mark carries the kind by its shape, not by a color. `ui/scripts/type-scale.test.ts` fails on any other size, a mono figure, or a year or kind mark drawn differently on a card, a search row and a Title page.
**Over:** sizes picked per rule (a 12.5px, a 13.5px and a 19px sat beside the steps); mono digits for every number.
**Because:** #2010: a year was mono on a card and sans in search, a running time mono in one place and sans in another, and the kind mark orange on a card but gray in search. Off-step sizes read as mistakes, and a scale gives the next page no size to invent.
**Revisit if:** a page needs a size between two steps for a reason the scale cannot meet; then a step joins the scale.

### A card's lines sit level across a row
**Chose:** a card's name keeps two lines' height, cut after the second with the full name as its `title`; the state line follows the year, and the bar sits last. `narrow.mjs` fails when one row's state lines sit at different heights.
**Over:** the state line pushed to the card's foot, which a bar or a note under it raised.
**Because:** #2010: a show held in part, or a name of two lines, set its card's lines apart from its neighbors'.
**Revisit if:** names of three lines are common enough that the cut hides what tells two Titles apart.

### Activity folds runs of Title Events, and hides none
**Chose:** three or more `title_changed`, `title_removed`, `want_added`, `want_matched` or `want_canceled` in a row, by one Caller, read as one line ("Updated 17 Titles", or "media path wanted 17 Titles" when a Caller did it) at the newest one's time, opening to each.
**Over:** leaving `title_changed` out of Activity.
**Because:** a scan's matches are each a Title gaining its name, poster and Profile, and the same Event carries a person's Profile change; folding keeps them in the history without one first scan filling the first screen.
**Revisit if:** another Event kind comes in runs.

### A destructive action asks in place, focused on the safe choice
**Chose:** one inline `Confirm` (`ui/src/confirm.tsx`): the question, the destructive action, then Keep, focus on Keep. One is open at a time in the whole app: opening another closes it (#2448). One whose action cannot be done says why and offers Keep alone. Only `Confirm` draws `button.danger`, filled red; the button that opens it is plain. Closing a dialog or leaving a page with unsaved edits asks through it too. In a table, the confirm opens in a row of its own under its row, and the opener keeps its room hidden, so no column or row moves (#2209). `ui/scripts/keyboard.test.ts` fails on `button.danger` outside `confirm.tsx` and on any `confirm(` in `ui/src`; `cancel-download.test.ts` fails on a row that moves, `media-path-widths.test.ts` on a card that changes width.
**Over:** a modal dialog (except the leave question, a `Confirm` in a `Modal`: it has no row to sit beside); the browser's `confirm()`; focus on the destructive button; a safe word per page (Keep it, Keep want, Back).
**Because:** #494: the question stays beside what it is about, and a keyboard user who opened it by mistake loses nothing with a second Enter. #1870: the destructive choice was gray text, weaker than the safe one, and the safe word changed page to page.
**Revisit if:** a confirm needs more than a sentence and two buttons, such as a choice of what to keep.

### A dialog holds the keyboard until it closes
**Chose:** one `Modal` (`ui/src/modal.tsx`) under every dialog: the page behind is inert, Tab cycles inside, Escape from anywhere and Back close it, and focus returns to what opened it. Focus shows as one `--beam` ring on every control. A skip link is the first stop on every page, shown only under keyboard focus (#2209); otherwise it is transparent as well as moved up, since a full-page capture draws above the window (#2446). A control repeated per row names its row ("Want S03E01").
**Over:** the native `<dialog>`; a ring per control; red, which reads as a refusal.
**Because:** #1890: Tab reached the page behind once a cycle, Back left the page, and 1,400 buttons on one show were all named Want.
**Revisit if:** two dialogs ever stack.

### Closing a panel gives focus back to its opener
**Chose:** every panel a button opens in the page calls `useFocusBack` (`ui/src/panel.ts`). On close, focus goes back to the opener only if it was lost with the panel. A panel drawn in place of its opener focuses the button of the same name drawn back. `ui/scripts/panel-focus.test.ts` walks the panels; Move to's is in `title-move.test.ts` (#2322).
**Over:** focusing the opener on every close; a ref on each opener, as `useConfirm` takes.
**Because:** focus fell to the page body, so a keyboard user lost their place. Opening a second panel moves focus on purpose, and the first one's close must not take it back. A ref per opener would be one more wire per page.
**Revisit if:** two buttons beside one panel share a name.

### A dialog opens once what it shows is read
**Chose:** `Dialog`'s `loading`: until its reads answer, its `Modal` is busy and shows only the backdrop and a Loading line (`.dialog-waiting`); then the dialog opens whole.
**Over:** a Loading line inside the open dialog; a placeholder of its final layout.
**Because:** #2004: the add dialog read Loading… and then grew by half a screen under the pointer. A placeholder would need a show's seasons before they are read.
**Revisit if:** a dialog's reads take long enough that an empty backdrop reads as broken.

### An action's sign is one notice in the app's frame, fading by CSS
**Chose:** `say` (`ui/src/notice.tsx`) sets one notice, a word and what was touched (a Title as a link), drawn by `Notice` in the app's frame, fixed at the bottom. A CSS fade ends it; hovering pauses the fade. Save and Add say it for every page: the shared form code says Saved or Added with what the page's save answers. `CancelWantConfirm` says Canceled. A Profile choice and a Take say what they started, from the operation's answer (`sayChanged`, `sayTaken`): Wanted with the Want a Profile made, Searching or why not, the episodes a Take widened the Want by (#2220). Scan answers as it starts, so `ScanButton` says Scanned with what the scan found once `media_path_list` shows each Media path it started ended, or Scan refused (#2463).
**Over:** each page's own notice line; a timer in script; a React context; a `say` call left to each page.
**Because:** Remove leaves the page it acts on, so its sign has to outlive that page (#1909). Fixed, its going moves nothing. A page test reads it with no clock, since happy-dom never ends an animation. #1881: Save, Add and Cancel Want gave no sign. With the answer in the type, a new form cannot compile without saying what it saved. Add from search also empties the search field: the list reopened under the notice and re-sorted as it re-read.
**Revisit if:** a sign needs more than a word and a link, such as Undo.

### A Test or Check says its answer in the notice
**Chose:** every Test and Check button is `TestButton` (`ui/src/test-button.tsx`). While it asks, it reads Testing or Checking and is busy, not disabled. Its answer goes to the notice after what it asked: "Tested qBittorrent · Not set up", "Checked Sonarr · 40 Titles". The page's state word or result shows the same answer. A call that failed says Failed. A refused input says nothing in the notice; the refusal shows at its field.
**Over:** a result word beside the state word; a disabled button while it asks.
**Because:** #2192: a Test whose answer matched what the page already showed changed nothing, so the click looked dead. A disabled button is drawn faded and reads as unavailable. Held by `ui/scripts/test-button.test.ts`, which also fails on a Test or Check button drawn without `TestButton`.
**Revisit if:** a Test takes long enough to need its progress shown.

### A Test answers for the values in view
**Chose:** the download client's Test (`ClientHead`) never answers for a saved value while an edit of it waits. On Settings > Downloads an unsaved `qbittorrent` edit disables it, as a Tracker's Test is. On onboarding's client step, where Next is the only Save (BEHAVIORS 8.12), Test saves the step's edit first and stays on the step. The answer stays in the head's state word.
**Over:** one rule for both pages; a test of unsaved values, which needs an operation that takes an address.
**Because:** #2427: a typed address tested as "Not set up" read as a verdict on that address. Disabled on the step, Test could never run before the step is left. Held by `ui/scripts/onboarding-steps.test.ts`.
**Revisit if:** an operation tests unsaved client settings.

### A Switch reads its value at once, busy while it saves
**Chose:** a Switch that saves on its click is `SavedSwitch`. It shows the new value at once and is `busy` until the save answers. `disabled` stays for a Switch that cannot change, such as a pinned key. Hover rings the track and never recolors it.
**Over:** disabling it while it saves; a lighter or grayer track under the pointer.
**Because:** #2192: an on Switch under the pointer and a Switch disabled while saving were both drawn gray, which reads as disabled, until a reload. Held by `ui/scripts/switch-busy.test.ts`.
**Revisit if:** a save takes long enough that a person needs to see it waiting.

### Activity's Feeds lists only Trackers with a Feed
**Chose:** a Tracker saved with `searching.feed: false` is left out of Activity's Feeds.
**Over:** listing it with a neutral "No Feed" and its search Schedule.
**Because:** #829: its row could never change, and `missing_search` searches it instead ([Feed](vocabulary.md)); whether it is failing shows on the Trackers page.
**Revisit if:** someone looks for a Tracker on Activity and cannot find it.

### A page test draws the real page in node, on happy-dom
**Chose:** `ui/scripts/page.ts` loads `ui/src` through Vite, draws a page with React on happy-dom, and answers each operation from a table the test gives. A test clicks and chooses as a person does, then reads the page and the calls it made.
**Over:** a hand-written DOM; tests of pure functions pulled out of a component; static markup only.
**Because:** a promised action is only proved by clicking it (#1434). A hand-written DOM copies whatever React touches and has no default actions. The answers come from code, not fixture files: that rule is for outside services, and these are Bowerbird's own operations, kept minimal on purpose.
**Revisit if:** a test needs layout or focus order, which happy-dom does not compute.

### A UI test process runs under limits a worker thread holds
**Chose:** `pnpm test` (`ui/scripts/run.ts`) runs every test file with a heap limit, a per-test timeout and a cap on files at once. A watchdog thread in each test process (`watchdog.ts`) ends it past a resident cap, a grace past the timeout, or when its runner is gone. Every Chrome start takes `CHROME_ARGS` (`ui/scripts/overflow.mjs`), which turns off `MacAppCodeSignClone`: macOS Chrome copies its 2,500-file bundle at each start and removes the copy only on a clean exit, and the harness kills Chrome (#2804). One Chrome serves the whole run (`ui/scripts/chrome.ts`): `run.ts` starts it, each measure opens a tab in a browser context of its own, and the run closes it over the DevTools protocol (#2805). `page.ts` refuses a bare `node --test`, fails a page that calls in a loop, and gives strict asserts a node as a short name. The values live in `ui/scripts/limits.ts`.
**Over:** the heap limit and timeout alone; a watchdog on the test's own thread; a cap on the whole run.
**Because:** #2101: a failed `assert.equal` on two elements formatted happy-dom's whole window, 1000 levels deep and outside any custom inspect. It ran synchronously, so no timer fired. With no limits it passed 70 GB resident. Under a 512 MB heap limit it still passed 3 GB in 2 s, because the growth was not in the old space. The runner runs in-process and polls its own parent, so when `pnpm` or `timeout` dies it exits and orphans each test process, which then sees its parent change.
**Revisit if:** the largest test process (0.35 GB today) or the slowest test (2.3 s) nears its limit.

### A UI test process ends on its own, and the runner counts each file
**Chose:** `run.ts` runs without `forceExit`. It fails the run and names a file whose process sent no summary, no result, or fewer results than tests it registered.
**Over:** `forceExit`; trusting node's own result for each file.
**Because:** #2357: `forceExit` ends a process with `process.exit`, which on macOS drops what it has not yet written to its pipe. Under load a file lost its last results, or all of them, and node passed it as one test with exit code 0. A file that holds a handle open now runs until the watchdog ends it, which fails it by name.
**Revisit if:** node's runner flushes a test process's output before it exits.

### A Release name wraps between its pieces
**Chose:** `ReleaseName` (`ui/src/common.tsx`) draws every Release name, a `<wbr>` after each `.`, `-` and `_`, with `overflow-wrap: break-word`. `ui/scripts/pick-groups.test.ts` fails on a page drawing `code.release` itself and on a style that breaks one inside a piece.
**Over:** `word-break: break-all` or `overflow-wrap: anywhere`.
**Because:** #2019: either lets a table column shrink to one letter, so `DETAiLS` split as `DETAi` / `LS`. `break-word` still breaks a piece wider than a phone.

### A Download is named by its Release
**Chose:** every page names a Download by the name its Tracker listed its Release by. The client's own name sits behind the row's details mark where it differs. A Download no Job holds has only the client's name. `ui/scripts/download-name.test.ts` holds it.
**Over:** the client's name everywhere.
**Because:** #2443: one season pack read `Show Name S01 1080p` on its Want page and the torrent's longer name on Downloads, so a person could not match the two. Refusals, Pick Release and a Job's story already name a Release as its Tracker listed it, and a Download is a Release handed to the client.

### A Media path wraps only after a slash
**Chose:** `PathName` (`ui/src/common.tsx`) draws a Media path's or a root folder's path, a `<wbr>` after each `/` and each folder name unbroken; a folder name wider than the line scrolls inside the path. Remove's confirm opens across its card, under what it is about. `ui/scripts/media-path-widths.test.ts` fails on a path broken inside a folder name or a card that changes width when the confirm opens.
**Over:** `overflow-wrap: anywhere`; breaking at `-` as a Release name does; the confirm in the actions cell; cutting the path in the middle with the whole in a `title`.
**Because:** #2190: `anywhere` let the path column shrink to one letter at 768 and 1024, and the confirm in its cell took the path column's width at 1440. Short cells that always wrapped gave a long path their room even at 1440. A folder name is one name, and a cut path hides the part that tells two apart.

### Pick Release groups its rows by the served verdict
**Chose:** Best, then the rows with no `ruled_out`, then those ruled out, one `tbody` each. A ruled-out row is dimmed as in a Job's story (`tr.off`), under Ruled out, its reason's question mark holding `reason`. With no Best and no row that fits, the head reads None fits. The running Release counts as fitting, since Running hides its verdict (#2441).
**Over:** a red pill for a reason a pick cannot overrule and a plain one for the rest; a verdict column.
**Because:** #2019: a reason such as Hungarian read as the Release's language, and red means only an error. The groups read `best` and `ruled_out` as served, so the browser judges nothing beyond matching `running_release` by name.

### Pick Release opens at its row, and a row's Take takes
**Chose:** `PickPanel` (`ui/src/release-picker.tsx`) on a Title, a Want and a Warning: on a show's page it opens under the season head or episode row that asked, opening a closed season, and scrolls into view when it opens and when its list arrives. Its root takes focus as it opens, not its first control, which on a Want or Warning with no children would be Close (#2446). On a Title and a Want, its Episode select lists every episode of the season, Not wanted ones too, since a Pick may take a Release for an episode the Want leaves out (BEHAVIORS.md 1.13; #2449). A season served without Parts it reads as the season does on opening (#2522). Each row's Take takes its Release in one click; a ruled-out one reads Take anyway. Only a Take over a running Download asks (BEHAVIORS.md 1.24). The add dialog keeps Pick and Add, since Add sends the Want too; its list sits under every episode, so it scrolls into view as it is drawn (#2430). Picking widens that dialog to 80rem, so a Release name takes one or two lines at 1440 (#2447). Each row reads `per_hour` beside its size.
**Over:** one panel above every season; Pick to choose a row, then a separate Take.
**Because:** #1885: the panel opened far from the row, sometimes below the fold, and a pick took two clicks under two names. A Take starts a Download a person can cancel, so it asks nothing.

### A Level is a bar on one fixed log scale
**Chose:** a log scale from 250MB/h to 250GB/h, widened only by a value outside it, shared by every bar on a page (a page shows at most one Profile select, so `ProfileLevels` scaling its own bars keeps this). The target's number sits above the bar, clear of its taller mark (#2456), and the ends' below, pointing apart. `LevelAxis` labels the decades, its GB/h help mark after the last (#2199). `LevelLine` is the one way a page shows a Level's range: on the Profiles page and under every Profile select (`ProfileLevels`); `levelWords` is only for a reason line.
**Over:** a linear scale; a scale fitted to the page's values; all three numbers under the bar; the Profile select's Levels as a line of text (#1851).
**Because:** linear squeezes a 700MB/h Level into a few pixels beside 200GB/h. A fitted scale moves under a dragged handle and differs page to page. Under the bar, a narrow Level's numbers (11, 16, 28GB/h) overlap on a phone. An arrow key moves a handle one two-digit value, since one step of the 1000 rounds back to where it was.
**Revisit if:** Levels past 1TB/h become common.

### The Levels editor moves its bars under the inputs when its box is narrow
**Chose:** in a box under 50rem, each Level's bar takes a line under its four inputs, and the axis a line under the keys; every row shares the same tracks. Below 40rem the table stacks like every `.stack` table. In the wide table every cell sits at the top of its row, centered on an input's line, so a refusal under one input grows the row downward and moves no other (#2457).
**Over:** a narrower bar beside the inputs; scrolling inside the box.
**Because:** #2305: at 1024 the Settings side list and the key column leave the editor about 530 px. The four inputs need most of it, so the box scrolled and cut the bars.

### Every bar reads with color off
**Chose:** each part of a bar names its meaning in `data-mark`. One `@media (forced-colors: active)` block in `style.css` draws each mark in system colors, and marks on one bar differ by shape. `data-mark` is reserved for bar parts: that block blanks the background of anything carrying it.
**Over:** `forced-color-adjust: none` on the bars, keeping the theme's colors; a border on every bar in every mode.
**Because:** #2051: forced colors drop backgrounds, gradients and shadows, the only things that drew a bar, so a Level read as loose numbers. The person's high-contrast colors win over the theme, and a new bar joins by naming its parts. Rules for a mark use `!important`: the person's mode outranks every page's own rule for a part.

### A graph is plain SVG, its series told apart by dash
**Chose:** the Stats page draws each graph as SVG polylines, colored only by the ink tokens (`--ink`, `--dim`, `--mute`) and each series dashed its own way, the same dash beside its name in the legend. With color off, every line takes the text color and keeps its dash.
**Over:** a chart library; a new color per series.
**Because:** eight small line graphs are a few dozen lines of code, and a library would outweigh them. The theme has no series colors, and a color alone does not read with color off.
**Revisit if:** a graph needs more than four series drawn at once, past what dashes tell apart.

### A graph fills its box from the second poll, or reads Waiting
**Chose:** the time axis spans the polls held, its ends in moment words. The value scale tops at a rounded step above the peak. A rate is drawn flat across the interval it averages, so two polls draw a line. A graph with no line reads Waiting (`STATS_WAITING`) in place of the plot. `ui/scripts/stats-page.test.ts` holds each of these.
**Over:** a fixed half-hour axis with the line growing from the left; a scale at the peak; a blank box.
**Because:** #2195: a fixed axis left the first minutes as a dash at the left edge, and a box with no line, scale or word read as broken. A rounded top reads at a glance. A flat zero needs a scale to tell it from the base line.

### Every list read a page at a time loads as you scroll; a list above another scrolls in its own box
**Chose:** one `MoreOnScroll` at the end of every list read a page at a time: the next page is read 800px before the end comes into view. A list with another below it (Activity's Jobs ended; Unmatched's Needs a match and No match) sits in a `ScrollBox`, 60vh tall, and grows only as that box is scrolled. Activity's lists read by cursor and offset with their own readers, not `usePagedList`.
**Over:** Previous and Next by address; a Show more button; stacked lists growing with the page, which made the list below unreachable once the one above kept loading.
**Because:** the project asked for no Next control (#1827). Only the last list on a page can grow with the page and leave the rest in reach.
**Revisit if:** a box inside the page scroll proves awkward on a phone.

### Compare connections are rows, tested when the page opens
**Chose:** Settings > Connections draws the `compare` section as one row per stored Sonarr or Radarr, not as its Fields, and calls `compare_test` when it opens. Add and Edit open one dialog for the address and the key together. Jellyfin and Plex server rows do the same with `jellyfin_test` and `plex_test`, and again after each save (#2227, #2769); `ui/src/reach.tsx` holds the state and the test for all of them.
**Over:** the section's Fields under one page Save with a Test button in the page head, as before #1806; testing only on a click; a Jellyfin row reading `sink_list`'s last send, which says nothing until a file is placed.
**Because:** the project (#1806): the Fields read as broken. An address and its key only work together, and a state shown far from its connection, gone on reload, said nothing. A test only reads, one status call to each, so showing the state without a click costs little.
**Revisit if:** Compare holds more than one Sonarr or Radarr; then the rows come from a list, not two fixed keys.

### A link inside a dialog opens a new tab
**Chose:** `Modal` sets `InDialog`, and `Link` inside it opens its page in a new tab. Held by `ui/scripts/add-dialog-pick.test.ts`.
**Over:** a same-tab link, or keeping each dialog's choices in the address to restore them on Back.
**Because:** a dialog's choices live in the page that opened it; the Add dialog's Profiles link dropped them (#2193). A new tab costs nothing to keep.
**Revisit if:** a dialog needs a link that should leave it.

### Change match marks a film entry more than a tenth off the held file
**Chose:** each film entry shows its listed running time beside the held file's (`heldRunningSeconds`, pieces added up), and reads Shorter or Longer past a tenth of the file's (`lengthAgainst`, `ui/src/rematch.ts`). Held by `ui/scripts/title-head.test.ts`.
**Over:** a fixed number of minutes; a confirm before an entry far off; `bowerbird_library::runs_whole`'s three quarters, which asks whether one disc of several runs whole, not whether this is another cut.
**Because:** a PAL speed-up runs 4% short and credits differ by a few minutes, while another cut or another film differs by far more (#2226). Choosing stays one click: a wrong pick is undone by another (BEHAVIORS 8.14).
**Revisit if:** the right film often reads Shorter or Longer.

### Change episodes opens under the head, in view
**Chose:** on a Want's page the Episodes editor opens under the head, above Choosing, Downloads, Needs help and Refused. It takes focus on its first control and scrolls into view as it opens and once its first plan is in. Held by `ui/scripts/change-episodes-in-view.test.ts`.
**Over:** the editor last on the page; drawing it inside the facts grid beside its button.
**Because:** #2431: it opened below the fold, so the button seemed to do nothing. Even straight under the head it can sit below the fold at 1440 x 900, so placing it alone is not enough. The facts grid is too narrow for a season list.
**Revisit if:** the head shrinks enough that the editor always opens in view.

### The Organizer: an Organize mode of the Library, marks in the page
**Chose:** the Organizer is the Library drawn as a table, behind an Organize button beside Scan, tinted red (`/?organize`, #2758, #2794). The Library's filters, search and sort choose its rows, so it has no filter line of its own. Rows use the product's ordinary list style (40 px rows in two barely different greys, 15 px type, card surface), and only the rows in view are drawn (#2695, #2795). Marks live in the Library page's state until Apply, which sends them as one `task_add`; turning Organize off drops them, and leaving the page with marks asks first, as the Tuner does. The Tuner draws the same way (#2701), so no page keeps a dense layout.
**Over:** a Settings > Organizer page with its own filters and head sorts, marks kept in local storage across reloads (#2660); the dense layout it had first, 18 px rows; marks stored on the server.
**Because:** the project asked for one set of filters and for the Organizer to be a mode of the Library (#2758). The project chose the product style over the dense one About 8 to 10 rows show at 1440 by 900 and a known cost.
**Revisit if:** the row count hurts real use, or Apply's words need the room.

### The Tuner ranks through the engine, from stored searches
**Chose:** each card calls `release_rank` with the whole draft on every edit. The engine rebuilds the Title's last search from its stored `Judged` steps and ranks it twice: under what is tried and under what is saved. A step now keeps the whole size, publish time, Category language and ids, as optional fields (#2658).
**Over:** ranking in the page (`model.js`), which would be a second copy of Decide's rules; `release_list`, which asks the Trackers and refuses while a download runs; a new table of raw search answers.
**Because:** the page computes no score or order, and that opening it asks no Tracker. The Judged steps already hold one row per Release of each search.
**Revisit if:** a search's step rows are pruned before a person tunes, or a rule reads a Release fact no step keeps. A step stored before #2658 has no whole size, so its Releases rank as size unknown until the Title is searched again.

### The Tuner names its settings in words
**Chose:** the Tuner shows `engine.languages` and `engine.upgrade_language_when_done` as Languages and Language upgrade (`TUNER_SETTING_NAMES`); the Settings page keeps the whole key.
**Over:** the whole key on both pages.
**Because:** the project (#2800): everything else on the Tuner reads as words, so a key there read as a stray constant. On the Settings page keys stay whole, as in YAML (#389).
**Revisit if:** the Tuner shows more settings, or the Settings page moves to names.
