# UI: Settings and the tuner

This file says how a value goes from an edit to a save, and why each Settings page has the shape it has. Read it before you change a page under `/settings`, a form or a refusal. Without it, a page saves on its own, drops an unsaved edit or shows a refusal far from the value it is about.

What every page shares is in [ui.md](ui.md). How the server stores and applies settings is in [settings.md](settings.md) and [config.md](config.md). How a setting must look is in [design-language.md](../design-language.md).

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="../diagrams/ui-settings-dark.svg">
  <img src="../diagrams/ui-settings-light.svg" alt="An edited value waits in the page's one draft. The page checks what it can know by itself, and a wrong value holds Save. Save sends every edit in one call, and the server checks each value and writes all of them or none. A refusal goes back under its own field. After a save the page reads the values back, then lets go of the edits.">
</picture>

Nothing on a Settings page is written until Save, with two exceptions. A confirmed Remove saves at once. In a list in view mode, a row's tick or switch and its order arrows save at once ([B5](../behavior-principles.md#b5-only-what-you-asked)): the arrows of media paths, a tracker's Enabled tick, and the arrows and tick of automations. Where the same table is in an edit view, nothing applies until Save. The draft holds only what differs from the stored values. So a value set back to what it was drops out, and a save does not undo what someone else saved meanwhile.

## The draft and Save

### A subpage edits through fields and one draft
**Chose:** `ui/src/fields.tsx` draws an input per field shape. Every edit waits in one draft until Save sends it as one `settings_save`, all or nothing. Enter sends nothing. Leaving with edits asks once, from any link or Back; a reload asks through the browser. An edit made while a save runs is kept.
**Over:** a form per group; saving each field as it changes.
**Because:** settings that work together must be checked and saved together. One Save per page also says plainly what is not saved yet.
**Revisit if:** a key needs an input its shape does not give; then add a shape, not a page.

### Save sends what is judged alone first, and settings last
**Chose:** when a page also holds edits that are not settings (Account's user name and password, a schedule's row), Save runs in this order:

1. `settings_save` with `plan`, so a refused setting stops the save before anything is written.
2. The page's own edits, the password before the user name.
3. One `schedule_set` per edited schedule.
4. `settings_save`.

**Over:** settings first; one operation for everything.
**Because:** a settings save may restart the server, so nothing can follow it.

### Save and Cancel are one control
**Chose:** `SaveCancel` (`ui/src/save-cancel.tsx`) draws every Save with Cancel beside it. When each is off (`cancelOff`): BEHAVIORS.md 9.14. The bar at the top stays, idle, when nothing changed; the one at the bottom shows only with edits. On Storage they stand on the heading of the first group they save (`inHead`), since its media paths save at once.
**Over:** a Cancel added page by page.
**Because:** a page showed Save with no way back. One control means no page can draw one without the other. A page's Cancel loses only edits still in view.

### Delete stands with the page's other actions
**Chose:** the Delete of the thing a page edits is the last action in its head (`remove` on a `FormPage`).
**Over:** Delete alone at the foot, under the fields.
**Because:** a page's buttons were split between its top and its bottom.

### A list is rows; Add and Edit open the thing's own form
**Chose:** a list of things (Compare connections, Jellyfin servers, users) is rows with nothing to edit in them. Its add control, such as `Add user`, is at its head and each row's actions at the row's end. Add and Edit open the same form: a `Dialog` for a few fields, a `FormPage` at its own address for a thing with sections. Each form has its own draft and Save. A confirmed Remove saves at once.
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
**Chose:** a row or a group has one `?`, beside its key. It holds the key's help, then a line per state: `File: <path>`, `Restarts: <reason>` (`StateMarks`, `originMark`). A value from the environment or a flag pins its key, which says why under its value. A default says nothing. An edited value no longer says File.
**Over:** a caption beside the input; a word beside the key; a `?` for each fact.
**Because:** a caption wrapped under the input and moved it. The reason for a restart comes from `settings_get`, so a person and an agent read the same words.

### An input shows the value in force
**Chose:** a field serves its `default` wherever Rust has one, and the input shows it as any value. Emptied, the input returns to it once left, and stores nothing. A new item holds only its required keys.
**Over:** a default in placeholder gray; a new item written with every default.
**Because:** placeholder gray also marks an example and a disabled field. A default written into an item stops following the default when that changes.

