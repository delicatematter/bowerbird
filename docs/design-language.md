# Design language

Every page follows these rules. Each names what implements it. `design-check` (`ui/scripts/design-check.test.ts`, run by `pnpm check`) fails on a rule marked checked; what it lets through is under [Exceptions](#exceptions). Which component to import for each pattern: [components.md](components.md).

1. A page has one h1, its name, with the page's actions at its right.
   `PageHead` (ui/src/page-head.tsx). Checked.
2. Every setting sits in a group: its h2 above, its rows in one panel, as Connections draws it. Related settings share a group (a Username and its Password). A product decision.
   `SettingsGroup` (page-head.tsx); `ListHead` for a list.
3. No section collapses, not even one that holds a single setting.
   Checked.
4. Settings holds settings and never links to Onboarding or another one-time setup.
   Checked.
5. A setting row is its full key, its control and at most one `?`, and the key has a base and a name that says what the setting does (`library.add_files_found_on_disk`). A row for something that is no setting (a user's Username and Password, a read-only Redirect URL, the Relay switch over two keys, the add dialogs' Name and App) has a plain name. One exception: Matching's always-on checks are named as keys, like the settings beside them. A product decision.
   `FieldEditor`, `FieldKey` (ui/src/fields.tsx).
6. On or off in a table row is a tick; everywhere else it is a switch. Both are filled `--red` when on. A number is an input with its unit after it. A product decision.
   `Checkbox` (ui/src/checkbox.tsx). Checked. What a row opens to, under it, is no row.
7. An edited row carries the edited mark in `--pending`: a change that is pending and not applied is marked so on every page, the edited mark of a row or a cell and a count of pending changes alike. An error stays told apart by its word and its box. A page saves the way every other Settings page saves.
   `FieldEditor` (`.field.changed`); the color is `--pending` (ui/src/style.css), `.tone-pending` as text, read by `.field.changed`, `tr.changed`, `.changed-count` and the Organizer's marks; `DraftProvider` (fields.tsx) and `SaveCancel` (ui/src/save-cancel.tsx).
8. A hint is one plain sentence behind a `?`, a line has at most one `?`, and a hint never mentions a default or that nothing is saved.
8a. A hint says what the key does not say; a key that explains itself has no `?`.
   `Help` (ui/src/help.tsx); `HelpMark`, `StateMarks` (fields.tsx). Checked: no word of a default or of saving; the rest is not.
9. The page surface holds no explanatory text.
   `copy-check` (ui/scripts/copy-check.mjs).
10. A list of things (connections, Media paths, rules) is the shared table: lists share their columns, columns never change over time, the add control reads `Add`, and the delete control is the `--dim` bin that turns `--error` on hover or press.
    `ColumnTable` (ui/src/columns.tsx); one connection table: `CONNECTION_COLUMNS` (columns.tsx), `AddressCell` (ui/src/address-cell.tsx) under Name, Address, State; `ButtonPrimary` (ui/src/button.tsx); `BinButton` (ui/src/bin.tsx). The bin is checked.
11. A state is one capitalized word in plain text.
    `.pill`, `StatePill` (ui/src/common.tsx), the one component for the state of a film, show, episode, Job or Download; every word and its color in ui/src/states.ts.
12. Only a thing that can be clicked has a border, a fill or a pill shape.
    `KindTag` and `.pill` (common.tsx) are plain text. Checked.
13. Of the buttons with words, only one that deletes or destroys is filled `--red`. `--recommended` never means delete, even in a theme where the two look alike.
    `DeleteDialog` (ui/src/delete.tsx) and `Confirm` (ui/src/confirm.tsx) draw `button.danger`.
14. A control that depends on a feature is drawn disabled and follows the feature.
    `Checkbox` with `disabled`, its `?` saying why.
15. No dialog opens for a reversible action, other than a delete (rule 59), or for a single field; the field is edited in its row.
    `FieldEditor`.
16. An explainer uses a fixed example that ships with the binary, never the Library.
    `ExplainPanel` (ui/src/explain-placement.tsx), drawn from ui/src/placement-example.json.
17. A page shows names, never ids, in the dark theme only, laid out for a desktop first.
    `TrackerName` (ui/src/tracker-names.tsx), `PathName` (common.tsx); style.css. The dark theme is checked.
18. Every rule holds for the Organizer and the Tuner, their tables included.
    ui/src/pages/Organizer.tsx, ui/src/pages/Tuner.tsx.
19. A password, key or token is the one Secret field: empty when nothing is stored, a fixed row of dots when something is. A click into the dots empties the field. Saving the dots untouched keeps what is stored. Beside it stand no `Set` word, no Set, Replace or Remove button, no note about its format and no dialog. A product decision.
    `SecretBox` (ui/src/secret-box.tsx), `SecretInput` (fields.tsx). Checked.
20. A user name and a password are two plain fields in their rows (`qbittorrent.username`, `qbittorrent.password`). Secrets are listed only under Advanced; no other list has a Secrets column. A product decision.
    Two fields: `qbittorrent.username` and `qbittorrent.password`; the Secrets list: ui/src/pages/Secrets.tsx.
21. A feature that can be off (Password sign-in, OIDC, Let's Encrypt) is a section of its own with its on/off switch first. It has no Remove button. Its other fields are not shown while it is off. A product decision.
    None yet (#2944).
22. One thing looks and reads the same on every page: one field for a Secret, one word for a state, one control that adds, one that deletes. A page names its settings by key or in words, never both. A product decision.
    The shared components of rules 6, 10, 11 and 19.
23. Beside a key stand its control and its `?` and nothing else: no badge, no tag, no second label. A title is the thing's own name (`animation`, not `Media path animation`), and a name says what the thing does (`pruning`, not `retention`).
    `FieldKey`, `StateMarks` (fields.tsx): a pinned key, one read from a file and one a save restarts for say so in the key's `?`.
24. A decision (a pick, a refusal, a replacement) shows its reason constant, one short technical line and a table of held against chosen. No generated sentence. A product decision.
    `Comparisons`, `FileCompared` (ui/src/comparison.tsx).
25. An action on a row sits in the row or in its expansion, never in a new column. While it runs, the row shows a spinner. A finished Test or Check leaves a mark beside its button until the page is left or it runs again: a check in `.tone-success`, or a cross in `.tone-error` with the reason behind a `?`. The row's state word updates with it. A product decision.
    `ButtonSecondary` with `ask` (ui/src/button.tsx): a spinner over its word, then the mark.
26. What keeps Bowerbird from working shows in one banner under the menu and above the page, on every page. One row per page it sends to, and one per Config file that does not load. A row the page itself says is left out there: Downloads heads with the client's state, Warnings lists its Warnings. A row raised while a page is open waits for the next page, so the page never moves down.
    `HardErrors` (ui/src/hard-errors.tsx).
27. A thing that opens and closes carries a chevron. An open list shows at most eight rows and scrolls inside.
    `TaskBar` (ui/src/task-bar.tsx).
28. A list's heading carries the `?` that says what the list is for. The form that adds an entry explains nothing.
    `ListHead` (page-head.tsx) with `Help`.
29. A column head that needs a word of explanation gets a `?` beside it, never an underline .
    `Th` (ui/src/columns.tsx), its hint by id in ui/src/hints.ts.
30. A `?` is only for a place with no room, like a key in a settings row. Where there is room (a panel, a banner, a dialog, an expansion), the text is shown. An error message is shown in full as text. A `?` with no text is never drawn. A product decision.
    `Help` (help.tsx) draws nothing without text; `ErrorBox` (common.tsx) shows the message in full.
31. No page scrolls sideways, unless a rule here allows it for that page. A product decision.
    Checked: what may scroll sideways is listed.
32. No dead space: a row, a field or a section does not leave empty room beside it; tighten the layout. A product decision.
    Every box on a Settings page spans the page and its settings columns fill the box (`.settings-form`, ui/src/style.css).
33. A toolbar fits one line: a search box, a sort control and a `Filters` button. Filters open in a second row.
    The toolbar in ui/src/paged-list.tsx.
34. Pressing a control never moves, resizes or restyles another element.
    The Settings Save bar stays, idle, beside head actions (`DraftProvider`, fields.tsx); `ColumnTable` columns; a row's or Media path's Remove asks over it (style.css); `ButtonSecondary` with `ask`.
35. Related things share one page under headings (Adapters sit under Trackers).
    `TrackersAndAdapters` (ui/src/pages/Adapters.tsx).
36. A button is a word that says what it does (`Add`, not `+`; `Delete` when files are deleted, `Remove` when they stay), and it is drawn disabled while it cannot act. The one exception: a list of one row has no order arrows.
    The buttons of rule 10; `ResetIconButton` (icons.tsx), the one exception (rule 46). Checked: a sign in place of a word fails.
37. The whole row highlights. A click on a row only expands or selects it; an action is a labeled button inside. No mark stays after a row is unselected.
    `tbody tr:hover` (ui/src/style.css); a row opens by its name's link, never by a click on the row.
38. In a view that collects changes (Organizer, Tuner), a click only marks. `Apply` carries the marks out, on the Tuner `Preview` then `Save`. Leaving the view drops them.
    ui/src/pages/Organizer.tsx, ui/src/pages/Tuner.tsx.
39. A page uses no internal term.
    The words in ui/src/words.ts; `copy-check`.
40. A kind (film, show) is told by a glyph or a shape, never by color.
    `KindTag`, `KindMark` (common.tsx).
41. While something is fetched, the page shows a spinner or a progress line where the result will be. A product decision.
    `Loading` (common.tsx).
42. The settings of one thing (one top-level key, like `tmdb`) sit on one page. They are split across menus only for a reason a person using the pages would agree with. A product decision.
    `ui/src/settings-homes.json`. Checked: a top-level key homed on two pages fails, unless design-check's `SPLITS` gives its reason.
43. An input field never contains a unit. The field holds the number, and the unit stands right after the field: `120` and then `GB/s`. Where the value can be written in more than one unit, the unit is a menu: a duration (`days` `hrs` `mins` `secs`), a rate of calls (`per day` `per hr` `per min` `per sec`), a size (`TB` `GB` `MB`), a bitrate (`GB/h` `MB/h`). A unit with no alternative (`%`, a daily quota) is plain text. A field opens in the unit its value is stored in, a duration in the largest that makes it a whole number (`3` `hrs`, never `0.12` `days`), and an empty field in the unit of its built-in value. The number may have decimals. A read-only value is written the same way: number, space, unit. A product decision.
    `UnitInput` (ui/src/fields.tsx), units in ui/src/units.ts; `fittingUnit` picks the unit a value opens in, `menuUnits` what its menu offers. Checked: a unit in a placeholder fails.
44. An input's width never depends on its value or its range. Every number box has one width, narrow; every text box and menu has one width; an address or a path is long. A product decision.
    `--number-box`, `--text-box` (ui/src/style.css); `isLong` (ui/src/units.ts) goes by the setting's key, example or default. A Tuner Level's row holds three numbers, so its boxes are one narrower width. Checked: a width of a field's own fails.
45. Units are words: secs, mins, hrs, days, weeks, months, years, and `per min` for a rate of calls. The same unit reads the same on every page. Data sizes and rates keep their short forms: MB, GB, MB/s, GB/h. A shown duration or age is singular for 1 (`1 hr`, `41 secs ago`). A product decision.
    `timeWord`, `timeAmount` (ui/src/units.ts), `durationLabel`, `momentLabel` (ui/src/words.ts). Checked: a one-letter unit after a number fails.
46. A Reset button is a glyph with no text. It is the one button without words. It keeps `aria-label="Reset"` and `title="Reset"`.
    `ResetIconButton` (ui/src/icons.tsx); it sits right after its control (`.field-value`, ui/src/style.css). Checked.
47. A list to choose from marks what is held and what would be taken by the row's look; it has no column for that. A product decision.
    `ReleaseTable` (ui/src/release-table.tsx).
48. A ruled-out row always shows its reason, a `.tone-bad` tag. One ruled out for a number shows that number red in its column too.
    `ReleaseTable`: the Seeders column.
49. Selected has one look everywhere: `--selected`. Held, current, active and picked are selected. `--selected` fills only a selected row, button or menu item; `--beam` is light: progress, the focus ring, a lit edge. Neither is ever a text color. A product decision.
    `--selected` and `--selected-ink` (ui/src/style.css). Checked: `design-check` fails on a text color that reads `--selected` or `--beam`.
50. What Bowerbird recommends has one look: `--recommended`.
    `--recommended` and `--recommended-ink` (style.css).
51. Every table is one table: a framed panel, a raised head, a rule after a row-head column, rows alternating `--row` and `--row-alt`, and the same rows (rule 63). No page has its own table look. A product decision.
    The Tables block in style.css styles bare `table`, so every table gets it; a bad value `.tone-bad`. The Organizer (virtual rows) and the Compare list (paired lines) are grids that wear the same frame, head, rows and expanded-row ground. A table that is a framed panel's body (a season) shares the panel's frame. Checked: a frame, ground or edge set on a table outside that block fails.
52. `--red` is a fill or an edge, never text. Error text is `--error`, lighter so small words stay readable.
    style.css.
53. A new look is a new token, defined once, or it is an existing token.
    Checked: `design-check` fails on a raw or mixed color, a shadow, a font size, a radius, a layer or a new property outside style.css's theme block, on a color in a component, on a token [Tokens](#tokens) does not list, and on a stylesheet of a page's own. The header's curtain (ui/src/drawings.css) keeps its own colors.
54. Text takes one type style and one tone from [Styles](#styles). A rule sets neither a face, size nor tracking of its own. A product decision.
    The Styles block of style.css; `pnpm library` draws each. Checked: `design-check` fails on a face, size or tracking outside the Styles block, on a weight other than 400, 500 or 600, and on a text color that is not a tone.
55. Every page shares one column, `--max` wide and centered in the window: the header, the progress strip, the banner, and the page under them. No page sets its own width; inside the column every box shares its edges. A product decision.
    `--max` (style.css) on `.site-header`, `.task-bar` and `main`. Checked.
56. A Settings page is its title, then sections. Every block stands under a section heading, also when the page has one block: Trackers has a Trackers section. An action on a list, such as `Add`, is on its heading's line. A name inside a section is smaller than the heading. A product decision.
    `ListHead`, and `SettingsGroup` which draws it (ui/src/page-head.tsx): one size, one gap above and below, with or without an `Add`.

57. A Save or Apply says how its request goes. The button reads `Saving…` or `Applying…` and cannot be pressed until it answers. Then a check in `.tone-success` stands beside it for 2 seconds, or a cross in `.tone-error` stays until the next try. The mark takes the free end of the row: left of a right-aligned bar, right of the buttons elsewhere. No button moves. An edit reads as pending until the page shows it saved, and never after. A product decision.
    `SaveButton` and `useSaving` (ui/src/save-cancel.tsx). Checked.
58. No page is busy. A product decision. Count:
    - A settings group has at most 10 setting rows; more is two groups.
    - A table row has at most 5 fields to edit, its order arrows and bin not counted.
    - A word that every row of a table repeats stands once, in the head; a field keeps its unit (rule 43).
    Not checked.
59. Every delete and remove asks first, in one small dialog that names the thing: "Delete Profile 4k-web?", its Delete, then Cancel. A row that only leaves a draft asks too. A season's Delete on a Title's page does not: its Preview names what goes, and the button there reads Save and delete. Dismiss, Cancel and closing ask nothing.
    `BinButton` (ui/src/bin.tsx) opens it itself; any other button uses `AskDelete` (ui/src/delete.tsx). A Title's Remove… and the Organizer keep their plan as the question.
60. A refused value says why under its own field, as soon as the page can know, and nothing on the form can be saved until it is fixed. Only a refusal that belongs to no field stands in the form's error box. A product decision.
    `useRefusal` and `FormHold` (ui/src/form-hold.tsx): a drawn `FieldError` turns off the form's `SaveButton` or `SubmitButton` by itself; `aside` is for words that refuse no value. The error under the field is checked.
61. A settings group is laid out by itself: its values start beside its own longest key, never at an x shared with the page. Two rows share a line where the group's widest control leaves room, and one below that. A product decision.
    `SettingsGroup` (ui/src/page-head.tsx) measures the key; `.settings-form` (ui/src/style.css) sets the columns.
62. Enter never saves a form; only its button does. In a field it does that field's own job: the next row, the option left, a new line. It saves only where one field is the whole edit, as a Profile's name. A product decision.
    `enterStays` (ui/src/modal.tsx). Checked.
63. Every table row has exactly one style from [Row styles](#row-styles), `plain` included. A product decision.
    `TableRow` for a table, `GridRow` for the Organizer and the Compare list (ui/src/table-row.tsx): `rowStyle` is required and typed by ui/src/row-styles.ts. Checked: a `<tr>` drawn anywhere else fails, and so does a look given to `tr` that is no row style.
64. A state changes a thing's look through a class [States](#states) lists for it. A product decision.
    Checked, and every class a component gives must have a style.
65. A fill that says something (`--selected`, `--recommended`, `--red`, `--ink`, a status color) is used only where [Fills](#fills) says, with the text color it names.
    Checked.

## Tokens

Read this before touching ui/. Colors come from the theme the setting `appearance.theme` names: each theme in ui/src/themes.json sets every color token, and ui/src/theme.ts paints it onto `:root`. The values below are Screening room's, the default. A new color token goes into every theme. Every other value is in the theme block (`:root`) of ui/src/style.css.

| Role | Token | Value |
|---|---|---|
| Surfaces | `--page` `--sunken` `--panel` `--raised` | #080808 #0c0c0c #121212 #1b1b1b |
| Table rows | `--row` `--row-alt` `--row-hover` | #121212 #181818 #1e1e1e |
| Film strip | `--film-base` `--film-frame` | #101010 #181818 |
| Lines | `--line-faint` `--line` `--line-strong` `--line-hover` `--line-bright` | #1b1b1b #272727 #313131 #3b3b3b #464646 |
| Show card plate | `--stack-plate` | #4b4b4b |
| Text | `--ink` `--dim` `--faint` | #f5f5f5 #b7b7b7 #9b9b9b |
| Primary button | `--white` / `--black` | = `--ink` / = `--page` |
| Selected, current, active, held | `--selected` / `--selected-ink` | #eeeeee / #0a0a0a |
| Recommended | `--recommended` / `--recommended-ink` | #861118 / #ffffff |
| Delete, on or error fill and edge; error text | `--red` `--error` | #bb0916 #ff6362 |
| Error ground, error line | `--red-ground` `--red-dim` | #250a09 #581414 |
| Pending, not applied (rule 7) | `--pending` | #f9aa60 |
| Bad value | `--bad` | = `--error` |
| Result: the fact that decided | `--result` | #ffffff |
| Accent: links and actions | `--accent` | #f5f5f5 |
| Attention: look here, a difference | `--attention` | #f4c352 |
| Success | `--success` | #aac7aa |
| Finding row | `--finding` | #2d220f |
| Light: progress, focus ring | `--beam` | #fff1d6 |
| Shadows | `--shadow-float` `--shadow-dialog` `--shadow-pressed` `--scrim` | tooltip and popover; dialog; a pressed button's inside; dialog backdrop |
| Mixed from the tokens above | `--primary-press` `--row-arrived` `--selected-hover` `--selected-line` `--tag-line-filled` `--bad-line` | a pressed primary button; a row just brought; a Settings entry under the pointer; a ring on a current row; a tag's edge on a filled row; a bad tag's edge |
| Icons | `--chevron` `--magnifier` | the select arrow; the search box's glass |
| Faces | `--display` `--text` `--mono` | Inter Tight, Inter, JetBrains Mono |
| Type | `--type-xs` `--type-s` `--type-m` `--type-base` `--type-l` `--type-xl` `--type-2xl` `--type-3xl` | 12 13 14 15 17 22 32 40 px |
| Spacing | `--space-1` … `--space-10` | 2 4 6 8 10 12 16 20 24 32 px |
| Radius | `--radius-s` `--radius` `--radius-round` | 4px 8px 999px |
| Row height | `--row-height` `--row-height-dense` | 44 40 px (dense: the Organizer) |
| Control height | `--control` `--control-s` `--control-xs` | 40 32 24 px |
| Page column | `--max` `--gutter` | 1600px; the space beside it |
| Field width (rule 44) | `--number-box` `--text-box` | 7 digits; 15rem |
| Show card plates | `--stack-step` | 7px: how far each plate sits out |
| Layers | `--layer-under` `--layer-raised` `--layer-header` `--layer-popover` `--layer-dialog` `--layer-tooltip` `--layer-skip` | -1 1 2 40 50 60 70 |

## Styles

The Styles block of ui/src/style.css. A type style sets face, size and tracking; the selectors that take one are listed on it. Weight (400, 500, 600) and line height stay with the rule. A screen-width query may swap a size for another step.

| Type style | Face, size | Used for |
|---|---|---|
| `.type-display` | display 40 | a Title's name |
| `.type-h1` | display 32 | page name |
| `.type-title` | display 22 | dialog and sign-in head |
| `.type-h2` | display 17 | section head |
| `.type-name` | display 15 | names, column heads |
| `.type-body` | text 15 | running text |
| `.type-control` | text 14 | buttons, fields, rows of facts |
| `.type-small` | text 13 | notes, tags, card lines |
| `.type-tiny` | text 12 | counts, chart labels |
| `.type-code` | mono 13 | keys, ids, file names, Release names |
| `.type-entry` | mono 14 | text and numbers typed into a field |

| Tone | Token |
|---|---|
| `.tone-primary` | `--ink`; `--faint` is its quietest weight, for code names and units |
| `.tone-info` | `--dim`: a supporting fact |
| `.tone-accent` | `--accent`: links and actions |
| `.tone-attention` | `--attention`: look here, a difference (`.differs`), a problem that does not stop work |
| `.tone-error` | `--error` |
| `.tone-success` | `--success` |
| `.tone-result` | `--result`: the fact that decided |
| `.tone-pending` | `--pending`: a change not yet applied (rule 7) |
| `.tone-bad` | `--bad` (= `--error`): a bad value, too few seeders |
| on a fill | `--selected-ink` on `--selected` or `--ink`, `--recommended-ink` on `--recommended` |

## Adding a look

Look for what is there first: a [row style](#row-styles), a [state](#states), a [fill](#fills), a [token](#tokens), a part in [components.md](components.md). A thing that is held, picked or active already has its look, and so does one that is recommended, edited, ruled out or wrong.

When none fits, add it in the same pull request, so the reviewer sees the new line:

- A row style: a line in ui/src/row-styles.ts, its rule in style.css's Tables block, and the line below that `design-check` prints.
- A state's class or a fill: its line in States or Fills.
- A color, size or shadow: a token in the theme block (a color in every theme of themes.json), and its line in Tokens.
- A break of a rule: a line in Exceptions with its reason. An exception counts what it covers, `(2)`, so it lets no third one in. One nothing needs fails too.

## Row styles

From ui/src/row-styles.ts, which `TableRow`'s type comes from. Rule 63.

| Style | Used for |
|---|---|
| `head` | The column heads |
| `plain` | A row with nothing to say about itself |
| `current` | Held, picked or active now |
| `recommended` | Recommended by Bowerbird |
| `changed` | Edited, not saved |
| `off` | Ruled out or not in play |
| `finding` | Library Doctor found something |
| `decided` | The fact that decided a comparison |
| `arrived` | Just brought by the Live stream; the tint fades |
| `episode` | An episode under its season |
| `episode-off` | An episode not wanted |
| `more` | What a row opens to, under it |

## States

The classes that change a thing's look. Rule 64.

| On | States |
|---|---|
| `a` | `skip-link` `button` |
| `button` | `primary` `danger` `pending` `link` `reset-button` `remove` `switch` `tick` `on` `media-default-pick` `fold` `help-mark` `tip-value` `organizer-finding-word` `organizer-dim` `organizer-planned` `bin-button` |
| `.nav-count` | `alert` |
| `.search-row` | `on` |
| `.bar-fill` | `fetching` `queued` |
| `.card` | `card-show` |
| `.poster` | `drawn` |
| `.card-note` | `trouble` |
| `.setting-line` | `changed` |
| `.tag` | `edited` `fixed` `pending` `tone-bad` |
| `code` | `path` `release` |
| `.dialog` | `match-dialog` `move-dialog` `remove-dialog` `pick-dialog` `leave-dialog` |
| `h3` | `tone-error` |
| `.media-default` | `invalid` |
| `.explain-row` | `lit` |
| `line` | `lit` |
| `.media-tray` | `unsorted` |
| `.media-column` | `drop` |
| `.field` | `changed` `invalid` |
| `label` | `check` |
| `.source-editor` | `changed` |
| `li` | `problem` |
| `b` | `organizer-after` |
| `span` | `unit` |
| `select` | `unit-menu` |
| `.tuner-profile-head` | `changed` |

## Fills

The fills that say something, the text on them, and what wears them. A surface (`--panel`, `--raised`) needs no line. Rule 65.

| Fill | Text on it | On |
|---|---|---|
| `--ink` | `--selected-ink` | `button.primary` `.filters-open[aria-expanded="true"]` `.range-tick` |
| `--white` | `--black` | `button.primary` `button.switch[aria-checked="true"]::after` |
| `--red` | `--ink` | `button.danger` `button.switch[aria-checked="true"]::before` `button.tick[aria-checked="true"]::before` `.nav-count.alert` `.field.invalid::before` `.field::before` |
| `--error` | `--black` | `button.danger` |
| `--selected` | `--selected-ink` | `.search-row.on` `.frame-held` `.bar-fill` `button.on` `.size-slider-dot` `.match-row[aria-pressed="true"]` `.match-row[aria-pressed="true"] *` `tr.current` `.settings-side::before` `a[aria-current="page"]` `.organizer-row.current` `.dot-now::after` |
| `--beam` |  | `.frame-fetching` `.bar-fill.fetching` |
| `gradient` |  | `.frame-fetching[style]` `.poster.drawn` |
| `--success` |  | `.size-slider-target` |
| `--pending` |  | `.setting-line.changed::before` `.field.changed::before` `.field.invalid::before` `.field::before` `.dot-to::after` `.tuner-profile-head.changed::before` |
| `--recommended` | `--recommended-ink` | `tr.recommended` |
| `--finding` |  | `.organizer-row.finding` |

## Local properties

A custom property set outside the theme block.

| Property | What it holds |
|---|---|
| `--row-paint` | A table row's ground, from its row style |
| `--org-over` `--org-tint` | An Organizer row's ground, over and under its hover |
| `--kind` | The kind mark's color, that of the text beside it |
| `--value-col` | How wide a settings group's values are (rule 61) |
| `--fold-gap` | From a folded Event's caret to its text |
| `--explain-step` | One line of the Explain picture |
| `--number-box` | Narrower in a Tuner Level, whose row holds three (rule 44) |
| `--cell` `--priority` `--resolution` `--compression` `--size` `--hdr` `--short` `--long` `--bin` | A Tuner Level's column widths |

## Exceptions

What `design-check` lets through, each with its reason.

| Check | Where | Why |
|---|---|---|
| `fold` | `src/action-list.tsx` | What an action will do: totals first, each opening to its lines |
| `fold` | `src/comparison.tsx (3)` | A comparison, open until closed |
| `fold` | `src/job-story.tsx (2)` | A long list of Release names inside an opened Job |
| `fold` | `src/pages/Onboarding.tsx` | The paths an import left out, under their count |
| `fold` | `src/pages/TitleHistory.tsx` | A Title's old Jobs, as the agreed Title page has them |
| `save` | `src/pages/Organizer.tsx` `src/preview-dialog.tsx` | The button opens or answers a dialog; the request is sent by a SaveButton |
| `button` | `src/pages/SignIn.tsx` | Never held: a password manager's fill may reach the page only at the press |
| `button` | `src/unmatched.tsx` | Stays pressed while its panel is open, which ButtonPrimary has no word for |
| `heading` | `src/pages/SignIn.tsx` `src/title-head.tsx` | The sign-in card and a Title's page have no PageHead |
| `enter` | `src/pages/SignIn.tsx (3)` | Signing in saves nothing |
| `enter` | `src/editable-title.tsx` | One field is the whole edit (rule 62) |
| `enter` | `src/unmatched.tsx` | A search |
| `input` | `src/pages/Account.tsx (2)` `src/pages/SignIn.tsx (3)` | A password being chosen or typed to sign in, not a stored Secret |
| `word` | `src/common.tsx` `src/paged-list.tsx` `src/pages/Warnings.tsx` | The × inside a tag or at a Warning's corner; its label says the word |
| `word` | `src/move-arrows.tsx (2)` | The order arrows (rule 36) |
| `row` | `.organizer-row[data-odd]` | The alternating gray: the list draws only the rows in view, so CSS cannot count them |
| `row` | `.organizer-row[data-keyed]` | The keyboard's place, an outline over any row style |
| `row` | `.organizer-row[data-remove] (3)` | A mark on the name, dots and tick, over any row style |
| `table` | `.rows (4)` | A list field's rows of inputs, no table to a reader |
| `table` | `.stack (2)` | At a phone's width a row is a block of labeled lines |
| `table` | `.tuner-levels (5)` | Too narrow for eleven columns, a Level takes two lines |
| `table` | `.tuner-table (2)` | The Tuner's table keeps its own frame inside its box |
| `effect` | `.poster` | A card's poster is lit under the pointer; no token can color a picture |
| `scroll` | `.table-scroll` | A table wider than its box scrolls in the box, never the page |
| `scroll` | `code.path` | A path longer than its box |
| `scroll` | `.source-editor` | Code, whose lines do not wrap |
| `scroll` | `.organizer-scroll` `.organizer-foot` | The Organizer has a column per Profile and Media path |
| `width` | `.toolbar input` `.toolbar.add-item input` `.search-for input` | A search box, not a setting |
| `width` | `.setting-line select` `.setting-line .toolbar input` | The agreed Title page's setting lines |
| `width` | `.tuner-levels select:not(.unit-menu)` | A Tuner Level's row (rule 44) |
