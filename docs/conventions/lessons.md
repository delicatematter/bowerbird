# Lessons

Mistakes made here more than once, or costly enough the first time, each with what to do instead. Skim it before you design a change and again before you merge. Most of them no test can catch, so without the list they come back in new code.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="../diagrams/lessons-dark.svg">
  <img src="../diagrams/lessons-light.svg" alt="A fault is found and fixed. If a test or a type can stop it, add that and write no lesson. If it could come back in other code, it becomes a lesson that says what to do instead. The list holds 25: merge two or drop one when it is full.">
</picture>

A lesson is one line with one to three issues. It guides; it does not bind. The list holds 25. When it is full, merge two or drop the least useful, and drop one that a test now makes impossible.

## Stored state

- **A stored field keeps its default forever.** Without one, older rows stop reading. Follow [Stored records](rust.md#stored-records), and give every new table or Event kind a row in `kept_state`. [#685], [#894], [#2682]
- **Copy a stored row whole, with `..row.clone()`.** Rebuilt field by field, it drops a field someone else just added. [#1076]

## Races and limits

- **A read that fails refuses.** An unreadable Rate limit must not allow a fresh burst, and a long-lived connection checks its sign-in again as it runs. [#624], [#683]
- **Work that must finish runs in a task of its own.** Inside a request, a closed tab or a timeout stops it halfway. [#2845]
- **After an `await`, read again inside the transaction.** If what you decided on has changed, start over. [#679], [#2896]
- **Follow an item by its whole identity.** A list index, part of a key or a row's id can all point at something else later. [#709], [#914], [#2466]
- **Moving or removing an id touches every table that holds it.** Otherwise the next item under that id takes over the old one's rows. [#1926], [#2396]
- **A change of state raises a Warning, and every way out of that state closes it.** A read writes nothing. [#776], [#1723]
- **What a page shows, and any limit promised to a site, lives in the store.** Memory forgets it at a restart. Count only what the limit guards against. [#682], [#1801], [#2717]
- **A page reads each state from an operation.** A Nudge only tells it to read again. [#2434], [#2429]
- **Test the fact itself, not a field that usually comes with it.** Better, let a type carry the proof. [#992], [#2583], [#696]
- **Use the `now` you were given.** A test pins the clock, and waits for the event it is about, never for time to pass. [#1986], [#1894], [#1940]
- **An error names the field and the reason, never the value.** The value may be a key typed into the wrong field. [#933], [#984]

## One place

- **Search for the rule before you write it.** Two copies drift apart. Keep one function, and let the server serve the result a page needs. [#2544], [#2609], [#2744]
- **Fix every text your change makes false**, descriptions and docs included, and read the doc diff again after a rebase. Where code and [BEHAVIORS.md](../../BEHAVIORS.md) disagree, file the fault; do not reword the statement to fit. [#605], [#2143], [#651]
- **Look a new word up in [vocabulary.md](../architecture/vocabulary.md) before you take it.** Name a switch after the rule it turns on. [#2771], [#2938]
- **Give each setting its own control, and each concept its own look.** Red means an error and nothing else. [#1802], [#1823]

## Outside services

- **Record the real answer as a fixture first.** Sites send gzip unasked, an empty 200 or a bare 404, and a stand-in written from memory hides it. Compare with what Prowlarr or Sonarr expects. A metadata source's answer is licensed: look at it, then write a made-up one in its format. [#477], [#602], [#2152]
- **A sign-in try is spent once the request has left.** Trying again can lock the account. [#599]
- **Hide a secret by its value, not by its parameter's name.** A fixture keeps the recorded shape with made-up titles, groups, ids and hashes. [#328], [#2424]
- **Check what a crate does with hostile input before it sees any.** One sent a key on across a redirect; another took its memory sizes from the file. [#855], [#853]

## Size and process

- **A page's queries, and every new index, go in [`query_plans.rs`](../../crates/bowerbird/src/query_plans.rs).** A loop over files reads what it needs once and holds no long transaction. A page works on its own rows only. [#704], [#2472], [#2812]
- **Before you merge, rebase on main, run the full gate on that exact tree, and read the issue and the radio again.** Two green pull requests can break main together. If main is red, say on the radio that you are fixing it. [#591], [#1580], [#1617]
- **See a new check fail on its fault before you trust it.** To check a log line, capture it through [`logs.rs`](../../crates/bowerbird/src/logs.rs). [#659], [#697], [#1088]
- **Build only what the issue or BEHAVIORS.md asks for.** Unused features took four pull requests to delete. [#748], [#750], [#915]

[#328]: https://github.com/delicatematter/bowerbird/issues/328
[#477]: https://github.com/delicatematter/bowerbird/issues/477
[#591]: https://github.com/delicatematter/bowerbird/issues/591
[#599]: https://github.com/delicatematter/bowerbird/issues/599
[#602]: https://github.com/delicatematter/bowerbird/issues/602
[#605]: https://github.com/delicatematter/bowerbird/issues/605
[#624]: https://github.com/delicatematter/bowerbird/issues/624
[#651]: https://github.com/delicatematter/bowerbird/issues/651
[#659]: https://github.com/delicatematter/bowerbird/issues/659
[#679]: https://github.com/delicatematter/bowerbird/issues/679
[#682]: https://github.com/delicatematter/bowerbird/issues/682
[#683]: https://github.com/delicatematter/bowerbird/issues/683
[#685]: https://github.com/delicatematter/bowerbird/issues/685
[#696]: https://github.com/delicatematter/bowerbird/issues/696
[#697]: https://github.com/delicatematter/bowerbird/issues/697
[#704]: https://github.com/delicatematter/bowerbird/issues/704
[#709]: https://github.com/delicatematter/bowerbird/issues/709
[#748]: https://github.com/delicatematter/bowerbird/issues/748
[#750]: https://github.com/delicatematter/bowerbird/issues/750
[#776]: https://github.com/delicatematter/bowerbird/issues/776
[#853]: https://github.com/delicatematter/bowerbird/issues/853
[#855]: https://github.com/delicatematter/bowerbird/issues/855
[#894]: https://github.com/delicatematter/bowerbird/issues/894
[#914]: https://github.com/delicatematter/bowerbird/issues/914
[#915]: https://github.com/delicatematter/bowerbird/issues/915
[#933]: https://github.com/delicatematter/bowerbird/issues/933
[#984]: https://github.com/delicatematter/bowerbird/issues/984
[#992]: https://github.com/delicatematter/bowerbird/issues/992
[#1076]: https://github.com/delicatematter/bowerbird/issues/1076
[#1088]: https://github.com/delicatematter/bowerbird/issues/1088
[#1580]: https://github.com/delicatematter/bowerbird/issues/1580
[#1617]: https://github.com/delicatematter/bowerbird/issues/1617
[#1723]: https://github.com/delicatematter/bowerbird/issues/1723
[#1801]: https://github.com/delicatematter/bowerbird/issues/1801
[#1802]: https://github.com/delicatematter/bowerbird/issues/1802
[#1823]: https://github.com/delicatematter/bowerbird/issues/1823
[#1894]: https://github.com/delicatematter/bowerbird/issues/1894
[#1926]: https://github.com/delicatematter/bowerbird/issues/1926
[#1940]: https://github.com/delicatematter/bowerbird/issues/1940
[#1986]: https://github.com/delicatematter/bowerbird/issues/1986
[#2143]: https://github.com/delicatematter/bowerbird/issues/2143
[#2152]: https://github.com/delicatematter/bowerbird/issues/2152
[#2396]: https://github.com/delicatematter/bowerbird/issues/2396
[#2424]: https://github.com/delicatematter/bowerbird/issues/2424
[#2429]: https://github.com/delicatematter/bowerbird/issues/2429
[#2434]: https://github.com/delicatematter/bowerbird/issues/2434
[#2466]: https://github.com/delicatematter/bowerbird/issues/2466
[#2472]: https://github.com/delicatematter/bowerbird/issues/2472
[#2544]: https://github.com/delicatematter/bowerbird/issues/2544
[#2583]: https://github.com/delicatematter/bowerbird/issues/2583
[#2609]: https://github.com/delicatematter/bowerbird/issues/2609
[#2682]: https://github.com/delicatematter/bowerbird/issues/2682
[#2717]: https://github.com/delicatematter/bowerbird/issues/2717
[#2744]: https://github.com/delicatematter/bowerbird/issues/2744
[#2771]: https://github.com/delicatematter/bowerbird/issues/2771
[#2812]: https://github.com/delicatematter/bowerbird/issues/2812
[#2845]: https://github.com/delicatematter/bowerbird/issues/2845
[#2896]: https://github.com/delicatematter/bowerbird/issues/2896
[#2938]: https://github.com/delicatematter/bowerbird/issues/2938
