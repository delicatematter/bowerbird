# Design language

Every page follows these rules. Each names what implements it. `design-check` (`ui/scripts/design-check.test.ts`, run by `pnpm test`) fails on a rule marked checked.

1. A page has one h1, its name, with the page's actions at its right.
   `PageHead` (ui/src/page-head.tsx). Checked.
2. Every setting sits in a section under an h2.
   A `.panel` headed by an h2; `ListHead` (page-head.tsx) for a list. Checked.
3. No section collapses, not even one that holds a single setting.
   Checked.
4. Settings holds settings and never links to Onboarding or another one-time setup.
   Checked.
5. A setting row is its full key, its control and at most one `?`, and the key has a base and a name that says what the setting does (`library.auto_adopt`).
   `FieldEditor`, `FieldKey` (ui/src/fields.tsx). Checked.
6. On or off is the `Switch`, a number is an input with its unit after it, and a Secret is the shared Secret field: empty, or a fixed row of dots.
   `Switch` (ui/src/switch.tsx); `SecretBox` (ui/src/secret-box.tsx); unit after the input: none yet (#2932). Checked: no on/off select, no Secret outside `SecretBox`, no `Set` word.
7. An edited row carries the edited mark, and a page saves the way every other Settings page saves.
   `FieldEditor` (`.field.changed`); `DraftProvider` (fields.tsx) and `SaveCancel` (ui/src/save-cancel.tsx).
8. A hint is one plain sentence behind a `?`, a line has at most one `?`, and a hint never mentions a default or that nothing is saved.
8a. A hint says what the key does not say; a key that explains itself has no `?`.
   `Help` (ui/src/help.tsx); `HelpMark`, `StateMarks` (fields.tsx). Checked.
9. The page surface holds no explanatory text.
   `copy-check` (ui/scripts/copy-check.mjs).
10. A list of things (connections, Media paths, rules) is the shared table: lists share their columns, columns never change over time, the add control reads `Add`, and the delete control is the gray bin that turns red on a click.
    `ColumnTable` (ui/src/columns.tsx); one connection table: none yet (#2939); `AddButton` (ui/src/form.tsx), `AddEntryButton` (fields.tsx); `BinButton` (ui/src/bin.tsx), `RemoveButton` (fields.tsx). Checked.
11. A state is one capitalized word in plain text.
    `.pill`, `StatePill` (ui/src/common.tsx); the words in ui/src/words.ts. Checked.
12. Only a thing that can be clicked has a border, a fill or a pill shape.
    `KindTag` and `.pill` (common.tsx) are plain text.
13. Only a button that deletes or destroys is red.
    `Confirm` (ui/src/confirm.tsx) draws the one `button.danger`. Checked.
14. A control that depends on a feature is drawn disabled and follows the feature.
    `Switch` with `disabled`, its `?` saying why.
15. No dialog opens for a reversible action or for a single field; the field is edited in its row.
    `FieldEditor`. Checked: an Edit or Change opens no dialog of one field.
16. An explainer uses a fixed example that ships with the binary, never the Library.
    None yet (#2946).
17. A page shows names, never ids, in the dark theme only, laid out for a desktop first.
    `TrackerName` (ui/src/tracker-names.tsx), `PathName` (common.tsx); style.css.
18. The Organizer and the Tuner keep their own table style, and the Tuner names its settings in words; every other rule holds for them.
    ui/src/pages/Organizer.tsx, ui/src/pages/Tuner.tsx.
