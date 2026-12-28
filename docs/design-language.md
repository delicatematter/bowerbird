# Design language

These are the rules every page of the web UI follows. Read them before you change anything under `ui/`; a reviewer judges the change against them. Without them each page grows its own colors, tables and wording, and people have to learn every page again.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="diagrams/design-language-dark.svg">
  <img src="diagrams/design-language-light.svg" alt="How a thing on a page gets its look. The questions: does a component draw it, is it held, recommended, edited, wrong, deleting or on, or finished well. A thing that is none of these is plain. A new look with its line in this doc passes design-check; a look this doc does not list is refused.">
</picture>

## The first rules

These thirteen come first. Cite one as "first rule 6"; "rule 6" alone is a numbered rule further down.

0. **Be consistent above all.** The same thing looks and reads the same on every page. Build from the components and CSS classes already there wherever you can.
1. **Show only text a person needs in order to act.** Keep explanations short, and put none in a sub-label.
2. **Use words anyone understands.** The UI has no jargon and shows nothing of how the code is built. One exception: a setting is labeled with its key (rule 5). An Automation's trigger is shown in words with its name, such as `title.changed`, since a script and an agent use it.
3. **A tooltip holds the tip or the explanation,** when there is one worth giving.
4. **Write plain, literal English.** Say what a thing is. Leave out the contrast with what it is not, and leave out prose.
5. **Take a fact off the page when it says little and a person can do nothing with it.** The same goes for text that explains too much.
6. **Draw no glow and no gradient.** Two exceptions: the curtain in the header, and the panel behind a card under the pointer, whose top fades to black so that films and shows look one height. Two flat colors that meet at a hard edge are no gradient, such as the progress in a frame and the high-contrast stripes.
7. **Let distance show what belongs together.** Things that are related stand near each other. More space between groups breaks up the page.
8. **A 14-inch laptop shows a page's main content without scrolling.**
9. **Input fields line up at the same width.**
10. **A row under the pointer is highlighted from edge to edge.**
11. **After a page refresh, the same tab is open and the same filters are on.**
12. **Write no text whose only job is to protect us.** No disclaimers, and no sentences about what might differ or go wrong. Say what happens, once.

What carries them out: the shared components in [components.md](components.md) for 0, `copy-check` (`ui/scripts/copy-check.mjs`) and the words in `words.ts` for 1 and 2, `Help` (`help.tsx`) for 3, rule 44's widths for 9, `tbody tr:hover`, `.settings-form > .field:hover` and `.setting-line:hover` (`style.css`) for 10, and the page's address for 11.

## How to pick a look

First look for a component in [components.md](components.md). If none draws the thing, ask what the thing says, such as held, edited or wrong: that has one look already. Red and green are never decoration. A red fill deletes or is on (the film strip of Page not found is the one drawing in it), and a green check says that something finished well.

