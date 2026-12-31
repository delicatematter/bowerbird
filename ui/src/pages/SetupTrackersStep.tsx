// Setup's Trackers step: each Connect tests one Tracker, by itself on a line found with all it needs. One that answered waits in the list, and Next saves the whole list.
import { useEffect, useRef, useState, type ReactNode } from "react";
import { ApiError, call } from "../api";
import { BinButton } from "../bin";
import { ButtonSecondary, type Asked } from "../button";
import { Checkbox } from "../checkbox";
import { ColumnTable, type Columns } from "../columns";
import { ErrorBox, Loading, announceChange, toOperationError, useLoad } from "../common";
import { ConnectButton } from "../connect-button";
import { DraftProvider, FieldError, RequiredMark, SecretNamesUnder, useDraft, useLeaveGuard, useSecretList } from "../fields";
import { Refusals } from "../form";
import { FormHold, useRefusal } from "../form-hold";
import { Help, HintScope } from "../help";
import { saveInput } from "../draft";
import { TORZNAB, connectsItself, hasNoKey, isComplete, listedWith, offerRows, offerSave, saveOfAll, sourcesWords, urlOf, type OfferRow, type OfferTyped, type Unsaved } from "../import-offers";
import { useKeyColumn } from "../key-column";
import { enterStays } from "../modal";
import { isConnected, readUntil, trackersConnected, type Connection } from "../onboarding";
import { PageHead } from "../page-head";
import { PICKED_PROWLARR, PROWLARR, prowlarrTyped, throughProwlarr } from "../prowlarr";
import { askRow } from "../reach";
import { SecretBox } from "../secret-box";
import { refusedFields, saveSettings } from "../settings-save";
import { StepButtons, useStepNext } from "../step-buttons";
import { TableRow } from "../table-row";
import { idsWithSecrets, newTrackerId, secretsOf } from "../tracker-add";
import { trackersFailing } from "../tracker-confirm";
import { at } from "../tree";
import { Named, useAdapterList, useNames, useTrackerList } from "../tracker-names";
import type { ConfigListOutput, FeedListOutput, ImportOffers, ProwlarrTestOutput, SaveFieldError, ScheduleListOutput, SettingsSaveInput, TrackerListOutput } from "../types";
import { trackerTroubleWord, INDEXER_LEFT_OUT, SITE_LEFT_OUT, KEY_AGAIN, NO_API_KEY, REQUIRED, trackerOn, trackerState } from "../words";
import { importRunChanged, loadImport } from "./ImportStep";
import { RemoveItem, useSettings } from "./SettingsBlocks";
import { NewSite, trackerAsked } from "./TrackerPage";
import { AdapterOf, StateWord, stateAsked, switchedOn, useConfigList, useFeeds } from "./Trackers";

/** What each Tracker answered on this page, by its id; a Prowlarr's is under `PICKED_PROWLARR`. */
type Answers = Record<string, Asked | "asking">;

/** The Prowlarr typed, asked whether it answers. */
const prowlarrAsked = (typed: ReturnType<typeof prowlarrTyped>) =>
  askRow(
    () =>
      call<ProwlarrTestOutput>("prowlarr_test", typed).then(
        (answer) => ({ answer }),
        (error: unknown) => ({ failed: toOperationError(error) }),
      ),
    (answer) => answer.prowlarr,
  )();

/** Asks what `input` would save whether it answers, and saves nothing. */
async function inputAsked(id: string, input: SettingsSaveInput): Promise<Asked> {
  if (id === PICKED_PROWLARR) {
    const typed = prowlarrTyped(input);
    return typed.api_key ? prowlarrAsked(typed) : { ok: false, reason: KEY_AGAIN };
  }
  const tracker = input.config?.find((one) => one.id === id)?.item;
  return trackerAsked(id, { tracker, secrets: secretsOf(tracker, input.secrets ?? {}) });
}

const SYNC = "prowlarr_sync";

/** Waits until the Prowlarr's sites are Trackers here; false once the step is left. Its save starts the run; `again` starts one more. */
async function prowlarrRead(again: boolean, stands: () => boolean): Promise<boolean> {
  if (again) await call("schedule_run", { schedule_id: SYNC });
  const run = await readUntil(
    async () => (await call<ScheduleListOutput>("schedule_list")).schedules.find(({ name }) => name === SYNC)?.runs[0],
    (last) => !!last?.finished_at,
    stands,
    () => new Promise((done) => setTimeout(done, 500)),
  );
  if (run?.failed) throw new ApiError({ kind: "unavailable", message: run.outcome ?? "" });
  return run !== undefined;
}

