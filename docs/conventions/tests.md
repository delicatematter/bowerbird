# Tests

How to write a test here, and what a reviewer checks before a pull request merges. A good test lets us change code fast, because it fails when something breaks and stays quiet when nothing did. Without these rules the suite fills with slow tests that repeat each other and fail on every change. The principles behind what Bowerbird does are in [behavior-principles.md](../behavior-principles.md), and those behind how it is built in [engineering-principles.md](../engineering-principles.md).

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="../diagrams/tests-dark.svg">
  <img src="../diagrams/tests-light.svg" alt="Where a test goes. If no rule or edge case could break unseen, write no test. If one function decides the rule, add a row to that function's table, and one engine test for each place that asks it. Otherwise it is a step in a story: one test whose failure names the step. Then break the rule. A test that fails stays, and one that passes proves nothing.">
</picture>

## What a test is for

- **It catches breakage or pins an edge case.** If you cannot name the fault it would catch, do not write it.
- **It checks the rule, not the code.** A rewrite that keeps the rule keeps the test green.
- **A test that fails on a change that broke nothing is the fault.** Fix or remove it in the same pull request, and say which.

## What we do not test

- **Wording and looks.** A person judges those, from the page and its pictures.
- **A browser, a page or a DOM, real or emulated.** The logic behind a page moves to a plain `.ts` file, and its test is in `ui/scripts`.
- **Libraries, cryptography included.** One plain test that we call it correctly is enough.
- **The obvious.** That a field holds what was put in it needs no test.

## Where a rule is tested

- **On the function that decides it.** The rules of choosing are tables over `decide()` in [`choice.rs`](../../crates/bowerbird-engine/src/decide/choice.rs): in memory, with no store and no Engine.
- **A few engine tests show that each place asks that function.** [`choice_readers.rs`](../../crates/bowerbird-engine/tests/choice_readers.rs) does it for a search, a Feed and the pages. They do not repeat the cases.
- **Cases of one rule are rows of one table.** Each row has a name, and a failure prints it.
- **Steps over one setup are one story.** Ask, search, send, complete, place, replace: one test, and each failure names its step.

Keep tests apart when a merge would hide something or make them wait for each other:

- they expect opposite outcomes, so one could cover for the other
- each needs its own files on disk, mode or clock
- they share a setup and nothing else

## How a test is set up

- **An engine test starts from `Rig`** ([`rig.rs`](../../crates/bowerbird-engine/tests/common/rig.rs)): a store, an Engine and the calls on both. When two files need the same helper, it goes in `common/`.
- **A crate's test files are one program**, modules of its `tests/main.rs` ([build.md](../architecture/build.md#one-test-program-per-crate)).
- **A new test that needs a whole library can read [the demo library](../demo-library.md).**
- **No sleep.** Set the clock, or wait for the event the test is about.
- **No real site or server.** A stand-in serves fixture files. A test that needs a real service is `#[ignore]`d and run by hand.
- **It leaves no file behind.**

## Prove it

Break the rule in the code and run the test. If it still passes, it proves nothing: fix it or delete it. When you merge or move tests, break each rule they held and see one fail. Name the rules you broke in the pull request.

A new or changed statement in [BEHAVIORS.md](../../BEHAVIORS.md) names its tests on its `Tests:` line. A renamed test is renamed there too.

## What runs where

- **On your machine:** the tests of what you changed, such as `cargo test -p bowerbird-engine --test main choosing::`, and `pnpm check` for the web UI.
- **On CI:** everything the change can break, before it merges ([ci.md](../architecture/ci.md)).

The engine's 700 or so tests take about 12 seconds on CI's arm64 runners. A new test there should cost milliseconds. If the total grows by seconds, look at the setup first.

## Review checklist

By eye:

- [ ] Each new test names a fault it would catch, and the pull request says which rule was broken to see it fail.
- [ ] No test checks wording, looks, a library or the obvious.
- [ ] A rule is tested on the function that decides it, not through the whole engine again.
- [ ] A new case is a row or a step in an existing test where one fits.
- [ ] A merged test hides no opposite outcome, and its failure names the case or step.
- [ ] A removed test's rule is still checked, or the pull request says why it is gone.
- [ ] New setup is in `common/`, not copied.

By [`source_rules.rs`](../../crates/bowerbird/tests/source_rules.rs), so there is no need to look:

| Rule | Check |
|---|---|
| No Rust test sleeps | `no_test_sleeps` |
| Every test file runs, in its crate's one program | `every_test_file_runs`, `a_test_program_of_its_own_says_why` |
| No engine test file adds its own `call`, `try_call` or `tick` | `engine_tests_call_through_the_shared_rig` |
| No browser, page or DOM in a frontend test | `no_frontend_test_has_a_browser` |
| Every behavior names tests that exist | `every_behavior_names_tests_that_exist` |