### An empty input shows an example
**Chose:** every typed field but a number serves an `example`, and its empty input shows it. A span, size, rate, percent or frequency has its shape's own. A text has its key's `#[schemars(example = …)]`, which agents read too. `every_typed_key_has_an_example` fails on a key without one.
**Over:** `unset` as the placeholder; a line of help under the field.
**Because:** a blank field says nothing about the form it takes.

### A required value has an asterisk
**Chose:** a value the person must give has an asterisk after its key, but not in a list's column heads. `mustGive` decides: the schema's `required`, with no default, not nullable and not pinned.
**Over:** an asterisk on everything the schema requires.
**Because:** a key with a default or a pin has its value already.

### A secret is one masked field
**Chose:** the one secret field (design rules 19 and 20, BEHAVIORS.md 9.19). A password typed to sign in or to change it is a plain password input.
**Over:** Set, Replace and Remove as separate controls; a mask as long as the value.
**Because:** `secret_list` serves only if a secret is set, which a mask of fixed length needs and no more. The mask's length tells nothing.

### Each group's keys set its own column
**Chose:** the key column is as wide as the group's widest key and its marks, measured by `useKeyColumn`. On a phone the key stands above its control. A key breaks only after a `.` (`FieldKey`), with its marks on its last line.
**Over:** one fixed column, or one for all pages; a break at `_`.
**Because:** a key that wrapped in a fixed column read as two keys. One column for every page left short keys far from their values. A break at `_` cuts a name in two.

### A typed name is made valid as it is typed
**Chose:** every field for a new name passes the text through `typedName`, so only a taken name is refused.
**Over:** changing half of it and refusing the rest.
**Because:** a person saw their name edited and then still refused. A dropped bracket loses nothing.

### A list of choices adds by a typed pick
**Chose:** a list of choices (`engine.languages`) adds as BEHAVIORS.md 9.14 says. A list of groups with one choice that must be given adds the same way, its other fields at their defaults.
**Over:** Add appending a row set to the first choice.
**Because:** the first choice is a guess, often one already in the list.

## Refusals

### A refused value is one `FieldError`, under its input
**Chose:** `FieldError` draws every refused value where design rule 60 and BEHAVIORS.md 9.29 say, in a typed filter too. It moves no column or chip. Every form with a required input sets `noValidate`. No count of refusals stands beside Save.
**Over:** a place per form; the browser's bubbles; "N not saved".
**Because:** one refusal read three ways across forms. `settings_save` names the row or its key (`levels.0`), so the page can put it there.

### A refusal the page can know holds Save at once
**Chose:** the page judges what it can (`ui/src/refusals.ts`). Such a refusal turns Save off at once. It is drawn when the field is left, when a save is tried, or 700 ms after typing stops on a wrong value. An empty required field waits to be left. A refusal only the server knows holds Save until its value is edited. Each form is a `FormHold` (`ui/src/form-hold.tsx`). Sign in stays pressable, since a password manager's fill may reach the page only at the press.
**Over:** a refusal at the first letter; one only after Save.
**Because:** a value half typed is not wrong yet, and a form should not open full of refusals.

### A refused value says what its field takes
**Chose:** one wording from the field, served as its `expects`: "a whole number, at least 0". The page and `settings_save` both use it, and a bound is part of it. It never says "must"; `a_refusal_says_what_its_field_takes` holds that. `settings_save` checks every value against its field before the Rust type parses it. A number field is a text input, so "abc" stays as typed. A whole number past its 32-bit type, or past what the browser holds exactly, is told that bound alone: "at most 2147483647".
**Over:** serde's message ("invalid type: string, expected u32"); checks only in the browser.
**Because:** a Rust type's name tells a person nothing, and an agent should get the words a person sees.

### A refusal of an unchanged value goes at any edit of its item
**Chose:** what BEHAVIORS.md 9.29 says.
**Over:** each refusal waiting for its own value; all going at any edit.
**Because:** an unchanged value passed before, so its refusal is about how it fits an edit. A media path that another now lies inside is one. The cost: a refusal that is still true hides until the next save names it again.
**Revisit if:** `settings_save` names the value a refusal relates to.

### A config item left out is one `ItemTrouble`
**Chose:** `ItemTrouble` (`ui/src/common.tsx`) draws what BEHAVIORS.md 9.31 says, and brings its own space.
**Over:** each row drawing the word.
**Because:** four rows each drew it against the word before it, so two words read as one.

## Where things are

### Settings subpages home each key by prefix
**Chose:** `ui/src/settings-homes.json` lists each subpage's key prefixes and config kinds. A key lives on the page with its longest matching prefix. A Rust test, `settings_homes`, fails on a key or a config kind with no home, and on a prefix used twice.
**Over:** a list of every key in TypeScript; a home per section alone.
**Because:** a whole section goes to a page with one prefix, and a new key under it needs no edit. JSON is what both sides can read.

