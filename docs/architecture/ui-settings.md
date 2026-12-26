# UI: Settings and the Tuner

This file says how a value goes from an edit to a save, and why each Settings page has the shape it has. Read it before you change a page under `/settings`, a form or a refusal. Without it, a page saves on its own, drops an unsaved edit or shows a refusal far from the value it is about.

What every page shares is in [ui.md](ui.md). How the server stores and applies settings is in [settings.md](settings.md) and [config.md](config.md). How a setting must look is in [design-language.md](../design-language.md).

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="../diagrams/ui-settings-dark.svg">
  <img src="../diagrams/ui-settings-light.svg" alt="An edited value waits in the page's one Draft. The page checks what it can know by itself, and a wrong value holds Save. Save sends every edit in one call, and the server checks each value and writes all of them or none. A refusal goes back under its own field. After a save the page reads the values back, then lets go of the edits.">
</picture>

Nothing on a Settings page is written until Save, except what saves on its own click (an `On` tick, a move of a card, a confirmed Remove). The Draft holds only what differs from the stored values. So a value set back to what it was drops out, and a save does not undo what someone else saved meanwhile.

## The Draft and Save

### A subpage edits through Fields and one Draft
**Chose:** `ui/src/fields.tsx` draws an input per Field shape. Every edit waits in one Draft until Save sends it as one `settings_save`, all or nothing. Enter sends nothing. Leaving with edits asks once, from any link or Back; a reload asks through the browser. An edit made while a save runs is kept.
**Over:** a form per group; saving each field as it changes.
**Because:** settings that work together must be checked and saved together. One Save per page also says plainly what is not saved yet.
**Revisit if:** a key needs an input its shape does not give; then add a shape, not a page.

### Save sends what is judged alone first, and settings last
**Chose:** when a page also holds edits that are not settings (Account's user name and password, a Schedule's row), Save runs in this order:

1. `settings_save` with `plan`, so a refused setting stops the save before anything is written.
2. The page's own edits, the password before the user name.
3. One `schedule_set` per edited Schedule.
4. `settings_save`.

**Over:** settings first; one operation for everything.
**Because:** a settings save may restart the server, so nothing can follow it.

### Save and Cancel are one control
**Chose:** `SaveCancel` (`ui/src/save-cancel.tsx`) draws every Save with Cancel beside it. On a page both are off until something changed (`cancelOff`). In a dialog Cancel stays on, as it is the way out. The bar at the top stays, idle, when nothing changed; the one at the bottom shows only with edits. On Storage they stand on the heading of the first group they save (`inHead`), since its Media paths save at once. A page's Cancel empties the Draft without asking. A dialog's asks once when something is unsaved, since Escape and a click beside it close it too.
**Over:** a Cancel added page by page.
**Because:** a page showed Save with no way back. One control means no page can draw one without the other. A page's Cancel loses only edits still in view.

### A tool that is not a field stands under Save
**Chose:** on a `FormPage`, Save follows the fields. A Tracker's Delete goes in the `after` slot, under Save.
**Over:** a tool between the fields and Save.
**Because:** Save read as part of the tool above it.

### A list is rows; Add and Edit open the thing's own form
**Chose:** a list of things (Compare connections, Jellyfin servers, users) is rows with nothing to edit in them. `Add` is at its head and each row's actions at the row's end. Add and Edit open the same form: a `Dialog` for a few fields, a `FormPage` at its own address for a thing with sections. Each form has its own Draft and Save. A confirmed Remove saves at once.
**Over:** every item as an open form under one page Save; a page per thing, however small.
**Because:** open forms side by side are hard to scan. With a save per form, a half-edited second item never goes along with the first.
**Revisit if:** a thing outgrows its dialog; then it moves to a `FormPage`.

## Fields

### A key reads whole; its group and its choices read in words
**Chose:** each input is labeled with its whole key, under its group named in words ("Rate limit", `groupWords`). A choice's value reads in words too, `tvdb` as "TheTVDB" (`choiceWords`), and the stored value stays as it is. A name the schema gives a choice wins (`Field.choice_names`), so a language has one name everywhere.
**Over:** a key split from its group; a key in words.
**Because:** a key is what YAML, an agent and a person all look for, so it stays whole. A stored choice is often only a code.

