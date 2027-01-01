# UI: the library, search and a title's page

This file says how a person finds a film or show, and what the pages that list, add and change one do. Read it before you change the library, the search bar, a title's page, Wants, Downloads or Activity. Without it, two pages count one show differently, or an edit acts before anyone pressed Save.

What every page shares is in [ui.md](ui.md). What a want is and how it is counted is in [wants.md](wants.md). The terms are in [vocabulary.md](vocabulary.md).

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="../diagrams/ui-library-dark.svg">
  <img src="../diagrams/ui-library-light.svg" alt="A title on the Library or Wants opens the title's page. So does a search result that Bowerbird holds or wants; any other result opens the add dialog, which adds a want. On the page every edit waits in a draft. Each edit asks the server whether it can be saved, and a refused one says why under its line and holds Save. A save that deletes files asks first. Save does all of it or none.">
</picture>

A title has one page, and every list links to it. The lists differ only in what they hold: the Library what is on disk, Wants what is still wanted. On the page nothing happens until Save, except Search, Cancel, Retry, Want it again and Remove, which act at once.

## The library

### The library is what is held
**Chose:** `title_list` returns only held titles, those with a live media file, unless `held` says otherwise. A title's page opens held or not.
**Over:** every title with an `available` count beside it; a default of both.
**Because:** something asked for with nothing on disk is not in the library. An agent that asks for the library gets it without knowing a flag. The test is a live file, so a gone file does not count.
**Revisit if:** a page needs held and not held titles in one sorted list.

### The library reads every held title once
**Chose:** the page reads 60 titles by Recently added and draws them, then the rest at 500 a request. It draws 60 more cards as its end nears, each with `content-visibility: auto`.
**Over:** a request per filter or sort; waiting for every title before the first card; a virtual grid.
**Because:** a filter that waits on the server feels slow, and Organize needs the whole list anyway. After the first load every change is in the page. Most of the load is the server building each row.
**Revisit if:** a library of tens of thousands of titles makes the whole read or its memory slow.

### Filters run in the page and are kept in the address
**Chose:** every filter and sort runs over the list the page read (`ui/src/library-filter.ts`), each as `title_list`'s own does. A row carries `wants_better` and `warned`, so those need no request. The page writes them to the address with `history.replaceState`: `/?name=…&media_path=movies&tag=…`.
**Over:** a history entry per change; tags that match any of several.
**Because:** a reload, and Back from a title, return to the same view, and Back does not step through each letter typed. Several tags narrow, as every other filter does. "At least 1080p" means every file is, since a show half in 720p is not held in 1080p.
**Revisit if:** people want "any of these tags", or a filter per season.

### Tabs are the media paths
**Chose:** Everything, then one tab per media path in config's order, each with its count under the other filters, 0 included. The server says which media path a title is under (`media_path_choice::choose`): where its files are, else its pick, else the first rule it matches. A title under none is only in Everything.
**Over:** a tab per tag; placing titles again in SQL; hiding an empty tab.
**Because:** media paths are the places the person named, in their order. A rule may name several tags, so no one tag stands for a media path. SQL would be a second copy of `choose`, with nothing to keep the two in step.

### Filters sit behind one button
**Chose:** design rule 33, at every width (`ui/src/paged-list.tsx`). The tabs and the active filters' chips stay in view.
**Over:** every filter in the toolbar; a drawer.
**Because:** on a phone the filters filled the first screen, with no poster in view.

### The scan lives in the library
**Chose:** Scan is in the library's head. What waits for a person is the Import tab. Neither has a Settings page.
**Over:** Settings > On disk; a scan on a media path's row in Storage.
**Because:** a scan changes what the library holds, so it belongs on that page.

### A removed title's kept file links to its page
**Chose:** on the Import tab, the reason of a `removed` row links to the title it was kept from, whose page offers Add (BEHAVIORS.md 1.7).
**Over:** an Add dialog in the row.
**Because:** `library_adopt` refuses a removed title, so the row's own actions cannot take the file back. The title's page already offers Add and counts the kept files.

### Organize is a mode of the library, with its marks in the page
**Chose:** Organize draws the library's rows as a table (`/?organize`, BEHAVIORS.md 8.40), and only the rows in view. Marks stay in the page until Apply sends them as one `task_add`. What acts on rows stands in the names band (`useBand`), next to the rows.
**Over:** a page of its own with its own filters; marks kept in the browser or on the server; a denser row than other lists.
**Because:** one set of filters serves both views. A mark is worth keeping only until it is applied. The same rows as every other list mean fewer on a screen, and no page that looks foreign.

