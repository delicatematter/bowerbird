# Automations

An automation is one or more triggers, and a form or a script that says what to do at each. Read this before you add a trigger or an action, or change what fires one. Without it, the likely mistakes are a run nobody asked for, a memory of what an action did, and a step that waits for a script.

- `bowerbird-script` runs Rhai with limits. Adapters use it too ([plugins.md](plugins.md#scripts)).
- `bowerbird-automations` holds the config item, the code its conditions and actions make, what a script reads and answers, and the test events. It knows no store.
- `bowerbird-wants/src/automation.rs` fires a trigger inside a transaction and notes each run.
- `bowerbird-engine/src/automated.rs` fires the ones a job reaches.
- `bowerbird/src/webhooks.rs` sends the webhooks they ask for.

| Trigger | Fires |
|---|---|
| `title.requested` | once a new want is written, not in an import |
| `title.identified` | when a person or an agent picked the match, by `title_update` or by the ids of `title_create` (`WantRecord::picked_by`), whichever match comes first |
| `title.metadata_refreshed` | at a title's first details, by any way, and at each later look-up |
| `title.matched` | once a choice is written, before the client gets the release |
| `title.download_started` | once the client took it |
| `title.download_stalled` | when the stored progress first has a stall, with or without a byte |
| `title.placed` | once a release's files are in the library, with the event of that name |
| `title.enumerated` | for each title, in every run of the schedule `enumerate` |
| `season.enumerated` | for each season of a show, right after it |

Each can change tags and send a webhook, and the last two can mark for cleanup. None fires before its step is written. An automation that tags by what a title is runs at `title.identified` and `title.metadata_refreshed`.

### An automation has several triggers
**Chose:** `triggers` is a set, and the automation runs at each. A form tests what every one of them knows (`Trigger::knows`), and a test runs the events of each.
**Over:** one trigger that stands for several steps, as "changed" would; a copy of the automation for each step.
**Because:** a person sees each step it runs at, and picks them. A first match a person picks fires two of them, and an automation on both runs twice.

### A list fires nothing for a title already here
**Chose:** a run that finds a title on a list notes the list on it. An automation with a condition on that list holds at the title's next trigger.
**Over:** a run for each title a list is found to hold.
**Because:** nothing happened to the title, and a first reading of a long list would run every automation for each title on it.

### A test event carries what the trigger knows, and no more
**Chose:** `AutomationEvent::new` keeps of a title what is known at the trigger. At `title.requested` that is its name, kind, year, lists and the tags picked for it. `Trigger::knows` lets a form test only those.
**Over:** a lookup as it is added; whatever facts happen to be there.
**Because:** a condition on a genre passed its test and never matched a real add.

### An add is judged by the tags its match will give
**Chose:** an add fires `title.requested`, and then foresees the tags of `title.metadata_refreshed` (`automation::foreseen`), of which nothing is kept. An add no media path takes is rolled back.
**Over:** judging it by the tags it has as it is added.
**Because:** a tag from a genre comes only at the match, and it can pick the media path.

### What is held is read one title at a time
**Chose:** the two `enumerated` triggers carry facts no other does: plays, age and size, of the season or of the whole title. A form reads `event.season` where there is one, else `event.title`, so one form serves both. No condition holds on a fact that is not known, and `is not` is not offered.
**Over:** these facts at every trigger; a condition that compares one season with another.
**Because:** a play or a day going by fires nothing, so only a look at every title in turn sees it. A title no player lists has no plays to know, and must not read as never played.

An automation for finished shows nobody wants more of: at `title.enumerated`, `wanted` is `no` and `status` is `ended`. For shows still running that you follow no further: `wanted` is `no` and `new_episodes` is `no`.

## What a script may do

### A script answers what to do, and Bowerbird does it
**Chose:** `run(event)` returns a list of actions, made by `tag_add`, `tag_remove`, `cleanup_mark` or `webhook_send`. A trigger refuses an action it cannot take. A script that marks has the word `cleanup_mark` in it, or the mark is refused: a save looks for the word to know that it needs the scope `delete`.
**Over:** host functions that act at once.
**Because:** a test then runs the same script on made-up events and has nothing to undo.
**Revisit if:** an action needs the answer of an earlier one.

### No trigger holds a step
**Chose:** a script answers inside the transaction that writes the step. Each has 2 seconds of its own, so a slow one makes no other be skipped.
**Over:** a step that waits until an automation lets it go on.
**Because:** a waiting step needs its own state, page and way out. The store has one writer, so a slow script would hold up every other write.
**Revisit if:** an automation has to ask a person or another service.

### An automation starts, picks and cancels nothing
**Chose:** it changes tags, marks for cleanup and sends webhooks. No action reaches a want, a release, a download or a file.
**Over:** actions that search, choose or cancel.
**Because:** profiles and rules choose. A second chooser would make a choice nobody can explain, and so would a cancel in the middle of one.

### A script that fails stops nothing
**Chose:** the step goes on, and a warning names the line.
**Over:** stopping at a failure.
**Because:** a typing mistake would otherwise stop every add.

## Cleanup

### An automation marks, and Bowerbird acts on marks by its settings
**Chose:** `cleanup_mark()` writes a row of the table `cleanup` and takes Wanted off, and nothing more. A person or `cleanup.auto_approve` approves it, and Keep ends it for good. No rule of Bowerbird's own says what gets marked, and none ships.
**Over:** an action that deletes; built-in rules for age or size.
**Because:** a condition written wrong then costs a mark a person can see, not files.

### Marks are rows of their own, one for a title and one for each season
**Chose:** `cleanup` holds `marked_at`, `approved_at` and `keep` by title and season, with no season for the film or the whole show. A show and its season each have a state of their own. Who did it is in the events.
**Over:** fields on the title; one state for the show with a list of seasons.
**Because:** a refresh writes the title whole, and two automations can mark the two for different reasons.

### A mark narrows the want's scope
**Chose:** `cleanup::mark` takes the season out of the scope, and cancels the want of a film or a whole show. Keep asks for it again. What was wanted before is not stored.
**Over:** a flag every search, feed match and upgrade reads; putting back what was wanted before the mark.
**Because:** what stops a season nobody wants then stops a marked one: one mechanism, and the tick on the page is true. A person who keeps something wants it.

### `settle` ends a mark in the transaction that takes the last file
**Chose:** `cleanup::settle` drops the marks of what has no live file. Every caller of `media_file::mark_gone` calls it, as do a refresh, a new match and a join of two titles. Keep stays.
**Over:** a check at each read; ending it on the next pass of `enumerate`.
**Because:** an approval left behind would hold for a file that comes later.

### Bowerbird deletes when room is needed, one unit at a time
**Chose:** every 30 seconds `Engine::clean_up` reads which media paths need room, and queues one task that deletes the film or season added first. A title with several seasons is several units, so a show gives up only what is needed. The next look reads the free space again.
**Over:** a plan of everything that goes, worked out once; deleting at the approval.
**Because:** the disk decides after each delete, so nothing goes that a smaller number would have covered.

- `cleanup::next` picks, and takes only what it is given: what is approved, the bytes spent, the limit, and what stops a unit. The look and the task call the same function, so the task cannot delete what the look would not.
- A unit larger than what is left of `cleanup.delete_at_most` is passed over. A season is never cut in half.
- Why a unit was passed over is kept in memory from the last look, with how much of the limit was used. `cleanup_list` serves them as `not_deleted` and `limit`. In shadow the look picks nothing: `shadow` is the reason of all that room is needed for.

### It never waits for the space to come back
**Chose:** a delete that frees nothing is followed by the next one at once, up to `cleanup.delete_at_most`.
**Over:** waiting for free space to rise; counting only what was freed.
**Because:** a file that still seeds has a second name, and on ZFS a snapshot holds the blocks. A wait would then stop cleanup for good. The limit is what holds it.

### The limit counts rows of its own
**Chose:** `cleanup_deleted` has a row for each delete, written in the transaction that lets the files go and marked `ended` in the one that logs the event. Rows older than a week go.
**Over:** summing the events.
**Because:** `pruning.keep_activity` can be shorter than the limit's week, and a restart between the commit and the delete needs to know what was in hand. `end_cut_short` ends such a row at the next look: it deletes nothing more, and the limit counts what went.

### A title left with nothing is removed
**Chose:** when the delete took the last live file and nothing is wanted, `remove_emptied` calls `want::remove_title`, the same as a person's Remove, by `bowerbird`. It is an [exception to B1](../behavior-principles.md#b1-no-hidden-behavior).
**Over:** leaving the title; removing any title without files.
**Because:** an empty entry nobody wants is work for a person. Where a person deleted the files or took Wanted off, they know the title is there, and it stays.

## Webhooks

What a receiver gets and checks is in [webhooks.md](../webhooks.md).

### A webhook is written with its step and sent by a task
**Chose:** the table `webhook` takes what it says in the step's transaction. Once a second `Engine::send_webhooks_at` queues a `webhook.send` task for each row that has none and takes those that are due, up to 8 at work together. It looks again as each one ends, so one that gets no answer holds only its own place. The row goes once it is sent or given up. One that failed waits as a look-up that failed does: 5 minutes more each time, up to an hour ([tasks.md](tasks.md#a-background-task-is-a-run-apart-that-no-page-shows)).
**Over:** sending inside the step; a queue of its own; one try.
**Because:** a step that is rolled back then told nobody, and a slow receiver holds up no step. Tasks already wait, try again and outlive a restart. The step is stored in `bowerbird-wants`, which knows no tasks, so the row stands between them.
**Given up:** the order they arrive in. A crash between the answer and the delete sends one twice, with the same `id`. Eight sends to a receiver that never answers hold up those to other receivers for 10 seconds.

### A webhook is given up after a set time
**Chose:** `webhook.max_retry_duration`, 1 hour by default, counted from the first try, which the task keeps (`Failures::since`). `give_up` ends a task whose next try would come later, after each failed try and at each round. So a page shows no try that never comes, and a changed value holds for those that wait.
**Over:** trying for good; a limit for each automation; a number of tries.
**Because:** each one waiting is a row and a task, and those to a receiver that is gone for good would grow without end.
**Cost:** a receiver that is down for longer misses them.

### A receiver that fails changes nothing
**Chose:** the failure is its own warning, `webhook_failed`, and the automation's last run reads it from there while it is open. A later webhook that is sent closes it, and so does a save, which `warning.closed` then names with the webhooks it dropped.
**Over:** a list of deliveries; sharing `automation_failed`, which a webhook that is sent must not close.
**Because:** a person looks in one place for why an automation did not work.

### The URL is a field, not an argument
**Chose:** `webhook.url` and `webhook.headers` are fields of the item. `webhook_send()` sends there, once for an event. Two receivers are two automations.
**Over:** `webhook_send(url, headers)`.
**Because:** a header's value is a secret, which goes only to the address it was given for ([secrets.md](secrets.md#a-moved-address-needs-its-secret-again)). Code can compute an address, and an agent can write code.

### Every header a person fills in is a secret
**Chose:** each value is stored encrypted, and Export writes only the names. Code may add headers of its own, but none that holds a credential by definition, such as `authorization`. A person's wins over the code's, and Bowerbird's own are set last.
**Over:** a choice of secret or plain for each header.
**Because:** nobody has to judge which value is one.

### The signature is a detached JWS that names its time and address
**Chose:** compact JWS with ES384, its payload left out, in `X-BB-Sig`. The protected header has `kid`, `iat` and `url`.
**Over:** ES256, whose security margin is smaller; an HMAC with a shared secret; a signature format of our own; an unencoded payload (RFC 7797), which few libraries read.
**Because:** any JOSE library checks it, and a receiver holds no secret. `iat` and `url` are signed, so a request cannot be sent again later or to another receiver.

### One key for the install, and Rotate replaces it at once
**Chose:** the secret `webhook.signing_key`, made at a start that finds none. `webhook_key_rotate` writes a new one, and no old one is kept.
**Over:** a key for each automation; two keys for a while.
**Because:** people rotate a key that leaked, and it must not sign then.
**Revisit if:** a receiver cannot take a new key without a gap.

### A webhook may go home and not to a link-local address
**Chose:** `AddressFilter::WEBHOOK` refuses link-local, unspecified, multicast and broadcast addresses. A name is looked up once, and the connection goes to [the address that was checked](trackers.md#a-link-with-no-key-may-leave-the-hosts). No redirect is followed.
**Over:** the public internet alone; any address.
**Because:** most receivers are at home, and a cloud machine gives out its own credentials at a link-local address.

## What a run leaves

### An automation runs only when its trigger fires
**Chose:** a save, a switch, a move and a delete run nothing, and no button runs one.
**Over:** a run over every title at a save; Run now on the list.
**Because:** a person then knows when one runs, and most triggers have no meaning without their step.
**Revisit if:** people want an automation applied to the titles they already have.

### An action has no memory and no undo
**Chose:** a tag's origin says `automation` and not which. A tag stays when the automation that added it is changed, turned off or deleted, or no longer holds, and at a rematch. Only a person's `added` and `removed` outlast a run.
**Over:** keeping what each one gave and taking it back when it no longer gives it.
**Because:** a webhook cannot be taken back either, so one rule holds for every action. `tag_remove` says what a person wants gone.

### A tag an automation changes fires nothing
**Chose:** `Step::run` goes through the automations of a step once, and each sees the tags the one before it left. The result is written with no further run.
**Over:** running again until the tags stay the same.
**Because:** two automations that undo each other would never end.

### What Bowerbird tags by itself are ordinary automations
**Chose:** `SHIPPED` holds four, which a start places once, as it does the shipped adapters. They are a person's own from then on.
**Over:** rules in code; items each version writes again.
**Because:** a person can read, change and delete each one, and no page has to tell two kinds apart.
**Given up:** an install that has them takes no later change to them.

## Tags

### Every tag comes from an automation or a person
**Chose:** `TitleRecord` maps each tag to its origin, `automation`, `added` or `removed`. The record keeps the source's facts, so a run needs no lookup. `removed` hides a tag an automation would give. `classifier` and `rule` are what older builds stored, and read as an automation's.
**Over:** a fixed classifier in code; a plain list of tags.
**Because:** a person can read what gives a tag and turn it off, and a person's correction must outlast every refresh.
**Revisit if:** tags need history.

### Tags say what a title is, not where it comes from or who made it
**Chose:** no shipped automation tags a country, studio, network or kind. A person's can.
**Over:** showing them apart.
**Because:** beside `documentary` or `standup`, `us` and a studio name read as noise. A media path and a tracker already tell films from shows by their kind.
**Revisit if:** many people write an automation for the same network or country.

### A field a title gains from the source fills at its next refresh
**Chose:** a new `TitleRecord` field the source serves, such as `genre`, is empty on stored titles until their next match or refresh.
**Over:** filling it at open; a lookup per stored title.
**Because:** stored records only grow, and a read must take the old shape as it is. A lookup per title would spend a metadata call on each.
**Except:** `facts`, which conditions read. `want::due_at_any_age` makes each title without them due once, at the pace of the other refreshes.
**Revisit if:** a field must be there for every title at once.

### A tag a person adds holds at most 40 characters, checked only where it is added
**Chose:** `title_update`, `title_create`, a list and an automation refuse a tag over 40 characters in its saved form. A fact's tag past the limit is left out of a run and told of, as nobody typed it and the rest of the run is still right. Reading a tag and an import's labels are not limited. The page's `tagOf` writes the same form as Rust's `Tag::new`.
**Over:** the limit inside `Tag::new`; the page sending what was typed and showing the saved form after.
**Because:** a check on read would stop a stored longer tag from decoding, and an import refusing a label would drop the item. Showing the saved form before Add is the only way a person sees the rewrite in time, and asking the server on every key costs a round trip per key.
**Revisit if:** a longer tag from an import is a problem in practice, or the page's form and the saved one differ for a tag in use.

## The form

### The script is made from the conditions and actions each time
**Chose:** an automation stores `match`, `conditions` and `actions`, and `generate` makes its code. Edited code is stored beside what it came from, so Reset can bring that back. Code with neither conditions nor actions has no form.
**Over:** storing both always; reading conditions out of code.
**Because:** two copies can differ. Code that a person changed fits no form in general.

### What an automation does is one field each
**Chose:** `triggers`, `match`, `conditions` and `actions` stand side by side in the item. A key in `actions` has the name of its script function: `tag_add`, `tag_remove`, `cleanup_mark`, `webhook_send`. `tag_add_facts` adds facts as tags.
**Over:** one `form` with all of them in it.
**Because:** an update compares each field on its own ([config.md](config.md#an-update-compares-each-field-with-what-was-shipped)). A person who added a tag to a shipped automation still gets its new conditions.

### A description belongs to the automation
**Chose:** `description` is a field of its own, at one place in the form and above the code. Only edited code turns Switch to form off.
**Over:** reading the code's first comment; a description for code alone.
**Because:** nothing a person wrote is lost or hidden.

### A save runs every test event
**Chose:** an item is refused when its code does not compile, or fails on one of the test events. An agent's save goes through the same check.
**Over:** a compile alone.
**Because:** Rhai finds a wrong name only when the line runs.