### A subpage has one heading, its name in the side list
**Chose:** every heading under it names what it holds, never "Settings", and no two share a name.
**Over:** a "Settings" heading above a subpage's keys.
**Because:** inside Settings, the word said nothing.

## Media paths

### Media paths are one table in their order
**Chose:** `MediaPaths` draws a row for each media path, in config's order.

- The kinds it takes are glyphs before its name. Its tags are one list. Any marks the last of a kind.
- ↑ and ↓ move a row past the next one that shares a kind with it (`stepPast`), since only between those two does order decide anything. In Settings the list is in view mode, so a move saves at once. One that leaves a media path in need of a tag opens its editor on the moved library instead.

**Over:** a column of cards for each kind, each ending in its default; a column of tags for each kind.
**Because:** a media path in two columns showed twice, and its download folder had no room. One row holds all of it, and the order reads top to bottom, as placing works ([placement.md](placement.md)). Arrows work by keyboard and on a phone.

### Setup's step is the same table
**Chose:** setup's media paths step draws `MediaPaths`. After an import it passes a library not saved yet (`held`), made from the root folders (`libraryFilled`). Every change goes to that library, and Next saves it. The dialog asks `settings_save` with `plan` first, and shows only what it refuses of the media path being edited, since another may still have no folder here.
**Over:** a form of its own for setup; saving each root folder at its own path when the step opens.
**Because:** two designs for one list confused people. A root folder's path is often another inside Bowerbird's container, and a save refuses a folder that is not there.

### A new media path goes just above the last
**Chose:** Settings and setup add a media path just above the last of its kinds (`put`). One switched on for a kind lands there too.
**Over:** first in the order.
**Because:** order is the only priority. There a new media path takes only what nothing before it takes, so adding one never moves where things go.

## Schedules

### A schedule edits in its row
**Chose:** each row has an Enabled tick and an Every field, under the schedule's raw name in code. A schedule that follows another shows its state as text. An edit joins the page's draft, and Escape puts the row back. A time that is wrong or outside the bounds is refused in the row (`everyError`).
**Over:** an Edit dialog or a Save per row.
**Because:** a schedule has only two values, so a dialog would be a longer way to them. One draft keeps one Save for the page.

## Trackers and adapters

### A tracker opens on its own page
**Chose:** Settings > Trackers is a list in view mode, so the Enabled tick in a row saves at once. A row opens `/settings/trackers/<id>`, and Add opens the same page at `/settings/trackers/new`, whose first field picks the adapter. The page is one draft in sections. `ui/src/tracker-sections.json` names each section's keys in order, and `every_tracker_field_has_one_section_on_its_page` fails on a key it leaves out. A tracker's points are edited in the tuner alone.
**Over:** a page drawn from the field list in order; a dialog.
**Because:** a tracker has many settings. Named sections keep the sign-in, the rate limit and seeding apart as more arrive.

### Any number of trackers may use one adapter
**Chose:** Add offers every adapter that has a name, used or not. The new tracker's id comes from its name, else from its adapter.
**Over:** only the adapters no tracker uses yet.
**Because:** an adapter can serve several sites, so a used one is still a valid pick.

### A tracker is tested only on a click
**Chose:** Connect on a tracker's page reads the tracker's first feed page with the values on the page (`indexer_test` with `feed: true`, and the unsaved `tracker` and `secrets`). It saves nothing. On the add page it stands at the bottom, before Add tracker, because it tests what the whole form holds. Its mark says a state a call found, from the page's opening; the rest, such as Off, is a word. Connect is disabled while Bowerbird does not call the tracker and no edit may change that.
**Over:** testing as the page opens; a result word beside the state word.
**Because:** it is a real call to someone's site. It uses the quota and can sign in. A result word only repeated the state.
**Revisit if:** `tracker_list` stops showing how the last call went.

### A seeding condition is turned on with a Switch
**Chose:** `remove_seeded.ratio` and `remove_seeded.seed_time` each have a Switch before their value. `remove_seeded.remove_when` shows only when both are on.
**Over:** a checkbox per condition.
**Because:** every on or off outside a table row is a Switch, and it reads the same as `remove_seeded.enabled` above it.