## Cards and counts

### One title, one card
**Chose:** `TitleCard` draws a title on the Library and on Wants. `title_list_wanted` serves each want's title as `title_list` counts it (`summary`), downloads included. On Wants the card says the want's own state, the word of its tab, and adds two short lines: Last try and Next try. Only `TitleCard` and a title's own page draw a full-size `Poster`.
**Over:** a table of Wants; the want's other facts under each card; progress from `job_list`.
**Because:** a poster is known at a glance, and one film should look the same on both pages. All its facts under a card let five wants fit a screen, so the rest is on the title's page. `job_list` leaves out a download queued in the client. The cost: `title_list_wanted` serves the title twice, and search times are not compared down a column.

### A card's name takes two lines at most
**Chose:** a card's name is cut after its second line, with the full name as its `title`. The state line follows the year, and the bar is last, at the card's foot. No room is kept for a second line (design rule 32).
**Over:** the state line at the card's foot.
**Because:** a longer name moved a card's lines far from its neighbors'.

### A show counts held episodes of those that are out
**Chose:** the card's bar, the Complete filter, the show's page and each season use `parts_available` of `parts_out_all`, both from the server. Only the show's page writes the numbers.

- An episode is out the day after it airs (BEHAVIORS.md 6.1), wanted or not.
- A special counts once it is held, or wanted and out.
- A season with none out counts every part it has.
- What a shadow choice holds counts as missing.