export function SetupTrackersStep({ onNext, skip }: { onNext: () => void; skip: ReactNode }) {
  const next = useStepNext(onNext);
  const [given, setGiven] = useState(false);
  const [answers, setAnswers] = useState<Answers>({});
  const [lacks, setLacks] = useState<string>();
  const [list, setList] = useState<Unsaved[]>([]);
  // Next saved the list. It stays drawn as it was until the next step opens.
  const [stored, setStored] = useState(false);
  const [removed, setRemoved] = useState(removedOffers);
  /** Asks a saved Tracker, or with `input` one not saved, whether it answers; its line says so. */
  const ask = async (id: string, input?: SettingsSaveInput): Promise<Asked> => {
    setAnswers((was) => ({ ...was, [id]: "asking" }));
    const asked = await (input ? inputAsked(id, input) : trackerAsked(id));
    // Deleted meanwhile, it has no answer to keep.
    setAnswers((was) => (was[id] === "asking" ? { ...was, [id]: asked } : was));
    return asked;
  };
  /** One added again under the name of one deleted is asked itself. */
  const forget = (ids: string[]) => setAnswers((was) => Object.fromEntries(Object.entries(was).filter(([id]) => !ids.includes(id))));
  /** Lists what the form tested. */
  const add = (one: Unsaved, asked: Asked) => {
    setList((was) => listedWith(was, one));
    setAnswers((was) => ({ ...was, [one.id]: asked }));
  };
  const leaveOut = (keys: string[]) => {
    const now = [...removedOffers(), ...keys];
    sessionStorage.setItem(REMOVED, JSON.stringify(now));
    setRemoved(now);
  };
  const saveList = async () => {
    await saveSettings(saveOfAll(list));
    leaveOut(list.flatMap(({ line }) => line ?? []));
    setStored(true);
    announceChange();
  };
  const trackersWork = async () => {
    if (answers[PICKED_PROWLARR] && !(await prowlarrRead(list.length === 0, next.stands))) return false;
    const [config, listed, feeds] = await Promise.all([
      call<ConfigListOutput>("config_list", { kind: "tracker" }),
      call<TrackerListOutput>("tracker_list"),
      call<FeedListOutput>("feed_list"),
    ]);
    const all = (config.kinds[0]?.items ?? []).map((file) => {
      const seen = listed.trackers.find((one) => one.id === file.id);
      const state = trackerState(
        seen,
        feeds.feeds.find((one) => one.indexer_id === file.id),
        switchedOn(file.item),
      );
      // One that just answered its Connect is not called again.
      return { id: file.id, state: state !== "off" && isConnected({ answer: answers[file.id] }) ? "working" : state, prowlarr: throughProwlarr(file.item) };
    });
    if (!all.some(({ state }) => state !== "off")) {
      setLacks("No trackers");
      return false;
    }
    return (await trackersFailing(all, async (id) => (await ask(id)).ok)).length === 0;
  };
  const apply = async () => {
    setLacks(undefined);
    if (list.length > 0) await saveList();
    let works = false;
    try {
      works = await trackersWork();
    } finally {
      // Its lines are those of saved Trackers from here on.
      if (!works) {
        setList([]);
        setStored(false);
      }
    }
    // The first line that says why, once drawn: the list may be longer than the window.
    if (!works) setTimeout(() => document.querySelector(".connect-why")?.scrollIntoView({ block: "center" }));
    return works;
  };
  const imported = useLoad("import_get", loadImport, importRunChanged);
  const asking = imported.status === "loading";
  return (
    <>
      <PageHead
        title={
          <>
            Trackers <Help tip="setup.trackers" about="Trackers" />
          </>
        }
      />
      <DraftProvider inHead onSaved={() => undefined}>
        <Trackers answers={answers} ask={ask} forget={forget} listing={{ list, setList, stored, add, removed, leaveOut }} onTyped={() => setLacks(undefined)} onGiven={setGiven} offers={imported.status === "ready" ? imported.value.offers : undefined} loading={asking} />
      </DraftProvider>
      {lacks && (
        <ErrorBox>
          <p>{lacks}</p>
        </ErrorBox>
      )}
      <StepButtons next={next} now={{ given, asking }} onNext={() => next.press(apply)} skip={skip} />
    </>
  );
}