### Keys come in the order a person fills them in
**Chose:** every type with two or more keys names its order in `x-order`. `crates/bowerbird/src/form_order.rs` fails on a type without it.
**Over:** serde_json's `preserve_order`.
**Because:** that feature would change the order of every map Bowerbird writes.

### A key says where its value comes from only in its `?`
**Chose:** a row or a group has one `?`, beside its key. It holds the key's help, then a line per state: `File: <path>`, `Pinned: <reason>`, `Restarts: <reason>` (`StateMarks`, `originMark`). A value from the environment or a flag pins its key. A default says nothing. An edited value no longer says File.
**Over:** a caption beside the input; a word beside the key; a `?` for each fact.
**Because:** a caption wrapped under the input and moved it. The reason for a restart comes from `settings_get`, so a person and an agent read the same words.

### An input shows the value in force
**Chose:** a Field serves its `default` wherever Rust has one, and the input shows it as any value. Emptied, the input returns to it once left, and stores nothing. A new item holds only its required keys.
**Over:** a default in placeholder gray; a new item written with every default.
**Because:** placeholder gray also marks an example and a disabled field. A default written into an item stops following the default when that changes.

### An empty input shows an example
**Chose:** every typed Field serves an `example`, and its empty input shows it. A Span, Rate, Percent or Frequency has its shape's own. A text or a number has its key's `#[schemars(example = …)]`, which agents read too. `every_typed_key_has_an_example` fails on a key without one.
**Over:** `unset` as the placeholder; a line of help under the field.
**Because:** a blank field says nothing about the form it takes.

### A required value has an asterisk
**Chose:** a value the person must give has an asterisk after its key, but not in a list's column heads. `mustGive` decides: the schema's `required`, with no default, not nullable and not pinned.
**Over:** an asterisk on everything the schema requires.
**Because:** a key with a default or a pin has its value already.

### A Secret is one masked field
**Chose:** the one Secret field ([design-language.md](../design-language.md)). A typed value replaces the stored one. Saving the dots untouched keeps it. Emptying the field removes it where the key may be empty. Stored Secrets are listed only under Advanced (`ui/src/pages/Secrets.tsx`). A password typed to sign in or to change it is a plain password input.
**Over:** Set, Replace and Remove as separate controls; a mask as long as the value.
**Because:** `secret_list` serves only if a Secret is set, which a mask of fixed length needs and no more. The mask's length tells nothing.

### Each group's keys set its own column
**Chose:** the key column is as wide as the group's widest key and its marks, measured by `useKeyColumn`. On a phone the key stands above its control. A key breaks only after a `.` (`FieldKey`), with its marks on its last line. A select is at most 16rem wide and cuts a long option.
**Over:** one fixed column, or one for all pages; a break at `_`.
**Because:** a key that wrapped in a fixed column read as two keys. One column for every page left short keys far from their values. A break at `_` cuts a name in two.

### An unset group opens on Edit and drafts nothing
**Chose:** an unset group's Edit opens its keys, and nothing is drafted until one is typed in. Its Remove follows its keys.
**Over:** drafting the group as it opens; Remove in Edit's place.
**Because:** a second click where Edit was would remove the group.

### A typed name is made valid as it is typed
**Chose:** every field for a new name passes the text through `typedName`, so only a taken name is refused.
**Over:** changing half of it and refusing the rest.
**Because:** a person saw their name edited and then still refused. A dropped bracket loses nothing.

### A list of choices adds by a typed pick
**Chose:** a list of choices (`engine.languages`) adds through a box that offers what is not in the list, narrowed as you type. Nothing is added until one is picked. A list of groups with one choice that must be given adds the same way, its other fields at their defaults.
**Over:** Add appending a row set to the first choice.
**Because:** the first choice is a guess, often one already in the list.
**Revisit if:** the order of a choice list matters.

## Refusals

