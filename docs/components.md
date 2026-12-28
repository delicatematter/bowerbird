# Components

This is the list of shared parts of the web UI, by what they are for. Read it before you build or change a page, and build from these. Without it the same button or table gets drawn twice, and the two drift apart.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="diagrams/components-dark.svg">
  <img src="diagrams/components-light.svg" alt="How to pick a component. First ask what the thing does: hold a setting, act, list things, or tell something. Then a smaller question picks the part, such as BinButton for a delete in a row. When none fits, build a shared part and list it here. A listed part drawn by hand fails pnpm check.">
</picture>

Ask what the thing does, go to that section, and take the row whose "Use for" fits. Draw nothing by hand that a listed part draws. `design-check` catches the common cases, such as a button, a bin, a tick or a table row; a reviewer looks for the rest. How each part must look and behave is in [design-language.md](design-language.md), and the token values are in its [Tokens](design-language.md#tokens) table.

When no part fits, build a shared one. Add its line here, and add it to the component library, which `pnpm library` in `ui/` opens (`ui/library.html`, `ui/src/library/`). The library draws each part from fixed sample data; its Settings views are the pages' own components on the samples in `library/answers.ts`. It is a dev page, left out of the build.

Paths are under `ui/src/`.

## Text

| Pattern | Use for | Import | Tokens |
|---|---|---|---|
| Small control | A button or field inside a row, card or tag editor | `.control-small`; its rule in `style.css` lists the places that take it by themselves | `--control-s` `--type-s` |
| Type style | Face, size and tracking of any text ([Styles](design-language.md#styles)) | `.type-display` `.type-h1` `.type-title` `.type-h2` `.type-name` `.type-body` `.type-control` `.type-small` `.type-tiny` `.type-code` `.type-entry` | `--type-*` `--display` `--text` `--mono` |
| Tone | Color of any text | `.tone-primary` `.tone-info` `.tone-attention` `.tone-error` `.tone-success` `.tone-pending` `.tone-bad` | the text tokens |
| Theme | The colors of every page, from `appearance.theme`; the component library switches it | `paint` from `theme.ts`; `themes.json` | every color token |

## Page frame

| Pattern | Use for | Import | Tokens |
|---|---|---|---|
| Page head | A page's h1, its summary value, actions at the right, tabs below | `PageHead` from `page-head.tsx` | `--space-4` `--space-6` `--space-7` |
| Section head | The h2 over a block of a Settings page (rule 56), a list's add control at the right, such as `Add Tracker` | `ListHead` from `page-head.tsx` | `--type-s` `--mono` `--control-s` |
| Settings group | A group of settings: h2 above, its `add` or Save bar at the right, rows in one panel, values beside the group's own widest key, two rows to a line where they fit (rule 61) | `SettingsGroup` from `page-head.tsx` | `--key-col` `--value-col` `--panel` `--raised` `--line-faint` `--radius` `--type-l` |
| Settings pane | What a Settings page's groups are drawn in | `SettingsPane` from `pages/Settings.tsx` | |
| Step buttons | A setup step's buttons ([rule 72](design-language.md#buttons-and-actions)): its own, Next and its mark at the left, Skip at the right end. A refusal anywhere in the step's `StepHold`, or a Connect with no answer yet, holds Next | `StepButtons`, `useStepNext` from `step-buttons.tsx`; `StepHold` from `form-hold.tsx` | `--page` `--success` |
| Setup steps | Setup's steps over each of its pages, with what each came to | `SetupSteps` from `setup-steps.tsx` | `--selected` `--selected-ink` `--line-strong` `--success` `--error` `--dim` `--faint` |
| Page not found | An address that names nothing, on every page | `NotFound` from `not-found.tsx` | `--red` `--beam` `--panel` `--raised` `--page` |
| Banner | What keeps Bowerbird from working, on every page | `Banner` from `banner.tsx`; `HardErrors` from `hard-errors.tsx` draws it in `App` | `--red-ground` `--red` `--red-dim` `--error` |
| Cover | The way into the Library after a switch to Active or at setup's end, and nowhere else: the words over a black window until the Library is drawn | `openLibraryBehind` from `blackout.tsx`; `App` draws `Blackout` | `--page` `--layer-blackout` `.type-h1` |

## Settings rows

| Pattern | Use for | Import | Tokens |
|---|---|---|---|
| Setting row | One config key, its control and its `?` | `FieldEditor`, `FieldKey` from `fields.tsx` | `--key-col` `--line-faint` `--mono` `--pending` |
| Rate limit rows | `rate_limit` of a Tracker or Adapter: plain rows, emptied to remove it | `RateLimitRows` from `rate-limit-rows.tsx` | as Setting row |
| Save and Cancel | A page or dialog that collects edits; `inHead` puts it on the first group's heading line (`Draft.bar`). With `off`, Save is disabled and its tooltip says why | `DraftProvider`, `SaveBar` from `fields.tsx`; `SaveCancel` from `save-cancel.tsx` | `--pending` |
| Save button | Every Save, Apply and add button of a form, such as `Add Tracker`: `Checking…` while a Preview is read, `Saving…` while its request runs, then a check for 2 seconds, or a cross once refused; `useSaving` holds its state, one for all bars of the same save | `SaveButton`, `useSaving` from `save-cancel.tsx` | `--success` `--error` |
| Secret field | Any password, key or token: empty or dots | `SecretBox` from `secret-box.tsx` | input tokens |
| Settings write | Every save of a setting, Config item or Secret; a refused one throws, and `atFields` or `refusedFields` say what to show at which field | `saveSettings` from `settings-save.ts` | |
| Browse | Beside every field that takes a folder on the server: opens its folders in columns and fills the field with the lit one, which its button names | `BrowseFolder` from `folder-pick.tsx`; `.folder-field` around the input and it, outside a Setting row | `Dialog` tokens, `--row` `--row-hover` `--row-height` `--line` `--selected` `--selected-ink` `--faint` |
| Tags box | Typing Tags anywhere: the known ones offered, Enter asks for the next | `TagsBox` from `tags-box.tsx` | input tokens |
| Tag editor | A Title's Tags where they change, on its page and in the Add dialog: a removed one struck, an added one marked, then the Add Tag box | `TagEditor` from `title-head.tsx` | `--pending`, `.tag` |
| Menu with samples | A menu whose choices each need a sample beside them, in groups; any other menu is a `<select>` | `SampleMenu` from `sample-menu.tsx` | input tokens, `--chevron` `--raised` `--row-hover` `--selected` `--selected-ink` `--dim` `--shadow-dialog` |
| Unit after input | A number with its unit after the box; the unit is a menu where the value has more than one (time, calls, size, bitrate) | `UnitInput` from `fields.tsx`; units from `units.ts` | `--mono` `--faint` `--type-s` `--chevron` |
| Add and Remove rows | A list value edited in its row | `ButtonSecondary` from `button.tsx`; `BinButton` with `remove` from `bin.tsx`, which asks | `--dim` `--error` `--raised` |
| Setting line | One setting of a Title's page, its buttons at the end of the line; `changed` marks an edit, `error` a refusal under it | `SettingLine` from `setting-line.tsx` | `--line-faint` `--pending` `--error` |
| Plain row | A read-only fact in a group that is no setting (Version, Install ID, MCP) | `PlainRow` from `fields.tsx` | `--key-col` |
| Error under a field | A refusal tied to one key; drawn, it turns off its form's Save (`FormHold`). `useRefusal` says when to draw one the page knows | `FieldError` from `fields.tsx`; `FormHold`, `useRefusal`, `SubmitButton` from `form-hold.tsx` | `--error` |
| Example under a field | What a typed value gives, such as a file's name from its format; a refusal takes its place | `example` of `Access` in `fields.tsx` | `--faint` |
| Required mark | A key that must be given | `RequiredMark` from `fields.tsx` | `--ink` |

## Choices and values

| Pattern | Use for | Import | Tokens |
|---|---|---|---|
| Checkbox | Every on/off value: a tick in a table row, a switch everywhere else | `Checkbox` from `checkbox.tsx`, its `type` `inside-table-row` or `switch` | `--red` `--white` `--faint` `--line-hover` `--line-bright` `--radius-s` `--radius-round` |
| Tick saved on click | A row's on/off that saves at once, outside a draft | `SavedCheckbox` from `saved-checkbox.tsx` | as `Checkbox` |
| Season ticks | Which seasons of a show are wanted, a row each | `SeasonTable` from `title-seasons.tsx` | as `Checkbox` |
| Size slider | A file's size against its Profile's Target and Allowed; read only | `SizeSlider` from `size-slider.tsx` | `--success` `--line` |
| Segmented tabs | One of a few views or filters; `radio` where one is always chosen | `Segmented`, `Segment` (`count`) from `segmented.tsx` | `--panel` `--line` `--radius` `--control-s` `--dim` `--row-alt` `--selected` `--selected-ink` |
| Range track | A Level's smallest, target and largest size, and the Band around the target, on one scale | `RangeTrack`, `RangeScale` from `range-track.tsx` | `--line`, `--line-bright`, `--faint`, `--ink` |

## Buttons

| Pattern | Use for | Import | Tokens |
|---|---|---|---|
| Primary button | The page's one main action, an add control over a list, such as `Add Tracker` | `ButtonPrimary` from `button.tsx`; in a form `SubmitButton` from `form-hold.tsx`, and for a save the Save button above | `--ink` `--selected-ink` `--white` `--black` |
| Secondary button | Any other action; with `ask`, a Check that spins while it runs, then leaves a check or a cross with its reason (`AskedMark`); with `off`, disabled in its place, its tooltip saying why | `ButtonSecondary` from `button.tsx` | `--raised` `--line` `--success` `--error` |
| Connect button | Every test of a thing at an address, with the values in view and saving nothing: Connect, then the film reel, a check, or a cross with the reason beside it. The row's other buttons are its children | `ConnectButton` from `connect-button.tsx` | `--raised` `--line` `--success` `--error` |
| Checked field's mark | What a field's check came to ([rule 76](design-language.md#words-hints-and-states)), after its button: the spinner, a check, an amber mark or a cross, each with its reason | `CheckedMark` from `button.tsx`; for a folder `FolderMark` from `folder-check.tsx` | `--beam` `--success` `--attention` `--error` |
| Link button | A quiet action that reads as a link | `ButtonLink` from `button.tsx` | `--dim` `--ink` |
| Copy button | Copies a text, then says so | `ButtonCopy` from `button.tsx` | as Primary button |
| Delete bin | Deletes a row, asked first; gray, red on hover | `BinButton` from `bin.tsx`; `text` says what else goes, `refused` why it cannot | `--dim` `--error` |
| Reset glyph | Puts a value back; the one wordless button | `ResetIconButton` from `icons.tsx` | `--dim` `--ink` |
| Connect answer | What one Connect over several things came to for one of them, in its own place: a spinner, then a check, or a cross with the reason | `ConnectAnswer` from `connect-button.tsx` | `--success` `--error` |
| Order arrows | A row's place in an order a person sets, and moving it | `MoveArrows` from `move-arrows.tsx` | `--dim` |
| Confirm | Asked by a button before a dangerous action ([below](#a-button-that-needs-confirmation)) | `confirm` on `ButtonSecondary`, `ButtonPrimary` or `ButtonLink`; `deleteOf` from `confirm.tsx` for a delete | `--red` `--error` `--white` |

### A button that needs confirmation

A button needs one when its action deletes, removes, cancels or destroys something, or when it can cost the person something they cannot take back, such as a sign-in at a Tracker. Dismiss, and closing with nothing changed, ask nothing. A big change shows a Preview instead ([rule 67](design-language.md#editing-and-saving)).

Mark the button with `confirm`. The dialog comes with it, and `onClick` runs only once it is confirmed:

```tsx
<ButtonSecondary
  confirm={{ title: "Cancel every waiting Task?", action: "Cancel all", cancel: KEEP_LABEL }}
  onClick={() => call("task_cancel", { all: true })}
>
  Cancel all
</ButtonSecondary>

<ButtonSecondary confirm={{ ...deleteOf(`Tracker ${name}`), text: TRACKER_SECRETS_GO }} onClick={remove}>
  Delete…
</ButtonSecondary>
```

- **`title` is the question, and names the thing:** "Delete Profile 4k-web?", never "Are you sure?".
- **`text` names what is lost,** in one line without a full stop. Leave it out when the title says it all. Where files are deleted from disk it says "permanently".
- **`action` repeats the title's verb:** `Delete`, `Remove and delete`, `Cancel all`. `doing` is what it reads while it runs.
- **`cancel` is Cancel,** unless the action itself cancels something: then it is `KEEP_LABEL`.
- **`harmless` is for an action that deletes nothing.** Its button is not red (rule 13).
- **`children` holds more than a text,** such as a list of files or a choice. `busy` holds the action while that is worked out, and leaving out `action` shows only the way out.

`onClick` returns its promise: the dialog stays until it ends and shows what refused it.

## Hints and states

| Pattern | Use for | Import | Tokens |
|---|---|---|---|
| Hint `?` | A tip or explanation, in one sentence ([first rule 3](design-language.md#the-first-rules)); text by id in `hints.ts` | `Help` from `help.tsx` | `--line-hover` `--radius-round` `--faint` `--type-xs` |
| Hint on a key | The `?` beside a settings key | `HelpMark` from `fields.tsx` | as `Help` |
| Hint on a column | The `?` beside a column head | `Th` (`tip`) from `columns.tsx` | as `Help` |
| Script source | An Adapter's or an Automation's Rhai, with line numbers, the edited mark and lines marked red | `SourceEditor` from `source-editor.tsx` | `--panel` `--pending` `--error` |
| Library Title search | A box that finds one Title of the Library and hands it over | `LibraryTitleSearch` from `library-title-search.tsx` | as Search |
| Error box | A refusal, its whole message as text; `children` for lines that are not one error | `ErrorBox` from `common.tsx` | `--red-ground` `--red` `--red-dim` `--radius` |
| State word | One capitalized state word | `StatePill`, `WantPill` from `common.tsx`; every state with its word and color in `states.ts` | `--type-s` `--ink` `--dim` `--error` |
| Loading | Where a fetched result will be | `Loading` from `common.tsx` | `--faint` |
| Spinner | Something running where no word fits: a turning film reel, the only spinner | `Spinner` from `common.tsx` | `--beam` |
| Empty list | "No <things>" and at most one action | `Empty`, `NoMatches` from `common.tsx` | `--panel` `--line-faint` `--radius` `--dim` |
| Time | A moment, ticking, full time on hover | `When` from `common.tsx` | none |

## Lists and tables

| Pattern | Use for | Import | Tokens |
|---|---|---|---|
| Table | Every table; a bare `<table>` gets the look, and fits when columns should size to their content. Every row is a `TableRow` from `table-row.tsx` with one `rowStyle` ([Row styles](design-language.md#row-styles)); a grid's is a `GridRow`. A row that opens or selects takes the click itself, by `opens` (rule 37); a card in a list, by `rowClick`. A row head is `th scope="row"`. A bad value is `.tone-bad`. `stack` stacks on narrow screens. The Organizer and Compare lists are grids in the same look | the Tables block in `style.css` | `--panel` `--line` `--raised` `--line-strong` `--row` `--row-alt` `--row-hover` `--selected` `--recommended` `--faint` `--bad` |
| Fixed-column table | A list of things; columns keep their widths | `ColumnTable`, `Columns` from `columns.tsx` | as Table |
| Connection columns | Name, Address, State; a Secret shows only under Advanced | `ColumnTable` with `CONNECTION_COLUMNS` from `columns.tsx`; `ConnectionRow` from `connection-row.tsx`, with its Connect, Edit and bin; `AddressCell` from `address-cell.tsx` | `--row` `--row-alt` |
| Media paths | The Media paths as a table in the order a Title is matched, with Add Media path, arrows, Edit and Remove; `page` for setup's step, `held` for a Library not saved yet | `MediaPaths` from `pages/SettingsBlocks.tsx` | table tokens, `.tag` |
| Profile Levels | A Profile's Levels as values under its select | `ProfileLevels` from `profile-levels.tsx` | as Table |
| Rule in words | What a form tests and does, in a table | `RuleIf`, `RuleThen` from `rule-words.tsx` | `--dim` `.tag` |
| Tracker answers | What a search came to at each Tracker, a row each: a check and its Releases, or a cross and the fixed reason, then what it was asked. `failedWords` (`words.ts`) where only a line fits | `TrackerAnswers` from `tracker-answers-table.tsx` | as Table; `--success` `--error` |
| Tracker line | Choose's Trackers on one line, each with a spinner while it is asked, then a check or a cross; the mark's tip has the words | `TrackerLine` from `tracker-line.tsx` | `--beam` `--success` `--error` |
| Release table | Releases to choose from: what is held as the first line, picked and recommended by look, and by `state`'s word where a row has one (`RELEASE_ROW_LABEL`); with scores, rows come sorted | `ReleaseTable` from `release-table.tsx` | as Table |
| Held against chosen | A decision's reason in its fixed words ("Higher score: 541 → 712") over its table, open: only the facts that differ, never the Tracker, a Diff column where a fact is a number; Diff and the lit row only where the Release would replace the file; a show's episodes averaged to one per season (`bySeason`, `comparison-season.ts`) | `Comparisons`, `FileCompared`, `HeldFacts` from `comparison.tsx` | as Table; `--dim` cells, the deciding row `--result` |
| Two copies | Two files for one film or episode, each with `Keep this` | `FileCopies` from `file-copies.tsx` | as Table; `--pending` on the kept one |
| Toolbar | Search box, sort, `Filters` | `FilterBar`, `Choice`, `TextFilter`, `FilterChips`, `usePagedList`, `MoreOnScroll` from `paged-list.tsx` | `--control-s` `--type-s` `--selected` |
| Open and close list | A list with a chevron that opens over the page, eight rows then scroll | `TaskBar` from `task-bar.tsx`; `Tasks` is every Task, a tab of Activity | `--chevron` `--row-height` `--line-strong` `--shadow-dialog` `--layer-popover` |
| What an action will do | Groups, the hardest to undo first, so a delete leads; each is a table head with its figures, opening to its lines as table rows; plain rows for totals; a line that will not be done says why | `ActionList` from `action-list.tsx` | as Table |
| Changed cell | A column of an edited row: what it held struck out, then what it holds ([rule 78](design-language.md#lists-and-tables)) | `Changed` from `changed.tsx`; `ruleChanges` from `rule-changes.ts` says which rows of an ordered list changed, and how | `--pending` |

## Titles and names

| Pattern | Use for | Import | Tokens |
|---|---|---|---|
| Card | A Title in the Library's or Wants' `.grid`; `want` adds the Want's state and its last and next try | `TitleCard` from `title-card.tsx` | `--radius` `--line-strong` `--stack-plate` `--stack-step` `--ink` `--dim` |
| Search result | A found Title to pick: poster, name, year, kind | `TitleResult` from `common.tsx` | `--dim` `--raised` |
| Match | The Titles a typed name finds, to pick a match; for a film, their length against the file's | `useMatchSearch`, `MatchList` from `match-list.tsx` | `--selected` `--dim` |
| Poster | A Title's cover | `Poster` from `common.tsx` | `--panel` `--radius` `--line-hover` |
| Kind | Film or show by shape | `KindTag`, `KindMark` from `common.tsx` | `--kind` `--dim` |
| Names | Never an id on a page | `TrackerName` from `tracker-names.tsx`; `ReleaseName`, `PathName` from `common.tsx` | `--mono` |
| Progress | How far anything is, in three styles (rule 41). `thin`, the default: the strip under the top menu, downloads, Library search, Matching. `film`: a card's episodes, Switch to Active while it checks, a dialog while it calculates (its answer goes through `leastWait` from `least-wait.ts`). `reel`: setup's Scan and Import steps, and the Import list while an import runs. `label` is the words beside it; a download with its words is `DownloadBar` from `common.tsx` | `Progress` from `progress.tsx` | `--film-frame` `--selected` `--beam` `--black` `--line-faint` `--faint` `--stack-plate` `--success` |

## Dialogs

| Pattern | Use for | Import | Tokens |
|---|---|---|---|
| Dialog | A form over the page; asks before dropping edits | `Dialog`, `DraftDialog` from `form.tsx` | `--panel` `--radius` `--line-strong` `--shadow-dialog` `--scrim` `--layer-dialog` |
| Agent Instructions | The text that tells an agent how to add or change an Adapter, selected, with Copy and Close | `AgentInstructions` from `agent-instructions.tsx` | as above |
| Confirm dialog | The confirm for a question no button can ask by itself: one read from the server first (Cancel of a download), or one a save, a link or a closing dialog asks | `ConfirmDialog` from `confirm.tsx` | Confirm tokens |
| Shell | Only to build a new kind of dialog | `Modal` from `modal.tsx` | as above |
| Preview | What a save would change, estimated, asked before it is saved. Only the Tuner's button opens it | `previewed` from `preview-dialog.tsx`; rows from `preview.ts` | `ActionList` tokens |
| Client switch | Asked before a save that chooses another download client, or gives it another address, while downloads are in progress in the one before | `useClientSwitch` from `client-switch.tsx` | Confirm tokens |
| Start searches switch | Whether a change of many Titles starts its searches and replacements; on when its dialog opens | `StartSearches` from `start-searches.tsx` | `Checkbox` tokens, `--dim` |
| Rule conditions | What a rule tests, edited: All conditions or Any condition, then a fact, a test and values each; `only` holds it to one fact | `Conditions`, `Part` from `rule-fields.tsx` | `.rule-condition` |
| Values from a fixed list | Several picked from a fixed list, such as the triggers of When: a tag each, and a menu that adds one | `WordChips` from `rule-fields.tsx` | `.tag` |
| Automation actions | What an Automation does, edited, a row each with its own fields beside its menu | `RuleChanges` from `rule-fields.tsx`, `WebhookFields` from `pages/AutomationWebhook.tsx` | `.tag` |
| Why these Tags | What gave or removed each of a Title's Tags | `WhyTags` from `title-tags-why.tsx` | `Dialog` tokens |
| List Preview | How many Titles a List would ask for, and why the rest are left | `useListPreview`, `ListPreviewDialog` from `list-preview.tsx` | `Dialog` tokens, `ActionList` tokens |
| Title Preview | What a Title page's save will do, and nothing it will not; red Save and delete when files go | `TitlePreviewDialog` from `title-preview.tsx` | `Dialog` tokens, `--error` |