/** The offers a person removed, or saved: a reload keeps them away. */
const REMOVED = "bowerbird.setup.dismissed_offers";
const removedOffers = (): string[] => JSON.parse(sessionStorage.getItem(REMOVED) ?? "[]") as string[];

const FOUND_COLUMNS: Columns = { name: "found-trackers", widths: ["120px", "96px", null, "200px", "170px", "360px"], narrow: ["96px", "84px", null, "150px", "90px", "250px"] };
const SAVED_COLUMNS: Columns = { name: "saved-trackers", widths: ["200px", null, "560px"], narrow: ["150px", null, "400px"] };

type Listing = {
  list: Unsaved[];
  setList: (next: (was: Unsaved[]) => Unsaved[]) => void;
  stored: boolean;
  add: (one: Unsaved, asked: Asked) => void;
  /** The keys of the offers left out. */
  removed: string[];
  leaveOut: (keys: string[]) => void;
};

/**
 * Each Tracker Radarr and Sonarr use, whole: its address to change and its key to type. One tested keeps its line,
 * so a key that was refused is typed again where it stands.
 */
function useFound(offers: ImportOffers | null | undefined, saved: ConfigListOutput["kinds"][number]["items"] | undefined, { list, setList, stored, removed, leaveOut }: Listing, picked: string | undefined) {
  const settings = useSettings();
  const secrets = useSecretList();
  const adapters = useAdapterList();
  const [typed, setTyped] = useState<Record<string, OfferTyped>>({});
  const [refused, setRefused] = useState<Record<string, SaveFieldError[]>>({});
  // By line, ahead of any draw: lines connect at the same time, and two may have one name.
  const ids = useRef<Record<string, string>>({});
  const torznab = adapters.status === "ready" ? adapters.value.adapters.find((one) => one.id === TORZNAB) : undefined;
  const lineOf = (row: OfferRow) => list.find(({ line }) => line === row.key);
  const inForm = list.filter(({ line }) => line === undefined);
  const items = [...(saved ?? []).map((file) => file.item), ...inForm.flatMap(({ input }) => (input.config ?? []).map(({ item }) => item))];
  const ready = saved && torznab && secrets.status === "ready" && settings.status === "ready";
  const all = (ready ? offerRows(offers, settings.value.values, items, removed, list.flatMap(({ line }) => line ?? [])) : []).filter(({ tracker }) => tracker || !inForm.some(({ id }) => id === PICKED_PROWLARR));
  const differs = (row: OfferRow, last: OfferTyped | undefined) => {
    const now = typed[row.key];
    return urlOf(row, now) !== urlOf(row, last) || (now?.api_key ?? "") !== (last?.api_key ?? "") || hasNoKey(row, now) !== hasNoKey(row, last);
  };
  /** Since it was tested, or found. */
  const edited = (row: OfferRow) => differs(row, lineOf(row)?.typed);
  /** Next has it to save. */
  const waits = (row: OfferRow) => !stored && (!!lineOf(row) || differs(row, undefined));
  const guard = useLeaveGuard(!stored && (inForm.length > 0 || all.some((row) => differs(row, undefined))));
  const type = (row: OfferRow, now: OfferTyped) => {
    setTyped((was) => ({ ...was, [row.key]: { ...was[row.key], ...now } }));
    setRefused((was) => ({ ...was, [row.key]: [] }));
  };
  const drop = (row: OfferRow) => {
    leaveOut([row.key]);
    setList((was) => was.filter(({ line }) => line !== row.key));
  };
  /** The line as it would be saved, listed for Next; undefined where a save would refuse it, which its fields then say (rule 60). */
  const check = async (row: OfferRow): Promise<Unsaved | undefined> => {
    if (!torznab) return undefined;
    const taken = [...(saved ?? []).map((file) => file.id), ...list.map(({ id }) => id), ...(picked ? [picked] : []), ...Object.values(ids.current), ...(secrets.status === "ready" ? idsWithSecrets(secrets.value.secrets.map((secret) => secret.name)) : [])];
    const id = !row.tracker ? PICKED_PROWLARR : (ids.current[row.key] ??= newTrackerId(row.name, TORZNAB, taken));
    const one = { id, line: row.key, typed: typed[row.key], input: offerSave(row, typed[row.key], id, torznab) };
    try {
      await saveSettings({ ...one.input, plan: true });
    } catch (thrown) {
      const errors = refusedFields(thrown);
      if (errors.length === 0) throw thrown;
      setRefused((was) => ({ ...was, [row.key]: errors }));
      return undefined;
    }
    setList((was) => listedWith(was, one));
    return one;
  };
  const keyLabel = torznab?.variables.find((one) => one.name === "api_key")?.label ?? "";
  return { rows: all, leftOut: (ready && offers?.left_out) || [], ids: Object.values(ids.current), adapter: torznab?.name, typed, lineOf, edited, waits, keyLabel, refused, type, drop, check, guard };
}