`design-check` (`ui/scripts/design-check.test.ts`, run by `pnpm check`) fails on a break of what a rule marks as checked. What it lets through is under [Exceptions](#exceptions).

Code and reviews cite a rule below by its number, and a number never changes. A number that is missing was merged into another rule. The rules are grouped by topic, so the numbers are out of order: search for `**34.`. After each rule comes the code that carries it out, under `ui/src/` unless the path says otherwise.

## Making a UI change

- **68. A new page or a redesign starts as a sketch,** and is built once an option is agreed. The sketch offers several options, uses real titles and draws the states the page can be in.
- **69. An agreed design is built as drawn, and nothing else changes.** A reviewer compares the result with the sketch.
- **70. A fault is fixed on every page that has it,** in the same pull request.

## Every page

- **22. A page names its settings by key or in words,** never both.
- **18. Every rule holds for the Organizer and the Tuner,** their tables included.
  Code: `pages/Organizer.tsx`, `pages/Tuner.tsx`.
- **1. A page has one h1,** its name, with the page's actions at its right. The Delete… of the thing the page edits is the last of them.
  Code: `PageHead` (`page-head.tsx`); `RemovePageItem` (`pages/SettingsBlocks.tsx`). The h1 is checked.
- **77. MacBook widths come first: 1512 and 1728 CSS pixels.** Every page looks good at both. Every other width is best effort, and a fix for one never changes the look at these two. A layout change is shown in pictures at both.
  Asked for by `.github/design-review.sh`.
- **55. Every page shares one column,** `--max` wide and centered in the window: the header, the progress strip, the banner, and the page under them. No page sets its own width. Inside the column every box shares its edges. The panel behind a card under the pointer reaches past them by its own edge, so the posters keep to the column.
  Code: `--max` (`style.css`) on `.site-header`, `.task-bar` and `main`. Checked.
- **17. A page shows names, never ids.** It has the dark theme only.
  Code: `TrackerName` (`tracker-names.tsx`), `PathName` (`common.tsx`), `style.css`. The dark theme is checked.
- **35. Related things share one page under headings.** Adapters sit under Trackers.
  Code: `TrackersAndAdapters` (`pages/Adapters.tsx`).
- **31. No page scrolls sideways,** unless a rule here allows it for that page.
  Checked: what may scroll sideways is listed.
- **32. No dead space, and nothing floats, is cut off or sits crooked.** A row, a field or a section leaves no empty room beside it: tighten the layout. A thing lines up with its neighbors and covers none of them. The gap between two groups (first rule 7) stays. A name that wraps on a card moves the lines under it down, since a second line kept free on every card would be dead space.
  Code: every box on a Settings page spans the page, and its settings columns fill the box (`.settings-form`, `style.css`).
- **34. Pressing a control never moves, resizes or restyles another element.** No empty gap is kept for what a press may show: it takes the place of something, stands in free room beside the control, or comes below it.
  Code: the Settings Save bar stays, idle, beside head actions (`DraftProvider`, `fields.tsx`); a Title page's takes the place of Remove… while there is something to save, and on a phone stands at the bottom of the window (`style.css`); `ColumnTable` columns; a row's or Media path's Remove asks over it (`style.css`); `ButtonSecondary` with `ask`. What leaving a field changes waits for the end of the press (`afterPress`, `press.ts`).
- **58. No page is busy or squeezed.** Rows, controls and lines of text keep room between them. Count:
  - A settings group has at most 10 setting rows. More is two groups.
  - A table row has at most 5 fields to edit, its order arrows and bin not counted.
  - A word that every row of a table repeats stands once, in the head. A field keeps its unit (rule 43).

  Not checked.
- **66. A page is dense, so it takes little scrolling.** A page's main list uses the height the window has. First rule 8 says what shows with no scrolling at all.
- **26. What keeps Bowerbird from working shows in one banner,** under the menu and above the page, on every page. It has one row per page it sends to, and one per Config file that does not load. A row the page itself says is left out there: Downloads heads with the client's state, and Warnings lists its Warnings. A row has no link on the page its link opens. A row raised while a page is open waits for the next page, so the page never moves down.
  Code: `HardErrors` (`hard-errors.tsx`).

## Words, hints and states

- **30. A tip stands behind a `?` everywhere,** also where there is room for its text. An error message is shown in full as text. A `?` with no text is never drawn. One exception: a disabled button is its own mark, and its tooltip says in a few words why it is off.
  Code: `off` of `ButtonSecondary`; `Help` (`help.tsx`) draws nothing without text; `ErrorBox` (`common.tsx`) shows the whole message.
- **8. A hint is one plain sentence behind a `?`.** A line has at most one `?`. A hint never mentions a default or that nothing is saved.
- **8a. A hint says what the key does not say.** A key that explains itself has no `?`.
  Code for 8 and 8a: `Help` (`help.tsx`); `HelpMark`, `StateMarks` (`fields.tsx`). Checked: no word of a default or of saving. The rest is not.
- **29. A column head that needs a word of explanation gets a `?` beside it,** never an underline.
  Code: `Th` (`columns.tsx`), its hint by id in `hints.ts`.
- **11. A state is one capitalized word in plain text.** The state of a tracker, a connection, the download client, a check or a schedule shows only when a person must act on it or wait for it. One that says all is fine or nothing is set yet (Working, Passes, Active, Never) is left out, and so is one that repeats a switch beside it. A State, Check or Result column is drawn only while some row has a word in it.
  Code: `.pill`, `StatePill` (`common.tsx`), the one component for the state of a film, show, episode, Job or Download; every word and its color in `states.ts`.
- **76. A field that is checked shows the result as one mark, never as a word.** The mark stands right after the field's button, or after the field when it has none: the spinner while the check runs, a green check when it passed, an amber mark with the reason in its tip when it passed and there is something to know, a red cross with the reason in its tip when it failed. Red means only that the thing cannot be used: a folder whose files are copied is amber. Nothing stands there while the field is empty. The cross is all that is said, also where a missing folder holds Save. Two reasons are text under the field instead (rule 60), and their cross has no tip: an overlap, which names the other folder, and why a folder on setup's Scan is not Radarr's or Sonarr's.
  - A row of the Media paths table has no mark: what is wrong stands there in words (rule 60), in the cell it is about.
  Code: `CheckedMark` (`button.tsx`), `FolderMark` (`folder-check.tsx`), and `ConnectButton` (`connect-button.tsx`) for a thing at an address. Checked: in a file that checks a field, a state word such as Found, No folder or Checking fails. Not checked: a word a function returns.
- **71. A Level's number reads "Priority 2" on every page, never "Level 2".** Where no number is shown, the word is Level. A held file that has none reads "Below". The API, the MCP and the setting keys keep `level`.
  Code: `priorityWords`, `factCell` (`words.ts`).
- **40. A kind (film, show) is told by a glyph or a shape,** never by color.
  Code: `KindTag`, `KindMark` (`common.tsx`).
- **41. While something is fetched, the page shows a spinner or a progress line** where the result will be. There is one spinner, a film reel in `--beam` that turns. A progress has one of three styles, and nothing else draws one. None moves for a person who asked for less motion.
  - **`thin`, a slim bar, is the default.** Every progress is thin unless the next two lines name its place: the strip under the top menu, Downloads, Activity, a Title page, Library search and the Import list's Matching. Its fill is `--beam`, gray while a download is queued, and full while nobody knows how far the work is.
  - **`film`, frames of a film strip that fill in,** is on a card, one frame for each episode, with the bar in its place past 24. It is also what a check or a plan shows while it runs: Switch to Active as it opens, beside Checking…, and a dialog that is working out what a change will do (rule 67), beside Calculating…. That is the Tuner's and a Title page's Preview, and Organize's Apply and Search. A check or a plan stays for 1 second at the least, so it never flashes.
  - **`reel`, a full film reel that winds onto an empty one, with its count,** is only on setup's Scan step, beside Radarr and Sonarr on setup's Import step, and over the Import list while an import runs.

  Each dialog keeps one height while it calculates and after, so its answer moves no button (rule 34); a longer answer scrolls.

  Code: `Loading`, `Spinner` (`common.tsx`); `Progress` (`progress.tsx`); `leastWait` (`least-wait.ts`).
- **24. A decision (a pick, a refusal, a replacement) shows its reason in fixed words,** one short line for each reason, over a table of held against chosen. The same reason reads the same on every page. It has no generated sentence, and only the API and MCP show the constant (`score_up`).
  Code: `comparisonWords`, `reasonWords`, `chosenWords` (`words.ts`).
  Code: `Comparisons`, `FileCompared` (`comparison.tsx`).

## Settings pages

- **4. Settings holds settings.** It never links to Onboarding or another one-time setup.
  Checked.
- **56. A Settings page is its title, then sections.** Every block stands under a section heading, also when the page has one block. The one exception is a heading that would repeat the page's title: that block has none, such as the Trackers on Trackers. An action on a list, such as `Add Tracker`, is on its heading's line, or on the page title's when the list has no heading. A name inside a section is smaller than the heading. Warnings has no section heading: its tabs name the list.
  Code: `ListHead`, and `SettingsGroup` which draws it (`page-head.tsx`): one size, one gap above and below, with or without an add control.
- **2. Every setting sits in a group:** its h2 above, its rows in one panel, as Connections draws it. Related settings share a group, such as `qbittorrent.username` and `qbittorrent.password`.
  Code: `SettingsGroup` (`page-head.tsx`); `ListHead` for a list.
- **3. No section collapses,** not even one that holds a single setting.
  Checked.
- **42. The settings of one thing (one top-level key, like `tmdb`) sit on one page.** They are split across menus only for a reason a person using the pages would agree with.
  Code: `settings-homes.json`. Checked: a top-level key homed on two pages fails, unless design-check's `SPLITS` gives its reason.
- **61. A settings group is laid out by itself.** Its values start beside its own longest key, never at an x shared with the page. Two rows share a line where the group's widest control leaves room, and one below that.
  Code: `SettingsGroup` (`page-head.tsx`) measures the key; `.settings-form` (`style.css`) sets the columns.
- **21. A feature that can be off (Password sign-in, OIDC, Let's Encrypt, a Tracker's seeding rule) is a section of its own,** with its on/off switch first, keyed `<feature>.enabled`. It has no Remove button. Its other fields are not shown while it is off.
  Code: `FeatureSwitch` in `SignInMethods`, `LetsEncrypt` (`pages/SettingsBlocks.tsx`) and a Tracker's `Seeding` (`pages/TrackerPage.tsx`). Checked but for the Tracker's, together with `form_order.rs`, which lists the switches that are no feature: one behavior, with no settings of its own.
- **14. A control that depends on a feature is drawn disabled** and follows the feature.
  Code: `Checkbox` with `disabled`, its `?` saying why.
- **5. A setting row is its full key, its control and at most one `?`.** The key has a base and a name that says what the setting does (`scoring.wait_for_better`). Settings that do the same kind of thing use the same word for it. A row for something that is no setting has a plain name: a user's Username and Password, a read-only Redirect URL, the Relay switch over two keys, the add dialogs' Name and App.
  Code: `FieldEditor`, `FieldKey` (`fields.tsx`).
- **23. Beside a key stand its control and its `?` and nothing else:** no badge, no tag, no second label. A title is the thing's own name (`animation`, not `Media path animation`). A name says what the thing does (`pruning`, not `retention`).
  Code: `FieldKey`, `StateMarks` (`fields.tsx`). A pinned key, one read from a file and one a save restarts for say so in the key's `?`.

## Fields and values

- **6. On or off in a table row is a tick; everywhere else it is a switch.** Both are filled `--red` when on, and gray when off. There is no third form. A number is an input with its unit after it.
  Code: `Checkbox` (`checkbox.tsx`), its `type` `inside-table-row` or `switch`. Checked. What a row opens to, under it, is no row.
- **43. An input field never contains a unit.** The field holds the number, and the unit stands right after the field: `120` and then `GB/s`. This holds on every page.
  - Where the value can be written in more than one unit, the unit is a menu: a duration (`days` `hrs` `mins` `secs`), a rate of calls (`per day` `per hr` `per min` `per sec`), a size (`TB` `GB` `MB`), a bitrate (`GB/h` `MB/h`).
  - A unit with no alternative (`%`, a daily quota) is plain text.
  - A field opens in the unit its value is stored in. A duration opens in the largest unit that makes it a whole number (`3` `hrs`, never `0.12` `days`). An empty field opens in the unit of its built-in value.
  - The number may have decimals.
  - A read-only value is written the same way: number, space, unit.

  Code: `UnitInput` (`fields.tsx`), units in `units.ts`; `fittingUnit` picks the unit a value opens in, `menuUnits` what its menu offers. Checked: a unit in a placeholder fails.
- **45. Units are words:** secs, mins, hrs, days, weeks, months, years, and `per min` for a rate of calls. The same unit reads the same on every page. Data sizes and rates keep their short forms: MB, GB, MB/s, GB/h. A shown duration or age is singular for 1 (`1 hr`, `41 secs ago`).
  Code: `timeWord`, `timeAmount` (`units.ts`), `durationLabel`, `momentLabel` (`words.ts`). Checked: a one-letter unit after a number fails.
- **44. An input's kind sets its width.** Its value, its range and its page never do. There are five kinds:

  | Kind | Width | Which inputs |
  |---|---|---|
  | Number | 7 digits, or `Not set` | A number, with its unit after it |
  | Text | 15rem | A name, an email, a user name, a password, a key, a Tag, and every menu but When |
  | Long | 24rem | An address, a path, the format of a file's or folder's name, an Automation's Description, or its When, whose choices hold words and a name |
  | Search | 22rem | A search box, and a list's filter by name |
  | Filter | 10.75rem | A box or a menu in the row `Filters` opens, which holds six |

  An input is narrower only where its place is. In setup's Radarr and Sonarr cards, narrower than an address, the API key is as wide as the address so that they line up (first rule 9). A Tuner Level's row holds three numbers and two menus, so its boxes are narrower. An Adapter's `categories` stand up to four in a line, a key and a menu each, so theirs are too.
  Code: `--number-box`, `--text-box`, `--long-box`, `--search-box`, `--filter-box`, all set in one block of `style.css`; `isLong` (`units.ts`) goes by the setting's key, example or default, and gives the class `text-long`. Checked: a width of a field's own fails.
- **19. A password, key or token is the one Secret field.** It is empty when nothing is stored, and a fixed row of dots when something is. A click into the dots empties the field. Saving the dots untouched keeps what is stored. Beside it stand no `Set` word, no Set, Replace or Remove button, no note about its format and no dialog.
  Code: `SecretBox` (`secret-box.tsx`), `SecretInput` (`fields.tsx`). Checked.
- **20. A user name, a password and an API key are plain fields in their rows** (`qbittorrent.username`, `qbittorrent.password`, `qbittorrent.api_key`). Where a key can stand in for the other two, all three show. Secrets are listed only under Advanced. No other list has a Secrets column.
  Code: the Secrets list is `pages/Secrets.tsx`.
- **60. A refused value says why under its own field,** as soon as the page can know, on every page. A refused row of a table has the red edge of a refused field (`invalid`) and its reason in the cell it is about. Nothing on the form can be saved until it is fixed. Only a refusal that belongs to no field stands in the form's error box.
  Code: `useRefusal` and `FormHold` (`form-hold.tsx`). A drawn `FieldError` turns off the form's `SaveButton` or `SubmitButton` by itself; `aside` is for words that refuse no value. The error under the field is checked.
- **79. A control's label names what it holds** (`Fact`), never an action it does not do.
  Code: `WordChips` (`rule-fields.tsx`).

## Editing and saving

- **7. An edited row carries the edited mark in `--pending`.** A change that is pending and not applied is marked so on every page: the edited mark of a row or a cell, and a count of pending changes. An error stays told apart by its word and its box. A page saves the way every other Settings page saves.
  Code: `FieldEditor` (`.field.changed`); the color is `--pending` (`style.css`), `.tone-pending` as text, read by `.field.changed`, `tr.changed`, `.changed-count` and the Organizer's marks; `DraftProvider` (`fields.tsx`) and `SaveCancel` (`save-cancel.tsx`).
- **57. A Save or Apply says how its request goes.** Every such button does it the same way.
  - The button reads `Saving…` or `Applying…` and cannot be pressed until the request answers.
  - Then a check in `.tone-success` stands beside it for 2 seconds, or a cross in `.tone-error` stays until the next try.
  - The mark takes the free end of the row: left of a right-aligned bar, right of the buttons elsewhere. No button moves.
  - An edit reads as pending until the page shows it saved, and never after.

  Code: `SaveButton` and `useSaving` (`save-cancel.tsx`). Checked.
- **62. Enter never saves a form; only its button does.** In a field, Enter does that field's own job: the next row, the option left, a new line.
  Code: `enterStays` (`modal.tsx`). Checked.
- **80. The UI has no page-wide keyboard shortcuts.** A key works only in the control that has focus, and Escape closes an open dialog, menu or tip.
- **38. In a view that collects changes (Organizer, Tuner), a click only marks.** `Apply` carries the marks out; on the Tuner it is `Preview`, then `Save`. Leaving the view drops them.
  Code: `pages/Organizer.tsx`, `pages/Tuner.tsx`.
- **67. A big change says what it will do before it starts,** such as one that searches for many Titles. Its Preview lists what will happen and nothing that will not.
  Code: `previewed` (`preview-dialog.tsx`) for the Tuner, `TitlePreviewDialog` (`title-preview.tsx`), `ApplyList` and `SearchList` (`pages/Organizer.tsx`), `SwitchToActive` (`pages/SwitchToActive.tsx`).
- **15. No dialog opens for a reversible action,** other than a delete (rule 59) or a big change (rule 67), or for a single field. The field is edited in its row.
  Code: `FieldEditor`.

## Buttons and actions

- **36. A button is a word that says what it does:** `Add Tag`, not `+`; `Delete` when files are deleted, `Remove` when they stay. It is drawn disabled while it cannot act. The one exception: a list of one row has no order arrows.
  Code: the buttons of rule 10. `ResetIconButton` (`icons.tsx`) is the one button without words (rule 46). Checked: a sign in place of a word fails.
- **46. A Reset button is a glyph with no text.** It is the one button without words. It keeps `aria-label="Reset"` and `title="Reset"`.
  Code: `ResetIconButton` (`icons.tsx`); it sits right after its control (`.field-value`, `style.css`). Checked.
- **13. Of the buttons with words, only one that deletes or destroys is filled `--red`.** `--recommended` never means delete, even in a theme where the two look alike.
  Code: `ConfirmDialog` (`confirm.tsx`) alone draws `button.danger`. Checked.
- **59. Every delete and remove asks first,** in one small dialog that names the thing: "Delete Profile 4k-web?", its Delete, then Cancel. A row that only leaves a draft asks too. A season's Delete on a Title's page does not: its Preview names what goes, and the button there reads Save and delete. Dismiss, Cancel and closing ask nothing.
  Code: `BinButton` (`bin.tsx`) asks by itself; any other button is given a `confirm` ([components.md](components.md#a-button-that-needs-confirmation)). A Title's Remove… and the Organizer show their plan in the same dialog.
- **25. An action on a row sits in the row or in its expansion,** never in a new column. While it runs, the row shows a spinner. A finished Check leaves a mark beside its button until the page is left or it runs again: a check in `.tone-success`, or a cross in `.tone-error` with the reason behind a `?`. A Connect's reason stands beside its cross in words, and a refused key or password reads Unauthorized; on a phone it is a line under the buttons that comes with the failure, as a field's refusal does (rule 60). When the answer takes the button off the page, it stands where the button stood. A state such a mark can say is said by the mark alone, with no word for it on the row or in the heading. On the pages that know the state unasked, the mark stands from the start.
  Code: `ButtonSecondary` with `ask` (`button.tsx`): a spinner over its word, then the mark.
- **75. No message pops up to say that an action worked.** The page itself shows the result, such as the new row, the changed value or the check beside Save. A failure, or a fact the page shows nowhere else, stands in place, where the action was taken.
  Code: the check beside a save, `SaveButton` (`save-cancel.tsx`). Checked: anything fixed over the page fails, unless it is listed.
- **72. Every step of setup has Next and Skip.** The buttons that do the step's work, and then Next, stand at the left. Skip stands alone at the right end of the same line with its `?`, plain on every step, and on a line below where it does not fit. What Next found wrong, and what Import's Connect found, stands above the buttons and may move them (rule 34). What connects one thing, such as the download client's Connect, stands with that thing. Import's one Connect asks both apps, so it stands before Next, and each app's card shows its own answer. An app that refused it does not hold Next once the other is connected (rule 60).
  - Connect proves a connection, and Next applies what the step still holds. The spinner beside it turns meanwhile, then a check stands there, and only then the next step opens. When something fails, the step stays and says what.
  - Next is enabled only when the step can go on as it stands, by the rule that holds a form's Save (rule 60): it has something to confirm, every required field and row is filled in, nothing is refused, no Connect in the step is still being answered, and what the step connects is connected with the values now in the fields. What is missing shows by its asterisk and its field's own state, never by a sentence. Skip always goes on.
  - The line stays at the window's bottom on a long step.

  Code: `StepButtons`, `useStepNext` (`step-buttons.tsx`); `canGoOn` (`onboarding.ts`) is the one rule, `isConnected` there says whether a Connect still stands, and `StepHold` (`form-hold.tsx`) counts every refusal in the step, and every Connect with no answer yet.

## Lists and tables

- **10. A list of things (connections, Media paths, rules) is the shared table.** Lists share their columns, and columns never change over time. The add control names what it adds in the UI's own word for it, such as `Add Media path`, `Add Tracker` or `Add condition`, and so does a dialog's button that saves the new thing. A bare `Add` stands only where the name does not fit, listed under Exceptions. The delete control is the `--dim` bin that turns `--error` on hover or press.
  Code: `ColumnTable` (`columns.tsx`); one connection table: `CONNECTION_COLUMNS` (`columns.tsx`), `AddressCell` (`address-cell.tsx`) under Name, Address, State; `ButtonPrimary` (`button.tsx`); `BinButton` (`bin.tsx`). The bin is checked.
- **51. Every table is one table,** and behaves the same: a framed panel, a raised head, a rule after a row-head column, rows alternating `--row` and `--row-alt`, two grays that barely differ, and the same rows (rule 63). What stands in a column lines up from row to row. No page has its own table look.
  Code: the Tables block in `style.css` styles bare `table`, so every table gets it; a bad value is `.tone-bad`. The Organizer (virtual rows) and the Compare list (paired lines) are grids that wear the same frame, head, rows and expanded-row ground. A table that is a framed panel's body (a season) shares the panel's frame. Checked: a frame, ground or edge set on a table outside that block fails.
- **73. A column head names what it measures.** Where a table shows what is held and what would replace it, the heads are Your file and New file, and what is held comes first. Where a row sums several files, they are Your files and New files. No head reads only Size when a row has two sizes.
  Code: `YOUR_FILE`, `NEW_FILE`, `YOUR_FILES`, `NEW_FILES` (`words.ts`).
- **78. When one column's value changes, that one column shows the change.** What goes is crossed out, what comes is marked, both in `--pending`, and the rest is plain. In a Preview's list, what comes stands first, then what stays, then what goes. There is never a column for now and another for after. Where a whole row is replaced by another, as in Choose, where a held file stands against a chosen Release, each keeps its row.
  Code: `Changed` (`changed.tsx`), `TitlePreviewDialog` (`title-preview.tsx`), `TagEditor` (`title-head.tsx`).
- **74. A page counts one thing in one unit, and films and shows are counted in Titles.** A sentence, tile, button and table about the same films and shows all give the same number of Titles, never of files or episodes in one of them. A show in a list reads as a film does, with no count of its episodes or files: its card gives its state and its size. The bar or frames on the card show how much of it is held. Episodes are counted only on the show's own page and in what is about that one show, such as its dialogs. Files are counted only where the files themselves are the subject: what a scan reads, what waits to be imported, one Title's files.
  Code: `choicesOf`, `leadWords` (`switch-active.ts`), `broughtIn` (`setup-arr.ts`). Checked: in a component or its words, a number counted in files or episodes, or with no unit, such as 7 of 120 or 4 not out yet, fails unless Exceptions lists it (`count`). Not checked: a sentence the server writes, a number with its unit in a column head, a count whose words are passed through a variable. A reviewer reads those, and whether a listed count still stands beside Titles for the same thing.
- **63. Every table row has exactly one style from [Row styles](#row-styles),** `plain` included.
  Code: `TableRow` for a table, `GridRow` for the Organizer and the Compare list (`table-row.tsx`): `rowStyle` is required and typed by `row-styles.ts`. Checked: a `<tr>` drawn anywhere else fails, and so does a look given to `tr` that is no row style.
- **37. A click anywhere on a row opens or selects it,** and does nothing more. An action is a labeled button inside. No mark stays after a row is unselected.
  Code: `opens` on `TableRow` and `GridRow` (`table-row.tsx`): the row presses its own first link or chevron, or runs the function it is given. A link, button, field or tick inside keeps its own click.
- **47. A list to choose from marks the chosen one and the recommended one by the row's color.** It has no column for that. What is held is the first line, under the column heads and gray like them (`held`): a line to compare with, never one to choose. A second click on the chosen row unchooses it.
  Code: `ReleaseTable` (`release-table.tsx`).
- **48. A ruled-out row always shows its reason,** a `.tone-bad` tag. One ruled out for a number shows that number red in its column too.
  Code: `ReleaseTable`: the Seeders column.
- **28. A list's heading carries the `?` that says what the list is for.** The form that adds an entry explains nothing.
  Code: `ListHead` (`page-head.tsx`) with `Help`.
- **33. A toolbar fits one line:** a search box, a sort control and a `Filters` button. Filters open in a second row.
  Code: the toolbar in `paged-list.tsx`.
- **27. A thing that opens and closes carries a chevron.** An open list shows at most eight rows and scrolls inside.
  Code: `TaskBar` (`task-bar.tsx`).

## Color and type

- **12. Only a thing that can be clicked has a border, a fill or a pill shape.**
  Code: `KindTag` and `.pill` (`common.tsx`) are plain text. Checked.
- **49. Selected has one look everywhere: `--selected`.** Current, active and picked are selected. A file held is selected on a card and a frame; in a list to choose from it has its own row style (rule 47). `--selected` fills only a selected row, button or menu item. `--beam` is light: progress, the focus ring, a lit edge. Neither is ever a text color.
  Code: `--selected` and `--selected-ink` (`style.css`). Checked: a text color that reads `--selected` or `--beam` fails.
- **50. What Bowerbird recommends has one look: `--recommended`.**
  Code: `--recommended` and `--recommended-ink` (`style.css`).
- **52. `--red` is a fill or an edge, never text.** Error text is `--error`, lighter so small words stay readable.
  Code: `style.css`.
- **53. A new look is a new token, defined once, or it is an existing token.**
  Checked: these fail outside `style.css`'s theme block: a raw or mixed color, a shadow, a font size, a radius, a layer or a new property. So do a color in a component, a token [Tokens](#tokens) does not list, and a stylesheet of a page's own. The header's curtain (`drawings.css`) keeps its own colors.
- **54. Text takes one type style and one tone from [Styles](#styles).** This holds for headers, buttons and tags too. A rule in the stylesheet sets neither a face, size nor tracking of its own.
  Code: the Styles block of `style.css`; `pnpm library` draws each. Checked: a face, size or tracking outside the Styles block fails, and so do a weight other than 400, 500 or 600 and a text color that is not a tone.
- **64. A state changes a thing's look through a class [States](#states) lists for it.** Do not invent a new mix of colors for a state that has one.
  Checked, and every class a component gives must have a style.
- **65. A fill that says something (`--selected`, `--recommended`, `--red`, `--ink`, a status color) is used only where [Fills](#fills) says,** with the text color it names.
  Checked.

## Tokens

Read this before touching ui/. Colors come from the theme the setting `appearance.theme` names: each theme in ui/src/themes.json sets every color token, and ui/src/theme.ts paints it onto `:root`. The values below are Screening room's, the default. A new color token goes into every theme. Every other value is in the theme block (`:root`) of ui/src/style.css.

| Role | Token | Value |
|---|---|---|
| Surfaces | `--page` `--sunken` `--panel` `--raised` | #080808 #0c0c0c #121212 #1b1b1b |
| Table rows | `--row` `--row-alt` `--row-hover` | #121212 #181818 #272727 |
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
| Field width (rule 44) | `--number-box` `--text-box` `--long-box` `--search-box` `--filter-box` | 7 digits; 15 24 22 10.75rem |
| Show card plates | `--stack-step` | 7px: how far each plate sits out |
| Layers | `--layer-under` `--layer-raised` `--layer-header` `--layer-popover` `--layer-dialog` `--layer-tooltip` `--layer-skip` `--layer-blackout` | -1 1 2 40 50 60 70 80 |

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
| `.tone-attention` | `--attention`: look here, a difference (`.differs`), a problem that does not stop work |
| `.tone-error` | `--error` |
| `.tone-success` | `--success` |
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
| `held` | The file held, over the Releases to choose from |
| `current` | Picked or active now |
| `recommended` | Recommended by Bowerbird |
| `changed` | Edited, not saved |
| `invalid` | Refused, or missing something it needs |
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
| `button` | `primary` `danger` `pending` `link` `reset-button` `remove` `switch` `tick` `on` `fold` `help-mark` `tip-value` `organizer-finding-word` `organizer-dim` `organizer-planned` `bin-button` |
| `.nav-count` | `alert` |
| `.search-row` | `on` |
| `.sample-row` | `at` |
| `.bar-fill` | `fetching` `queued` |
| `.save-bar` | `bottom` |
| `.card` | `card-show` |
| `.poster` | `drawn` |
| `.card-note` | `trouble` |
| `.setting-line` | `changed` |
| `.tag` | `edited` `tone-bad` |
| `code` | `path` `release` |
| `.dialog` | `match-dialog` `move-dialog` `remove-dialog` `pick-dialog` |
| `h3` | `tone-error` |
| `.field` | `changed` `invalid` |
| `label` | `check` |
| `.source-editor` | `changed` |
| `li` | `problem` `done` `current` `skipped` `failed` |
| `.setup-step` | `closed` |
| `b` | `organizer-after` |
| `span` | `unit` |
| `select` | `unit-menu` |
| `.tuner-profile-head` | `changed` |

## Fills

The fills that say something, the text on them, and what wears them. A surface (`--panel`, `--raised`) needs no line. Rule 65. The `gradient` line lists the hard edges and the card panel first rule 6 allows.

| Fill | Text on it | On |
|---|---|---|
| `--ink` | `--selected-ink` | `button.primary` `.filters-open[aria-expanded="true"]` `.range-tick` |
| `--white` | `--black` | `button.primary` `button.switch[aria-checked="true"]::after` |
| `--red` | `--ink` | `button.danger` `button.switch[aria-checked="true"]::before` `button.tick[aria-checked="true"]::before` `.nav-count.alert` `.field.invalid::before` `.field::before` |
| `--error` | `--black` | `button.danger` |
| `--selected` | `--selected-ink` | `.search-row.on` `.frame-held` `.bar-fill` `button.on` `.size-slider-dot` `.match-row[aria-pressed="true"]` `.match-row[aria-pressed="true"] *` `.folder-row[aria-pressed="true"]` `.folder-row[aria-pressed="true"] *` `tr.current` `.settings-side::before` `a[aria-current="page"]` `.organizer-row.current` `.dot-now::after` `li.done::after` `.setup-step-sign` `.sample-row[aria-selected="true"]` |
| `--beam` |  | `.frame-fetching` `.bar-fill.fetching` |
| `gradient` |  | `.frame-fetching[style]` `.card::before` |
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
| `--longest-key` | The characters of an Adapter's longest saved category, which set how many stand in a line (rule 44) |
| `--fold-gap` | From a folded Event's caret to its text |
| `--number-box` | Narrower in a Tuner Level, whose row holds three (rule 44) |
| `--col` `--col-narrow` | A list column's width, and on a narrow window |
| `--cell` `--priority` `--resolution` `--remux` `--size` `--hdr` `--short` `--long` `--bin` | A Tuner Level's column widths |

## Exceptions

Three steps of setup, three pages, four tables, five dialogs and one cover break a rule by design, and nothing else may cite them:

- **Scan** (first rules 3 and 8, rules 10, 25, 32 and 72) holds how far each Media path's scan is. The Media paths stand two to a line, with an odd last one alone at the left, since each has only its reels and one fact. The reels stand for the spinner of a running row. Two seconds after every scan ended, the paths fold into one line of what the Library holds, over one line of posters that never changes. Under them stands Issues, because that list is what the scans found. Its Import bar stays at the window's bottom, with Import in the place of Next and Continue in the place of Skip. With no Issues, Continue stands there alone, since nothing is left to apply.
- **Media paths in setup** (rule 72) says on a Media path's row what still holds Next, in as few words as it takes, such as At least one Tag: an imported one has its fields in a dialog, so no asterisk on the page can say it.
- **Complete** (first rule 5) credits TMDB and TheTVDB, whose data every page after it shows. Its buttons finish setup, so it has no Next and no Skip (rule 72).
- **A Title's page** (first rule 5) ends its left column with one line that credits TMDB and TheTVDB, since TheTVDB asks that its credit be shown to people viewing its data.
- **An Automation's page** (first rule 0, rules 8, 56 and 58) opens with its form, which has no heading: the form is the Automation the title names. The first line of a webhook's Headers has a second `?`, on the signature a receiver has to read. Under code the public key stands beside the URL, where the line has room, and in the form under the Headers. Every row of Test Events names its event, such as `title.changed`, since a row is one event and a script and an agent know it by that name.
- **Switch to Active** (first rule 12, rules 34 and 36) says under each of its three choices what happens to the files afterwards, also that missing episodes still download and that upgrades may come with new uploads. Without that, Lock and Skip read as if downloads stop. All three buttons switch, as the page's name says, so each names only what it does with the Titles listed: the third reads Do nothing. A Title given a Profile it meets leaves the list at once, so the list and the counts always agree. A refused Profile adds its line to its own row, since a list of hundreds cannot hold that room in each.
- **The table of each Tracker's answer** (`TrackerAnswers`; rules 11, 17 and 58) has no head. Choose has `TrackerLine` instead, a mark and a name for each on one line, with the rest in the mark's tip. A row reads a check and `2 Releases`, or a cross and why the search failed, so an answer and a failure stand in one place. What the Tracker was asked is in the words sent, an id among them.
- **The comparison table** (first rule 0) names the size per hour Size: each value ends in `/h`, and the table shows no other size. A table that also has the size of the whole file calls the two Size and Size per hour.
- **The Media paths table** (first rule 0, rules 8, 10, 15, 30, 32, 36 and 60) shows only what decides something. Name, Path and Download folder are as wide as what they hold, and Tags takes the rest: as many Tags as fit on one line, then a count whose tip has the others. A first Tag too long for the line is cut, and its tip has the whole Tag; with no room for that, the count stands alone, such as 3 Tags. With one Media path there is no Tags column and no Remove, and with no two that share a kind there is no Order and no arrow. The `?` beside its name says in two sentences how the order works. Files take space twice and +16 more open their own tips, with no `?`. An arrow that leaves a Media path in need of a Tag opens its dialog, and Cancel there undoes the move. One that takes neither kind says Films, shows or both among its Tags, where there is room for it. On a phone the download folder is labeled Downloads, so its path stays on the same line.
- **The waiting Tasks** (rule 73) stand in one table for each day, whose first head is the day, such as Tomorrow, in place of Name. Only the first table names the other columns, since all of them line up.
- **The Preview of a List** (rule 67) also counts what the List will not ask for, by reason, over the count of what it will. Its counts then add up to the list a person knows, so a short count does not read as a fault.
- **The Media path dialog** (rule 22) names the setting `tags` as Tags, the word the table has over the same Tags.
- **The name dialog of every other show or film** (rule 15) holds a single field, so that every row of Names of newly added files is edited one way, beside the values a name can hold and its example.
- **Choose** (first rule 10, rules 34 and 48) lights no held row under the pointer, since that row cannot be chosen. It puts Chosen before the name of the row clicked, beside Recommended or Same Release, so a name that filled its line takes a second one. A row is faded when it cannot be chosen, unless it is the recommended one, and one a Rule refuses that can be chosen keeps its reason unfaded. A Release that is only no better than the file held shows no reason; when none is recommended, the line over the list says why.
- **The folder picker** (first rule 0, rules 32 and 34) cuts a long name in a column, so that three columns fit and every row has one height; the path line, the button and the tooltip have the whole name. An empty folder and a refusal are plain text in their column, since a box there would read as a fourth column. The path line keeps its room while no folder is selected, so the first click moves no column. A path too long for its line wraps at any width, in the path line, the button and the message that names a missing folder: a path is never cut there, and what is under it moves.
- **The cover on the way to the Library** (first rule 5, rules 41, 53 and 75) turns the whole window to the page's own black over 1 second, with a few words and the one emoji of the UI. It stands for 2 seconds or until the Library is drawn, whichever is later. It stands in place of the spinner, so nothing half drawn shows while Bowerbird restarts.

What `design-check` lets through, each with its reason:

| Check | Where | Why |
|---|---|---|
| `add` | `src/rule-fields.tsx` | The number box of a condition on year, rating or votes: seven digits wide (rule 44), too narrow for `Add Rating`; the row's first box names the fact |
| `add` | `src/pages/Tuner.tsx` | The head over a Profile's Levels: its column is as wide as the bin under it, and the range beside it needs the room |
| `fold` | `src/action-list.tsx` | What an action will do: a row per group, each opening to its lines |
| `fold` | `src/comparison.tsx (3)` | A comparison, open until closed |
| `fold` | `src/job-story.tsx (2)` | A long list of Release names inside an opened Job |
| `fold` | `src/pages/ScanStep.tsx` | The paths an import left out |
| `fold` | `src/pages/TitleHistory.tsx` | A Title's old Jobs, as the agreed Title page has them |
| `save` | `src/pages/Organizer.tsx` `src/preview-dialog.tsx` | The button opens or answers a dialog; the request is sent by a SaveButton |
| `button` | `src/pages/SignIn.tsx` | Never held: a password manager's fill may reach the page only at the press |
| `heading` | `src/pages/SignIn.tsx` `src/title-head.tsx` | The sign-in card and a Title's page have no PageHead |
| `enter` | `src/pages/SignIn.tsx (3)` | Signing in saves nothing |
| `enter` | `src/unmatched.tsx` | A search |
| `input` | `src/pages/Account.tsx (2)` `src/pages/SignIn.tsx (3)` | A password being chosen or typed to sign in, not a stored Secret |
| `count` | `src/setup-arr.ts (3)` `src/scan.tsx (2)` | What a scan reads or misses: files on disk, whose Titles are not known until it ends |
| `count` | `src/pages/UnseenFolders.tsx (2)` | The files of a folder that is not found, against those there |
| `count` | `src/pages/Warnings.tsx` | The files and folders one Warning says are not imported |
| `count` | `src/pages/Activity.tsx (2)` | The episodes one show's Want gained and lost |
| `count` | `src/words.ts (16)` `src/title-draft.ts (5)` `src/pages/TitleHistory.tsx` `src/search.tsx` `src/scope.tsx` `src/title-dialogs.tsx` `src/title-preview.tsx` `src/title-seasons.tsx` `src/title-side.tsx` | One Title's files or episodes, on its page and its dialogs |
| `count` | `src/import-screen.tsx (2)` | How far an import is, and the seasons a show on disk opens to |
| `count` | `src/scan-progress.ts` `src/library-search.tsx` | How far a run is, in files read or in Titles |
| `count` | `src/fields.tsx` `src/pages/ImportStep.tsx (3)` | Which row of which list, for a screen reader; it counts no Title |
| `count` | `src/pages/Organizer.tsx` | The label of a row's files; it holds no number |
| `switch` | `src/pages/AutomationPage.tsx` | An Automation's Enabled: Name comes first, and Enabled stands beside When |
| `state` | `src/pages/SettingsBlocks.tsx (2)` | The certificate's state, a row of its own with its date; the row style of a refused Media path |
| `state` | `src/save-cancel.tsx` | The label of a Save while its Preview is read (rule 57) |
| `word` | `src/paged-list.tsx` `src/pages/SettingsBlocks.tsx` `src/rule-fields.tsx` | The × inside a tag; its label says the word |
| `word` | `src/move-arrows.tsx (2)` | The order arrows (rule 36) |
| `row` | `.organizer-row[data-odd]` | The alternating gray: the list draws only the rows in view, so CSS cannot count them |
| `row` | `.organizer-row[data-keyed]` | The keyboard's place, an outline over any row style |
| `row` | `.organizer-row[data-remove] (3)` | A mark on the name, dots and tick, over any row style |
| `table` | `.rows (4)` | A list field's rows of inputs, no table to a reader |
| `table` | `.schedules (3)` | On a narrow window the last run goes under its row, so the row takes two lines |
| `table` | `.stack (2)` | On a narrow window a row is a block of labeled lines |
| `table` | `.tuner-levels (5)` | Too narrow for eleven columns, a Level takes two lines |
| `table` | `.tuner-table (2)` | The Tuner's table keeps its own frame inside its box |
| `scroll` | `.table-scroll` | A table wider than its box scrolls in the box, never the page |
| `scroll` | `code.path` | A path longer than its box |
| `scroll` | `.folder-columns` | A column for each folder on the way to the lit one |
| `scroll` | `.source-editor` | Code, whose lines do not wrap |
| `scroll` | `.organizer-scroll` `.organizer-foot` | The Organizer has a column per Profile and Media path |
| `popup` | `a.skip-link` | The keyboard's link past the menu |
| `popup` | `.tooltip` | The text of a `?`, opened by a person |
| `popup` | `.dialog-backdrop` | A dialog, opened by a person |
| `popup` | `.blackout` | The cover on the way to the Library, in place of a half drawn page |
| `width` | `.search input` | It fills the header's search, which has the search width |
| `width` | `.unit-input select.unit-menu` | A unit reads as a word, as wide as it is |
| `width` | `.tuner-levels select:not(.unit-menu)` | A Tuner Level's row (rule 44) |