### A refused value is one `FieldError`, under its input
**Chose:** `FieldError` draws every refused value, on pages, in dialogs, on sign-in and in a typed filter. It stands under its input and moves no column or chip. A list row's refusal stands on its row; a list drawn as raw JSON lists each refusal below the input with its key. Every form with a required input sets `noValidate`. No count of refusals stands beside Save.
**Over:** a place per form; the browser's bubbles; "N not saved".
**Because:** one refusal read three ways across forms. `settings_save` names the row or its key (`levels.0`), so the page can put it there.

### A refusal the page can know holds Save at once
**Chose:** the page judges what it can (`ui/src/refusals.ts`). Such a refusal turns Save off at once. It is drawn when the field is left, when a save is tried, or 700 ms after typing stops on a wrong value. An empty required field waits to be left. A refusal only the server knows holds Save until its value is edited. Each form is a `FormHold` (`ui/src/form-hold.tsx`). Sign in stays pressable, since a password manager's fill may reach the page only at the press.
**Over:** a refusal at the first letter; one only after Save.
**Because:** a value half typed is not wrong yet, and a form should not open full of refusals.

### A refused value says what its Field takes
**Chose:** one wording from the Field, served as its `expects`: "a whole number, at least 0". The page and `settings_save` both use it, and a bound is part of it. It never says "must"; `a_refusal_says_what_its_field_takes` holds that. `settings_save` checks every value against its Field before the Rust type parses it. A number field is a text input, so "abc" stays as typed.
**Over:** serde's message ("invalid type: string, expected u32"); checks only in the browser.
**Because:** a Rust type's name tells a person nothing, and an agent should get the words a person sees.

### A refusal of an unchanged value goes at any edit of its item
**Chose:** after a refused save, a refusal of a value the person changed stays until that value changes. A refusal of a value they did not change goes at the next edit of its item.
**Over:** each refusal waiting for its own value; all going at any edit.
**Because:** an unchanged value passed before, so its refusal is about how it fits an edit. A Media path that another now lies inside is one. The cost: a refusal that is still true hides until the next save names it again.
**Revisit if:** `settings_save` names the value a refusal relates to.

### A Config item left out is one `ItemTrouble`
**Chose:** a Config item the running process leaves out reads Invalid, or Not valid YAML, through `ItemTrouble` (`ui/src/common.tsx`), with its refusals behind a `?`. With a State column it is the state, alone. Elsewhere it follows the name, and brings its own space.
**Over:** each row drawing the word.
**Because:** four rows each drew it against the word before it, so two words read as one.

## Where things are

### Settings subpages home each key by prefix
**Chose:** `ui/src/settings-homes.json` lists each subpage's key prefixes and Config kinds. A key lives on the page with its longest matching prefix. A Rust test, `settings_homes`, fails on a key or a Config kind with no home, and on a prefix used twice.
**Over:** a list of every key in TypeScript; a home per section alone.
**Because:** a whole section goes to a page with one prefix, and a new key under it needs no edit. JSON is what both sides can read.
**Revisit if:** a key's page needs more than its prefix says.

### A subpage has one heading, its name in the side list
**Chose:** every heading under it names what it holds, never "Settings", and no two share a name.
**Over:** a "Settings" heading above a subpage's keys.
**Because:** inside Settings, the word said nothing.

## Media paths

### Media paths are one table in their order
**Chose:** `MediaPaths` draws a row for each Media path, in Config's order.

- The Kinds it takes are glyphs before its name. Its Tags are one list, two at most, then a count that opens to the rest. Any marks the last of a Kind.
- ↑ and ↓ move a row past the next one that shares a Kind with it (`stepPast`), since only between those two does order decide anything. A move saves at once. One that leaves a Media path in need of a Tag opens its editor on the moved Library instead.
- What is wrong stands in red in the cell it is about, on a row with a red edge (`invalid`).
- With no Kind shared there are no numbers and no arrows.

**Over:** a column of cards for each Kind, each ending in its default; a column of Tags for each Kind.
**Because:** a Media path in two columns showed twice, and its download folder had no room. One row holds all of it, and the order reads top to bottom, as placing works ([placement.md](placement.md)). Arrows work by keyboard and on a phone.
**Revisit if:** the list gets longer than a screen.

