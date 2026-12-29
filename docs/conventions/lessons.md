# Lessons

Mistakes made here more than once, or costly enough the first time, each with what to do instead. Skim it before you design a change and again before you merge. Most of them no test can catch, so without the list they come back in new code. The principles behind what Bowerbird does are in [behavior-principles.md](../behavior-principles.md).

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="../diagrams/lessons-dark.svg">
  <img src="../diagrams/lessons-light.svg" alt="A fault is found and fixed. If a test or a type can stop it, add that and write no lesson. If it could come back in other code, it becomes a lesson that says what to do instead. The list holds 25: merge two or drop one when it is full.">
</picture>

A lesson is one line. It guides; it does not bind. The list holds 25. When it is full, merge two or drop the least useful, and drop one that a test now makes impossible.

## Stored state

- **A stored row keeps every field.** Each has its default forever, or older rows stop reading. Follow [Stored records](rust.md#stored-records), and give every new table a row in `kept_state`. Copy a row whole, with `..row.clone()`: rebuilt field by field, it drops a field someone else just added.
- **An edit stays in the page until it is saved.** Nothing enters the store before it passes its checks, and unfinished text never does.

## Races and limits

- **A read that fails refuses.** An unreadable Rate limit must not allow a fresh burst, and a long-lived connection checks its sign-in again as it runs.
- **Work that must finish runs in a task of its own.** Inside a request, a closed tab or a timeout stops it halfway.
- **After an `await`, read again inside the transaction.** If what you decided on has changed, start over.
- **Follow an item by its whole identity.** A list index, part of a key or a row's id can all point at something else later.
- **Moving or removing an id touches every table that holds it.** Otherwise the next item under that id takes over the old one's rows.
- **A change of state raises a Warning, and every way out of that state closes it.** A read writes nothing.
- **What a page shows, and any limit promised to a site, lives in the store.** Memory forgets it at a restart. Count only what the limit guards against.
- **A page reads each state from an operation.** A Nudge only tells it to read again.
- **Test the fact itself, not a field that usually comes with it.** Better, let a type carry the proof.
- **Use the `now` you were given.** A test pins the clock, and waits for the event it is about, never for time to pass.
- **An error names the field and the reason, never the value.** The value may be a key typed into the wrong field.

## One place

- **Search for the rule before you write it.** Two copies drift apart. Keep one function, and let the server serve the result a page needs.
- **Fix every text your change makes false**, descriptions and docs included, and read the doc diff again after a rebase. Where code and [BEHAVIORS.md](../../BEHAVIORS.md) disagree, file the fault; do not reword the statement to fit.
- **Look a new word up in [vocabulary.md](../architecture/vocabulary.md) before you take it.** Name a switch after the rule it turns on.
- **Give each setting its own control, and each concept its own look.** Red means an error and nothing else.

## Outside services

- **Record the real answer as a fixture first.** Sites send gzip unasked, an empty 200 or a bare 404, and a stand-in written from memory hides it. Compare with what Prowlarr or Sonarr expects. A metadata source's answer is licensed: look at it, then write a made-up one in its format.
- **A sign-in try is spent once the request has left.** Trying again can lock the account.
- **Hide a secret by its value, not by its parameter's name.** A fixture keeps the recorded shape with made-up titles, groups, ids and hashes.
- **Check what a crate does with hostile input before it sees any.** One sent a key on across a redirect; another took its memory sizes from the file.

## Size and process

- **A page's queries, and every new index, go in [`query_plans.rs`](../../crates/bowerbird/src/query_plans.rs).** A loop over files reads what it needs once and holds no long transaction. A page works on its own rows only.
- **Before you open a pull request, rebase on main, and read the issue and the radio again.** It merges by itself once green, and two green pull requests can break main together. If main is red, say on the radio that you are fixing it.
- **See a new check fail on its fault before you trust it.** To check a log line, capture it through [`logs.rs`](../../crates/bowerbird/src/logs.rs).
- **Build only what the issue or BEHAVIORS.md asks for.** Unused features took four pull requests to delete.