type Found = ReturnType<typeof useFound>;
type Asking = { answers: Answers; ask: (id: string, input?: SettingsSaveInput) => Promise<Asked>; forget: (ids: string[]) => void };

function FoundTrackers({ found, ...asking }: { found: Found } & Asking) {
  return (
    <FormHold>
      <ColumnTable columns={FOUND_COLUMNS} className="stack found-trackers">
        <thead>
          <TableRow rowStyle="head">
            <th>Name</th>
            <th>Adapter</th>
            <th>
              Address
              <RequiredMark when />
            </th>
            <th>
              {found.keyLabel}
              <RequiredMark when />
            </th>
            <th>From</th>
            <th />
          </TableRow>
        </thead>
        <tbody>
          {found.rows.map((row) => (
            <FoundLine key={row.key} row={row} found={found} {...asking} />
          ))}
          {found.leftOut.map(({ name, left_out, from }) => (
            <TableRow rowStyle="off" key={`${left_out} ${name}`}>
              <td className="row-name">{name}</td>
              <td />
              <td>
                <span className="tag type-small tone-bad">{INDEXER_LEFT_OUT[left_out]}</span>
              </td>
              <td />
              <td data-label="From">{sourcesWords(from)}</td>
              <td />
            </TableRow>
          ))}
        </tbody>
      </ColumnTable>
    </FormHold>
  );
}

function FoundLine({ row, found, answers, ask, forget }: { row: OfferRow; found: Found } & Asking) {
  const typed = found.typed[row.key];
  const url = typed?.url ?? row.url;
  const key = typed?.api_key ?? "";
  const keyless = hasNoKey(row, typed);
  const [noUrl, leaveUrl] = useRefusal(url.trim() === "" ? REQUIRED : undefined, url);
  const [noKey, leaveKey] = useRefusal(!keyless && key === "" ? REQUIRED : undefined, key);
  const errors = found.refused[row.key] ?? [];
  const atUrl = errors.filter(({ field }) => field.endsWith("url"));
  const said = (own: string | undefined, theirs: SaveFieldError[]) => [...(own ? [own] : []), ...theirs.map(({ message }) => message)].map((message) => <FieldError key={message}>{message}</FieldError>);
  const tested = found.lineOf(row);
  const edited = found.edited(row);
  const connect = async (): Promise<Asked | undefined> => {
    try {
      const one = tested && !edited ? tested : await found.check(row);
      return one && (await ask(one.id, one.input));
    } catch (error: unknown) {
      return { ok: false, reason: toOperationError(error).message };
    }
  };
  return (
    <TableRow rowStyle={found.waits(row) ? "changed" : "plain"}>
      <td className="row-name">{row.name}</td>
      <td data-label="Adapter">{row.tracker ? found.adapter : PROWLARR}</td>
      <td data-label="Address *" onBlur={leaveUrl}>
        <input type="text" className="text-long" inputMode="url" spellCheck={false} aria-label={`${row.name} address`} value={url} onChange={(event) => found.type(row, { url: event.target.value })} />
        {said(noUrl, atUrl)}
      </td>
      <td data-label={`${found.keyLabel}${keyless ? "" : " *"}`} onBlur={leaveKey}>
        <SecretBox label={`${row.name} ${found.keyLabel}`} stored={false} typed={key} disabled={keyless} onType={(api_key) => found.type(row, { api_key })} />
        {row.tracker && (
          <label className="switch-word">
            <Checkbox type="inside-table-row" on={keyless} label={`${row.name}: ${NO_API_KEY}`} onChange={(no_key) => found.type(row, { no_key, api_key: "" })} />
            {NO_API_KEY}
          </label>
        )}
        {said(noKey, errors.filter((error) => !atUrl.includes(error)))}
      </td>
      <td data-label="From">{sourcesWords(row.from)}</td>
      <td className="row-actions">
        <ConnectButton name={row.name} itself={connectsItself(row, typed, tested !== undefined)} typed={typed} disabled={!isComplete(row, typed) || errors.length > 0} known={!tested || edited ? undefined : answers[tested.id]} connect={connect}>
          <BinButton
            word="Remove"
            what={row.tracker ? `Tracker ${row.name}` : `${PROWLARR} connection`}
            onDelete={async () => {
              if (tested) forget([tested.id]);
              found.drop(row);
            }}
          />
        </ConnectButton>
      </td>
    </TableRow>
  );
}