### Setup's step is the same table
**Chose:** setup's Media paths step draws `MediaPaths`. After an Import it passes a Library not saved yet (`held`), made from the root folders (`libraryFilled`). Every change goes to that Library, and Next saves it. The dialog asks `settings_save` with `plan` first, and shows only what it refuses of the Media path being edited, since another may still have no folder here.
**Over:** a form of its own for setup; saving each root folder at its own path when the step opens.
**Because:** two designs for one list confused people. A root folder's path is often another inside Bowerbird's container, and a save refuses a folder that is not there.

### A new Media path goes just above the last
**Chose:** Settings and setup add a Media path just above the last of its Kinds (`put`). One switched on for a Kind lands there too.
**Over:** first in the order.
**Because:** order is the only priority. There a new Media path takes only what nothing before it takes, so adding one never moves where things go.

## Schedules

### A Schedule edits in its row
**Chose:** each row has an `On` tick and an `Every` field, under the Schedule's raw name in code. A Schedule that follows another shows its state as text. An edit joins the page's Draft, and Escape puts the row back. A time that is wrong or outside the bounds is refused in the row (`everyError`).
**Over:** an Edit dialog or a Save per row.
**Because:** a Schedule has only two values, so a dialog would be a longer way to them. One Draft keeps one Save for the page.

## Trackers and Adapters

### A Tracker opens on its own page
**Chose:** Settings > Trackers is rows, and the `On` tick in a row saves at once. A row opens `/settings/trackers/<id>`, and Add opens the same page at `/settings/trackers/new`, whose first field picks the Adapter. The page is one Draft in sections. `ui/src/tracker-sections.json` names each section's keys in order, and `every_tracker_field_has_one_section_on_its_page` fails on a key it leaves out. A Tracker's points are edited in the Tuner alone.
**Over:** a page drawn from the Field list in order; a dialog.
**Because:** a Tracker has many settings. Named sections keep the sign-in, the Rate limit and seeding apart as more arrive.
**Revisit if:** one section grows longer than all the others together.

### Any number of Trackers may use one Adapter
**Chose:** Add offers every Adapter that has a name, used or not. The new Tracker's id comes from its name, else from its Adapter.
**Over:** only the Adapters no Tracker uses yet.
**Because:** an Adapter can serve several sites, so a used one is still a valid pick.

### A Tracker is tested only on a click
**Chose:** Connect on a Tracker's page reads the Tracker's first Feed page with the values on the page (`indexer_test` with `feed: true`, and the unsaved `tracker` and `secrets`). It saves nothing. Its mark says a state a call found, from the page's opening; the rest, such as Off, is a word. Connect is disabled while Bowerbird does not call the Tracker and no edit may change that.
**Over:** testing as the page opens; a result word beside the state word.
**Because:** it is a real call to someone's site. It uses the quota and can sign in. A result word only repeated the state.
**Revisit if:** `tracker_list` stops showing how the last call went.

### A seeding condition is turned on with a Switch
**Chose:** `seeding.ratio` and `seeding.seed_time` each have a Switch before their value. `seeding.remove_when` shows only when both are on.
**Over:** a checkbox per condition.
**Because:** every on or off outside a table row is a Switch, and it reads the same as `seeding.enabled` above it.

### Adapters are one table under the Trackers
**Chose:** every Adapter has a row under the Adapters heading of Settings > Trackers. `/settings/adapters` goes to `/settings/trackers#adapters`; one Adapter's page is `/settings/adapters/<id>`. The bin works only on an Adapter no Tracker uses. Add lists the shipped Adapters that are missing. A file the load refused has a row of its own.
**Over:** a subpage for Adapters.
**Because:** Trackers pick from them, so they belong together. A refused file runs as no Adapter, so `adapter_list` alone would hide it, and nobody could remove it.
**Revisit if:** the list outgrows the page.

## Connections