**Over:** wanted episodes only; every part the show has.
**Because:** the library is what is held, so the base is what could be held now. An episode that has not aired is not missing. Specials are outside a show by default (BEHAVIORS.md 1.3), so one nobody asked for is no gap. The Complete filter counts in Rust for the reason in [wants.md](wants.md#the-complete-filter-counts-in-rust).
**Revisit if:** the library should count only what a want covers.

### A show in a list has no count
**Chose:** design rule 74, on the Library and on Wants. `Fitted` measures the card's line and drops what does not fit.
**Over:** "7 of 120", "4 not out yet" and "3 files not found".
**Because:** beside counts of titles, counts of episodes and files confuse, and the show's page has them.

### A want's one state word comes from the server
**Chose:** every want, `TitleSummary` and `Known` carries a `WantState`: the first that holds of a fixed list ([vocabulary.md](vocabulary.md#want-states)). A show adds its counts by state.
**Over:** each page working out a word from `progress`.
**Because:** four pages said different words for one want, and an agent should read the word a person sees.

### Wants better is the server's judgment
**Chose:** a page shows `wants_better` and its reason as `title_read` and `title_list_wanted` give them. On a title's page an episode's file says Upgrade.
**Over:** the page comparing a file with the profile's levels.
**Because:** a search makes the same judgment (`CompiledProfile::wants_better`), and a copy would drift from it.

## Search and adding

### The search bar answers at every key, and from the source after a pause
**Chose:** `metadata_search` with `local: true` at every key, never waiting on the network. The metadata source is asked 500 ms after the last key, from two letters on, and a newer key cancels it. Both answers make one list: the source's fills a row it shares in place, and adds the rest below. A shared row has the same TMDB or TheTVDB id, else the same kind, name and year.
**Over:** `title_list` by name in a group of its own; a new operation for the local answer.
**Because:** nothing moves under the pointer. One operation gives one shape for both answers, so an agent asks the same way. Ranking is on the server, with the names.
**Revisit if:** the local answer needs more than 8 rows.

### One search covers films and shows
**Chose:** the bar calls `metadata_search` with no `kind`, and the server asks both and ranks them together.
**Over:** a call per kind; a kind toggle beside the field.
**Because:** a person should not have to choose first, and two lists ranked apart cannot be put in one order.

### A known result opens its page; a new one opens the add dialog
**Chose:** a result Bowerbird holds or wants opens its title's page. A `removed` one reads Removed and opens Add, as does any other. When the source fails, the bar offers to add by name.
**Over:** adding in one click with the default profile.
**Because:** one click added wants under the wrong profile.

### The add dialog starts on the user's new want profile
**Chose:** the dialog has the profile, a show's seasons, and the media path when there are several. The profile is the title's own when it has one, else the user's new want profile, from `profile_list`. A pick is for that title only. Nothing offers new episodes of an ended show, but a saved `future` stays, so a show that returns still takes them.
**Over:** the last pick becoming the default; the new want profile for every title.
**Because:** a pick made for one title should not decide the next. `title_create` replaces a title's profile, so starting on another would change a whole show to add one season.
**Revisit if:** people want a profile per kind remembered.

### The add dialog previews the media path through `metadata_lookup`
**Chose:** `metadata_lookup` classifies the fetched metadata and serves the media paths in the order offered, each read-only or not. The first writable one is picked. `title_create` gets a `media_path_id` only when the person changed it.
**Over:** adding first and showing it after; an operation for the preview.
**Because:** a person or an agent should see where a title lands before asking for it, and the lookup already has the facts. A media path sent only when changed lets a later tag edit still move a title that has no files.
**Revisit if:** the choice reads something only a stored title has.

### A new want's scope is previewed in the browser
**Chose:** `metadata_lookup` serves the show's episodes without storing them, and the page counts which are in the scope. A shared case file tests the page and the server alike (`crates/bowerbird-core/src/scope-includes.cases.json`). A change to an existing want is planned by `title_update`.
**Over:** a `plan` on `title_create`; adding the want paused, then changing it.
**Because:** a plan on `title_create` would have to match first. A paused want stays behind when the tab is closed. Counting seasons over known episodes is a few lines.
**Revisit if:** a scope depends on more than which seasons are chosen.

### The season chooser is one row per season
**Chose:** `ScopePicker` lists every season as a row, newest first, with its episode and held counts.
**Over:** older seasons folded into one row; episodes under each season.
**Because:** a want takes whole seasons, so there is no episode to look for, and a folded season has to be opened to be read.

### A film's profile reads in GB for its running time
**Chose:** where a film's running time is known, its profile's levels show sizes in GB. The page scales `profile_list`'s `two_hours` sizes to it. A show keeps GB/h, since its episodes differ in length.
**Over:** the server serving sizes for each running time.
**Because:** people think in file sizes, and scaling is one multiplication.
**Revisit if:** a level's size stops growing evenly with the running time.

## A title's page

### A title has one page, by its own id
**Chose:** `/titles/<title id>` is the only page of a film or show. The Library, Wants and search all link there. `/wants/<id>` only redirects, and keeps its query.
**Over:** a page per want.
**Because:** two pages of one film each showed half of it. The Library and Wants are two lists of the same thing.
**Revisit if:** one title can have two wants.

### The page is a draft until Save
**Chose:** every setting edits a draft (`ui/src/title-draft.ts`). Every edit sends the draft to `title_update` with `plan`: a refusal stands under its line and holds Save, and the downloads a save would end stand in the last line, Once saved. Save sends the same input without `plan`, at once (BEHAVIORS.md 1.40). Only a save that deletes files asks first.
**Over:** each control saving as it changes; a Preview before every Save; searching the trackers for the plan; a question per change.
**Because:** the page works as Settings does. Most saves are small and can be changed back, so a second click costs more than it tells. A deleted file does not come back. A search before Save would cost calls for a draft nobody may save.
**Revisit if:** a save of one title can do more harm than a deletion it asks about.

### A show's page reads the parts it needs
**Chose:** `title_read` always serves every season's counts and size. It serves parts and their files only when asked: `seasons` for those seasons, `held_or_wanted` for each season with a part that is not `skipped`. The page asks `held_or_wanted`, draws every season as a row, and reads another season's parts when it opens.
**Over:** every part on every read; counts alone, then each open season; old seasons folded into one row.
**Because:** a show can have over a thousand episodes, and an agent's first read should stay small. The page needs every held or wanted part at once, since it marks the held ones and matches a new download to them.

### A season is wanted whole, by its checkbox
**Chose:** one checkbox per season, on while the want covers it. An episode has none. Every season has Search, Choose and Delete in one place; one that cannot act is off, with its reason in the tooltip. Search acts at once and wants the season. Choose wants it and Delete takes it out, both at Save.
**Over:** a want per episode; deleting as the box is unchecked; buttons that come and go with the box.
**Because:** people take a season whole, and rarely one episode. A file must not go because a box was unchecked.

### Unchecking a season takes out that season and nothing else
**Chose:** an `all` want becomes a list of the other seasons, and keeps its parts with no season through `seasonless`. When the season still airs, New episodes turns off with it in the same draft. A finished season leaves New episodes as it was.
**Over:** a scope that excludes a season; leaving New episodes on.
**Because:** with New episodes on, an unchecked airing season would still take its later episodes, so the page shows both change. An excluded season would be a new form of scope for every reader. The cost: `seasonless` also takes such parts announced later, which `all` without `future` did not.
**Revisit if:** people uncheck an airing season only to skip the episodes already out.

### Move to opens with no media path chosen
**Chose:** Move to… starts on none, and its button is off until a pick. The pick goes into the draft. `title_move` with no media path still plans for the rules' pick.
**Over:** opening on the rules' pick; moving by itself after a tag changes.
**Because:** the page chose a place nobody picked. An agent reads the plan it asked for, so a default there costs nothing.

### Removing states what it does from a plan
**Chose:** `title_delete` with `plan: true` returns the file count and if the files are deleted, and the dialog says that. Remove then acts at once. A plan that is refused turns the button off, with the reason beside it.
**Over:** the page reading `storage.delete_files_of_removed_titles`.
**Because:** the operation that acts says what it will do, so an agent gets the same answer and the page does not copy what a setting means.
**Revisit if:** removing gains a choice per call.

### Change match marks a film of another length
**Chose:** each film found shows its listed running time beside the held file's, its pieces added up. It says so when the two differ by more than a tenth of the file's (`lengthAgainst`, `ui/src/rematch.ts`). A pick goes into the draft.
**Over:** a fixed number of minutes; a question before a film far off; the three quarters of `bowerbird_library::runs_whole`, which asks if one disc of several is whole.
**Because:** PAL speed-up makes a film 4% shorter and credits differ by a few minutes, while another cut or film differs by far more. A wrong pick is undone by another (BEHAVIORS.md 8.14).

### Choose is the tuner's table in a dialog
**Chose:** `TitlePick` (`ui/src/title-pick.tsx`) draws `title_list_releases` with the tuner's `ReleaseTable`.

- The held file is the first line, under the heads (`held_file`). Then the highest score is first. Ten rows show, the recommended always among them.
- The page asks with `progress`: the held file is there at once, and each tracker's mark ends its spinner as it answers. A `release_list` nudge tells the page to ask again, as `tuner_search` does for the tuner. The releases come together once every tracker answered, so no row moves under the pointer.
- A season's list leaves out releases of single episodes (`packsOnly`).
- Choose puts the pick in the draft. On a warning, which has no draft, it takes it at once.

**Over:** a panel under the season; groups for best, fitting and ruled out; the browser scoring the held file; the comparison under a picked row.
**Because:** a person learns one table for both places. The held file's quality, size and score stand right over the releases, so a comparison under each row said them twice.
**Revisit if:** the highest score is often a ruled-out release.

### A row beside a held file shows the comparison's score
**Chose:** a release compared with a held file shows the comparison's score. It leaves out points that never count against a file: `full_season`, and the tracker's when the held file's tracker is not known.
**Over:** the ranking's score on every row.
**Because:** the ranking's score could show a release ahead of the held file for points that did not decide.

### Adding can pick the release too
**Chose:** the add dialog keeps its own Choose, and its Add sends the want with the pick. The list scrolls into view as it is drawn, and the dialog widens to 80rem.
**Over:** adding first, then picking on the title's page.
**Because:** adding starts a search, which could take another release first.

## Downloads and Activity

### A download is named by its release
**Chose:** every page names a download as its tracker listed the release. The client's own name is behind the row's `?` when it differs. A download no job holds has only the client's name.
**Over:** the client's name everywhere.
**Because:** one season pack had two names on two pages, so a person could not match them.

### Activity folds runs of title events and hides none
**Chose:** three or more events of one kind that `FOLDS` names, such as `title.match_updated` or `title.requested`, in a row by one caller read as one line: "Updated 17 titles". It has the newest one's time and opens to each.
**Over:** leaving `title.match_updated` out.
**Because:** a first scan would fill the screen. The same event also carries a merge and a title that needs a match, so it cannot be left out.

### What was done to Bowerbird has a tab of its own
**Chose:** System lists saves, updates, secrets, tokens, users, schedules and pruned history. Each save and update shows a diff per changed field (`ui/src/diff.ts`, `Diff`). Events leaves these out, and each tab has its own filter.
**Over:** a group in the one filter; a page of its own in the header.
**Because:** a person who asks what an update changed would search for it between downloads. A diff needs more room than a row of the list gives.

### Activity's feeds lists only trackers with a feed
**Chose:** a tracker with `check_new_releases: false` is left out.
**Over:** listing it with "No feed".
**Because:** its row would never change. The Trackers page shows if it fails.
