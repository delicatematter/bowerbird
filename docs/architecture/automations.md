# Automations

An Automation is one or more triggers, and a form or a Script that says what to do at each. Read this before you add a trigger or an action, or change what fires one. Without it, the likely mistakes are a run nobody asked for, a memory of what an action did, and a step that waits for a Script.

- `bowerbird-script` runs Rhai with limits. Adapters use it too ([plugins.md](plugins.md#scripts)).
- `bowerbird-automations` holds the Config item, the form's code, what a Script reads and answers, and the test events. It knows no store.
- `bowerbird-wants/src/automation.rs` fires a trigger inside a transaction and notes each run.
- `bowerbird-engine/src/automated.rs` fires the ones a Job reaches.
- `bowerbird/src/webhooks.rs` sends the webhooks they ask for.

| Trigger | Fires |
|---|---|
| `title.requested` | once a new Want is written, not in an Import |
| `title.identified` | when a person or an agent picked the match, by `title_update` or by the ids of `title_create` (`WantRecord::picked_by`), whichever match comes first |
| `title.metadata_refreshed` | at a Title's first details, by any way, and at each later look-up |
| `title.matched` | once a choice is written, before the client gets the Release |
| `title.download_started` | once the client took it |
| `title.download_stalled` | when the stored progress first has a stall, with or without a byte |
| `title.placed` | once a Release's files are in the Library, with the Event of that name |
| `title.enumerated` | for each Title, in every run of the Schedule `enumerate` |
| `season.enumerated` | for each season of a show, right after it |

Each can change Tags and send a webhook, and the last two can mark for cleanup. None fires before its step is written. An Automation that tags by what a Title is runs at `title.identified` and `title.metadata_refreshed`.

### An Automation has several triggers
**Chose:** `triggers` is a set, and the Automation runs at each. A form tests what every one of them knows (`Trigger::knows`), and a test runs the events of each.
**Over:** one trigger that stands for several steps, as "changed" would; a copy of the Automation for each step.
**Because:** a person sees each step it runs at, and picks them. A first match a person picks fires two of them, and an Automation on both runs twice.

### A List fires nothing for a Title already here
**Chose:** a run that finds a Title on a List notes the List on it. An Automation with a condition on that List holds at the Title's next trigger.
**Over:** a run for each Title a List is found to hold.
**Because:** nothing happened to the Title, and a first reading of a long List would run every Automation for each Title on it.

### A test event carries what the trigger knows, and no more
**Chose:** `AutomationEvent::new` keeps of a Title what is known at the trigger. At `title.requested` that is its name, kind, year, Lists and the Tags picked for it. `Trigger::knows` lets a form test only those.
**Over:** a lookup as it is added; whatever facts happen to be there.
**Because:** a condition on a genre passed its test and never matched a real add.

### An add is judged by the Tags its match will give
**Chose:** an add fires `title.requested`, and then foresees the Tags of `title.metadata_refreshed` (`automation::foreseen`), of which nothing is kept. An add no Media path takes is rolled back.
**Over:** judging it by the Tags it has as it is added.
**Because:** a Tag from a genre comes only at the match, and it can pick the Media path.

### What is held is read one Title at a time
**Chose:** the two `enumerated` triggers carry facts no other does: plays, age and size, of the season or of the whole Title. A form reads `event.season` where there is one, else `event.title`, so one form serves both. No condition holds on a fact that is not known, and `is not` is not offered.
**Over:** these facts at every trigger; a condition that compares one season with another.
**Because:** a play or a day going by fires nothing, so only a look at every Title in turn sees it. A Title no player lists has no plays to know, and must not read as never played.

An Automation for finished shows nobody wants more of: at `title.enumerated`, `wanted` is `no` and `status` is `ended`. For shows still running that you follow no further: `wanted` is `no` and `new_episodes` is `no`.

## What a Script may do

### A Script answers what to do, and Bowerbird does it
**Chose:** `run(event)` returns a list of actions, made by `tag_add`, `tag_remove`, `cleanup_mark` or `webhook_send`. A trigger refuses an action it cannot take.
**Over:** host functions that act at once.
**Because:** a test then runs the same Script on made-up events and has nothing to undo.
**Revisit if:** an action needs the answer of an earlier one.

### No trigger holds a step
**Chose:** a Script answers inside the transaction that writes the step. Each has 2 seconds of its own, so a slow one makes no other be skipped.
**Over:** a step that waits until an Automation lets it go on.
**Because:** a waiting step needs its own state, page and way out. The store has one writer, so a slow Script would hold up every other write.
**Revisit if:** an Automation has to ask a person or another service.

### An Automation starts, picks and cancels nothing
**Chose:** it changes Tags, marks for cleanup and sends webhooks. No action reaches a Want, a Release, a Download or a file.
**Over:** actions that search, choose or cancel.
**Because:** Profiles and Rules choose. A second chooser would make a choice nobody can explain, and so would a cancel in the middle of one.

### A Script that fails stops nothing
**Chose:** the step goes on, and a Warning names the line.
**Over:** stopping at a failure.
**Because:** a typing mistake would otherwise stop every add.

## Cleanup

### An Automation marks, and Bowerbird acts on marks by its settings
**Chose:** `cleanup_mark()` writes a row of the table `cleanup` and takes Wanted off, and nothing more. A person or `cleanup.auto_approve` approves it, and Keep ends it for good. No rule of Bowerbird's own says what gets marked, and none ships.
**Over:** an action that deletes; built-in rules for age or size.
**Because:** a condition written wrong then costs a mark a person can see, not files.

### Marks are rows of their own, one for a Title and one for each season
**Chose:** `cleanup` holds `marked_at`, `approved_at` and `keep` by Title and season, with no season for the film or the whole show. A show and its season each have a state of their own. Who did it is in the Events.
**Over:** fields on the Title; one state for the show with a list of seasons.
**Because:** a refresh writes the Title whole, and two Automations can mark the two for different reasons.

### A mark narrows the Want's Scope
**Chose:** `cleanup::mark` takes the season out of the Scope, and cancels the Want of a film or a whole show. Keep asks for it again. What was wanted before is not stored.
**Over:** a flag every search, Feed match and upgrade reads; putting back what was wanted before the mark.
**Because:** what stops a season nobody wants then stops a marked one: one mechanism, and the tick on the page is true. A person who keeps something wants it.

### `settle` ends a mark in the transaction that takes the last file
**Chose:** `cleanup::settle` drops the marks of what has no live file. Every caller of `media_file::mark_gone` calls it, as do a refresh, a new match and a join of two Titles. Keep stays.
**Over:** a check at each read; ending it on the next pass of `enumerate`.
**Because:** an approval left behind would hold for a file that comes later.

### Bowerbird deletes when room is needed, one unit at a time
**Chose:** every 30 seconds `Engine::clean_up` reads which Media paths need room, and queues one Task that deletes the film or season added first. A Title with several seasons is several units, so a show gives up only what is needed. The next look reads the free space again.
**Over:** a plan of everything that goes, worked out once; deleting at the approval.
**Because:** the disk decides after each delete, so nothing goes that a smaller number would have covered.

- `cleanup::next` picks, and takes only what it is given: what is approved, the bytes spent, the limit, and what stops a unit. The look and the Task call the same function, so the Task cannot delete what the look would not.
- A unit larger than what is left of `cleanup.delete_at_most` is passed over. A season is never cut in half.
- Why a unit was passed over is kept in memory from the last look, with how much of the limit was used. `cleanup_list` serves them as `not_deleted` and `limit`. In Shadow the look picks nothing: `shadow` is the reason of all that room is needed for.

### It never waits for the space to come back
**Chose:** a delete that frees nothing is followed by the next one at once, up to `cleanup.delete_at_most`.
**Over:** waiting for free space to rise; counting only what was freed.
**Because:** a file that still seeds has a second name, and on ZFS a snapshot holds the blocks. A wait would then stop Cleanup for good. The limit is what holds it.

### The limit counts rows of its own
**Chose:** `cleanup_deleted` has a row for each delete, written in the transaction that lets the files go and marked `ended` in the one that logs the Event. Rows older than a week go.
**Over:** summing the Events.
**Because:** `pruning.keep_activity` can be shorter than the limit's week, and a restart between the commit and the delete needs to know what was in hand. `end_cut_short` ends such a row at the next look: it deletes nothing more, and the limit counts what went.

### A Title left with nothing is removed
**Chose:** when the delete took the last live file and nothing is wanted, `remove_emptied` calls `want::remove_title`, the same as a person's Remove, by `bowerbird`. It is an [exception to B1](../behavior-principles.md#b1-no-hidden-behavior).
**Over:** leaving the Title; removing any Title without files.
**Because:** an empty entry nobody wants is work for a person. Where a person deleted the files or took Wanted off, they know the Title is there, and it stays.

## Webhooks

What a receiver gets and checks is in [webhooks.md](../webhooks.md).

### A webhook is written with its step and sent by a Task
**Chose:** the table `webhook` takes what it says in the step's transaction. Once a second `Engine::send_webhooks_at` queues a `webhook.send` Task for each row that has none and takes those that are due, up to 8 at work together. It looks again as each one ends, so one that gets no answer holds only its own place. The row goes once it is sent. One that failed waits as a look-up that failed does: 5 minutes more each time, up to an hour ([tasks.md](tasks.md#a-background-task-is-a-run-apart-that-no-page-shows)).
**Over:** sending inside the step; a queue of its own; one try.
**Because:** a step that is rolled back then told nobody, and a slow receiver holds up nothing. Tasks already wait, try again and outlive a restart. The step is stored in `bowerbird-wants`, which knows no Tasks, so the row stands between them.
**Given up:** the order they arrive in. A crash between the answer and the delete sends one twice, with the same `id`.
**Revisit if:** a receiver that is gone for good keeps too many waiting.

### A receiver that fails changes nothing
**Chose:** the failure is its own Warning, `webhook_failed`, and the Automation's last run reads it from there while it is open. A later webhook that is sent closes it, and so does a save, which `warning.closed` then names with the webhooks it dropped.
**Over:** a list of deliveries; sharing `automation_failed`, which a webhook that is sent must not close.
**Because:** a person looks in one place for why an Automation did not work.

### The URL is a field, not an argument
**Chose:** `webhook.url` and `webhook.headers` are fields of the item. `webhook_send()` sends there, once for an event. Two receivers are two Automations.
**Over:** `webhook_send(url, headers)`.
**Because:** a header's value is a Secret, which goes only to the address it was given for ([secrets.md](secrets.md#a-moved-address-needs-its-secret-again)). Code can compute an address, and an agent can write code.

### Every header a person fills in is a Secret
**Chose:** each value is stored encrypted, and Export writes only the names. Code may add headers of its own, but none that holds a credential by definition, such as `authorization`. A person's wins over the code's, and Bowerbird's own are set last.
**Over:** a choice of secret or plain for each header.
**Because:** nobody has to judge which value is one.

### The signature is a detached JWS that names its time and address
**Chose:** compact JWS with ES256, its payload left out, in `X-BB-Sig`. The protected header has `kid`, `iat` and `url`.
**Over:** an HMAC with a shared secret; a signature format of our own; an unencoded payload (RFC 7797), which few libraries read.
**Because:** any JOSE library checks it, and a receiver holds no secret. `iat` and `url` are signed, so a request cannot be sent again later or to another receiver.

### One key for the install, and Rotate replaces it at once
**Chose:** the Secret `webhook.signing_key`, made at a start that finds none. `webhook_key_rotate` writes a new one, and no old one is kept.
**Over:** a key for each Automation; two keys for a while.
**Because:** people rotate a key that leaked, and it must not sign then.
**Revisit if:** a receiver cannot take a new key without a gap.

### A webhook may go home and not to a link-local address
**Chose:** `url_field::refused_at` refuses link-local, unspecified, multicast and broadcast addresses. A name is checked as it is resolved for the connection. No redirect is followed.
**Over:** the public internet alone; any address.
**Because:** most receivers are at home, and a cloud machine gives out its own credentials at a link-local address.

## What a run leaves

### An Automation runs only when its trigger fires
**Chose:** a save, a switch, a move and a delete run nothing, and no button runs one.
**Over:** a run over every Title at a save; Run now on the list.
**Because:** a person then knows when one runs, and most triggers have no meaning without their step.
**Revisit if:** people want an Automation applied to the Titles they already have.

### An action has no memory and no undo
**Chose:** a Tag's origin says `automation` and not which. A Tag stays when the Automation that added it is changed, turned off or deleted, or no longer holds, and at a rematch. Only a person's `added` and `removed` outlast a run.
**Over:** keeping what each one gave and taking it back when it no longer gives it.
**Because:** a webhook cannot be taken back either, so one rule holds for every action. `tag_remove` says what a person wants gone.

### A Tag an Automation changes fires nothing
**Chose:** `Step::run` goes through the Automations of a step once, and each sees the Tags the one before it left. The result is written with no further run.
**Over:** running again until the Tags stay the same.
**Because:** two Automations that undo each other would never end.

### What Bowerbird tags by itself are ordinary Automations
**Chose:** `SHIPPED` holds four, which a start places once, as it does the shipped Adapters. They are a person's own from then on.
**Over:** rules in code; items each version writes again.
**Because:** a person can read, change and delete each one, and no page has to tell two kinds apart.
**Given up:** an install that has them takes no later change to them.

## Tags

### Every Tag comes from an Automation or a person
**Chose:** `TitleRecord` maps each Tag to its origin, `automation`, `added` or `removed`. The record keeps the source's facts, so a run needs no lookup. `removed` hides a Tag an Automation would give. `classifier` and `rule` are what older builds stored, and read as an Automation's.
**Over:** a fixed Classifier in code; a plain list of Tags.
**Because:** a person can read what gives a Tag and turn it off, and a person's correction must outlast every refresh.
**Revisit if:** Tags need history.

### Tags say what a Title is, not where it comes from or who made it
**Chose:** no shipped Automation tags a country, studio, network or Kind. A person's can.
**Over:** showing them apart.
**Because:** beside `documentary` or `standup`, `us` and a studio name read as noise. A Media path and a Tracker already tell films from shows by their Kind.
**Revisit if:** many people write an Automation for the same network or country.

### A field a Title gains from the source fills at its next refresh
**Chose:** a new `TitleRecord` field the source serves, such as `genre`, is empty on stored Titles until their next match or refresh.
**Over:** filling it at open; a lookup per stored Title.
**Because:** stored records only grow, and a read must take the old shape as it is. A lookup per Title would spend a metadata call on each.
**Except:** `facts`, which conditions read. `want::due_at_any_age` makes each Title without them due once, at the pace of the other refreshes.
**Revisit if:** a field must be there for every Title at once.

### A Tag a person adds holds at most 40 characters, checked only where it is added
**Chose:** `title_update`, `title_create`, a List and an Automation refuse a Tag over 40 characters in its saved form. A fact's Tag past the limit is left out of a run and told of, as nobody typed it and the rest of the run is still right. Reading a Tag and an Import's labels are not limited. The page's `tagOf` writes the same form as Rust's `Tag::new`.
**Over:** the limit inside `Tag::new`; the page sending what was typed and showing the saved form after.
**Because:** a check on read would stop a stored longer Tag from decoding, and an Import refusing a label would drop the item. Showing the saved form before Add is the only way a person sees the rewrite in time, and asking the server on every key costs a round trip per key.
**Revisit if:** a longer Tag from an Import is a problem in practice, or the page's form and the saved one differ for a Tag in use.

## The form

### The form's Script is made from it each time
**Chose:** a form stores only itself, and `generate` makes its code. Edited code is stored with the form it came from, so Reset can bring that back.
**Over:** storing both always; reading a form out of code.
**Because:** two copies can differ. Code that a person changed has no form in general.

### A description belongs to the Automation
**Chose:** `description` is a field of its own, at one place in the form and above the code. Only edited code turns Switch to form off.
**Over:** reading the code's first comment; a description for code alone.
**Because:** nothing a person wrote is lost or hidden.

### A save runs every test event
**Chose:** an item is refused when its code does not compile, or fails on one of the test events. An agent's save goes through the same check.
**Over:** a compile alone.
**Because:** Rhai finds a wrong name only when the line runs.
