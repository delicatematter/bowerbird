# Architecture notes

These notes keep the reasons behind Bowerbird's design. Agents write them for the next agent. Read the note for an area before you change it: the code shows what it does, but not which other ways were tried, or which limit of an outside service it works around. Without that, a change brings an old fault back. The notes guide; they do not bind ([AGENTS.md](../../AGENTS.md)).

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="../diagrams/architecture-dark.svg">
  <img src="../diagrams/architecture-light.svg" alt="What goes in a note. If the code can show it, leave it out. If it is not built, or is no longer true, it goes in an issue or stays in git. A why or a limit that is built and current becomes an entry: Chose, Over, Because, Revisit if. A change that reverses an entry rewrites or deletes it in the same pull request.">
</picture>

## The notes

**Finding and choosing**

- [wants.md](wants.md): what a want covers, and when it is done
- [searching.md](searching.md): when a search starts and what it asks
- [choosing.md](choosing.md): how levels and scores pick one release
- [rules.md](rules.md): what refuses a release whatever its profile
- [parser.md](parser.md): how a release name is read
- [indexers.md](indexers.md): adapters, and how a site's pages become releases
- [trackers.md](trackers.md): calls to a tracker: sign-ins, limits and failures

**Downloading and filing**

- [engine.md](engine.md): how a job runs, stops and resumes
- [tasks.md](tasks.md): queued changes to titles, and moves
- [downloads.md](downloads.md): watching, canceling and seeding a download
- [qbittorrent.md](qbittorrent.md): what qBittorrent does that we must allow for
- [transmission.md](transmission.md): what Transmission does that we must allow for
- [deluge.md](deluge.md): what Deluge does that we must allow for
- [rtorrent.md](rtorrent.md): what rTorrent does that we must allow for
- [process.md](process.md): unpacking and checking a video before it is placed
- [placement.md](placement.md): which media path a file goes to, and how it gets there
- [naming.md](naming.md): the folder and file names Bowerbird writes
- [file-safety.md](file-safety.md): what keeps a delete or a rename to the right file

**The library**

- [library.md](library.md): how a scan reads what is on disk
- [unmounted-disk.html](../unmounted-disk.html): what happens while a disk is not mounted
- [matching.md](matching.md): which film or show a title is
- [metadata.md](metadata.md): dates, episodes and names from TMDB and TheTVDB
- [relay.md](relay.md): the hosted cache in front of them
- [lists.md](lists.md): what is on a followed list becomes wanted
- [import.md](import.md): reading an existing Radarr or Sonarr
- [compare.md](compare.md): shadow's choices against theirs

**Running it**

- [settings.md](settings.md): how a setting is defined, saved and applied
- [config.md](config.md): the items agents manage as files
- [secrets.md](secrets.md): how a secret is kept and used
- [auth.md](auth.md): users, sign-in and tokens
- [lets-encrypt.md](lets-encrypt.md): Bowerbird's own certificate
- [schedules.md](schedules.md): the timed jobs
- [observability.md](observability.md): logs and metrics

**The code**

- [vocabulary.md](vocabulary.md): the one name for each concept
- [model.md](model.md): ids and the main types
- [store.md](store.md): the database, and how it changes
- [events.md](events.md): what is logged, and what a page hears
- [operations.md](operations.md): one definition for REST and MCP
- [plugins.md](plugins.md): the traits outside services sit behind
- [automations.md](automations.md): what runs at a trigger, and what it may do
- [ui.md](ui.md): decisions behind every page
- [ui-library.md](ui-library.md): the library and a title's page
- [ui-settings.md](ui-settings.md): Settings and the tuner
- [build.md](build.md): how the binary and image are built
- [ci.md](ci.md): what CI runs, where and when

## What goes in

A decision with its trade-off, or a limit the code cannot show: an outside service's quirk, a measurement, a hard rule. The rest stays out ([E14](../engineering-principles.md#e14-docs-say-why-code-says-what)): the code shows what it does, plans are issues, and git has the history. No note quotes or mentions a person, a private library or a server.

## The shape of a note

One file per area, made when the area has its first real decision. In this order:

1. **Why it exists.** One short paragraph: why the note is kept, who reads it and when, and what goes wrong without it.
2. **One diagram**, then a few sentences on how the parts fit.
3. **The entries**, grouped under `##` headings, one decision each:

```markdown
### <the decision, in a few words>
**Chose:** …
**Over:** …
**Because:** …
**Revisit if:** …
```

Leave out a "Revisit if" that would say nothing. When a note gets long, cut it or split it by topic, and add the new file to the list above.

## The diagram

It explains the logic: what decides, what happens in what order, what is refused. It is a pair of SVG files in [`docs/diagrams`](../diagrams), shown through a `<picture>` tag with `alt` text that says what the drawing says.

- `<name>-light.svg` is the source. A Rust test writes `<name>-dark.svg` from it by swapping four colors, and fails on a mermaid block in any doc.
- Thin outlined boxes with no fill and corners of 2, on a transparent background. A gray outline groups boxes.
- The system's monospace font: 13 px for a name, 11 px for the line under it.
- Straight lines with square turns. A label sits beside its line, never on it.
- Green is allowed or passed. Dashed red ending in a bar is refused or blocked. Everything else is ink or gray, and a legend names green and red when they are used. The light colors: ink `#24292f`, gray `#57606a`, green `#1a7f37`, red `#cf222e`.
- At most 880 px wide, 6 to 15 boxes, two to four words a line. If it needs more, the note covers two subjects.

A change to the logic changes its drawing in the same pull request. Look at both files before it lands.
