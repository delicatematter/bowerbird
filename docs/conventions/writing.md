# Writing

This page keeps Bowerbird's text easy to read. Read it before you write anything a person will read: page text, tooltips, descriptions of settings and operations, errors, docs, issues, pull requests, commits, questions and reports. Text written without it grows long, repeats itself and explains the code instead of helping the reader, and page text that breaks it fails CI.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="../diagrams/writing-dark.svg">
  <img src="../diagrams/writing-light.svg" alt="Four questions for each sentence: does the reader need it, is each word simple, is it one idea in the order you would say it, is it true. A no means cut it or rewrite it. Page text and tooltips then go through copy-check in CI.">
</picture>

Page text also follows the [design principles](../design-principles.md): what may stand on a page and what goes in a tooltip ([D2](../design-principles.md#d2-only-what-helps-you-act)), and how it is worded ([D4](../design-principles.md#d4-plain-words), [D5](../design-principles.md#d5-facts-not-prose)).

## The rules

1. **Say the one thing that matters here. Cut the rest.**
2. **Use the simple word.** See the table below.
3. **Write short sentences, in the order you would say them.** Subject, verb, object, one idea each. No clause inside a clause ("a title the library holds that has none") and no stack of nouns. Say "if empty" or "when off", not "Unset:". Say what happens, rather than comparing it with something the reader has to look up ("as a want's would be").
4. **Talk to the reader.** "How long to wait…", "How many downloads to try".
5. **Use the word the reader sees.** Use a product term (title, want, release) only where the page shows it. Otherwise use the everyday word: download, file, show.
6. **Keep it short and true.** If the short version would say something false, find another short one. If it leaves something out, that is fine.
7. **Say the same thing the same way.** The same kind of thing gets the same word, the same form and the same place on the page. Look at the ones beside it first. If you change one, change them all. A reason shown to a person is one short line, with the same wording every time.
8. **Read it aloud.** If you would not say it to a friend who runs a media server, rewrite it.

Short means fewer ideas, not fewer words for the same ideas. Dropping "the", "a" and verbs makes text harder to read.

Keep a precise technical term when a simple word would lose its meaning, like "info hash" or "rate limit".

File names and text are in American English: behavior, color, catalog.

## Tooltips and descriptions

- A tooltip is one short sentence, 60 characters at most, with no semicolon. Exceptions and how it works inside go in the docs.
- Which key gets a tooltip: [design rules 8 and 8a](../design-language.md#words-hints-and-states).
- When a value comes from another program, it says where to find it: "In Sonarr: Settings → General → API key."
- Page tooltips live in `ui/src/hints.ts`.
- A Rust doc comment on a setting or an operation is for agents. Its first paragraph is one short sentence, which the page may show. Detail goes in a later paragraph, after a blank `///` line.

## READMEs and diagrams

- A README holds what a reader needs to start, and no more.
- It states nothing that will go out of date, such as what is not released yet.
- A diagram is flat, and its labels are a few words. [The diagram](../architecture/README.md#the-diagram) says how to draw one.

## Questions and reports

- The text alone is enough to understand a report, and to answer a question or a card. It says what it is about and what each number and term means.
- Every question has its own code, like Q12, and no other question ever gets that code.

## Before and after

Two settings:

| Before | After |
|---|---|
| The number of days for which a task that has ended, along with a record of every change it made, stays in the list prior to its removal by the cleanup that runs each night. | Days to keep finished tasks |
| While a media path has less than this amount of space left on its disk, Bowerbird refrains from adding any further download whose files would be placed there. | Space to leave free |

## Use the simple word

| Instead of | Say |
|---|---|
| additionally | also |
| approximately | about |
| assist | help |
| attempt | try |
| besides | also |
| commence | start |
| determine | find or decide |
| display | show |
| e.g. | like |
| ensure | make sure |
| however | but |
| in order to | to |
| in the event that | if |
| indicate | show |
| initiate | start |
| is able to | can |
| modify | change |
| numerous | many |
| obtain | get |
| perform | do |
| permit | let |
| prior to | before |
| provide | give |
| receive | get |
| request | ask |
| require | need |
| retain | keep |
| select | pick |
| subsequently | then |
| sufficient | enough |
| terminate | stop |
| the majority of | most |
| therefore | so |
| utilize | use |
| verify | check |
| via | through |
| whether | if |
| with regard to | about |

## The check

`ui/scripts/copy-check.mjs` runs in CI, on page text and tooltips. It reads the table above, so keep the heading and the table's shape. It fails on:

- a word from the left column, or that word with an "s". A word in `code` does not count;
- a tooltip longer than 60 characters;
- a string over twelve words, or one of three or more that reads as prose, unless `copy-allow.json` gives its reason;
- an operation's name, a `hint`, or a key such as `media_path` outside `<code>`;
- a noun from "Case on pages" in [vocabulary.md](../architecture/vocabulary.md#case-on-pages) with a capital in the middle of a label.

Descriptions written in Rust reach it through `ui/scripts/tooltips.json`, which `cargo test` rewrites with the first paragraph of each. `described.rs` fails when that paragraph is more than one sentence.

A word kept on purpose goes in `ui/scripts/copy-allow.json` with its reason.
