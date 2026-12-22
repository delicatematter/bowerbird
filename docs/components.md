# Components

Read this before building a page. Build from these; draw nothing by hand that one of them draws. `pnpm library` in ui/ opens the component library (`ui/library.html`, `ui/src/library/`): each part drawn from fixed sample data. Its Settings views are the pages' own components on the samples in `library/answers.ts`. It is a dev page, left out of the build. A new shared part goes there too. Rules are in [design-language.md](design-language.md); token values in its Tokens table.

Paths are under `ui/src/`.

## Text

| Pattern | Use for | Import | Tokens |
|---|---|---|---|
| Small control | A button or field inside a row, card or tag editor | `.control-small` (the rule lists the places that take it) | `--control-s` `--type-s` |
| Type style | Face, size and tracking of any text ([Styles](design-language.md#styles)) | `.type-display` `.type-h1` `.type-title` `.type-h2` `.type-name` `.type-body` `.type-control` `.type-small` `.type-tiny` `.type-code` `.type-entry` | `--type-*` `--display` `--text` `--mono` |
| Tone | Color of any text | `.tone-primary` `.tone-info` `.tone-accent` `.tone-attention` `.tone-error` `.tone-success` `.tone-result` `.tone-pending` `.tone-bad` | the text tokens |
| Theme | The colors of every page, from `appearance.theme`; the component library switches it | `paint` from `theme.ts`; `themes.json` | every color token |

## Page frame

| Pattern | Use for | Import | Tokens |
|---|---|---|---|
| Page head | A page's h1, its summary value, actions at the right, tabs below | `PageHead` from `page-head.tsx` | `--space-4` `--space-6` `--space-7` |
| Section head | The h2 over every block of a Settings page (rule 56), a list's `Add` at the right | `ListHead` from `page-head.tsx` | `--type-s` `--mono` `--control-s` |
| Settings group | A group of settings: h2 above, its `add` or Save bar at the right, rows in one panel, values beside the group's own widest key, two rows to a line where they fit (rule 61) | `SettingsGroup` from `page-head.tsx` | `--key-col` `--value-col` `--panel` `--raised` `--line-faint` `--radius` `--type-l` |
| Settings pane | What a Settings page's groups are drawn in | `SettingsPane` from `pages/Settings.tsx` | |
| Banner | What keeps Bowerbird from working, on every page | `Banner` from `banner.tsx`; `HardErrors` from `hard-errors.tsx` draws it in `App` | `--red-ground` `--red` `--red-dim` `--error` |
| Toast | The word after an action is done | `say`, `sayDone`, `sayTaken` from `notice.tsx` | `--sunken` `--ink` `--radius` `--type-m` |

## Settings rows

| Pattern | Use for | Import | Tokens |
|---|---|---|---|
| Setting row | One config key, its control and its `?` | `FieldEditor`, `FieldKey` from `fields.tsx` | `--key-col` `--line-faint` `--mono` `--pending` |
| Rate limit rows | `rate_limit` of a Tracker or Adapter: plain rows, emptied to remove it | `RateLimitRows` from `rate-limit-rows.tsx` | as Setting row |
| Save and Cancel | A page or dialog that collects edits; `inHead` puts it on the first group's heading line (`Draft.bar`) | `DraftProvider`, `SaveBar` from `fields.tsx`; `SaveCancel` from `save-cancel.tsx` | `--pending` |
| Save button | Every Save, Apply and Add of a form: `Checking…` while a Preview is read, `Saving…` while its request runs, then a check for 2 seconds, or a cross once refused; `useSaving` holds its state, one for all bars of the same save | `SaveButton`, `useSaving` from `save-cancel.tsx` | `--success` `--error` |
| Secret field | Any password, key or token: empty or dots | `SecretBox` from `secret-box.tsx` | input tokens |
| Settings write | Every save of a setting, Config item or Secret; a refused one throws, and `atFields` or `refusedFields` say what to show at which field | `saveSettings` from `settings-save.ts` | |
| Tags box | Typing Tags anywhere: the known ones offered, Enter asks for the next | `TagsBox` from `tags-box.tsx` | input tokens |
| Unit after input | A number with its unit after the box; the unit is a menu where the value has more than one (time, calls, size, bitrate) | `UnitInput` from `fields.tsx`; units from `units.ts` | `--mono` `--faint` `--type-s` `--chevron` |
| Add and Remove rows | A list value edited in its row | `ButtonSecondary` from `button.tsx`; `BinButton` with `remove` from `bin.tsx`, which asks | `--dim` `--error` `--raised` |
| Setting line | One setting of a Title's page, its buttons at the end of the line; `changed` marks an edit, `error` a refusal under it | `SettingLine` from `setting-line.tsx` | `--line-faint` `--pending` `--error` |
| Plain row | A read-only fact in a group that is no setting (Version, Install ID, MCP) | `PlainRow` from `fields.tsx` | `--key-col` |
| Error under a field | A refusal tied to one key; drawn, it turns off its form's Save (`FormHold`). `useRefusal` says when to draw one the page knows | `FieldError` from `fields.tsx`; `FormHold`, `useRefusal`, `SubmitButton` from `form-hold.tsx` | `--error` |
| Required mark | A key that must be given | `RequiredMark` from `fields.tsx` | `--ink` |

## Controls

| Pattern | Use for | Import | Tokens |
|---|---|---|---|
| Checkbox | Every on/off value: a tick in a table row, a switch everywhere else | `Checkbox` from `checkbox.tsx`, its `type` `inside-table-row` or `switch` | `--red` `--white` `--faint` `--line-hover` `--line-bright` `--radius-s` `--radius-round` |
| Tick saved on click | A row's on/off that saves at once, outside a draft | `SavedCheckbox` from `saved-checkbox.tsx` | as `Checkbox` |
| Season ticks | Which seasons of a show are wanted, a row each | `SeasonTable` from `title-seasons.tsx` | as `Checkbox` |
| Size slider | A file's size against its Profile's Target and Allowed; read only | `SizeSlider` from `size-slider.tsx` | `--success` `--line` |
| Segmented tabs | One of a few views or filters; `radio` where one is always chosen | `Segmented`, `Segment` (`count`) from `segmented.tsx` | `--panel` `--line` `--radius` `--control-s` `--dim` `--row-alt` `--selected` `--selected-ink` |
| Primary button | The one main action of a place | `button.primary` | `--white` `--black` `--raised` `--line-strong` |
| Link button | A quiet action that reads as a link | `button.link` | `--faint` `--dim` `--raised` |
| Primary button | The page's one main action, an Add over a list | `ButtonPrimary` from `button.tsx` | `--ink` `--selected-ink` |
| Secondary button | Any other action; with `ask`, a Test or Check that spins while it runs, then leaves a check or a cross with its reason (`AskedMark`) | `ButtonSecondary` from `button.tsx` | `--raised` `--line` `--success` `--error` |
| Danger and link buttons | The one red delete; a quiet word | `ButtonDanger`, `ButtonLink` from `button.tsx` | `--red` `--dim` |
| Copy button | Copies a text, then says so | `ButtonCopy` from `button.tsx` | as above |
| Delete bin | Asks in the delete dialog, then deletes a row; gray, red on hover | `BinButton` from `bin.tsx` | `--dim` `--error` |
| Reset glyph | Puts a value back; the one wordless button | `ResetIconButton` from `icons.tsx` | `--dim` `--ink` |
| Editable title | A title that opens into a field where it stands, with Save | `EditableTitle` from `editable-title.tsx` | `--ink`, `--raised` |
| Order arrows | A row's place in an order a person sets, and moving it | `MoveArrows` from `move-arrows.tsx` | `--dim` |
| Range track | A Level's smallest, target and largest size, and the Band around the target, on one scale | `RangeTrack`, `RangeScale` from `range-track.tsx` | `--line`, `--line-bright`, `--faint`, `--ink` |
| Delete dialog | Names the thing ("Delete Profile 4k-web?"), then Delete and Cancel; every delete that is not a bin opens it from its own button | `AskDelete` from `delete.tsx` | `--red` `--error` `--white` |
| Destroy | Asks in place before a step that is not a delete, or whose plan needs the page; the red button | `useConfirm`, `Confirm` from `confirm.tsx` | `--red` `--error` `--white` |

## Hints and states

| Pattern | Use for | Import | Tokens |
|---|---|---|---|
| Hint `?` | One sentence where there is no room; text by id in `hints.ts` | `Help` from `help.tsx` | `--line-hover` `--radius-round` `--faint` `--type-xs` |
| Hint on a key | The `?` beside a settings key | `HelpMark` from `fields.tsx` | as `Help` |
| Hint on a column | A column head's word on hover | `Th` (`tip`) from `columns.tsx` | as `Help` |
| Error box | A refusal, its whole message as text; `children` for lines that are not one error | `ErrorBox` from `common.tsx` | `--red-ground` `--red` `--red-dim` `--radius` |
| State word | One capitalized state word | `StatePill`, `WantPill` from `common.tsx`; every state with its word and color in `states.ts` | `--type-s` `--ink` `--dim` `--error` |
| Loading | Where a fetched result will be | `Loading` from `common.tsx` | `--faint` |
| Spinner | Something running where no word fits | `Spinner` from `common.tsx` | `--line` `--beam` |
| Empty list | "No <things>" and at most one action | `Empty`, `NoMatches` from `common.tsx` | `--panel` `--line-faint` `--radius` `--dim` |
| Time | A moment, ticking, full time on hover | `When` from `common.tsx` | none |

## Lists and tables

| Pattern | Use for | Import | Tokens |
|---|---|---|---|
| Table | Every table; a bare `<table>` gets the look. Every row is a `TableRow` from `table-row.tsx` with one `rowStyle` (design-language.md, Row styles); a grid's is a `GridRow`. A row head is `th scope="row"`. A bad value is `.tone-bad`. `stack` stacks on narrow screens. The Organizer and Compare lists are grids in the same look | the Tables block in `style.css` | `--panel` `--line` `--raised` `--line-strong` `--row` `--row-alt` `--row-hover` `--selected` `--recommended` `--faint` `--bad` |
| Fixed-column table | A list of things; columns keep their widths | `ColumnTable`, `Columns` from `columns.tsx` | as Table |
| Connection columns | Name, Address, State; a Secret shows only under Advanced | `ColumnTable` with `CONNECTION_COLUMNS` from `columns.tsx`; `AddressCell` from `address-cell.tsx` | `--row` `--row-alt` |
| Profile Levels | A Profile's Levels as values under its select | `ProfileLevels` from `profile-levels.tsx` | as Table |
| Release table | Releases to choose from; held and taken by look, and by `state`'s word where a row has one (`RELEASE_ROW_LABEL`); with scores, rows come sorted | `ReleaseTable` from `release-table.tsx` | as Table |
| Held against chosen | A decision's reason line (`score_up · 541 → 712`) over its table, open: only the facts that differ, never the Tracker, a Difference column where a fact is a number; a show's episodes averaged to one per season (`bySeason`, `comparison-season.ts`) | `Comparisons`, `FileCompared`, `HeldFacts` from `comparison.tsx` | as Table; `--dim` cells, the deciding row `--result` |
| Two copies | Two files for one film or episode, each with `Keep this` | `FileCopies` from `file-copies.tsx` | as Table; `--pending` on the kept one |
| Toolbar | Search box, sort, `Filters` | `FilterBar`, `Choice`, `TextFilter`, `FilterChips`, `usePagedList`, `MoreOnScroll` from `paged-list.tsx` | `--control-s` `--type-s` `--selected` |
| Open and close list | A list with a chevron that opens over the page, eight rows then scroll | `TaskBar` from `task-bar.tsx` | `--chevron` `--row-height` `--line-strong` `--shadow-dialog` `--layer-popover` |
| What an action will do | Groups, each with its figures, opening to its lines; plain rows for totals | `ActionList` from `action-list.tsx` | `--line-strong` `--line-faint` `--row` `--row-alt` |

## Titles and names

| Pattern | Use for | Import | Tokens |
|---|---|---|---|
| Card | A Title in the Library grid | `TitleCard` from `title-card.tsx` | `--radius` `--line-strong` `--stack-plate` `--stack-step` `--ink` `--dim` |
| Search result | A found Title to pick: poster, name, year, kind | `TitleResult` from `common.tsx` | `--dim` `--raised` |
| Poster | A Title's cover | `Poster` from `common.tsx` | `--panel` `--radius` `--line-hover` |
| Kind | Film or show by shape | `KindTag`, `KindMark` from `common.tsx` | `--kind` `--dim` |
| Names | Never an id on a page | `TrackerName` from `tracker-names.tsx`; `ReleaseName`, `PathName` from `common.tsx` | `--mono` |
| Progress | Frames held and fetching | `Frames`, `Bar`, `DownloadBar` from `common.tsx` | `--film-frame` `--selected` `--beam` `--line-faint` |

## Dialogs

| Pattern | Use for | Import | Tokens |
|---|---|---|---|
| Dialog | A form over the page; asks before dropping edits | `Dialog`, `DraftDialog` from `form.tsx` | `--panel` `--radius` `--line-strong` `--shadow-dialog` `--scrim` `--layer-dialog` |
| Agent Instructions | The text that tells an agent how to add or change an Adapter, selected, with Copy and Close | `AgentInstructions` from `agent-instructions.tsx` | as above |
| Shell | Only to build a new kind of dialog | `Modal` from `modal.tsx` | as above |
| Preview | What a save would change, estimated, asked before it is saved; it reads Calculating… until the numbers are known. Only the Tuner's button opens it | `previewed` from `preview-dialog.tsx`; rows from `preview.ts` | `ActionList` tokens |
| Title Preview | What a Title page's save will do, and nothing it will not; red Save and delete when files go | `TitlePreviewDialog` from `title-preview.tsx` | `Dialog` tokens, `--error` |
| Go Active | Shadow's plan before the switch to Active | `GoActive`, `GoActiveDialog` from `go-active.tsx` | `Dialog` tokens, `ActionList` tokens |

## Duplicates to fold

None left. `pages/Trackers.tsx` and `pages/Account.tsx` draw bare tables: their columns size to their content, and `ColumnTable` would fix them.