/** Each Tracker saved or tested in the form, those Radarr and Sonarr use, then Settings > Trackers' Site form for one more: one that answers its Connect joins the list. */
function Trackers({ onTyped, onGiven, offers, loading, answers, ask, forget, listing }: { listing: Listing; onTyped: () => void; /** Whether what is listed is connected. */ onGiven: (given: boolean) => void; offers?: ImportOffers | null; loading: boolean } & Asking) {
  const listed = useTrackerList();
  const configured = useConfigList("tracker");
  const feeds = useFeeds();
  const names = useNames();
  const draft = useDraft();
  const [picked, setPicked] = useState<string>();
  const form = useRef<HTMLFormElement>(null);
  useKeyColumn(form);
  const stored = configured.status === "ready" ? (configured.value.kinds[0]?.items ?? []) : undefined;
  const found = useFound(offers, stored, listing, picked);
  const { list, setList, add } = listing;
  const inForm = list.filter(({ line }) => line === undefined);
  // Once Next saved the list, what it brought in is not drawn twice, and a Prowlarr's sites not at all.
  const listsProwlarr = list.some(({ id }) => id === PICKED_PROWLARR);
  const saved = (stored ?? []).filter((file) => !list.some(({ id }) => id === file.id) && !(listsProwlarr && throughProwlarr(file.item)));
  const leftOut = listed.status === "ready" && !listsProwlarr ? listed.value.left_out : [];
  const edited = draft.changes > 0;
  const typed = edited || found.rows.some((row) => !found.lineOf(row) || found.edited(row));
  useEffect(onTyped, [typed]);
  /** What a saved Tracker's line shows. */
  const lineOf = (file: NonNullable<typeof stored>[number]) => {
    const tracker = listed.status === "ready" ? listed.value.trackers.find((t) => t.id === file.id) : undefined;
    const feed = feeds.status === "ready" ? feeds.value.feeds.find((f) => f.indexer_id === file.id) : undefined;
    const state = trackerState(tracker, feed, switchedOn(file.item), !!trackerTroubleWord(file));
    return { tracker, feed, state, known: answers[file.id] ?? stateAsked(state, feed) };
  };
  const on = saved.filter((file) => switchedOn(file.item));
  const lines = (prowlarr: boolean): Connection[] => on.filter((file) => throughProwlarr(file.item) === prowlarr).map((file) => ({ answer: lineOf(file).known }));
  const given = trackersConnected({
    own: [
      ...lines(false),
      ...found.rows.map((row) => ({ answer: answers[found.lineOf(row)?.id ?? ""], edited: found.edited(row) })),
      ...inForm.map(({ id }) => ({ answer: answers[id] })),
      // In the form until it answers.
      ...(picked !== undefined || edited ? [{}] : []),
    ],
    theirs: [...(answers[PICKED_PROWLARR] ? [{ answer: answers[PICKED_PROWLARR] }] : []), ...lines(true)],
  });
  useEffect(() => onGiven(given), [given]);
  const latest = useRef(draft);
  latest.current = draft;
  const connect = async (id: string): Promise<Asked | undefined> => {
    if (!(await draft.check())) return undefined;
    const input = saveInput(draft.settings, draft.items, draft.secrets);
    const asked = await inputAsked(id, input);
    const now = latest.current;
    // Typed in meanwhile, the answer is for other values.
    if (now.settings !== draft.settings || now.items !== draft.items || now.secrets !== draft.secrets) return undefined;
    if (!asked.ok) return asked;
    // It is in the list above now, and the form is free for one more.
    add({ id, input }, asked);
    clear();
    return undefined;
  };
  const clear = () => {
    draft.cancel();
    setPicked(undefined);
  };
  // The same form: `useKeyColumn` watches the one it first saw.
  if (listed.status === "loading" || configured.status === "loading")
    return (
      <form ref={form} onKeyDown={enterStays}>
        <Loading />
      </form>
    );
  return (
    <form ref={form} noValidate onKeyDown={enterStays} onSubmit={(event) => event.preventDefault()}>
      {saved.length + inForm.length + leftOut.length > 0 && (
        <ColumnTable columns={SAVED_COLUMNS} className="stack">
          <thead>
            <TableRow rowStyle="head">
              <th>Name</th>
              <th>Adapter</th>
              <th />
            </TableRow>
          </thead>
          <tbody>
            {saved.map((file) => {
              const { tracker, feed, state, known } = lineOf(file);
              const name = names.tracker(file.id);
              return (
                <TableRow rowStyle="plain" key={file.id}>
                  <td className="row-name">
                    <Named id={file.id} name={name} />
                  </td>
                  <td data-label="Adapter">
                    <AdapterOf item={file.item} names={names} />
                  </td>
                  <td className="row-actions">
                    <ConnectButton name={name} disabled={!trackerOn(state)} known={known} connect={() => ask(file.id)}>
                      {listed.status === "ready" && !known && state !== "not_read" && (
                        <span className="connect-word">
                          <StateWord file={file} listed={tracker} feed={feed} />
                        </span>
                      )}
                      {throughProwlarr(file.item) ? <BinButton what={`tracker ${name}`} onDelete={() => undefined} disabled /> : <RemoveItem kind="tracker" id={file.id} name={name} onDeleted={() => forget([file.id])} />}
                    </ConnectButton>
                  </td>
                </TableRow>
              );
            })}
            {leftOut.map(({ name, left_out }) => (
              <TableRow rowStyle="off" key={`${left_out} ${name}`}>
                <td className="row-name">{name}</td>
                <td data-label="Adapter">{PROWLARR}</td>
                <td className="row-actions">
                  <span className="tag type-small tone-bad">{SITE_LEFT_OUT[left_out]}</span>
                </td>
              </TableRow>
            ))}
            {inForm.map(({ id, input }) => {
              const item = input.config?.[0]?.item;
              const given = at(item, "name");
              const name = id === PICKED_PROWLARR ? PROWLARR : typeof given === "string" && given !== "" ? given : names.adapter(String(at(item, "adapter")));
              return (
                <TableRow rowStyle={listing.stored ? "plain" : "changed"} key={id}>
                  <td className="row-name">{name}</td>
                  <td data-label="Adapter">{id === PICKED_PROWLARR ? PROWLARR : <AdapterOf item={item} names={names} />}</td>
                  <td className="row-actions">
                    <ConnectButton name={name} known={answers[id]} connect={() => ask(id, input)}>
                      <BinButton
                        word="Remove"
                        what={id === PICKED_PROWLARR ? `${PROWLARR} connection` : `Tracker ${name}`}
                        onDelete={async () => {
                          forget([id]);
                          setList((was) => was.filter((one) => one.id !== id));
                        }}
                      />
                    </ConnectButton>
                  </td>
                </TableRow>
              );
            })}
          </tbody>
        </ColumnTable>
      )}
      {loading && <Loading />}
      {found.guard}
      {found.rows.length + found.leftOut.length > 0 && <FoundTrackers found={found} answers={answers} ask={ask} forget={forget} />}
      <SecretNamesUnder value={`tracker.${picked ?? ""}.`}>
        <HintScope value="tracker.">
          <div className="panel settings-form">
            <NewSite picked={picked} unsaved={[...list.map(({ id }) => id), ...found.ids]} onPick={setPicked} />
          </div>
        </HintScope>
      </SecretNamesUnder>
      {picked !== undefined && (
        <div className="actions form-actions">
          <ConnectButton typed={[draft.items, draft.secrets, draft.settings]} form disabled={draft.saving} connect={() => connect(picked)}>
            <ButtonSecondary disabled={draft.saving} onClick={clear}>
              Cancel
            </ButtonSecondary>
          </ConnectButton>
        </div>
      )}
      {picked !== undefined && <Refusals />}
    </form>
  );
}
