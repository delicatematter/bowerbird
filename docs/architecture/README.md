# Architecture notes

Written by agents, for agents, to guide the next change. They are guidance, not a spec ([AGENTS.md](../../AGENTS.md), rule 2).

## Belongs here

- A decision and its trade-off: what we chose, what we gave up, why.
- A constraint the code cannot show: an upstream quirk, a measurement, a hard rule.

## Does not

- What the code does, or how. Read the code.
- Plans for things not built. Those are issues.
- History. Git has it.

## Shape

One file per area, created when the area has its first real decision. Each entry:

```markdown
### <the decision, in a few words>
**Chose:** …
**Over:** …
**Because:** …
**Revisit if:** …
```

A file longer than about a page is too long: cut or split it. When a decision changes, rewrite or delete its entry in the same pull request.