### Adapters are one table under the trackers
**Chose:** every adapter has a row under the Adapters heading of Settings > Trackers. `/settings/adapters` goes to `/settings/trackers#adapters`; one adapter's page is `/settings/adapters/<id>`. The bin works only on an adapter no tracker uses. Add lists the shipped adapters that are missing. A file the load refused has a row of its own.
**Over:** a subpage for adapters.
**Because:** trackers pick from them, so they belong together. A refused file runs as no adapter, so `adapter_list` alone would hide it, and nobody could remove it.

## Connections

### A Connect answers for the values in view
**Chose:** a Connect beside fields asks with what is typed and saves nothing. An edit clears its mark, and a save of the tested values keeps it. The page first asks for a plan of its save, so a refused value shows at its field. A tracker is asked with `indexer_test`, the download client with `settings_save` and `test_client`, a Prowlarr with `prowlarr_test`, and setup's Import with `import_check`. In setup's trackers step one that answers waits in the list, and Next saves the whole list in one `settings_save`. A line found with all it needs presses its own Connect, once. On the add page Add tracker is off until its Connect worked (BEHAVIORS.md 3.25), and so is the Save of a move off Prowlarr.
**Over:** a Connect that saves first; a disabled Connect until Save; an operation of its own for the client, which would repeat the save's checks of each value and of where a stored secret may go.
**Because:** a state beside a typed address reads as an answer about that address. A button beside Save that also saved gave no sign of it. On Import a saved address would start shadow's own import before Next is pressed.
**Revisit if:** another setting's connection needs a test of its unsaved values.

### Compare connections are rows, tested when the page opens
**Chose:** Settings > Connections has a row per server and tests each as it opens (BEHAVIORS.md 9.13), with `compare_test`, `jellyfin_test` or `plex_test`. Add and Edit open one dialog for the address and the key together. `ui/src/reach.tsx` holds the test for all of them, and runs it again after each save. A Prowlarr has the same row under Settings > Trackers once it is connected. It is added from the add form's Adapter field, because a person looks there for new trackers.
**Over:** the section's fields under the page's Save; a test only on a click; the state from `sink_list`'s last send, which says nothing until a file is placed.
**Because:** an address and its key only work together, so apart they read as broken. The test only reads, one status call to each program, so showing the state unasked costs little. It is the mark beside Connect.
**Revisit if:** Compare holds more than one Sonarr or Radarr.

## The tuner

### The tuner ranks through the engine, from stored searches
**Chose:** each title in Fitting calls `release_rank` with the whole draft, 400 ms after an edit settles. The engine reads the title's last search and ranks it twice, under the draft and under what is saved. The page lists the ten best (`topRows`).
**Over:** ranking in the page; `title_list_releases`, which asks the trackers and refuses while a download runs; the steps of the title's job, which a title with no job lacks.
**Because:** a ranking in the page would be a second copy of `decide`'s rules. Opening the tuner must cost no call to a tracker.
**Revisit if:** a rule reads a fact of a release that a last search does not keep.

### The tuner names its settings by key
**Chose:** every row in Scoring, Languages and General shows its whole key, as every Settings row does. A score's parts use the same keys.
**Over:** words for the points.
**Because:** with words in one place and keys in another, a person cannot match a score to the setting that made it.

### A profile's levels are a table of values
**Chose:** levels are edited in the tuner as number fields, one row per level. Everywhere else `ProfileLevels` (`ui/src/profile-levels.tsx`) shows them: `Level | Smallest | Target | Largest`, the values in force, with None for a missing end. A film shows sizes for its running time, a show rates per hour. A title's page says only the first level beside its select (`levelBrief`), since its size bar shows the rest.
**Over:** a bar per level on a shared scale; sliders.
**Because:** bars and sliders are hard to set to an exact value.

### The tuner's levels take a second line in a narrow box
**Chose:** in a box under 1080 px, Prefer HDR, Range and the two sizes move to a second line, each but Range with its name.
**Over:** scrolling inside the box; narrower columns.
**Because:** the side list and the key column take room even on a wide screen, and the number fields need the rest.

### The new want profile is on the user's row
**Chose:** `new_want_profile_set` writes a column of `user`, and `title_create` reads it. The server resolves a deleted profile to `Profiles::default_profile`. `profile_list` names it, which every profile picker already loads.
**Over:** a table keyed by user; a field on `/auth/session`; the browser's storage.
**Because:** it is one value with one place that resolves it. A session's answer is read once at sign-in, so it would be old after a change, and auth cannot see profiles. Browser storage is per browser, not per person. The cost: the store's SQL reads the auth area's table.
**Revisit if:** a second preference per user appears; then auth should own them.
