# Writing

Write so a person gets it on the first read. This goes for page text, tooltips, settings and operation descriptions, error messages, docs, issues, pull requests and commit messages.


File names and text are American English: behavior, color, catalog.

## The rules

1. **Say the one thing that matters. Cut the rest.** A tooltip is one short line, 60 characters at most, one sentence, no semicolon. Edge cases, exceptions and how it works inside go in the docs, not the tooltip. A page's tooltip lives in `ui/src/hints.ts`; it says what the key does not say, and where a value comes from another program, where to find it there ("In Sonarr: Settings → General → API key."). A key that says it all has none. A Rust doc comment is for agents: its first paragraph is one short line, and detail goes in a later paragraph, after a blank `///` line.
2. **Use the simple word.** See the table below.
3. **Write short sentences in the order you would say them.** Subject, verb, object. One idea per sentence. No clause inside a clause ("a Title the Library holds that has none"). No stacks of nouns. Say "if empty" or "when off", not "Unset:". No comparison the reader has to resolve ("as a Want's would be"): say what happens.
4. **Talk to the reader.** "How long to wait…", "How many downloads to try".
5. **Use the word the reader sees.** Use a product term (Title, Want, Release) only where the page shows it. Otherwise use the everyday word: download, file, show.
6. **Keep it short and true.** If the short version would say something false, find another short one. Never give up truth to be short. Never give up short to be complete.
7. **Read it aloud.** Would you say it to a friend who runs a media server? If not, rewrite it.

Short means fewer ideas, not fewer words for the same ideas. Dropping "the", "a" and verbs makes text harder to read, not shorter.

Keep a precise technical term when a simple word would lose what it means, like "info hash" or "rate limit".

## Before and after

Two examples, from Settings:

| Before | After |
|---|---|
| The number of days for which a Task that has ended, along with a record of every change it made, stays in the list prior to its removal by the cleanup that runs each night. | Days to keep finished tasks |
| While a Media path has less than this amount of space left on its disk, Bowerbird refrains from adding any further Download whose files would be placed there. | Space to leave free |

## Use the simple word

| Instead of | Say |
|---|---|
| additionally | also |
| approximately | about |
| assist | help |
| assist | help |
| attempt | try |
| commence | start |
| determine | find or decide |
| however | but |
| in order to | to |
| indicate | show |
| modify | change |
| numerous | many |
| obtain | get |
| permit | let |
| prior to | before |
| provide | give |
| receive | get |
| request | ask |
| require | need |
| retain | keep |
| select | pick |
| subsequently | then |
| subsequently | then |
| sufficient | enough |
| terminate | stop |
| terminate | stop |
| the majority of | most |
| therefore | so |
| therefore | so |
| utilize | use |
| utilize | use |
| verify | check |

## The check

`ui/scripts/copy-check.mjs` runs in CI. It fails when page text or a tooltip uses a word from the left column, or that word with an "s". A word in `code` does not count. It also fails when a tooltip is longer than 60 characters, and on a word cased against vocabulary.md's "Case on pages". The operator's longer example has 48.

Settings, Config and Schedule descriptions are written in Rust for agents. They reach the check through `ui/scripts/tooltips.json`, which `cargo test` rewrites with each one's first paragraph. `described.rs` fails on a first paragraph of more than one sentence. The hints in `ui/src/hints.ts` are page text and checked as tooltips.

A word kept on purpose goes in `ui/scripts/copy-allow.json` with its reason.
