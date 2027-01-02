# Engineering principles

How Bowerbird is built, tested and released, the heaviest principle first. Each one is the reason behind several rules in [AGENTS.md](../AGENTS.md), the [conventions](conventions/) and the [architecture notes](architecture/README.md). Use those for the details, and use this page where they have no answer. Cite a principle by its label, like E3.

## E1. Complexity only in the domain

Hard code belongs in choosing, matching and placing, and everything around them stays plain.

- **Means:** Searches spread over days are tasks with a start time on the one queue, with no timer of their own. An entity is stored as one JSON document, so a new field changes no table. A feature nobody uses is deleted.
- **Not:** A guard against a fault nobody has seen. An abstraction that is harder to follow than the copies it replaces. A second queue.

## E2. One home per rule

A rule is written once, and everything that needs it asks that one place.

- **Means:** An operation is defined once and served to both pages and agents. One function, `decide()`, picks the release for a search, a feed and the pages. The web UI's types are generated from the Rust types.
- **Not:** A page that works out a result the server already has. A fix in one of two copies.

## E3. A rule has a check

A rule that a machine can check is checked by one, and breaking it stops the work.

- **Means:** Clippy refuses a raw file delete or rename outside the two guards. A test fails when a statement in `BEHAVIORS.md` names a test that does not exist. A wrong value in a setting stops the start.
- **Not:** A promise to be careful. More text about a rule that was already broken. A check nobody has seen fail.

## E4. A stored row has one form

The code knows only the form in which today's build stores a row.

- **Means:** Before v1 a stored form may change. The pull request that changes it gives the SQL that brings an installed store to the new form. Nothing enters the store before it passes its checks.
- **Not:** A default, an alias or a rewrite at start for what an older build stored. A missing value read as permission.

## E5. Test the logic, fast

A test earns its place by catching a real break without slowing the next change.

- **Means:** The rules of choosing are rows of one table, tested on `decide()` with no store. The engine's 700 or so tests take about 12 seconds. A new test is seen to fail with its rule broken.
- **Not:** A test of wording, looks or a library. A browser. A sleep.

## E6. Dependencies earn their place

Each dependency is worth its risk, and that is written down.

- **Means:** `docs/dependencies.md` says what each one is for, why we do not write our own, and what could go wrong. Cryptography always comes from a library. The Matroska and MP4 readers are our own, because the libraries trusted sizes written in the file.
- **Not:** A crate for a few lines of code. Our own copy of what a well-kept library does.

## E7. One static binary

Everything Bowerbird needs to run is compiled into one file.

- **Means:** The web UI, the fonts, SQLite and the TLS roots are inside it. The container image holds the binary and its license texts, on an empty base. CI fails a binary that is not static.
- **Not:** A helper process, a system library, or a file to install beside it.

## E8. Trust nothing from outside

Input from a site, a file or a stranger is checked before it is used.

- **Means:** An archive that claims more than a set share of its own size is refused. A key is never sent on to another host by a redirect. CI never runs code from a fork.
- **Not:** A size, path or link taken at its word. A stranger's text followed as an instruction. A defense against an attack that cannot happen.

## E9. Our own work, safe to publish

Everything in the repository is ours to share and says nothing private.

- **Means:** We learn how another program behaves, then write our own code from that. Metadata in tests is made up, in the real format. A check looks for private details in every commit and pull request.
- **Not:** A copied list, test or line of code, even reworded. A licensed answer kept as a test file. A default that comes from one person's server.

## E10. Green merges itself

CI decides whether a change goes in, and nobody waits to press a button.

- **Means:** Every change is a pull request that merges once its checks pass. An agent runs only the tests of what it changed, and CI runs the rest. A pull request holds one whole, meaningful change.
- **Not:** A merge past a red check. A full test run on a laptop. A row of tiny pull requests for one task.

## E11. Release what was tested

A release is an image that `main` already built and tested.

- **Means:** Only `main` publishes. The daily release takes the newest tested image and compiles nothing. Each image is signed, so anyone can check which commit it came from.
- **Not:** An image published from a branch. A rebuild at release time. A version typed by hand.

## E12. Measure, do not guess

A number or a design rests on real data.

- **Means:** The score a replacement must gain was modeled over two years of releases. Build settings are kept for their timings: optimized dependencies cut the test run from 732 to 477 seconds. A site's stand-in in a test starts from its recorded answer.
- **Not:** A round number that feels right. A stand-in written from memory. A rule tried on one title.

## E13. One name per thing

A thing has one name in the code, the API, the docs and the pages.

- **Means:** `vocabulary.md` holds each term. Events read `entity.actioned`, like `title.placed`, and tasks read `entity.action`, like `title.refresh`. A rename changes every use in one pull request.
- **Not:** A second word for an idea that has one. An alias that keeps an old name working.

## E14. Docs say why, code says what

A doc records why a decision was made, and never repeats what the code shows.

- **Means:** An architecture note names what was chosen, what was turned down, and the reason. A decision that is reversed rewrites its note in the same pull request. A change in behavior edits `BEHAVIORS.md` in the same pull request as the code.
- **Not:** A comment that restates the code. A plan for something not built. A history of old decisions.

## E15. Ask the filesystem, do not predict it

Bowerbird tries a file operation and goes by what the system answers.

- **Means:** Each way of placing a file is tried until one works. An unpack writes until the disk says it is full, removes what it wrote and gives that reason. A check comes first only where trying could lose data or break a limit, as in the guard and the limits on archives.
- **Not:** A list of the errors a filesystem is expected to give. A guess from a disk's type, name or free space. A failure with no reason.

## E16. Config is YAML, state is SQLite

What a person or a release can change is in a YAML file, and what Bowerbird works out or records is in the database.

- **Means:** A schedule's length is in `settings.yaml`, and its last run is in the store. A release changes a shipped profile or adapter by a patch to its file. A person can read, copy and put back their config without a tool.
- **Not:** A value kept in both. A default written into a file. A table for something a person edits.

## E17. Answers hold constants, pages write the words

An answer holds constants and values, and the page makes the line from them.

- **Means:** A reason is an enum, with its numbers and names in fields of their own. An error is the one written text, and a page shows it whole. A text in an answer is a `FreeText`, which TypeScript refuses to match, cut or compare, and a time is a `Timestamp`. `answers.rs` names every other string. Today's sentences are in `text-breaks.json`, which only gets shorter.
- **Not:** A written reason, result or state in an answer. A page that matches, cuts or compares text. A new name in `text-breaks.json`.
