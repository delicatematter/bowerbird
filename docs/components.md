# Components

This is the list of shared parts of the web UI, by what they are for. Read it before you build or change a page, and build from these. Without it the same button or table gets drawn twice, and the two drift apart.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="diagrams/components-dark.svg">
  <img src="diagrams/components-light.svg" alt="How to pick a component. First ask what the thing does: hold a setting, act, list things, or tell something. Then a smaller question picks the part, such as BinButton for a delete in a row. When none fits, build a shared part and list it here. A listed part drawn by hand fails pnpm check.">
</picture>

Ask what the thing does, go to that section, and take the row whose "Use for" fits. Draw nothing by hand that a listed part draws. `design-check` catches the common cases, such as a button, a bin, a tick or a table row; a reviewer looks for the rest. How each part must look and behave is in [design-language.md](design-language.md), and the tokens are in its [Tokens](design-language.md#tokens) table.

When no part fits, build a shared one. Add its line here, and add it to the component library, which `pnpm library` in `ui/` opens (`ui/library.html`, `ui/src/library/`). The library draws each part from fixed sample data; its Settings views are the pages' own components on the samples in `library/answers.ts`. It is a dev page, left out of the build.

Paths are under `ui/src/`.

## Text

Text takes a type style and a tone from [Styles](design-language.md#styles). Its words are in sentence case ([rule 81](design-language.md#words-hints-and-states)).

| Pattern | Use for | Import |
|---|---|---|
| Small control | A button or field inside a row, card or tag editor | `.control-small`; its rule in `style.css` lists the places that take it by themselves |
| Theme | The colors of every page, from `appearance.theme`; the component library switches it | `paint` from `theme.ts`; `themes.json` |

## Page frame

| Pattern | Use for | Import |
|---|---|---|
| Page head | A page's h1, its summary value, actions at the right, tabs below | `PageHead` from `page-head.tsx` |
| Section head | The h2 over a block of a Settings page (rule 56), a list's add control at the right, such as `Add tracker` | `ListHead` from `page-head.tsx` |
| Settings group | A group of settings: h2 above, its `add` or Save bar at the right, rows in one panel, values beside the group's own widest key, two rows to a line where they fit (rule 61) | `SettingsGroup` from `page-head.tsx` |
| Settings pane | What a Settings page's groups are drawn in | `SettingsPane` from `pages/Settings.tsx` |
| Step buttons | A setup step's buttons ([rule 72](design-language.md#buttons-and-actions)); a refusal or an open Connect in its `StepHold` holds Next | `StepButtons`, `useStepNext` from `step-buttons.tsx`; `StepHold` from `form-hold.tsx` |
| Setup steps | Setup's steps over each of its pages, with what each came to | `SetupSteps` from `setup-steps.tsx` |
| Page not found | An address that names nothing, on every page | `NotFound` from `not-found.tsx` |
| Banner | What keeps Bowerbird from working, on every page | `Banner` from `banner.tsx`; `HardErrors` from `hard-errors.tsx` draws it in `App` |
| Cover | The way into the library after a switch to active or at setup's end, and nowhere else: the words over a black window until the library is drawn | `openLibraryBehind` from `blackout.tsx`; `App` draws `Blackout` |

## Settings rows

| Pattern | Use for | Import |
|---|---|---|
| Setting row | One config key, its control and its `?` | `FieldEditor`, `FieldKey` from `fields.tsx` |
| Rate limit rows | `rate_limit` of a tracker or adapter: plain rows, emptied to remove it | `RateLimitRows` from `rate-limit-rows.tsx` |
| Save and Cancel | A page or dialog that collects edits; `inHead` puts it on the first group's heading line (`Draft.bar`). With `off`, Save is disabled and its tooltip says why | `DraftProvider`, `SaveBar` from `fields.tsx`; `SaveCancel` from `save-cancel.tsx` |
| Save button | Every Save, Apply and add button of a form, such as `Add tracker` (rule 57); `useSaving` holds its state, one for all bars of the same save | `SaveButton`, `useSaving` from `save-cancel.tsx` |
| Secret field | Any password, key or token: empty or dots | `SecretBox` from `secret-box.tsx` |
| Settings write | Every save of a setting, config item or secret; a refused one throws, and `atFields` or `refusedFields` say what to show at which field | `saveSettings` from `settings-save.ts` |
| Browse | Beside every field that takes a folder on the server, or with `file`, what the file is, a file: opens its folders in columns and fills the field with the lit one, which its button names | `BrowseFolder` from `folder-pick.tsx`; `.folder-field` around the input and it, outside a setting row |
| Tags box | Typing tags anywhere: the known ones offered, Enter asks for the next | `TagsBox` from `tags-box.tsx` |
| Tag editor | A title's tags where they change, on its page and in the Add dialog: a removed one struck, an added one marked, then the Add tag box | `TagEditor` from `title-head.tsx` |
| Add tag of an automation | A tag typed, or picked from one list of the known tags and the facts; a fact reads "its genre" wherever it stands | `TagMenu` from `tag-menu.tsx`; `TagFact` from `rule-words.tsx` |
| Menu with samples | A menu whose choices each need a sample beside them, in groups; any other menu is a `<select>` | `SampleMenu` from `sample-menu.tsx`; its open list, for a box of another kind, `SampleList` |
| Unit after input | A number with its unit after the box; the unit is a menu where the value has more than one (time, calls, size, bitrate) | `UnitInput` from `fields.tsx`; units from `units.ts` |
| Add and Remove rows | A list value edited in its row | `ButtonSecondary` from `button.tsx`; `BinButton` with `remove` from `bin.tsx`, which asks |
| Setting line | One setting of a title's page, its buttons at the end of the line; `changed` marks an edit, `error` a refusal under it | `SettingLine` from `setting-line.tsx` |
| Plain row | A read-only fact in a group that is no setting (Version, Install ID, MCP) | `PlainRow` from `fields.tsx` |
| Error under a field | A refusal tied to one key; drawn, it turns off its form's Save (`FormHold`). `useRefusal` says when to draw one the page knows | `FieldError` from `fields.tsx`; `FormHold`, `useRefusal`, `SubmitButton` from `form-hold.tsx` |
| Example under a field | What a typed value gives, such as a file's name from its format; a refusal takes its place | `example` of `Access` in `fields.tsx` |
| Required mark | A key that must be given | `RequiredMark` from `fields.tsx` |

## Choices and values

| Pattern | Use for | Import |
|---|---|---|
| Checkbox | Every on/off value: a tick in a table row, a switch everywhere else | `Checkbox` from `checkbox.tsx`, its `type` `inside-table-row` or `switch` |
| Tick saved on click | A row's on/off that saves at once, outside a draft | `SavedCheckbox` from `saved-checkbox.tsx` |
| Scope ticks | What a token may do, a row each with its line; `locked` says why it can get no more. `ScopeNeeded` under the button when none is ticked | `ScopeTicks` from `scope-ticks.tsx` |
| Season ticks | Which seasons of a show are wanted, a row each | `SeasonTable` from `title-seasons.tsx` |
| Size slider | A file's size against its profile's Target and Allowed; read only | `SizeSlider` from `size-slider.tsx` |
| Segmented tabs | One of a few views or filters; `radio` where one is always chosen | `Segmented`, `Segment` (`count`) from `segmented.tsx` |
| Range track | A level's smallest, target and largest size, and the tolerance around the target, on one scale | `RangeTrack`, `RangeScale` from `range-track.tsx` |

## Buttons

| Pattern | Use for | Import |
|---|---|---|
| Primary button | The page's one main action, an add control over a list, such as `Add tracker` | `ButtonPrimary` from `button.tsx`; in a form `SubmitButton` from `form-hold.tsx`, and for a save the Save button above |
| Secondary button | Any other action; with `ask`, a Check that spins while it runs, then leaves a check or a cross with its reason (`AskedMark`); with `off`, disabled in its place, its tooltip saying why | `ButtonSecondary` from `button.tsx` |
| Connect button | Every test of a thing at an address, with the values in view and saving nothing: Connect, then the film reel, a check, or a cross with the reason beside it. The row's other buttons are its children, such as an Add tracker that waits for it | `ConnectButton` from `connect-button.tsx` |
| Checked field's mark | What a field's check came to ([rule 76](design-language.md#words-hints-and-states)) | `CheckedMark` from `button.tsx`; for a folder `FolderMark` from `folder-check.tsx` |
| Link button | A quiet action that reads as a link | `ButtonLink` from `button.tsx` |
| Copy button | Copies a text, then says so | `ButtonCopy` from `button.tsx` |
| Delete bin | Deletes a row, asked first; gray, red on hover | `BinButton` from `bin.tsx`; `text` says what else goes, `refused` why it cannot, `off` the same as its tooltip, drawn faded |
| Reset glyph | Puts a value back; the one wordless button | `ResetIconButton` from `icons.tsx` |
| Connect answer | What one Connect over several things came to for one of them, in its own place: a spinner, then a check, or a cross with the reason | `ConnectAnswer` from `connect-button.tsx` |
| Order arrows | A row's place in an order a person sets, and moving it | `MoveArrows` from `move-arrows.tsx` |
| Confirm | Asked by a button before a dangerous action ([below](#a-button-that-needs-confirmation)) | `confirm` on `ButtonSecondary`, `ButtonPrimary` or `ButtonLink`; `deleteOf` from `confirm.tsx` for a delete |

### A button that needs confirmation

A button needs one when its action deletes, removes, cancels or destroys something, or when it can cost the person something they cannot take back, such as a sign-in at a tracker. A big change shows a Preview instead ([rule 67](design-language.md#editing-and-saving)).

Mark the button with `confirm`. The dialog comes with it, and `onClick` runs only once it is confirmed:

```tsx
<ButtonSecondary
  confirm={{ title: "Cancel every waiting task?", action: "Cancel all", cancel: KEEP_LABEL }}
  onClick={() => call("task_cancel", { all: true })}
>
  Cancel all
</ButtonSecondary>

<ButtonSecondary confirm={{ ...deleteOf(`Tracker ${name}`), text: TRACKER_SECRETS_GO }} onClick={remove}>
  Delete…
</ButtonSecondary>
```

- **`title` is the question, and names the thing:** "Delete profile 1080p-compressed?", never "Are you sure?".
- **`text` names what is lost,** in one line without a full stop. Leave it out when the title says it all. Where files are deleted from disk it says "permanently".
- **`action` repeats the title's verb:** `Delete`, `Remove and delete`, `Cancel all`. `doing` is what it reads while it runs.
- **`cancel` is Cancel,** unless the action itself cancels something: then it is `KEEP_LABEL`.
- **`harmless` is for an action that deletes nothing.** Its button is not red (rule 13).
- **`children` holds more than a text,** such as a list of files or a choice. `busy` holds the action while that is worked out, and leaving out `action` shows only the way out.

`onClick` returns its promise: the dialog stays until it ends and shows what refused it.

## Hints and states

| Pattern | Use for | Import |
|---|---|---|
| Hint `?` | A tip or explanation, in one sentence ([D2](design-principles.md#d2-only-what-helps-you-act)); text by id in `hints.ts` | `Help` from `help.tsx` |
| Hint on a key | The `?` beside a settings key | `HelpMark` from `fields.tsx` |
| Hint on a column | The `?` beside a column head | `Th` (`tip`) from `columns.tsx` |
| Why | An error or a reason under the state it belongs to, whole | `Why` from `common.tsx`; `whyWords` for the words alone |
| Script source | An adapter's or an automation's Rhai, with line numbers, the edited mark and lines marked red | `SourceEditor` from `source-editor.tsx` |
| Library title search | A box that finds one title of the library and hands it over | `LibraryTitleSearch` from `library-title-search.tsx` |
| Error box | A refusal, its whole message as text, or a failed read with its Retry; `children` for lines that are not one error | `ErrorBox` from `common.tsx` |
| State word | One capitalized state word | `StatePill`, `WantPill` from `common.tsx`; every state with its word and color in `states.ts` |
| Loading | Where a fetched result will be | `Loading` from `common.tsx` |
| Spinner | Something running where no word fits: a turning film reel, the only spinner | `Spinner` from `common.tsx` |
| Empty list | "No <things>" and at most one action | `Empty`, `NoMatches` from `common.tsx` |
| Time | A moment, ticking, full time on hover | `When` from `common.tsx` |

## Lists and tables

| Pattern | Use for | Import |
|---|---|---|
| Table | Every table; a bare `<table>` gets the look, and fits when columns should size to their content. Every row is a `TableRow` from `table-row.tsx` with one `rowStyle` ([Row styles](design-language.md#row-styles)); a grid's is a `GridRow`. A row that opens or selects takes the click itself, by `opens` (rule 37); a card in a list, by `rowClick`. A row head is `th scope="row"`. A bad value is `.tone-bad`. `stack` stacks on narrow screens. The organizer and Compare lists are grids in the same look | the Tables block in `style.css` |
| Fixed-column table | A list of things; columns keep their widths | `ColumnTable`, `Columns` from `columns.tsx` |
| Connection columns | Name, Address, State; a secret shows only under Advanced | `ColumnTable` with `CONNECTION_COLUMNS` from `columns.tsx`; `ConnectionRow` from `connection-row.tsx`, with its Connect, Edit and bin; `AddressCell` from `address-cell.tsx` |
| Media paths | The media paths as a table in the order a title is matched, with Add media path, arrows, Edit and Remove; `page` for setup's step, `held` for a library not saved yet | `MediaPaths` from `pages/SettingsBlocks.tsx` |
| Profile levels | A profile's levels as values under its select | `ProfileLevels` from `profile-levels.tsx` |
| Rule in words | What a form tests and does, in a table | `RuleIf`, `RuleThen` from `rule-words.tsx` |
| Tracker answers | What a search came to at each tracker, a row each: a check and its releases, or a cross and the fixed reason, then what it was asked. `failedWords` (`words.ts`) where only a line fits | `TrackerAnswers` from `tracker-answers-table.tsx` |
| Tracker line | Choose's trackers on one line, each with a spinner while it is asked, then a check or a cross; the mark's tip has the words | `TrackerLine` from `tracker-line.tsx` |
| Release table | Releases to choose from: what is held as the first line, picked and recommended by look, and by `state`'s word where a row has one (`RELEASE_ROW_LABEL`); with scores, rows come sorted | `ReleaseTable` from `release-table.tsx` |
| Held against chosen | A decision's reason in its fixed words ("Higher score: 541 → 712") over its table, open: only the facts that differ, never the tracker, a Diff column where a fact is a number; Diff and the lit row only where the release would replace the file; a show's episodes averaged to one per season, named "S09 average" (`bySeason`, `comparison-season.ts`) | `Comparisons`, `FileCompared` from `comparison.tsx` |
| Two copies | Two files for one film or episode, each with `Keep this` | `FileCopies` from `file-copies.tsx` |
| Toolbar | Search box, sort, `Filters` | `FilterBar`, `Choice`, `TextFilter`, `FilterChips`, `usePagedList`, `MoreOnScroll` from `paged-list.tsx` |
| List menu | Two long lists on one page: a menu under the tabs shows one at a time, and the address holds which | `useListMenu` from `paged-list.tsx`, in a `FilterBar` |
| Open and close list | A list with a chevron that opens over the page, eight rows then scroll | `TaskBar` from `task-bar.tsx`; `Tasks` is every task, a tab of Activity |
| What an action will do | Groups, the hardest to undo first, so a delete leads; each is a table head with its figures, opening to its lines as table rows; plain rows for totals; a line that will not be done says why | `ActionList` from `action-list.tsx` |
| Diff | What a save or an update did to each field: its name, then the lines gone and come; two places apart have "…" between them, and a long one opens | `Diff` from `diff-view.tsx`; its lines from `fieldDiff` and `valuesDiff` in `diff.ts` |
| Changed cell | A column of an edited row: what it held struck out, then what it holds ([rule 78](design-language.md#lists-and-tables)) | `Changed` from `changed.tsx`; `ruleChanges` from `rule-changes.ts` says which rows of an ordered list changed, and how |

## Titles and names

| Pattern | Use for | Import |
|---|---|---|
| Card | A title in the Library's or Wants' `.grid`; `want` adds the want's state and its last and next try | `TitleCard` from `title-card.tsx` |
| Search result | A found title to pick: poster, name, year, kind | `TitleResult` from `common.tsx` |
| Match | The titles a typed name finds, to pick a match; for a film, their length against the file's | `useMatchSearch`, `MatchList` from `match-list.tsx` |
| Poster | A title's cover | `Poster` from `common.tsx` |
| Kind | Film or show by shape | `KindTag`, `KindMark` from `common.tsx` |
| Names | Never an id on a page | `TrackerName` from `tracker-names.tsx`; `ReleaseName`, `PathName` from `common.tsx` |
| Progress | How far anything is, in the style [rule 41](design-language.md#words-hints-and-states) names for its place; a dialog's answer goes through `leastWait` (`least-wait.ts`). `label` is the words beside it; a download with its words is `DownloadBar` from `common.tsx` | `Progress` from `progress.tsx` |

## Dialogs

| Pattern | Use for | Import |
|---|---|---|
| Dialog | A form over the page; asks before dropping edits | `Dialog`, `DraftDialog` from `form.tsx` |
| Set up with Tailscale | The steps that give Bowerbird a certificate from Tailscale, each command with Copy, filled in for this install | `TailscaleSetup` from `tailscale-dialog.tsx` |
| Agent instructions | The text that tells an agent how to add or change an adapter, selected, with Copy and Close | `AgentInstructions` from `agent-instructions.tsx` |
| Confirm dialog | The confirm for a question no button can ask by itself: one read from the server first (Cancel of a download), or one a save, a link or a closing dialog asks | `ConfirmDialog` from `confirm.tsx` |
| Unauthorized | A call Bowerbird refused for a missing scope, on any page. It opens by itself; a page adds nothing | `Unauthorized` from `unauthorized.tsx`, once in `main.tsx` |
| Signed out at the proxy | The card in place of any page once the proxy's sign-in ended. It shows by itself; a page adds nothing | `ProxySignedOut` from `proxy-signed-out.tsx`, once in `main.tsx` |
| Shell | Only to build a new kind of dialog | `Modal` from `modal.tsx` |
| Preview | What a save would change, estimated, asked before it is saved. Only the tuner's button opens it | `previewed` from `preview-dialog.tsx`; rows from `preview.ts` |
| Client switch | Asked before a save that chooses another download client, or gives it another address, while downloads are in progress in the one before | `useClientSwitch` from `client-switch.tsx` |
| Start searches switch | Whether a change of many titles starts its searches and replacements; on when its dialog opens | `StartSearches` from `start-searches.tsx` |
| Rule conditions | What a rule tests, edited: All conditions or Any condition, then a fact, a test and values each; `only` holds it to one fact | `Conditions`, `Part` from `rule-fields.tsx` |
| Values from a fixed list | Several picked from a fixed list, such as the triggers of When: a tag each, and a menu that adds one | `WordChips` from `rule-fields.tsx` |
| Automation actions | What an automation does, edited, a row each with its own fields beside its menu | `RuleChanges` from `rule-fields.tsx`, `WebhookFields` from `pages/AutomationWebhook.tsx` |
| Why these tags | What gave or removed each of a title's tags | `WhyTags` from `title-tags-why.tsx` |
| List preview | How many titles a list would ask for, and why the rest are left | `useListPreview`, `ListPreviewDialog` from `list-preview.tsx` |
| Delete seasons | Asked before a title page's save that deletes files: the seasons, their folders and the size, with a red Save and delete | `DeleteSeasonsDialog` from `title-dialogs.tsx` |
