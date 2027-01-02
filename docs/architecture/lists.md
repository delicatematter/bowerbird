# Lists

A list is a list of films and shows kept somewhere else. What is on it becomes wanted titles. Read this before you add a kind of list, or change what a run or an import does with one. Without it, the likely mistakes are a title that comes back after a person removed it, and a list that reads the wrong film because two share a name.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="../diagrams/lists-dark.svg">
  <img src="../diagrams/lists-light.svg" alt="A run reads a list every hour, or when it is saved. When the list gives no answer, nothing changes. An entry with no id is passed over. One whose title is here already, or was removed or canceled here, gets the list noted on that title, and nothing else changes. One that Radarr or Sonarr kept off its lists is not asked for. Any other is added and wanted, with the profile and tags of the list.">
</picture>

Crate `bowerbird-lists` reads and follows lists. What a list does to a title is in `bowerbird-titles/src/listed.rs`.

| Kind | What it reads | What a person gives |
|---|---|---|
| `plex_watchlist` | the watchlist of one Plex account | that account's token, a secret |
| `trakt` | a user's watchlist, or one of their lists | the Client ID of their own Trakt app, a secret; the user; the list |
| `address` | a JSON list at an address | the address |

An IMDb or Letterboxd list has no kind of its own. Put it on [MDBList](https://mdblist.com), and add its address there, with `/json` at the end, as an `address`.

## What a list may do

### A list only adds
**Chose:** a run asks for each title that Bowerbird has under none of its ids. A title already here keeps its profile, its scope and Locked. One removed or canceled here is not asked for again. One taken off the list stays.
**Over:** removing what left the list; asking again for what a person took away.
**Because:** a list that answers short for an hour would then empty a library. A person's removal is a decision, and the list knows nothing of it.
**Revisit if:** people want a list that mirrors.

### Titles are matched by id, never by name
**Chose:** TMDB's id, then IMDb's, then TheTVDB's, within one kind. An entry with none of the three is counted in the preview and passed over.
**Over:** a search by name and year.
**Because:** nobody watches a run, and a wrong match downloads a wrong film.
**Revisit if:** a source many people use gives names alone.

### Every list takes films and shows
**Chose:** a list has no kind. An automation with a condition on the fact `list` sorts what came from it, and media paths and trackers go by tag.
**Over:** a `kinds` field; filters by year, genre or date on the list.
**Because:** an automation says all of that already, and a second place to say it would differ from the first.

### A title remembers its lists
**Chose:** the `TitleRecord` holds the ids of the lists it is or was on. A run notes a list on a title found on it, and fires no trigger.
**Over:** a table of what each list held at its last reading; asking the list again for each condition.
**Because:** a condition then reads it as it reads a genre, with no call. A title taken off the list keeps its tag, since a list only adds.
**Revisit if:** a condition has to know what is on a list now.

### A list's id is not the list
**Chose:** table `list_identity` holds the place each id reads. A save of a list and each run compare it (`listed::settle`). Another place takes the id off every title, and so does a save of a Plex token (`listed::forget`). Neither fires a trigger. A tag it gave stays. A deleted list keeps its row, so its id given to another list is caught too. A reading that ends after such a change notes nothing.
**Over:** the id alone; clearing at a delete; asking Plex each hour whose the token is.
**Because:** a condition names the id, and a person uses a name again or edits an address. A delete changes no title (above). A token of another account opens another watchlist. The cost: a new token of the same account also forgets what had left the watchlist, and the run after the save notes the rest again.

## Reading

### One schedule reads them all
**Chose:** `list_sync`, every hour, on while a list is enabled. A save of an enabled list or of its secret runs it at once. A list that does not answer changes nothing, and the others go on. No list is read until setup ended.
**Over:** a length of time per list.
**Because:** a run costs a few calls. A second time to set would change nothing a person sees.

### A list names no other place for its key
**Chose:** the key of `plex_watchlist` goes to Plex and that of `trakt` to Trakt, and neither kind has an address field. A key's secret has to end in the name of its field. An `address` has no key, and one with a query is refused.
**Over:** a key beside an address.
**Because:** an item can be saved by an agent, and no edit of it may send a key elsewhere. An address is shown in full, so a key in it would show.
**Revisit if:** many lists people use need a key in a header.

### Each person has their own Trakt app
**Chose:** a person makes an app at Trakt and gives its Client ID, which reads public lists. There is no sign-in, so a private list is not read.
**Over:** one Client ID shipped with Bowerbird.
**Because:** the repository is public, and one ID shared by everyone shares one rate limit and can be turned off for all.

### Plex documents neither call
**Limit:** the watchlist and the ids of an entry come from Plex's discover service, which Plex's own apps use. An answer of another shape fails the reading and changes nothing.

## Lists from Radarr and Sonarr

### Setup brings the ticked ones, once
**Chose:** Connect shows each of their lists. A kind Bowerbird reads has a tick; another is named with the reason. Next saves the ticked ones before titles come in. A list that did not add by itself there, or took only part of a show, comes in off. A Trakt list comes in off until it has a Client ID. The page says so for each. One left out keeps no tick, and comes in later by its name from the connection setup saved.
**Over:** a list that asks for more here than it did there, with nothing said.
**Because:** a run asks for whole shows, so a list that took only pilots would ask for hundreds of seasons.

### The folder of a list stays behind
**Chose:** the page names each list's root folder and says it is not brought in. The `?` beside it names the automation.
**Over:** a folder on a list.
**Because:** tags pick the media path, and an automation with a condition on `list` gives them.

### A list both follow is one list
**Chose:** two that read the same become one, with the tags of both. When their quality profiles took two profiles, the import refuses and names both. The person picks one profile for the two, or takes one tick off.
**Over:** the profile of either; two lists of one address.
**Because:** nothing says which of the two a person meant.

### A title kept off lists there stays off here
**Chose:** what a Radarr or Sonarr keeps its lists from adding goes into `list_barred`. No list asks for it. A person still can.
**Over:** a removed title for each.
**Because:** Bowerbird never had it, so Removed would list films nobody removed here.
