// Settings > Tuner: the ranking numbers, the Trackers' numbers and the Profiles on top, as the other
// Settings pages lay out their settings; Fitting below ranks real Titles' Releases under them. Every edit re-ranks
// through `release_rank`; nothing is written before Apply.
import { Fragment, useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { ApiError, call } from "../api";
import { ErrorBox, ErrorWords, ItemTrouble, Loading, Spinner, announceChange, readBack, refusalWords, toOperationError, useChoices, useLoad, withCode } from "../common";
import { same } from "../draft";
import { FormHold, SubmitButton, useFormHold, useRefusal } from "../form-hold";
import { refusalsIn, standing } from "../refusals";
import { FieldError, FieldKey, Input, RequiredMark, SaveBar, UnitInput, stopAt, useLeaveGuard } from "../fields";
import { GB_PER_HOUR, PERCENT, timeAmount } from "../units";
import { ButtonSecondary } from "../button";
import { levelRange, type LevelRange } from "../level-range";
import { EditableTitle } from "../editable-title";
import { MoveArrows, type Moved } from "../move-arrows";
import { RangeScale, RangeTrack, SizeFor } from "../range-track";
import { BinButton } from "../bin";
import { Help } from "../help";
import { onChange, type LiveMessage } from "../live";
import { Modal } from "../modal";
import { say } from "../notice";
import { previewed } from "../preview-dialog";
import { refusedFields, saveSettings } from "../settings-save";
import { LibrarySearchLine, searchActive, useLibrarySearch } from "../library-search";
import { SaveCancel, useSaving, type Outcome } from "../save-cancel";
import { ListHead, PageHead, SettingsGroup } from "../page-head";
import { TOP, topRows } from "../release-pick";
import { ReleaseTable } from "../release-table";
import { titleNamed, titleWords, useTitlesLookup } from "../titles-named";
import { Checkbox } from "../checkbox";
import { TrackerNames, useNames } from "../tracker-names";
import {
  changeCount,
  changesOf,
  moveLevel,
  nameRefusal,
  rankInput,
  refusalKey,
  refusalLine,
  refusedValue,
  removalOf,
  renameChanges,
  renamed,
  renamedSaved,
  savedOf,
  signed,
  levelRefusals,
  type Draft,
  type Engine,
  type Saved,
  type SavedScoring,
} from "../tuner";
import type {
  Compression,
  ConfigListOutput,
  ConfigSchemaOutput,
  Field,
  Item,
  Level,
  LevelResolution,
  OperationError,
  Profile,
  RankedRelease,
  ReleaseRankOutput,
  SaveFieldError,
  Title,
  TitleListOutput,
} from "../types";
import { COMPRESSION_WORDS, DEFAULT_NOT_SAVED, DONE_LABEL, countOf, itemTroubleWord, pointKey, PREFER_HDR_WORD, RELEASE_ROW_LABEL, RULED_OUT_LABEL, rateBytes, rateLabel, sizeLabel, trackerTroubleWord, typedName, percentValue, NOT_SET, REQUIRED, withoutYear } from "../words";
import { fieldAt, useSettings } from "./SettingsBlocks";
import { ResetIconButton } from "../icons";
import { TableRow, rowClick } from "../table-row";

const COMPRESSIONS: Compression[] = ["lossless", "compressed"];
const RESOLUTIONS: LevelResolution[] = ["2160p", "1080p", "720p", "sd", "any"];
/** How many Titles whose files arrived last Fitting offers. */
const OFFERED = 10;

const configApplied = (change: LiveMessage) => change.kind === "event" && change.event.name === "config_applied";

export function Tuner() {
  const settings = useSettings();
  const trackers = useLoad("config_list:tracker", () => call<ConfigListOutput>("config_list", { kind: "tracker" }), configApplied);
  const profiles = useChoices();
  const profileItems = useLoad("config_list:profile", () => call<ConfigListOutput>("config_list", { kind: "profile" }), configApplied);
  const schema = useLoad("config_schema", () => call<ConfigSchemaOutput>("config_schema", {}), false);
  const failed = [settings, trackers, profiles, profileItems, schema].find((loaded) => loaded.status === "failed");
  if (failed?.status === "failed") return <ErrorBox error={failed.error} />;
  if (settings.status !== "ready" || trackers.status !== "ready" || profiles.status !== "ready" || profileItems.status !== "ready" || schema.status !== "ready") return <Loading />;
  const engine = settings.value.values.engine as Engine;
  const files: Files = { trackers: trackers.value.kinds[0]?.items ?? [], profiles: profileItems.value.kinds[0]?.items ?? [] };
  const saved = savedOf(
    { languages: engine.languages },
    settings.value.values.scoring as SavedScoring,
    files.trackers,
    profiles.value,
    files.profiles,
  );
  const band = fieldAt(schema.value.fields.profile ?? [], "tolerance");
  return <Board live={saved} files={files} fields={settings.value.fields} band={band} removeRefused={profiles.value.remove_refused} shipped={profiles.value.shipped} />;
}

/** An edit is ranked once typing stops this long. */
const EDIT_WAIT_MS = 400;

/** Each Tracker and Profile as Config lists it, one that does not load too. */
type Files = { trackers: Item[]; profiles: Item[] };

type BoardProps = { live: Saved; files: Files; fields: Field[]; band: Field | undefined; removeRefused: Record<string, string[]>; shipped: Record<string, Profile> };

function Board({ live, files, fields, band, removeRefused, shipped }: BoardProps) {
  const loadedSearch = useLibrarySearch(false);
  const search = loadedSearch.status === "ready" ? loadedSearch.value : undefined;
  // The edits, with what was saved when they began: another tab's save is then no edit of this page.
  const [edited, setEdited] = useState<{ draft: Draft; saved: Saved } | null>(null);
  const { draft, saved } = edited ?? { draft: live.draft, saved: live };
  const [refusals, setRefusals] = useState<SaveFieldError[]>([]);
  const [failed, setFailed] = useState<OperationError>();
  // A box may hold what it never drafted, as `-` for a number: put back with the rest.
  const [resets, setResets] = useState(0);
  const saving = useSaving("Preview");
  // Each Fitting Title's ranking, once it answered: whether its Releases are known and its pick differs.
  const [ranked, setRanked] = useState<Record<string, Ranked>>({});
  const changes = changeCount(draft, saved);
  const leaving = useLeaveGuard(changes > 0);
  const levelsRefused = levelRefusals(draft);
  const refused = Object.keys(levelsRefused).length > 0;
  // Fitting keeps the last draft whose Levels stood.
  const ranking = useRef(draft);
  if (!refused) ranking.current = draft;

  const edit = (change: (draft: Draft) => void) => {
    const next = structuredClone(draft);
    change(next);
    setEdited({ draft: next, saved });
    setRefusals((now) => standing(now, refusedValue, draft, next));
  };

  const changed = () => ({ ...changesOf(draft, saved), reset: [], secrets: {} });
  const starts = useRef(false);
  const before = async () => {
    const going = await previewed(changed());
    starts.current = going?.search ?? false;
    return going !== undefined;
  };
  const apply = async (): Promise<Outcome> => {
    const refused = (reason: ReactNode): Outcome => {
      setTimeout(stopAt); // Once React has drawn it.
      return { refused: reason };
    };
    setFailed(undefined);
    try {
      const answer = await saveSettings({ ...changed(), search: starts.current });
      const ruledOut = starts.current ? (answer.ruled_out ?? 0) : 0;
      setRefusals([]);
      // After the save: it may name a Profile that save made.
      if (draft.default !== saved.draft.default) {
        await call("new_want_profile_set", { profile_id: draft.default }).catch((error: unknown) => {
          const failure = toOperationError(error);
          throw new ApiError({ ...failure, message: `${DEFAULT_NOT_SAVED}: ${failure.message}` });
        });
      }
      // The edits stand until the page shows them saved; one made since stays.
      await readBack();
      setEdited((now) => (now === edited ? null : now));
      return { answer: ruledOut > 0 ? `${RULED_OUT_LABEL} ${ruledOut}` : undefined };
    } catch (error) {
      const errors = refusedFields(error);
      if (errors.length > 0) {
        setRefusals(errors);
        return refused(withCode(errors.map(refusalLine).join("; ")));
      }
      announceChange();
      const failure = toOperationError(error);
      setFailed(failure);
      return refused(failure.message);
    }
  };
  // At once, not with Save; the page's unsaved edits stay.
  // A renamed Profile's panel is the same panel, so its title's check outlives the new id.
  const panelKeys = useRef<Record<string, string>>({});
  const panelKey = (id: string) => {
    const key = panelKeys.current[id] ?? id;
    // The latest name holds the key; a new Profile under an old name takes one of its own.
    const holder = Object.keys(panelKeys.current).filter((to) => panelKeys.current[to] === key && draft.profiles[to] !== undefined).at(-1);
    return holder === undefined || holder === id ? key : `${id}/new`;
  };
  const rename = async (from: string, to: string): Promise<void> => {
    // One never saved is known to this page alone.
    if (live.draft.profiles[from] !== undefined) {
      await saveSettings({ config: renameChanges(from, to, live) });
      say({ word: DONE_LABEL.Save });
    }
    const key = panelKey(from);
    delete panelKeys.current[to];
    panelKeys.current[to] = key;
    announceChange();
    setEdited((now) => now && { draft: renamed(now.draft, from, to), saved: renamedSaved(now.saved, from, to) });
    setRefusals((now) => now.filter((refusal) => refusal.kind !== "profile" || refusal.id !== from));
  };
  const reset = () => {
    setEdited(null);
    setResets((n) => n + 1);
    setRefusals([]);
    setFailed(undefined);
  };

  const refusalAt = (key: string) => levelsRefused[key] ?? refusals.find((refusal) => refusalKey(refusal) === key)?.message;
  // The count covers the Titles whose Releases are known: a Title never searched has no pick to compare.
  const known = Object.values(ranked).filter((one) => one.known);
  const differing = known.filter((one) => one.differs).length;
  const locked = search !== undefined && searchActive(search);
  const head = (
    <PageHead
      title="Tuner"
      summary={known.length > 0 && `${differing} of ${countOf(known.length, "Title")} ${known.length === 1 ? "differs" : "differ"}`}
      actions={
        <>
          {/* The count stands before Preview, as every Settings page's stands before Save, and grows leftward (rule 34). */}
          {changes > 0 && <span className="changed-count">{changes} changed</span>}
          <SaveCancel submit="Preview" saving={saving} disabled={refused || locked} idle={changes === 0} before={before} onSave={apply} onCancel={reset} />
        </>
      }
    />
  );
  const sections = (
    // While the Library is searched by these values none can be edited.
    <fieldset key={resets} className="tuner-fields" disabled={locked}>
      <Scoring draft={draft} saved={saved} fields={fields} edit={edit} refusalAt={refusalAt} />
      <SideBySide>
        <TrackerPriority files={files.trackers} draft={draft} saved={saved} edit={edit} refusalAt={refusalAt} />
        <Languages draft={draft} saved={saved} fields={fields} edit={edit} refusalAt={refusalAt} />
      </SideBySide>
      <General draft={draft} saved={saved} fields={fields} edit={edit} refusalAt={refusalAt} />
      <Profiles draft={draft} saved={saved} files={files.profiles} band={band} removeRefused={removeRefused} shipped={shipped} edit={edit} refusalAt={refusalAt} onRename={rename} panelKey={panelKey} />
    </fieldset>
  );
  // Known before the sections render, so the top box holds only what no field shows.
  const shown = shownKeys(draft, fields);
  const elsewhere = refusals.filter((refusal) => !shown.has(refusalKey(refusal)));
  return (
    <FormHold>
      <section aria-label="Tuner">
        {head}
        {leaving}
        {search && <LibrarySearchLine search={search} />}
        {failed && <ErrorBox error={failed} />}
        {elsewhere.length > 0 && <ErrorBox error={{ kind: "invalid_input", message: elsewhere.map(refusalLine).join("; ") }} />}
        {sections}
        <Fitting
          draft={ranking.current}
          saved={saved}
          // Its numbers are the pending ones: say so where they are read, with the page's Preview (nothing at rest).
          bar={
            changes > 0 && <SaveBar where="head" submit="Preview" changes={changes} saving={saving} disabled={refused || locked} before={before} onSave={apply} onCancel={reset} />
          }
          onRanked={(id, one) =>
            setRanked((now) => {
              if (same(now[id], one)) return now;
              const { [id]: _, ...rest } = now;
              return one ? { ...rest, [id]: one } : rest;
            })
          }
        />
      </section>
    </FormHold>
  );
}

type Edit = (change: (draft: Draft) => void) => void;
type RefusalAt = (key: string) => string | undefined;
type Ranked = { known: boolean; differs: boolean };

const WAIT = "scoring.wait_for_better";
const LANGUAGES = "engine.languages";

/** Every refusal key a field on the page shows; none shows a Profile's description. */
function shownKeys(draft: Draft, fields: Field[]): Set<string> {
  const keys = [
    ...Object.keys(draft.scoring).map((key) => `scoring.${key}`),
    WAIT,
    ...(fieldAt(fields, LANGUAGES) ? [LANGUAGES] : []),
    ...Object.keys(draft.trackers).flatMap((id) => [`tracker/${id}/film_points`, `tracker/${id}/show_points`]),
  ];
  for (const [id, profile] of Object.entries(draft.profiles)) {
    const at = (field: string) => `profile/${id}/${field}`;
    keys.push(at(""), at("levels"));
    if (!profile) continue;
    keys.push(at("tolerance"), ...profile.levels.flatMap((_, index) => ["min", "target", "max"].map((end) => at(`levels.${index}.${end}`))));
  }
  return new Set(keys);
}


/** One setting's row, marked as every Settings row is when edited or refused. */
function Row(props: { name: string; tip?: string; changed: boolean; /** Its Field and value, refused before any save. */ judge?: { field: Field; value: unknown }; refused?: string; children: ReactNode }) {
  const { judge } = props;
  const [known, leave] = useRefusal(judge && props.changed ? refusalsIn(judge.field, judge.value)[0]?.message : undefined, judge?.value);
  const refused = known ?? props.refused;
  return (
    <div className={`field${props.changed ? " changed" : ""}${refused ? " invalid" : ""}`} onBlur={leave}>
      <FieldKey name={props.name}>
        <Help about={props.name} tip={props.tip} />
        {props.changed && <span className="visually-hidden"> changed</span>}
      </FieldKey>
      <div className="field-value">
        {props.children}
        {refused && <FieldError>{refused}</FieldError>}
      </div>
    </div>
  );
}

/** A whole number, its refusal under it; `signs`, it reads `+200` once left. A half-typed one (`-`) waits for its digits. */
function NumberBox({ label, value, signs, refused, onChange }: { label: string; value: number; signs?: boolean; refused?: string; onChange: (value: number) => void }) {
  const shown = (n: number) => (signs ? signed(n) : String(n));
  const [text, setText] = useState(shown(value));
  useEffect(() => setText((now) => (Number(now) === value ? now : shown(value))), [value]);
  const whole = (typed: string) => /^[+-]?\d+$/.test(typed.trim());
  const [known, leave] = useRefusal(whole(text) ? undefined : text.trim() === "" ? REQUIRED : "A whole number", text);
  const said = known ?? refused;
  return (
    <>
      <input
        className="tuner-number"
        type="text"
        inputMode="numeric"
        aria-label={label}
        aria-invalid={!!said || undefined}
        value={text}
        onChange={(event) => {
          setText(event.target.value);
          if (whole(event.target.value)) onChange(Number(event.target.value));
        }}
        onBlur={(event) => {
          leave(event);
          if (whole(text)) setText(shown(Number(text)));
        }}
      />
      {said && <FieldError>{said}</FieldError>}
    </>
  );
}

/** Two groups side by side. */
function SideBySide({ children }: { children: ReactNode }) {
  return <div className="tuner-pair">{children}</div>;
}

type SectionProps = { draft: Draft; saved: Saved; edit: Edit; refusalAt: RefusalAt };

export function Scoring({ draft, saved, fields, edit, refusalAt }: SectionProps & { fields: Field[] }) {
  return (
    <SettingsGroup title="Scoring">
      {(fieldAt(fields, "scoring")?.fields ?? []).filter(({ key }) => key !== WAIT).map(({ key: name }) => {
        const key = name.slice("scoring.".length);
        const refused = refusalAt(name);
        return (
          <Row key={key} name={name} tip={name} changed={draft.scoring[key] !== saved.draft.scoring[key]}>
            <NumberBox label={name} signs={!key.endsWith("_threshold")} value={draft.scoring[key]} refused={refused} onChange={(value) => edit((d) => void (d.scoring[key] = value))} />
          </Row>
        );
      })}
    </SettingsGroup>
  );
}

function TrackerPriority({ files, draft, saved, edit, refusalAt }: SectionProps & { files: Item[] }) {
  const names = useNames();
  const trackers = Object.keys(draft.trackers).sort();
  if (trackers.length === 0) return null;
  const columns = [
    ["film_points", "Films"],
    ["show_points", "Shows"],
  ] as const;
  return (
    <div className="tuner-group">
      <ListHead
        title={
          <>
            Tracker Priority <Help about="Tracker Priority" tip="tuner.trackers" />
          </>
        }
      />
      <div className="panel tuner-table">
        <table className="tuner-trackers">
          <thead>
            <TableRow rowStyle="head">
              <th>Tracker</th>
              {columns.map(([key, label]) => (
                <th key={key}>{label}</th>
              ))}
            </TableRow>
          </thead>
          <tbody>
            {trackers.map((id) => {
              const changed = !same(draft.trackers[id], saved.draft.trackers[id]);
              const file = files.find((one) => one.id === id);
              return (
                <TableRow rowStyle={changed ? "changed" : "plain"} key={id} data-tracker={id}>
                  <td>
                    {names.tracker(id)}
                    {file && trackerTroubleWord(file) && <ItemTrouble file={file} />}
                    {changed && <span className="visually-hidden"> changed</span>}
                  </td>
                  {columns.map(([key, label]) => (
                    <td key={key}>
                      <NumberBox label={`${names.tracker(id)} ${label.toLowerCase()}`} signs value={draft.trackers[id][key]} refused={refusalAt(`tracker/${id}/${key}`)} onChange={(value) => edit((d) => void (d.trackers[id][key] = value))} />
                    </td>
                  ))}
                </TableRow>
              );
            })}
          </tbody>
        </table>
      </div>
    </div>
  );
}

function Languages({ draft, saved, fields, edit, refusalAt }: SectionProps & { fields: Field[] }) {
  const field = fieldAt(fields, LANGUAGES);
  const { languages } = draft.engine;
  return (
    <div className="tuner-group">
      <SettingsGroup title="Languages">
        {field && (
          <Row name={LANGUAGES} tip={LANGUAGES} changed={!same(languages, saved.draft.engine.languages)} judge={{ field, value: languages }} refused={refusalAt(LANGUAGES)}>
            <Input field={field} label={LANGUAGES} value={languages} disabled={false} onChange={(value) => edit((d) => void (d.engine.languages = value))} />
          </Row>
        )}
      </SettingsGroup>
    </div>
  );
}

/** What holds for every Profile. */
function General(props: SectionProps & { fields: Field[] }) {
  const { draft, saved, fields, edit, refusalAt } = props;
  const wait = fieldAt(fields, WAIT);
  return (
    <SettingsGroup title="General">
      {wait && (
        <Row name={WAIT} tip={WAIT} changed={!same(draft.wait, saved.draft.wait)} judge={{ field: wait, value: draft.wait }} refused={refusalAt(WAIT)}>
          <Input field={wait} label={WAIT} value={draft.wait} disabled={false} onChange={(value) => edit((d) => void (d.wait = value))} />
        </Row>
      )}
      <Row name="profiles.default" tip="profiles.default" changed={draft.default !== saved.draft.default}>
        <select aria-label="profiles.default" value={draft.default} onChange={(event) => edit((d) => void (d.default = event.target.value))}>
          {Object.keys(draft.profiles)
            .filter((id) => draft.profiles[id])
            .sort()
            .map((id) => (
              <option key={id} value={id}>
                {id}
              </option>
            ))}
        </select>
      </Row>
    </SettingsGroup>
  );
}

/** The running times the two size columns show, in minutes. */
const LENGTHS: [number, string][] = [
  [30, timeAmount(30, "m")],
  [90, timeAmount(90, "m")],
];

function Profiles({
  draft,
  saved,
  band,
  files,
  removeRefused,
  shipped,
  edit,
  refusalAt,
  onRename,
  panelKey,
}: SectionProps & { files: Item[]; band: Field | undefined; removeRefused: Record<string, string[]>; shipped: Record<string, Profile>; onRename: (from: string, to: string) => Promise<void>; panelKey: (id: string) => string }) {
  const [adding, setAdding] = useState(false);
  const troubled = files.filter((file) => itemTroubleWord(file) !== null);
  const profiles = Object.keys(draft.profiles).filter((id) => !troubled.some((file) => file.id === id)).sort();
  const bandByDefault = typeof band?.default === "string" ? band.default : undefined;
  const rangesOf = (profile: Profile) => profile.levels.map((level) => levelRange(level, percentValue(profile.tolerance ?? bandByDefault ?? "") ?? 0));
  return (
    <>
      <ListHead
        title={
          <>
            Profiles <Help tip="profiles" about="Profiles" />
          </>
        }
        add={
          <button type="button" aria-label="Add Profile" onClick={() => setAdding(true)}>
            Add
          </button>
        }
      />
      <div className="panel tuner-profiles">
      {profiles.map((id) => {
        const profile = draft.profiles[id];
        return (
          <ProfilePanel
            key={panelKey(id)}
            id={id}
            nameRefusal={(name) => nameRefusal(name, draft, saved)}
            onRename={(name) => onRename(id, name)}
            profile={profile}
            was={saved.draft.profiles[id] ?? null}
            removal={removalOf(id, draft, saved, removeRefused[id] ?? [])}
            bandByDefault={bandByDefault}
            ranges={profile ? rangesOf(profile) : []}
            refusalAt={refusalAt}
            onRemove={() =>
              edit((d) => {
                // One never saved has nothing to remove on Save.
                if (saved.draft.profiles[id] === undefined) delete d.profiles[id];
                else d.profiles[id] = null;
              })
            }
            edit={(change) => edit((d) => change(d.profiles[id] as Profile))}
          />
        );
      })}
      {troubled.map((file) => {
        const removed = draft.profiles[file.id] === null;
        return (
          <section key={file.id} className={`tuner-profile${removed ? " tuner-removed" : ""}`} aria-label={file.id}>
            <div className={`tuner-profile-head${removed ? " changed" : ""}`}>
              <EditableTitle title={file.id} label="Profile name" />
              {removed && <span className="visually-hidden"> changed</span>}
              <span className="tuner-band">
                <ItemTrouble file={file} />
              </span>
              <span className="tuner-profile-actions">
                {!removed && <BinButton what={`Profile ${file.id}`} onDelete={() => edit((d) => void (d.profiles[file.id] = null))} />}
              </span>
            </div>
          </section>
        );
      })}
      </div>
      {adding && <AddProfile draft={draft} saved={saved} shipped={shipped} onClose={() => setAdding(false)} onAdd={(id, profile) => edit((d) => void (d.profiles[id] = profile))} />}
    </>
  );
}

const resolutionWord = (resolution: LevelResolution) => (resolution === "sd" ? "SD" : resolution === "any" ? "Any" : resolution);

function ProfilePanel(props: {
  id: string;
  nameRefusal: (name: string) => string | undefined;
  onRename: (name: string) => Promise<void>;
  profile: Profile | null;
  was: Profile | null;
  removal: ReturnType<typeof removalOf>;
  bandByDefault: string | undefined;
  ranges: LevelRange[];
  refusalAt: RefusalAt;
  onRemove: () => void;
  edit: (change: (profile: Profile) => void) => void;
}) {
  const { id, profile, was, removal, refusalAt, edit } = props;
  const key = (field: string) => `profile/${id}/${field}`;
  const whole = refusalAt(key(""));
  const levelsRefused = refusalAt(key("levels"));
  const headChanged = (profile === null) !== (was === null) || profile?.tolerance !== was?.tolerance;
  const bandRefused = refusalAt(key("tolerance"));
  // The Level last moved, so its arrow keeps focus on the row it went to.
  const [moved, setMoved] = useState<Moved & { to: number }>();
  const move = (index: number, by: -1 | 1) => {
    edit((p) => void (p.levels = moveLevel(p.levels, index, by)));
    setMoved((last) => ({ to: index + by, by, n: (last?.n ?? 0) + 1 }));
  };
  const headRefused = [whole, bandRefused].filter(Boolean);
  return (
    <section className={`tuner-profile${profile ? "" : " tuner-removed"}`} aria-label={id} data-profile={id}>
      <div className={`tuner-profile-head${headChanged ? " changed" : ""}`}>
        <EditableTitle title={id} label="Profile name" clean={typedName} refusal={props.nameRefusal} onSave={profile ? props.onRename : undefined} />
        {headChanged && <span className="visually-hidden"> changed</span>}
        {profile && (
          <span className="tuner-band">
            <span className="tone-info type-small">
              Band <Help tip="profile.tolerance" about="Band" />
            </span>
            <UnitInput
              label={`${id} band`}
              unit={PERCENT}
              stored={profile.tolerance}
              byDefault={props.bandByDefault}
              invalid={!!bandRefused}
              // The built-in value typed back is no edit.
              onChange={(stored) => edit((p) => void (p.tolerance = stored === props.bandByDefault && !was?.tolerance ? undefined : stored))}
            />
            {profile.tolerance && profile.tolerance !== props.bandByDefault && <ResetIconButton onClick={() => edit((p) => void (p.tolerance = undefined))} />}
          </span>
        )}
        <span className="tuner-profile-actions">
          {typeof removal === "object" && <Help text={refusalWords(removal.why)} about={`Delete Profile ${id}`} />}
          {(removal === "remove" || typeof removal === "object") && <BinButton what={`Profile ${id}`} disabled={removal !== "remove"} onDelete={props.onRemove} />}
        </span>
      </div>
      {headRefused.map((message) => (
        <FieldError key={message}>{message}</FieldError>
      ))}
      {profile && (
        <table className="tuner-levels">
          <thead>
            <TableRow rowStyle="head">
              <th>Priority</th>
              <th>Resolution</th>
              <th>Compression</th>
              <th>Smallest</th>
              <th>Target</th>
              <th>Largest</th>
              <th>{PREFER_HDR_WORD}</th>
              <th>
                <span className="visually-hidden">Range, GB/h</span>
                <RangeScale />
              </th>
              {LENGTHS.map(([minutes, label]) => (
                <th key={minutes} className="num">
                  {label}
                </th>
              ))}
              <th>
                <ButtonSecondary label={`Add Level to ${id}`} onClick={() => edit((p) => void p.levels.push({ resolution: "1080p" }))}>
                  Add
                </ButtonSecondary>
              </th>
            </TableRow>
          </thead>
          <tbody>
            {profile.levels.map((level, index) => (
              <LevelRow
                key={index}
                id={id}
                index={index}
                only={profile.levels.length === 1}
                level={level}
                range={props.ranges[index]}
                changed={!same(level, was?.levels[index])}
                refusalAt={(field) => refusalAt(key(`levels.${index}.${field}`))}
                up={index > 0 ? () => move(index, -1) : undefined}
                down={index < profile.levels.length - 1 ? () => move(index, 1) : undefined}
                moved={moved?.to === index ? moved : undefined}
                onFocused={() => setMoved(undefined)}
                edit={edit}
              />
            ))}
          </tbody>
        </table>
      )}
      {levelsRefused && (
        <p className="tuner-no-level">
          <FieldError>{levelsRefused}</FieldError>
        </p>
      )}
    </section>
  );
}

function LevelRow(props: {
  id: string;
  index: number;
  /** The Profile's one Level: nothing to move it past. */
  only: boolean;
  level: Level;
  range: LevelRange;
  changed: boolean;
  refusalAt: (field: string) => string | undefined;
  up?: () => void;
  down?: () => void;
  moved?: Moved;
  onFocused: () => void;
  edit: (change: (profile: Profile) => void) => void;
}) {
  const { id, index, level, range, edit } = props;
  const name = `${id} Priority ${index + 1}`;
  const set = (change: (level: Level) => void) => edit((p) => change(p.levels[index]));
  const rate = (end: "min" | "target" | "max", label: string) => (
    <td data-label={label} className={props.refusalAt(end) ? "invalid" : undefined}>
      <UnitInput label={`${name} ${end}`} unit={GB_PER_HOUR} stored={level[end]} invalid={!!props.refusalAt(end)} onChange={(stored) => set((l) => void (l[end] = stored))} />
      {props.refusalAt(end) && <FieldError>{props.refusalAt(end)}</FieldError>}
    </td>
  );
  return (
    <TableRow rowStyle={props.changed ? "changed" : "plain"}>
      <td data-label="Priority">
        <MoveArrows place={String(index + 1)} name={name} movable={!props.only} up={props.up} down={props.down} moved={props.moved} onFocused={props.onFocused} />
        {props.changed && <span className="visually-hidden"> changed</span>}
      </td>
      <td data-label="Resolution">
        <select aria-label={`${name} resolution`} value={level.resolution} onChange={(event) => set((l) => void (l.resolution = event.target.value as LevelResolution))}>
          {RESOLUTIONS.map((resolution) => (
            <option key={resolution} value={resolution}>
              {resolutionWord(resolution)}
            </option>
          ))}
        </select>
      </td>
      <td data-label="Compression">
        <select
          aria-label={`${name} compression`}
          value={level.compression ?? ""}
          onChange={(event) => set((l) => void (l.compression = (event.target.value as Compression) || undefined))}
        >
          <option value="">Any</option>
          {COMPRESSIONS.map((compression) => (
            <option key={compression} value={compression}>
              {COMPRESSION_WORDS[compression]}
            </option>
          ))}
        </select>
      </td>
      {rate("min", "Smallest")}
      {rate("target", "Target")}
      {rate("max", "Largest")}
      <td data-label={PREFER_HDR_WORD}>
        <Checkbox type="inside-table-row" label={`${name} ${PREFER_HDR_WORD}`} on={level.prefer_hdr ?? false} onChange={(on) => set((l) => void (l.prefer_hdr = on || undefined))} />
      </td>
      <td>
        <RangeTrack range={range} />
      </td>
      {LENGTHS.map(([minutes, label]) => (
        <td key={minutes} className="num" data-label={label}>
          <SizeFor range={range} minutes={minutes} />
        </td>
      ))}
      <td>
        <BinButton what={`Priority ${index + 1} (${resolutionWord(level.resolution)}) of Profile ${id}`} onDelete={() => edit((p) => void p.levels.splice(index, 1))} />
      </td>
    </TableRow>
  );
}

/** A new Profile under a new id, starting from the Levels of one already here, or of one a new install has. */
function AddProfile({ draft, saved, shipped, onClose, onAdd }: { draft: Draft; saved: Saved; shipped: Record<string, Profile>; onClose: () => void; onAdd: (id: string, profile: Profile) => void }) {
  const [id, setId] = useState("");
  const hold = useFormHold();
  const start = saved.draft.default;
  const from = Object.keys(draft.profiles).filter((other) => draft.profiles[other]);
  const [copy, setCopy] = useState(draft.profiles[start] ? start : (from[0] ?? ""));
  const others = Object.keys(shipped).filter((id) => !draft.profiles[id]);
  // One not here yet names the new Profile, until a name is typed.
  const startFrom = (next: string) => {
    setCopy(next);
    if (!id || others.includes(id)) setId(others.includes(next) ? next : "");
  };
  const add = () => {
    hold.attempt(true);
    if (nameRefusal(id, draft, saved)) return;
    const { description: _, ...levels } = structuredClone(draft.profiles[copy] ?? shipped[copy] ?? { levels: [] });
    onAdd(id, levels);
    onClose();
  };
  return (
    <Modal
      label="Add Profile"
      onClose={onClose}
      onSubmit={(event) => {
        event.preventDefault();
        add();
      }}
    >
      <FormHold hold={hold}>
        <h2>Add Profile</h2>
        <NewName id={id} refusal={nameRefusal(id, draft, saved)} onChange={setId} />
        <div className="field">
          <label className="field-key" htmlFor="tuner-new-from">
            Levels from
          </label>
          <div className="field-value">
            <select id="tuner-new-from" value={copy} onChange={(event) => startFrom(event.target.value)}>
              {from.map((other) => (
                <option key={other} value={other}>
                  {other}
                </option>
              ))}
              {others.length > 0 && (
                <optgroup label="Not here">
                  {others.map((other) => (
                    <option key={other} value={other}>
                      {other}
                    </option>
                  ))}
                </optgroup>
              )}
            </select>
          </div>
        </div>
        <div className="actions">
          <SubmitButton>Add</SubmitButton>
          <button type="button" onClick={onClose}>
            Close
          </button>
        </div>
      </FormHold>
    </Modal>
  );
}

function NewName({ id, refusal, onChange }: { id: string; refusal: string | undefined; onChange: (id: string) => void }) {
  const [refused, leave] = useRefusal(refusal, id);
  return (
    <div className={`field${refused ? " invalid" : ""}`} onBlur={leave}>
      <label className="field-key" htmlFor="tuner-new-id">
        Name
        <RequiredMark when />
      </label>
      <div className="field-value">
        <input id="tuner-new-id" type="text" autoFocus value={id} onChange={(event) => onChange(typedName(event.target.value))} />
        {refused && <FieldError>{refused}</FieldError>}
      </div>
    </div>
  );
}

/** A Title Fitting shows: one of the last placed, or one added by name, which has a bin. */
type Offered = { title: Title; added: boolean };

/** The Titles whose files arrived last; each ranks its stored search, and searches only once clicked. */
function Fitting({ draft, saved, bar, onRanked }: { draft: Draft; saved: Saved; bar: ReactNode; onRanked: (id: string, ranked: Ranked | undefined) => void }) {
  const [offered, setOffered] = useState<Offered[]>();
  const [failed, setFailed] = useState<OperationError>();
  const [open, setOpen] = useState<string>();
  useEffect(() => {
    call<TitleListOutput>("title_list", { held: true, sort: "added", limit: OFFERED }).then(
      (page) => setOffered(page.items.map((item) => ({ title: item.title, added: false }))),
      (error: unknown) => setFailed(toOperationError(error)),
    );
  }, []);
  const add = (title: Title) => {
    setOffered((now) => [{ title, added: true }, ...(now ?? []).filter((one) => one.title.id !== title.id)]);
    setOpen(title.id);
  };
  const remove = (id: string) => {
    setOffered((now) => now?.filter((one) => one.title.id !== id));
    onRanked(id, undefined);
  };
  return (
    <>
      <ListHead title="Fitting" add={bar} />
      <div className="toolbar add-item">
        <TitleSearch onPick={add} />
      </div>
      {failed && <ErrorBox error={failed} />}
      {offered === undefined && !failed ? (
        <Loading />
      ) : (
        <div className="panel tuner-fitting" aria-label="Fitting">
          {(offered ?? []).map(({ title, added }) => (
            <TitleRow
              key={title.id}
              title={title}
              draft={draft}
              saved={saved}
              open={open === title.id}
              onToggle={() => setOpen((now) => (now === title.id ? undefined : title.id))}
              onRemove={added ? () => remove(title.id) : undefined}
              onRanked={(ranked) => onRanked(title.id, ranked)}
            />
          ))}
        </div>
      )}
    </>
  );
}

/** A Library Title by name; choosing one adds it to Fitting. */
function TitleSearch({ onPick }: { onPick: (title: Title) => void }) {
  const [typed, setTyped] = useState("");
  const { offered, waiting } = useTitlesLookup(typed, true);
  // The text Enter was pressed on before its lookup answered.
  const [entered, setEntered] = useState<string>();
  const list = "tuner-titles";
  const pick = (text: string) => {
    const title = titleNamed(text, offered);
    if (!title) return false;
    onPick(title);
    setTyped("");
    return true;
  };
  useEffect(() => {
    if (entered === undefined || waiting) return;
    setEntered(undefined);
    if (!pick(entered)) say({ word: `No Title named "${entered}"` });
  });
  return (
    <>
      <input
        type="search"
        aria-label="Add a Title"
        placeholder="Add a Title"
        list={list}
        value={typed}
        autoComplete="off"
        onChange={(event) => {
          // A choice from the list arrives as its whole label.
          if (offered.some((title) => titleWords(title) === event.target.value) && pick(event.target.value)) return;
          setEntered(undefined);
          setTyped(event.target.value);
        }}
        onKeyDown={(event) => {
          if (event.key === "Enter") {
            event.preventDefault();
            if (!typed.trim()) return;
            if (waiting) setEntered(typed);
            else if (!pick(typed)) say({ word: `No Title named "${typed}"` });
          }
        }}
      />
      <datalist id={list}>
        {offered.map((title) => (
          <option key={title.id} value={titleWords(title)} />
        ))}
      </datalist>
    </>
  );
}

/** `value`, once it has stood still for EDIT_WAIT_MS. */
function useSettled(value: string): string {
  const [settled, setSettled] = useState(value);
  useEffect(() => {
    const timer = setTimeout(() => setSettled(value), EDIT_WAIT_MS);
    return () => clearTimeout(timer);
  }, [value]);
  return settled;
}

/**
 * One Title: its stored search ranked under what the page tries, once an edit settles. Opened, it searches once (the
 * engine skips a Title with a search younger than 12 hours) and lists its Releases.
 */
function TitleRow(props: {
  title: Title;
  draft: Draft;
  saved: Saved;
  open: boolean;
  onToggle: () => void;
  onRemove?: () => void;
  onRanked: (ranked: Ranked | undefined) => void;
}) {
  const { title, draft, saved, open } = props;
  const input = useMemo(() => rankInput(title.id, draft, saved), [title.id, draft, saved]);
  const asked = useSettled(JSON.stringify(input));
  const atRest = useMemo(() => JSON.stringify(rankInput(title.id, saved.draft, saved)), [title.id, saved]);
  // The last ranking under the saved settings: what a pending score moved from.
  const [savedRank, setSavedRank] = useState<ReleaseRankOutput>();
  const [rank, setRank] = useState<ReleaseRankOutput>();
  const [rankFailed, setRankFailed] = useState<OperationError>();
  const [asking, setAsking] = useState(false);
  const [searched, setSearched] = useState(false);
  const [searchFailed, setSearchFailed] = useState<OperationError>();
  const [tick, setTick] = useState(0);
  const latest = useRef(props);
  latest.current = props;
  const searching = asking || rank?.searching === true;
  const watching = useRef(searching);
  watching.current = searching;

  useEffect(() => {
    let current = true;
    call<ReleaseRankOutput>("release_rank", JSON.parse(asked)).then(
      (answer) => {
        if (!current) return;
        setRank(answer);
        if (asked === atRest) setSavedRank(answer);
        setRankFailed(undefined);
        latest.current.onRanked({ known: answer.searched_at !== null, differs: answer.differs });
      },
      (error: unknown) => {
        if (!current) return;
        setRankFailed(toOperationError(error));
        // A failed ranking says nothing about the numbers now tried: the count leaves the Title out.
        latest.current.onRanked(undefined);
      },
    );
    return () => {
      current = false;
    };
    // A Save moves what is saved, not what is tried: `differs` and the old scores follow it.
  }, [asked, atRest, tick, asking]);
  // Opened the first time: one search ask, answered at once while the engine searches on.
  useEffect(() => {
    if (!open || searched) return;
    setSearched(true);
    setAsking(true);
    call<ReleaseRankOutput>("release_rank", { title_id: title.id, search: true }).then(
      () => setAsking(false),
      (error: unknown) => {
        setAsking(false);
        setSearchFailed(toOperationError(error));
      },
    );
  }, [open]);
  // A search of this Title moves its Job, or ends the Tuner's: rank again.
  useEffect(
    () =>
      onChange((change) => {
        if (change.kind !== "nudge") return;
        const { nudge } = change;
        const ended = nudge.name === "tuner_search" && nudge.title_id === latest.current.title.id;
        if (ended || (nudge.name === "job" && watching.current)) setTick((n) => n + 1);
      }),
    [],
  );
  const failed = searchFailed ?? rankFailed ?? rank?.search_failed?.error;
  const unsearched = rank?.search_failed?.indexer_ids ?? [];
  const differs = rank?.differs === true;
  const profile = rank ? draft.profiles[rank.profile_id] : undefined;
  return (
    <article className={`tuner-title${open ? " open" : ""}`} aria-label={title.name} aria-busy={searching || undefined} data-title={title.id}>
      <div className="tuner-title-head" {...rowClick(true)}>
        <button type="button" className="tuner-title-name" aria-expanded={open} onClick={props.onToggle}>
          <span className="tuner-chevron" aria-hidden="true" />
          <span>{withoutYear(title.name, title.year)}</span>
          {title.year != null && <span className="muted">{title.year}</span>}
        </button>
        <span className="muted">
          {title.profile_id ?? NOT_SET}
          {rank && rank.profile_id !== title.profile_id && ` · ${rank.profile_id}`}
        </span>
        {rank && rank.searched_at !== null && (
          <span className="muted num">
            {rank.releases.length > TOP && `Top ${TOP} of `}
            {countOf(rank.releases.length, "Release")}
          </span>
        )}
        {/* Locked takes no upgrade: where its files are held, its list marks no row to take. */}
        {title.locked && <span className="muted">Locked</span>}
        {differs && (
          <span className="tuner-mark" aria-label="Differs">
            ≠
          </span>
        )}
        {searching && <Spinner label="Searching" />}
        <span className="tuner-spring" />
        {props.onRemove && <BinButton word="Remove" what={`${title.name} from Fitting`} onDelete={props.onRemove} />}
      </div>
      {open && failed && (
        <p className="trouble tuner-failed">
          {searchFailed || rankFailed || unsearched.length === 0 ? (
            <ErrorWords error={failed} />
          ) : (
            <>
              Not searched: <TrackerNames ids={unsearched} />
            </>
          )}
        </p>
      )}
      {open && rank !== undefined && (rank.releases.length === 0 ? !searching && !failed && <p className="muted tuner-empty">Nothing</p> : <Releases releases={rank.releases} was={savedRank?.releases ?? []} levels={profile?.levels ?? []} />)}
    </article>
  );
}

function Releases({ releases, was, levels }: { releases: RankedRelease[]; was: RankedRelease[]; levels: Level[] }) {
  const [shown, setShown] = useState<string>();
  const names = useNames();
  return (
    <div className="tuner-list">
      <ReleaseTable
        quality
        score
        rows={topRows(releases.map((release) => ({
          name: release.name,
          tracker: release.indexer_id === null ? "" : names.tracker(release.indexer_id),
          sizeText: release.bytes != null && sizeLabel(release.bytes),
          seeders: release.seeders,
          quality: release.quality,
          score: release.score.total,
          scoreWas: was.find((one) => one.name === release.name)?.score.total,
          state: rowLabel(release),
          current: release.held,
          recommended: release.best,
          out: refused(release),
          fewSeeders: release.rule === "min_seeders",
          reason: release.ruled_out,
          open: shown === release.name,
          onToggle: () => setShown((now) => (now === release.name ? undefined : release.name)),
          expansion: <Why release={release} target={release.level === null ? undefined : levels[release.level - 1]?.target} />,
        })))}
      />
    </div>
  );
}

const rowLabel = ({ held, maybe_held, best }: RankedRelease) =>
  held ? RELEASE_ROW_LABEL.held : maybe_held ? RELEASE_ROW_LABEL.maybe : best ? RELEASE_ROW_LABEL.best : undefined;

/** Ruled out by the rules, not only no better than the held file. */
const refused = (release: RankedRelease) => release.cause !== null && release.cause !== "not_upgrade";

/** How a row's score adds up: each point's constant, its points and the value behind it, then the total. */
function Why({ release, target }: { release: RankedRelease; target?: string | null }) {
  const names = useNames();
  const behind = (point: string): ReactNode => {
    if (point === "on_target" && release.per_hour != null) {
      const of = target ? rateBytes(target) : null;
      return `${rateLabel(release.per_hour)}${of == null ? "" : ` of ${rateLabel(of)}`}`;
    }
    if (point === "tracker") return release.indexer_id === null ? null : names.tracker(release.indexer_id);
    return null;
  };
  return (
    <dl className="tuner-parts" aria-label={`Score of ${release.name}`}>
      {release.score.parts.map((part) => (
        <Fragment key={pointKey(part)}>
          <dt>
            <code>{pointKey(part)}</code>
          </dt>
          <dd className="num" data-points={part.points}>
            {signed(part.points)}
          </dd>
          <dd className="muted">{behind(part.point)}</dd>
        </Fragment>
      ))}
      <dt className="tuner-total">
        <code>total</code>
      </dt>
      <dd className="num tuner-total" data-total={release.score.total}>
        {release.score.total}
      </dd>
      <dd />
    </dl>
  );
}
