// Settings > Tuner (#2658): the ranking numbers, the Trackers' numbers and the Profiles on the left,
// real Titles ranked under them in one column on the right, each pane scrolling by itself.
// Every edit re-ranks through `release_rank`; nothing is written before Apply.
import { useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { call } from "../api";
import { ErrorBox, ErrorWords, Loading, ReleaseName, announceChange, refusalWords, toOperationError, useChoices, useLoad, withCode } from "../common";
import { ColumnTable, type Columns } from "../columns";
import { FieldError, Input, useLeaveGuard } from "../fields";
import { BinButton } from "../bin";
import { Help } from "../help";
import { onChange, type LiveMessage } from "../live";
import { Modal } from "../modal";
import { say, titleNamed as titleNoticed } from "../notice";
import { searchedNotice } from "../title-head";
import { Check, titleNamed, titleWords, useTitlesLookup } from "../profile-check";
import { Switch } from "../switch";
import { TrackerNames, useNames } from "../tracker-names";
import {
  POINTS,
  changeCount,
  changesOf,
  idRefusal,
  kindsWord,
  rankInput,
  refusalKey,
  savedOf,
  signed,
  type Draft,
  type Engine,
  type Saved,
} from "../tuner";
import type {
  ConfigListOutput,
  ConfigSchemaOutput,
  Field,
  Level,
  LevelResolution,
  OperationError,
  Profile,
  RankedRelease,
  ReleaseRankOutput,
  SaveFieldError,
  SettingsSaveOutput,
  Title,
  TitleListOutput,
  WantSearchOutput,
} from "../types";
import { DEFAULT_PROFILE_LABEL, DONE_LABEL, HDR_SHORT, countOf, dotJoined, PREFER_HDR_WORD, RULED_OUT_LABEL, TRACKER_POINTS_HELP, TUNER_SETTING_NAMES, qualityLead, rateBytes, sizeLabel, typedName } from "../words";
import { fieldAt, useSettings } from "./SettingsBlocks";

const RESOLUTIONS: LevelResolution[] = ["2160p", "1080p", "720p", "sd", "any"];
const CARDS_EACH = 5;
const POINT_NAMES: Record<string, string> = { ...Object.fromEntries(POINTS), tracker: "Tracker" };

const configApplied = (change: LiveMessage) => change.kind === "event" && change.event.name === "config_applied";

/** A card: a Title, whether the page asked a search for it that has not answered yet, and how that ask failed. */
type Card = { title: Title; asking: boolean; refused?: OperationError };

export function Tuner() {
  const settings = useSettings();
  const trackers = useLoad("config_list:tracker", () => call<ConfigListOutput>("config_list", { kind: "tracker" }), configApplied);
  const profiles = useChoices();
  const schema = useLoad("config_schema", () => call<ConfigSchemaOutput>("config_schema", {}), false);
  const failed = [settings, trackers, profiles, schema].find((loaded) => loaded.status === "failed");
  if (failed?.status === "failed") return <ErrorBox error={failed.error} />;
  if (settings.status !== "ready" || trackers.status !== "ready" || profiles.status !== "ready" || schema.status !== "ready") return <Loading />;
  const engine = settings.value.values.engine as Engine;
  const saved = savedOf(
    { points: engine.points, min_increase: engine.min_increase, languages: engine.languages, upgrade_language_when_done: engine.upgrade_language_when_done },
    trackers.value.kinds[0]?.items ?? [],
    profiles.value,
  );
  const band = fieldAt(schema.value.fields.profile ?? [], "tolerance");
  return <Board saved={saved} fields={settings.value.fields} band={band} removeRefused={profiles.value.remove_refused} />;
}

const PLAN_WAIT_MS = 400;

/** The searches Apply would queue (#2792), as `settings_save`'s plan of the draft counts them; 0 until it answers. */
function usePlannedSearches(draft: Draft, saved: Saved): number {
  const [searches, setSearches] = useState(0);
  const { values, config } = changesOf(draft, saved);
  const asked = Object.keys(values).length > 0 || config.length > 0 ? JSON.stringify({ values, config }) : null;
  useEffect(() => {
    setSearches(0);
    if (asked === null) return;
    let current = true;
    const planned = { ...(JSON.parse(asked) as object), reset: [], secrets: {}, plan: true };
    // A plan scans every Title of the changed Profile or Kind: wait for typing to stop.
    const timer = setTimeout(() => {
      // A refusal shows at Apply, at its field.
      call<SettingsSaveOutput>("settings_save", planned).then(
        (answer) => current && setSearches(answer.searches ?? 0),
        () => undefined,
      );
    }, PLAN_WAIT_MS);
    return () => {
      current = false;
      clearTimeout(timer);
    };
  }, [asked]);
  return searches;
}

type BoardProps = { saved: Saved; fields: Field[]; band: Field | undefined; removeRefused: Record<string, string[]> };

function Board({ saved, fields, band, removeRefused }: BoardProps) {
  const [edited, setEdited] = useState<Draft | null>(null);
  const draft = edited ?? saved.draft;
  const [refusals, setRefusals] = useState<SaveFieldError[]>([]);
  const [failed, setFailed] = useState<OperationError>();
  const [busy, setBusy] = useState(false);
  const [cards, setCards] = useState<Card[]>();
  const [differs, setDiffers] = useState<Record<string, boolean>>({});
  const [rankRefused, setRankRefused] = useState<OperationError>();
  const changes = changeCount(draft, saved);
  const leaving = useLeaveGuard(changes > 0);
  const searches = usePlannedSearches(draft, saved);

  useEffect(() => {
    const newest = (kind: string) =>
      call<TitleListOutput>("title_list", { kinds: [kind], sort: "released", limit: CARDS_EACH }).then((page) => page.items.map((item) => item.title));
    Promise.all([newest("show"), newest("film")]).then(
      ([shows, films]) => {
        const titles = [...shows, ...films];
        setCards(titles.map((title) => ({ title, asking: true })));
        titles.forEach(search);
      },
      (error: unknown) => setFailed(toOperationError(error)),
    );
  }, []);

  const asked = (id: string, refused?: unknown) =>
    setCards((now) => now?.map((card) => (card.title.id === id ? { ...card, asking: false, refused: refused === undefined ? undefined : toOperationError(refused) } : card)));
  /** A shown card's search (#2839): the engine searches only a Title with no search younger than 12 hours. It
   * answers at once and searches on (#2845). */
  const search = (title: Title) => {
    call<ReleaseRankOutput>("release_rank", { title_id: title.id, search: true }).then(
      () => asked(title.id),
      (error: unknown) => asked(title.id, error),
    );
  };

  const edit = (change: (draft: Draft) => void) => {
    const next = structuredClone(draft);
    change(next);
    setEdited(next);
  };
  const refusalAt = (key: string) => refusals.find((refusal) => refusalKey(refusal) === key)?.message;

  const add = (title: Title) => {
    setCards((now) => [{ title, asking: true }, ...(now ?? []).filter((card) => card.title.id !== title.id)]);
    call<WantSearchOutput>("want_search", { title_id: title.id }).then(
      (answer) => {
        asked(title.id);
        const word = searchedNotice(answer);
        if (word) say({ word, ...titleNoticed(title) });
      },
      (error: unknown) => asked(title.id, error),
    );
  };
  const remove = (id: string) => {
    setCards((now) => now?.filter((card) => card.title.id !== id));
    setDiffers(({ [id]: _, ...rest }) => rest);
  };

  const apply = async () => {
    const { values, config, defaultTo } = changesOf(draft, saved);
    setBusy(true);
    setFailed(undefined);
    let wrote = false;
    let ruledOut = 0;
    try {
      if (Object.keys(values).length > 0 || config.length > 0) {
        const answer = await call<SettingsSaveOutput>("settings_save", { values, reset: [], config, secrets: {} });
        if (answer.errors.length > 0) {
          setRefusals(answer.errors);
          return;
        }
        wrote = true;
        ruledOut = answer.config.reduce((sum, item) => sum + (item.ruled_out ?? 0), 0);
      }
      if (defaultTo) await call("new_want_profile_set", { profile_id: defaultTo });
      setRefusals([]);
      setEdited(null);
      say({ word: DONE_LABEL.Save, answer: ruledOut > 0 ? `${RULED_OUT_LABEL} ${ruledOut}` : undefined });
      announceChange();
    } catch (error) {
      setFailed(toOperationError(error));
      // The Config is written: saved follows it, so a retry sends only the default.
      if (wrote) announceChange();
    } finally {
      setBusy(false);
    }
  };
  const reset = () => {
    setEdited(null);
    setRefusals([]);
    setFailed(undefined);
  };

  const differing = Object.values(differs).filter(Boolean).length;
  const bar = (
    <div className="tuner-bar">
      <TitleSearch onPick={add} />
      <span className="tuner-count">
        <b>{differing}</b> {differing === 1 ? "Title differs" : "Titles differ"}
      </span>
      <span className="tuner-spring" />
      <button type="button" disabled={changes === 0 || busy} onClick={reset}>
        Reset
      </button>
      <button type="button" className="primary" disabled={changes === 0 || busy} aria-busy={busy || undefined} onClick={apply}>
        {changes > 0 ? `Apply · ${dotJoined([countOf(changes, "change"), searches > 0 && countOf(searches, "search", "searches")])}` : "Apply"}
      </button>
    </div>
  );
  const shownKeys = new Set<string>();
  const at = (key: string) => {
    shownKeys.add(key);
    return refusalAt(key);
  };
  const left = (
    <Dials draft={draft} saved={saved} fields={fields} band={band} removeRefused={removeRefused} edit={edit} refusalAt={at} />
  );
  const elsewhere = refusals.filter((refusal) => !shownKeys.has(refusalKey(refusal)));
  return (
    <section className="tuner-page fill-window" aria-label="Tuner">
      <h1 className="visually-hidden">Tuner</h1>
      {leaving}
      {bar}
      <div className="tuner">
        {left}
        <div className="tuner-cards" aria-label="Titles">
          {failed && <ErrorBox error={failed} />}
          {rankRefused && <ErrorBox error={rankRefused} />}
          {elsewhere.length > 0 && <ErrorBox error={{ kind: "invalid_input", message: elsewhere.map((refusal) => refusal.message).join("; ") }} />}
          {cards === undefined ? (
            <Loading />
          ) : (
            cards.map((card) => (
              <TitleCard
                key={card.title.id}
                card={card}
                draft={draft}
                saved={saved}
                onRemove={() => remove(card.title.id)}
                onDiffers={(differ) => setDiffers((now) => (now[card.title.id] === differ ? now : { ...now, [card.title.id]: differ }))}
                onRefused={setRankRefused}
              />
            ))
          )}
        </div>
      </div>
    </section>
  );
}

/** A Library Title by name; choosing one adds its card. */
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

/** A signed whole number; a half-typed one (`-`) waits for its digits. */
function NumberBox({ label, value, refused, onChange }: { label: string; value: number; refused?: string; onChange: (value: number) => void }) {
  const [text, setText] = useState(String(value));
  useEffect(() => setText((now) => (Number(now) === value ? now : String(value))), [value]);
  return (
    <span className={refused ? "invalid" : undefined}>
      <input
        className="tuner-number"
        type="text"
        inputMode="numeric"
        aria-label={label}
        aria-invalid={refused ? true : undefined}
        value={text}
        onChange={(event) => {
          setText(event.target.value);
          if (/^-?\d+$/.test(event.target.value.trim())) onChange(Number(event.target.value));
        }}
      />
      {refused && <FieldError>{refused}</FieldError>}
    </span>
  );
}

function TextBox(props: { label: string; value: string; refused?: string; placeholder?: string; onChange: (value: string) => void }) {
  return (
    <span className={props.refused ? "invalid" : undefined}>
      <input
        type="text"
        aria-label={props.label}
        aria-invalid={props.refused ? true : undefined}
        placeholder={props.placeholder}
        value={props.value}
        onChange={(event) => props.onChange(event.target.value)}
      />
      {props.refused && <FieldError>{props.refused}</FieldError>}
    </span>
  );
}

type DialsProps = {
  draft: Draft;
  saved: Saved;
  fields: Field[];
  /** A Profile's `tolerance`, as config_schema describes it. */
  band: Field | undefined;
  removeRefused: Record<string, string[]>;
  edit: (change: (draft: Draft) => void) => void;
  refusalAt: (key: string) => string | undefined;
};

function Dials({ draft, saved, fields, band, removeRefused, edit, refusalAt }: DialsProps) {
  const names = useNames();
  const [adding, setAdding] = useState(false);
  const [open, setOpen] = useState<string>();
  const trackers = Object.keys(draft.trackers).sort();
  const kinds = Object.keys(draft.engine.min_increase);
  const profiles = Object.keys(draft.profiles).sort();
  const setting = (key: "languages" | "upgrade_language_when_done") => {
    const field = fieldAt(fields, `engine.${key}`);
    if (!field) return null;
    const refused = refusalAt(`engine.${key}`);
    const name = TUNER_SETTING_NAMES[key];
    return (
      <div className={`tuner-row tuner-setting${field.shape === "list" ? " tuner-stack" : ""}`}>
        <span>
          {name}
          <Help about={name} text={tip(field.description)} />
        </span>
        <span>
          <Input field={field} label={name} value={draft.engine[key]} disabled={false} onChange={(value) => edit((d) => void (d.engine[key] = value))} />
          {refused && <FieldError>{refused}</FieldError>}
        </span>
      </div>
    );
  };
  return (
    <div className="tuner-dials" aria-label="Ranking">
      <section>
        <h2>Scoring</h2>
        {POINTS.map(([key, label]) => (
          <div key={key} className="tuner-row">
            <span>
              {label}
              <Help about={label} text={tip(fieldAt(fields, `engine.points.${key}`)?.description)} />
            </span>
            <NumberBox
              label={label}
              value={draft.engine.points[key] ?? 0}
              refused={refusalAt(`engine.points.${key}`)}
              onChange={(value) => edit((d) => void (d.engine.points[key] = value))}
            />
          </div>
        ))}
        <div className="tuner-row tuner-kinds tuner-columns" aria-hidden="true">
          <span />
          {kinds.map((kind) => (
            <span key={kind}>{kindsWord(kind)}</span>
          ))}
        </div>
        <div className="tuner-row tuner-kinds">
          <span>
            Minimum increase
            <Help about="Minimum increase" text={tip(fieldAt(fields, "engine.min_increase")?.description)} />
          </span>
          {kinds.map((kind) => (
            <NumberBox
              key={kind}
              label={`Minimum increase ${kindsWord(kind).toLowerCase()}`}
              value={draft.engine.min_increase[kind]}
              refused={refusalAt(`engine.min_increase.${kind}`)}
              onChange={(value) => edit((d) => void (d.engine.min_increase[kind] = value))}
            />
          ))}
        </div>
      </section>
      {trackers.length > 0 && (
        <section>
          <h2>
            Trackers
            <Help about="Trackers" text={TRACKER_POINTS_HELP} />
          </h2>
          <div className="tuner-row tuner-trackers tuner-columns" aria-hidden="true">
            <span />
            <span>Films</span>
            <span>Shows</span>
          </div>
          {trackers.map((id) => (
            <div key={id} className="tuner-row tuner-trackers">
              <span>{names.tracker(id)}</span>
              {(["film_points", "show_points"] as const).map((key) => (
                <NumberBox
                  key={key}
                  label={`${names.tracker(id)} ${key === "film_points" ? "films" : "shows"}`}
                  value={draft.trackers[id][key]}
                  refused={refusalAt(`tracker/${id}/searching.${key}`)}
                  onChange={(value) => edit((d) => void (d.trackers[id][key] = value))}
                />
              ))}
            </div>
          ))}
        </section>
      )}
      <section>
        <h2 className="tuner-head">
          <span>Profiles</span>
          <button type="button" aria-label="Add Profile" onClick={() => setAdding(true)}>
            Add
          </button>
        </h2>
        {setting("languages")}
        {setting("upgrade_language_when_done")}
        {profiles.map((id) => (
          <ProfileCard
            key={id}
            id={id}
            profile={draft.profiles[id]}
            isDefault={draft.default === id}
            band={band}
            changed={JSON.stringify(draft.profiles[id]) !== JSON.stringify(saved.draft.profiles[id] ?? null)}
            refusalAt={refusalAt}
            onOpen={() => setOpen(id)}
            edit={(change) => edit((d) => change(d.profiles[id] as Profile))}
          />
        ))}
      </section>
      {adding && <AddProfile draft={draft} onClose={() => setAdding(false)} onAdd={(id, profile) => edit((d) => void (d.profiles[id] = profile))} />}
      {open !== undefined && draft.profiles[open] !== undefined && (
        <ProfileDialog
          id={open}
          draft={draft}
          builtin={saved.builtins.has(open) || saved.draft.profiles[open] === undefined}
          refused={removeRefused[open] ?? []}
          refusalAt={refusalAt}
          edit={edit}
          onClose={() => setOpen(undefined)}
        />
      )}
    </div>
  );
}

function ProfileCard(props: {
  id: string;
  profile: Profile | null;
  isDefault: boolean;
  band: Field | undefined;
  changed: boolean;
  refusalAt: (key: string) => string | undefined;
  onOpen: () => void;
  edit: (change: (profile: Profile) => void) => void;
}) {
  const { id, profile, refusalAt, edit } = props;
  const key = (field: string) => `profile/${id}/${field}`;
  const whole = refusalAt(key("")) ?? refusalAt(key("levels"));
  return (
    <div className={`tuner-profile${props.changed ? " tuner-changed" : ""}${profile ? "" : " tuner-removed"}`} role="group" aria-label={id} data-profile={id}>
      <div className="tuner-profile-head">
        <span className="tuner-title">
          <button type="button" className="tuner-name" onClick={props.onOpen}>
            {id}
          </button>
          {props.isDefault && <span className="tuner-mark">{DEFAULT_PROFILE_LABEL}</span>}
        </span>
        {profile && (
          <>
            <span className="tuner-band">
              Band
              <Help about="Band" text={tip(props.band?.description)} />
            </span>
            <TextBox
              label={`${id} band`}
              value={profile.tolerance ?? ""}
              placeholder={typeof props.band?.default === "string" ? props.band.default : undefined}
              refused={refusalAt(key("tolerance"))}
              onChange={(value) => edit((p) => void (p.tolerance = value || undefined))}
            />
          </>
        )}
      </div>
      {whole && <FieldError>{whole}</FieldError>}
      {profile && (
        <>
          <div className="tuner-level tuner-columns" aria-hidden="true">
            <span>Level</span>
            <span>Min</span>
            <span>Target</span>
            <span>Max</span>
            <span>HDR</span>
            <span />
          </div>
          {profile.levels.map((level, index) => (
            <LevelRow key={index} id={id} index={index} level={level} refusalAt={(field) => refusalAt(key(`levels.${index}.${field}`))} edit={edit} />
          ))}
          <div className="tuner-profile-foot">
            <button type="button" onClick={() => edit((p) => void p.levels.push({ resolution: "1080p" }))}>
              Add Level
            </button>
          </div>
        </>
      )}
    </div>
  );
}

function LevelRow(props: {
  id: string;
  index: number;
  level: Level;
  refusalAt: (field: string) => string | undefined;
  edit: (change: (profile: Profile) => void) => void;
}) {
  const { id, index, level, edit } = props;
  const name = `${id} Level ${index + 1}`;
  const set = (change: (level: Level) => void) => edit((p) => change(p.levels[index]));
  const rate = (end: "min" | "target" | "max") => (
    <TextBox
      label={`${name} ${end}`}
      value={level[end] ?? ""}
      refused={props.refusalAt(end)}
      onChange={(value) => set((l) => void (l[end] = value || undefined))}
    />
  );
  return (
    <div className="tuner-level">
      <select aria-label={`${name} resolution`} value={level.resolution} onChange={(event) => set((l) => void (l.resolution = event.target.value as LevelResolution))}>
        {RESOLUTIONS.map((resolution) => (
          <option key={resolution} value={resolution}>
            {resolution === "sd" ? "SD" : resolution === "any" ? "Any" : resolution}
          </option>
        ))}
      </select>
      {rate("min")}
      {rate("target")}
      {rate("max")}
      <Switch label={`${name} ${PREFER_HDR_WORD}`} on={level.prefer_hdr ?? false} onChange={(on) => set((l) => void (l.prefer_hdr = on || undefined))} />
      <BinButton label={`Remove ${name}`} onClick={() => edit((p) => void p.levels.splice(index, 1))} />
    </div>
  );
}

/** A new Profile under a new id, starting from the Levels of one already here. */
function AddProfile({ draft, onClose, onAdd }: { draft: Draft; onClose: () => void; onAdd: (id: string, profile: Profile) => void }) {
  const [id, setId] = useState("");
  const [tried, setTried] = useState(false);
  const from = Object.keys(draft.profiles).filter((other) => draft.profiles[other]);
  const [copy, setCopy] = useState(draft.default);
  const refused = tried ? idRefusal(id, draft) : undefined;
  const add = () => {
    setTried(true);
    if (!id || idRefusal(id, draft)) return;
    const { description: _, ...levels } = structuredClone(draft.profiles[copy] ?? { levels: [] });
    onAdd(id, levels);
    onClose();
  };
  return (
    <Modal
      label="Add Profile"
      className="tuner-dialog"
      onClose={onClose}
      onSubmit={(event) => {
        event.preventDefault();
        add();
      }}
    >
      <h2>Add Profile</h2>
      <div className={`field${refused ? " invalid" : ""}`}>
        <label className="field-key" htmlFor="tuner-new-id">
          Name
        </label>
        <div className="field-value">
          <input id="tuner-new-id" type="text" autoFocus value={id} onChange={(event) => setId(typedName(event.target.value))} />
          {refused && <FieldError>{refused}</FieldError>}
        </div>
      </div>
      <div className="field">
        <label className="field-key" htmlFor="tuner-new-from">
          Levels from
        </label>
        <div className="field-value">
          <select id="tuner-new-from" value={copy} onChange={(event) => setCopy(event.target.value)}>
            {from.map((other) => (
              <option key={other} value={other}>
                {other}
              </option>
            ))}
          </select>
        </div>
      </div>
      <div className="actions">
        <button type="submit" className="primary" disabled={!id}>
          Add
        </button>
        <button type="button" onClick={onClose}>
          Close
        </button>
      </div>
    </Modal>
  );
}

/** What a Profile's rows have no room for: its description and wait, Default, Remove, and the Check. */
function ProfileDialog(props: {
  id: string;
  draft: Draft;
  builtin: boolean;
  refused: string[];
  refusalAt: (key: string) => string | undefined;
  edit: (change: (draft: Draft) => void) => void;
  onClose: () => void;
}) {
  const { id, draft, edit } = props;
  const profile = draft.profiles[id];
  const verb = props.builtin ? "Reset" : "Remove";
  const set = (change: (profile: Profile) => void) => edit((d) => change(d.profiles[id] as Profile));
  const field = (key: "description" | "choose_after", label: string, input: ReactNode) => {
    const refused = props.refusalAt(`profile/${id}/${key}`);
    return (
      <div className={`field${refused ? " invalid" : ""}`}>
        <label className="field-key" htmlFor={`tuner-${key}`}>
          {label}
        </label>
        <div className="field-value">
          {input}
          {refused && <FieldError>{refused}</FieldError>}
        </div>
      </div>
    );
  };
  return (
    <Modal label={id} className="tuner-dialog" onClose={props.onClose}>
      <h2>{id}</h2>
      {profile && (
        <>
          {field(
            "description",
            "Description",
            <textarea id="tuner-description" rows={3} value={profile.description ?? ""} onChange={(event) => set((p) => void (p.description = event.target.value || undefined))} />,
          )}
          {field(
            "choose_after",
            "Choose after",
            <input id="tuner-choose_after" type="text" placeholder="1h" value={profile.choose_after ?? ""} onChange={(event) => set((p) => void (p.choose_after = event.target.value || undefined))} />,
          )}
          <Check profile={id} draft={profile} />
        </>
      )}
      {props.refused.length > 0 && <p className="trouble">{refusalWords(props.refused)}</p>}
      <div className="actions">
        {profile && draft.default !== id && (
          <button type="button" onClick={() => edit((d) => void (d.default = id))}>
            Make default
          </button>
        )}
        {profile && (
          <button
            type="button"
            disabled={props.refused.length > 0 || draft.default === id}
            onClick={() => {
              edit((d) => void (d.profiles[id] = null));
              props.onClose();
            }}
          >
            {verb}
          </button>
        )}
        <button type="button" onClick={props.onClose}>
          Close
        </button>
      </div>
    </Modal>
  );
}

/** One Title's last search, ranked by the engine under what the page tries. */
function TitleCard(props: {
  card: Card;
  draft: Draft;
  saved: Saved;
  onRemove: () => void;
  onDiffers: (differ: boolean) => void;
  onRefused: (error: OperationError | undefined) => void;
}) {
  const { card, draft, saved } = props;
  const input = useMemo(() => rankInput(card.title.id, draft, saved), [card.title.id, draft, saved]);
  const asked = JSON.stringify(input);
  const [rank, setRank] = useState<ReleaseRankOutput>();
  const [tick, setTick] = useState(0);
  const latest = useRef(props);
  latest.current = props;
  const searching = card.asking || rank?.searching === true;
  const watching = useRef(searching);
  watching.current = searching;

  useEffect(() => {
    let current = true;
    call<ReleaseRankOutput>("release_rank", JSON.parse(asked)).then(
      (answer) => {
        if (!current) return;
        setRank(answer);
        latest.current.onRefused(undefined);
        latest.current.onDiffers((answer.releases.find((release) => release.best)?.name ?? null) !== answer.saved_best);
      },
      (error: unknown) => current && latest.current.onRefused(toOperationError(error)),
    );
    return () => {
      current = false;
    };
  }, [asked, tick, card.asking]);
  // A search of this Title moves its Job, or ends the Tuner's: rank again.
  useEffect(
    () =>
      onChange((change) => {
        if (change.kind !== "nudge") return;
        const { nudge } = change;
        const ended = nudge.name === "tuner_search" && nudge.title_id === latest.current.card.title.id;
        if (ended || (nudge.name === "job" && watching.current)) setTick((n) => n + 1);
      }),
    [],
  );
  const failed = card.refused ?? rank?.search_failed?.error;
  const unsearched = rank?.search_failed?.indexer_ids ?? [];

  const best = rank?.releases.find((release) => release.best)?.name ?? null;
  const differs = rank !== undefined && best !== rank.saved_best;
  const profile = rank ? draft.profiles[rank.profile_id] : undefined;
  return (
    <article className={`tuner-card${differs ? " tuner-differs" : ""}`} aria-label={card.title.name} aria-busy={searching || undefined} data-title={card.title.id}>
      <header className="tuner-card-head">
        <h3>{card.title.name}</h3>
        {card.title.year != null && <span className="muted">{card.title.year}</span>}
        <span className="muted">
          {card.title.profile_id ?? "None"}
          {rank && rank.profile_id !== card.title.profile_id && ` · ${rank.profile_id}`}
        </span>
        {differs && <span className="tuner-mark" aria-label="Differs">≠</span>}
        {searching && <span className="tuner-spinner" aria-label="Searching" />}
        <span className="tuner-spring" />
        <BinButton label={`Remove ${card.title.name}`} onClick={props.onRemove} />
      </header>
      {failed && (
        <p className="trouble tuner-failed">
          {card.refused || unsearched.length === 0 ? (
            <ErrorWords error={failed} />
          ) : (
            <>
              Not searched: <TrackerNames ids={unsearched} />
            </>
          )}
        </p>
      )}
      {rank === undefined ? null : rank.releases.length === 0 ? (
        !searching && !failed && <p className="muted tuner-empty">Nothing</p>
      ) : (
        <Releases releases={rank.releases} levels={profile?.levels ?? []} />
      )}
    </article>
  );
}

/** A schema description with its `code` spans drawn as code, as the Settings page draws them. */
const tip = (text?: string | null) => (text ? withCode(text) : undefined);

const COLUMNS: Columns = { name: "tuner-releases", widths: [null, "5rem", "4.5rem", "3.5rem", "4.5rem"] };

function Releases({ releases, levels }: { releases: RankedRelease[]; levels: Level[] }) {
  const bodies: ReactNode[] = [];
  let shown: number | null | undefined;
  let rows: ReactNode[] = [];
  const close = () => {
    if (rows.length > 0) bodies.push(<tbody key={bodies.length}>{rows}</tbody>);
    rows = [];
  };
  for (const release of releases) {
    if (release.level !== shown) close();
    if (release.level !== null && release.level !== shown) {
      const level = levels[release.level - 1];
      rows.push(
        <tr key={`level-${release.level}`} className="tuner-level-name">
          <th colSpan={COLUMNS.widths.length} scope="rowgroup">
            Level {release.level}
            {level && ` · ${level.resolution === "sd" ? "SD" : level.resolution === "any" ? "Any" : level.resolution}`}
          </th>
        </tr>,
      );
    }
    shown = release.level;
    const level = release.level === null ? undefined : levels[release.level - 1];
    rows.push(<ReleaseRow key={release.name} release={release} target={level?.target} />);
  }
  close();
  return (
    <ColumnTable columns={COLUMNS} className="data tuner-releases">
      <thead>
        <tr>
          <th>Release</th>
          <th className="num">Size</th>
          <th>Quality</th>
          <th className="num">Score</th>
          <th>Scoring</th>
        </tr>
      </thead>
      {bodies}
    </ColumnTable>
  );
}

function ReleaseRow({ release, target }: { release: RankedRelease; target?: string | null }) {
  const goal = target ? rateBytes(target) : null;
  const off = release.per_hour != null && goal ? Math.round(((release.per_hour - goal) / goal) * 100) : null;
  const quality = [qualityLead(release.quality), release.quality.hdr && HDR_SHORT[release.quality.hdr], release.quality.upscaled && "upscaled"].filter(Boolean).join(", ");
  const out = release.ruled_out !== null;
  return (
    <tr className={`${release.best ? "tuner-best" : ""}${out ? " off" : ""}`} data-release={release.name}>
      <td title={release.name}>
        <ReleaseName name={release.name} />
      </td>
      <td className="num">
        {release.per_hour != null && `${sizeLabel(release.per_hour)}/h`}
        {off !== null && <span className="per-hour"> {signed(off)}%</span>}
      </td>
      <td className="tuner-quality" title={quality}>
        {quality}
      </td>
      {out ? (
        <td colSpan={2}>
          <span className="trouble">{release.ruled_out}</span>
        </td>
      ) : (
        <>
          <td className="num tuner-score">{release.score?.total ?? ""}</td>
          <td className="tuner-parts">
            {release.score?.parts.map((part) => (
              <span key={part.point} title={POINT_NAMES[part.point] ?? part.point} aria-label={`${POINT_NAMES[part.point] ?? part.point} ${signed(part.points)}`}>
                {signed(part.points)}
              </span>
            ))}
          </td>
        </>
      )}
    </tr>
  );
}
