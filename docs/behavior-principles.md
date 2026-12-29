# Behavior principles

How Bowerbird acts, the heaviest principle first. Each one is the reason behind several statements in [BEHAVIORS.md](../BEHAVIORS.md). What never changes is in [INVARIANTS.md](../INVARIANTS.md). Use those for the details, and use this page where they have no answer. Cite a principle by its label, like B3.

## B1. No hidden behavior

Everything Bowerbird does comes from something a person can see: a setting, a switch, a field or a written rule.

- **Means:** Remux only is a switch on each level, not a silent rule. An automation's description is its own field, never read from a comment in its code. Activity names who did each thing: a person, an agent or Bowerbird.
- **Not:** A special case for one kind of show that no page mentions. A convention you have to know. An effect nobody was told about.
- **Exception:** When cleanup deletes the last files of a film or show that wants nothing more, Bowerbird removes the film or show too, though no setting says so. Without files and without a want it is only an empty entry, which a person would have to find and remove by hand. Activity names it.

## B2. Never lose a file

Bowerbird checks before it replaces or deletes, and keeps the file when it cannot be sure.

- **Means:** The old file goes only after the new one is in place. A new file is judged by what it measures, not by its name. A media path that is not loaded is a mistake, never a deletion.
- **Not:** Replace now and recover later. A check so strict that it refuses good files.

## B3. Opinionated, with knobs

Bowerbird comes with a clear answer for everyone, and a person can tune it with settings and automations.

- **Means:** A new install starts with five profiles, and each can be edited, renamed or removed. The tuner sets the points, the sizes and how much better a new file must be. Automations add what only your library needs.
- **Not:** A question where a good default will do. A default copied from one person's setup. A knob for every detail, or a switch that lets a clearly broken file in.

## B4. One rule for every case

One rule covers every case, so a person can predict what will happen.

- **Means:** The same file gets the same score as a release and in the library. A feed and a search decide by the same rule. Run now does exactly what the timed run does.
- **Not:** A special case beside the score. An exception with no written reason.
- **Exception:** A held file larger than its level allows keeps that level, though a release of that size does not fit it, because any release that fits a level would otherwise replace the file for no good reason. An exception to a principle is allowed only when it is justified and its reason is written in the code and in the doc.

## B5. Only what you asked

An action does what it says, and starts nothing else that the page did not name.

- **Means:** Connect tests and saves nothing. Edits stay on the page until Save. A new tag moves no file, and turning on one season does not search the others.
- **Not:** A save that quietly works through the whole library. An automation that undoes its old tags when you change it.
- **Exception:** In a list in view mode, a row's tick or switch and its order arrows save at once, because that one click is the whole change and a Save button would only add a step. Where the same table is in an edit view, nothing applies until Save.

## B6. Big changes show first

Before a change that reaches many titles or cannot be undone, Bowerbird shows what will happen and a person agrees.

- **Means:** The tuner's Preview counts what a save would search and replace. Leaving shadow lists the titles below their profile and offers three choices. Every delete names what goes.
- **Not:** Hundreds of searches from one click with no warning. A Preview on a small save.

## B7. Your choice wins

What a person decides stands over what Bowerbird would do.

- **Means:** A release you pick is taken even when its score is lower or its name reads as another film, and it stays. A locked title is not upgraded until you unlock it. A film you removed does not come back with an import.
- **Not:** A rule that quietly undoes a choice. A block with no way past it for a person who knows better.

## B8. Works without you

Bowerbird handles what it can by itself, and asks only what a person must decide.

- **Means:** A wrong file is refused and the next release is tried. What fails for a moment is tried again later. Upkeep that changes nothing of yours stays out of Activity.
- **Not:** A warning for every single failure. A question whose answer Bowerbird can work out.

## B9. Keep what is known

A fact about a file is stored when it is known, because it can be impossible to find later.

- **Means:** Each file keeps its release name and its tracker for good. An import brings along the source of each file. An unknown fact is stored as unknown, not as a guess.
- **Not:** Dropping a fact because nothing uses it yet. Storing a result that can be worked out again.

## B10. Simple over complete

Bowerbird takes the simplest way that is right for real libraries, and leaves rare cases out.

- **Means:** One mark, `search_again`, covers every title that needs another search. Bowerbird places a file by trying, so there is no filesystem setting. Shadow is one switch, not a second version of each feature.
- **Not:** A new state, setting or mechanism for a case nobody has met. A guard against a fault nobody has seen.

## B11. Agents work like people

An agent acts under the same rules as a person, and each limit on it is written down.

- **Means:** An agent's pick counts as a person's pick. An agent can write an adapter for a new tracker with no change to Bowerbird. Only a person can change who may sign in.
- **Not:** A feature that works only on a page or only for agents, with no reason given. Old names kept alive for agents.
- **Exception:** Only a person's pick takes a release that reads as another film or show, or as extras. A person can know what the file is. An agent reads the same name Bowerbird did, so it knows no better.

## B12. Easy on other services

Bowerbird calls other services slowly enough to stay welcome, and still gets its work done.

- **Means:** Every tracker has a limit, and a search that meets it waits and goes on later. Queued upgrades are spread over days. A tracker that counts early stops can require a finish.
- **Not:** A burst of calls after a change. A pause so long that the product stops working for a day.

## B13. Stands on its own

Every feature works without the media apps a library came from.

- **Means:** After the import, those apps can be shut down. Bowerbird is one binary. Metadata comes through the project's relay, or with your own keys.
- **Not:** A feature that reads another media app to do its daily work. A list copied from another project that must be kept up by hand.

## B14. Safe by default

A new install is protected before anyone changes a setting.

- **Means:** Nobody gets in without signing in. Every secret is stored encrypted and never shown. Bowerbird follows no link that leads out of its folders.
- **Not:** An install script piped into a shell. A defense that adds work and stops no real attack.