### A Connect answers for the values in view
**Chose:** a Connect beside fields asks with what is typed and saves nothing. An edit clears its mark, and a save of the tested values keeps it. The page first asks for a plan of its save, so a refused value shows at its field. A Tracker is asked with `indexer_test`, the download client with `settings_save` and `test_client`, a Prowlarr with `prowlarr_test`, and setup's Import with `import_check`. In setup's Trackers step one that answers waits in the list, and Next saves the whole list in one `settings_save`. A line found with all it needs presses its own Connect, once.
**Over:** a Connect that saves first; a disabled Connect until Save; an operation of its own for the client, which would repeat the save's checks of each value and of where a stored Secret may go.
**Because:** a state beside a typed address reads as an answer about that address. A button beside Save that also saved gave no sign of it. On Import a saved address would start Shadow's own import before Next is pressed.
**Revisit if:** another setting's connection needs a test of its unsaved values.

### Compare connections are rows, tested when the page opens
**Chose:** Settings > Connections has one row per stored Sonarr or Radarr and calls `compare_test` as it opens. Add and Edit open one dialog for the address and the key together. Jellyfin and Plex rows do the same with `jellyfin_test` and `plex_test`. `ui/src/reach.tsx` holds the test for all of them, and runs it again after each save. A Prowlarr has the same row under Settings > Trackers once it is connected. It is added from the add form's Adapter field, because a person looks there for new Trackers.
**Over:** the section's Fields under the page's Save; a test only on a click; the state from `sink_list`'s last send, which says nothing until a file is placed.
**Because:** an address and its key only work together, so apart they read as broken. The test only reads, one status call to each program, so showing the state unasked costs little. It is the mark beside Connect.
**Revisit if:** Compare holds more than one Sonarr or Radarr.

## The Tuner

### The Tuner ranks through the engine, from stored searches
**Chose:** each Title in Fitting calls `release_rank` with the whole draft, 400 ms after an edit settles. The engine reads the Title's last search and ranks it twice, under the draft and under what is saved. The page lists the ten best (`topRows`).
**Over:** ranking in the page; `title_list_releases`, which asks the Trackers and refuses while a download runs; the steps of the Title's Job, which a Title with no Job lacks.
**Because:** a ranking in the page would be a second copy of Decide's rules. Opening the Tuner must cost no call to a Tracker.
**Revisit if:** a rule reads a fact of a Release that a last search does not keep.

### The Tuner names its settings by key
**Chose:** every row in Scoring, Languages and General shows its whole key, as every Settings row does. A score's parts use the same keys.
**Over:** words for the points.
**Because:** with words in one place and keys in another, a person cannot match a score to the setting that made it.
**Revisit if:** the keys no longer fit.

### A Profile's Levels are a table of values
**Chose:** Levels are edited in the Tuner as number fields, one row per Level. Everywhere else `ProfileLevels` (`ui/src/profile-levels.tsx`) shows them: `Level | Smallest | Target | Largest`, the values in force, with None for a missing end. A film shows sizes for its running time, a show rates per hour. A Title's page says only the first Level beside its select (`levelBrief`), since its size bar shows the rest.
**Over:** a bar per Level on a shared scale; sliders.
**Because:** bars and sliders are hard to set to an exact value.

### The Tuner's Levels take a second line in a narrow box
**Chose:** in a box under 1160 px, Prefer HDR, Range and the two sizes move to a second line, each with its name.
**Over:** scrolling inside the box; narrower columns.
**Because:** the side list and the key column take room even on a wide screen, and the number fields need the rest.

### The New Want Profile is on the user's row
**Chose:** `new_want_profile_set` writes a column of `user`, and `title_create` reads it. The server resolves a deleted Profile to `Profiles::default_profile`. `profile_list` names it, which every Profile picker already loads.
**Over:** a table keyed by user; a field on `/auth/session`; the browser's storage.
**Because:** it is one value with one place that resolves it. A session's answer is read once at sign-in, so it would be old after a change, and auth cannot see Profiles. Browser storage is per browser, not per person. The cost: the store's SQL reads the auth area's table.
**Revisit if:** a second preference per user appears; then auth should own them.
