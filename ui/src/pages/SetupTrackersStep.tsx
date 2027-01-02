// Setup's Trackers step: each Connect tests one Tracker, by itself on a line found with all it needs. One that answered waits in the list, and Next saves the whole list.
import { useEffect, useRef, useState, type ReactNode, type RefObject } from "react";
import { AddressCell } from "../address-cell";
import { call } from "../api";
import { BinButton } from "../bin";
import { ButtonSecondary, type Asked } from "../button";
import { Checkbox } from "../checkbox";
import { ColumnTable, Th, type Columns } from "../columns";
import { ErrorBox, Loading, announceChange, failedRead, toOperationError, useLoad } from "../common";
import { ConnectButton } from "../connect-button";
import { DraftProvider, FieldError, RequiredMark, SecretNamesUnder, useDraft, useLeaveGuard, useSecretList } from "../fields";
import { Refusals } from "../form";
import { FormHold, useRefusal } from "../form-hold";
import { type AnyText, freeText, type FreeText } from "../free-text";
import { Help, HintScope } from "../help";
import { saveInput } from "../draft";
import { connectsItself, directRows, hasNoKey, isComplete, keyOf, keysOf, listedWith, offerRows, otherRows, offerSave, saveOfAll, sourcesWords, unsavedTrackers, urlOf, type DirectRow, type OfferRow, type OfferTyped, type Unsaved } from "../import-offers";
import { useKeyColumn } from "../key-column";
import { enterStays } from "../modal";
import { isConnected, readUntil, trackersConnected, type Connection } from "../onboarding";
import { PageHead } from "../page-head";
import { PICKED_PROWLARR, PROWLARR, prowlarrTyped, prowlarrUrl, throughProwlarr } from "../prowlarr";
import { SecretBox } from "../secret-box";
import { refusedFields, saveSettings } from "../settings-save";
import { StepButtons, useStepNext } from "../step-buttons";
import { TableRow } from "../table-row";
import { directDraft, idsWithSecrets, newTrackerId } from "../tracker-add";
import { trackersFailing } from "../tracker-confirm";
import { configApplied } from "../live";
import { at } from "../tree";
import { Named, useAdapterList, useNames, useTrackerList } from "../tracker-names";
import type { ConfigListOutput, ConfigSchemaOutput, FeedListOutput, ImportGetOutput, ImportOffers, SaveFieldError, ScheduleListOutput, SettingsSaveInput, TrackerListOutput } from "../types";
import type { Off } from "../want-actions";
import { CHECKING_LABEL, COMES_BACK, trackerTroubleWord, INDEXER_LEFT_OUT, siteLeftOut, NO_API_KEY, REQUIRED, trackerOn, trackerState } from "../words";
import { importRunChanged } from "./ImportStep";
import { ProwlarrBin } from "./ProwlarrConnection";
import { RemoveItem, useSettings } from "./SettingsBlocks";
import { NewSite, TrackerGoes, inputAsked, trackerAsked, type OnSites } from "./TrackerPage";
import { AdapterOf, MOVE_HERE, StateWord, stateAsked, switchedOn, useConfigList, useFeeds } from "./Trackers";

/** What each Tracker answered on this page, by its id; a Prowlarr's is under `PICKED_PROWLARR`. */
type Answers = Record<string, Asked | "asking">;

const SYNC = "prowlarr_sync";

/** Waits until the Prowlarr's sites are Trackers here; false once the step is left, or when it could not be read. Its save starts the run; `again` starts one more. `onFailed` is told why it could not be read. */
async function prowlarrRead(again: boolean, stands: () => boolean, onFailed: (reason: FreeText) => void): Promise<boolean> {
  if (again) await call("schedule_run", { schedule_id: SYNC });
  const run = await readUntil(
    async () => (await call<ScheduleListOutput>("schedule_list")).schedules.find(({ name }) => name === SYNC)?.runs[0],
    (last) => !!last?.finished_at,
    stands,
    () => new Promise((done) => setTimeout(done, 500)),
  );
  if (run?.failed) {
    onFailed(run.outcome ?? freeText(""));
    return false;
  }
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
  const [sites, setSites] = useState<Sites>(NO_SITES);
  const counts = useRef<Counted>({ given: "" });
  /** Asks a typed one. A Prowlarr also gives the sites it would bring in beside the Trackers of now. */
  const askInput = (id: string, input: SettingsSaveInput) => {
    const { given, ...unsaved } = counts.current;
    return inputAsked(id, input, unsaved, (found) => setSites({ ...found, given }));
  };
  /** Asks a saved Tracker, or with `input` one not saved, whether it answers; its line says so. */
  const ask = async (id: string, input?: SettingsSaveInput): Promise<Asked> => {
    setAnswers((was) => ({ ...was, [id]: "asking" }));
    const asked = await (input ? askInput(id, input) : trackerAsked(id));
    // Deleted meanwhile, it has no answer to keep.
    setAnswers((was) => (was[id] === "asking" ? { ...was, [id]: asked } : was));
    return asked;
  };
  /** One added again under the name of one deleted is asked itself. */
  const forget = (ids: string[]) => {
    setAnswers((was) => Object.fromEntries(Object.entries(was).filter(([id]) => !ids.includes(id))));
    if (ids.includes(PICKED_PROWLARR)) setSites(NO_SITES);
  };
  const onAsked = (id: string, asked: Asked) => setAnswers((was) => ({ ...was, [id]: asked }));
  /** Lists what the form tested. */
  const add = (one: Unsaved, asked: Asked) => {
    setList((was) => listedWith(was, one));
    onAsked(one.id, asked);
  };
  const leaveOut = (keys: string[]) => {
    const now = [...removedOffers(), ...keys];
    sessionStorage.setItem(REMOVED, JSON.stringify(now));
    setRemoved(now);
  };
  const fresh = list.filter((one) => !one.saved);
  const saveList = async () => {
    if (fresh.length > 0) await saveSettings(saveOfAll(fresh));
    leaveOut(list.flatMap(({ line }) => line ?? []));
    setStored(true);
    announceChange();
  };
  const trackersWork = async () => {
    const [config, listed, feeds] = await Promise.all([
      call<ConfigListOutput>("config_list", { kind: "tracker" }),
      call<TrackerListOutput>("tracker_list"),
      call<FeedListOutput>("feed_list"),
    ]);
    const all = (config.kinds[0]?.items ?? []).map((file) => {
      const seen = listed.trackers.find((one) => one.id === file.id);
      const state = trackerState(
        seen,
        feeds.feeds.find((one) => one.tracker_id === file.id),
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
    let read = true;
    try {
      if (answers[PICKED_PROWLARR]) {
        read = false;
        read = await prowlarrRead(!fresh.some(({ id }) => id === PICKED_PROWLARR), next.stands, (reason) => onAsked(PICKED_PROWLARR, { ok: false, reason }));
      }
      works = read && (await trackersWork());
    } finally {
      // Its lines are those of saved Trackers from here on. Until the Prowlarr was read they stay as they are, as only its own has its sites.
      if (!works) {
        setList(read ? [] : list.map((one) => ({ ...one, saved: true })));
        setStored(false);
      }
    }
    // The first line that says why, once drawn: the list may be longer than the window.
    if (!works) setTimeout(() => document.querySelector(".connect-why")?.scrollIntoView({ block: "center" }));
    return works;
  };
  const trackers = fresh.filter(({ line }) => line === undefined).flatMap(({ input }) => (input.config ?? []).map(({ item }) => item));
  const imported = useLoad(`import_get ${JSON.stringify(trackers)}`, () => call<ImportGetOutput>("import_get", { trackers }), (change) => importRunChanged(change) || configApplied(change));
  // One more in the form asks anew, and the lines stay meanwhile.
  const last = useRef<ImportGetOutput>(undefined);
  if (imported.status === "ready") last.current = imported.value;
  // All that the step's parts read. They are drawn once it is in, so each finds it and only this place has a failed one.
  const reads = [useTrackerList(), useConfigList("tracker"), useFeeds(), useAdapterList(), useSecretList(), useSettings(), useLoad("config_schema", () => call<ConfigSchemaOutput>("config_schema", {}), false)];
  const failed = failedRead(imported, ...reads);
  const shown = last.current && reads.every(({ status }) => status === "ready");
  return (
    <>
      <PageHead
        title={
          <>
            Trackers <Help tip="setup.trackers" about="Trackers" />
          </>
        }
      />
      {shown ? (
        <DraftProvider inHead onSaved={() => undefined}>
          <Trackers answers={answers} ask={ask} forget={forget} listing={{ list, setList, stored, add, removed, leaveOut, sites, counts, askInput }} onTyped={() => setLacks(undefined)} onGiven={setGiven} applying={next.mark !== undefined} offers={last.current?.offers} />
        </DraftProvider>
      ) : (
        !failed && <Loading />
      )}
      {failed && <ErrorBox error={failed} />}
      {lacks && (
        <ErrorBox>
          <p>{lacks}</p>
        </ErrorBox>
      )}
      <StepButtons next={next} now={{ given, asking: !shown || !!failed }} onNext={() => next.press(apply)} skip={skip} />
    </>
  );
}

/** The offers a person removed, or saved: a reload keeps them away. */
const REMOVED = "bowerbird.setup.dismissed_offers";
const removedOffers = (): string[] => JSON.parse(sessionStorage.getItem(REMOVED) ?? "[]") as string[];

/** The Adapter column has room for Move to Bowerbird before it is there. All six stand whatever the lines need, or each line that comes or goes would move the others' cells (D10). The last holds why a Connect failed, in two lines, no taller than a field. */
const FOUND_COLUMNS: Columns = { name: "found-trackers", widths: ["150px", "234px", null, "180px", "160px", "340px"], narrow: ["126px", "164px", null, "150px", "90px", "200px"] };
const SAVED_COLUMNS: Columns = { name: "saved-trackers", widths: ["200px", null, "560px"], narrow: ["150px", null, "400px"] };

type Listing = {
  list: Unsaved[];
  setList: (next: (was: Unsaved[]) => Unsaved[]) => void;
  stored: boolean;
  add: (one: Unsaved, asked: Asked) => void;
  /** The keys of the offers left out. */
  removed: string[];
  leaveOut: (keys: string[]) => void;
  sites: Sites;
  counts: RefObject<Counted>;
  askInput: (id: string, input: SettingsSaveInput) => Promise<Asked>;
};

/** What a Prowlarr counts as saved. `given`: that and what is saved, in one text. */
type Counted = Partial<ReturnType<typeof unsavedTrackers>> & { given: string };
/** Those the Prowlarr would bring in, as it last answered for `given`. */
type Sites = Parameters<OnSites>[0] & { given: string };
const NO_SITES: Sites = { direct: [], others: [], given: "" };

/**
 * Each Tracker Radarr and Sonarr use, whole: its address to change and its keys to type. One tested keeps its line,
 * so a key that was refused is typed again where it stands.
 */
function useFound(offers: ImportOffers | null | undefined, saved: ConfigListOutput["kinds"][number]["items"] | undefined, { list, setList, stored, removed, leaveOut, sites, counts }: Listing, ask: Asking["ask"], answer: Answers[string] | undefined, picked: string | undefined, onPick: (id: string) => void) {
  const draft = useDraft();
  const settings = useSettings();
  const secrets = useSecretList();
  const adapters = useAdapterList();
  const [typed, setTyped] = useState<Record<string, OfferTyped>>({});
  const [refused, setRefused] = useState<Record<string, SaveFieldError[]>>({});
  // By line, ahead of any draw: lines connect at the same time, and two may have one name.
  const ids = useRef<Record<string, string>>({});
  const here = adapters.status === "ready" ? adapters.value.adapters : [];
  const lineOf = (row: OfferRow) => list.find(({ line }) => line === row.key);
  const inForm = list.filter(({ line }) => line === undefined);
  const ready = saved && adapters.status === "ready" && secrets.status === "ready" && settings.status === "ready";
  const all = (ready ? offerRows(offers, settings.value.values, here, removed, list.flatMap(({ line }) => line ?? [])) : []).filter(({ adapter }) => adapter || !inForm.some(({ id }) => id === PICKED_PROWLARR));
  const differs = (row: OfferRow, last: OfferTyped | undefined) => {
    const now = typed[row.key];
    return urlOf(row, now) !== urlOf(row, last) || keysOf(row).some(({ name }) => keyOf(now, name) !== keyOf(last, name)) || hasNoKey(row, now) !== hasNoKey(row, last);
  };
  /** Since it was tested, or found. */
  const edited = (row: OfferRow) => differs(row, lineOf(row)?.typed);
  /** Since it was saved, or found. */
  const changed = (row: OfferRow) => (lineOf(row)?.saved ? edited(row) : differs(row, undefined));
  /** Next has it to save. */
  const waits = (row: OfferRow) => !stored && ((!!lineOf(row) && !lineOf(row)?.saved) || changed(row));
  const guard = useLeaveGuard(!stored && (inForm.some((one) => !one.saved) || all.some(changed)));
  const type = (row: OfferRow, now: OfferTyped) => {
    setTyped((was) => ({ ...was, [row.key]: { ...was[row.key], ...now } }));
    setRefused((was) => ({ ...was, [row.key]: [] }));
  };
  const drop = (row: OfferRow) => {
    leaveOut([row.key]);
    setList((was) => was.filter(({ line }) => line !== row.key));
  };
  const taken = () => [...(saved ?? []).map((file) => file.id), ...list.map(({ id }) => id), ...(picked ? [picked] : []), ...Object.values(ids.current), ...(secrets.status === "ready" ? idsWithSecrets(secrets.value.secrets.map((secret) => secret.name)) : [])];
  /** The line as it would be saved, listed for Next; undefined where a save would refuse it, which its fields then say (rule 60). */
  const check = async (row: OfferRow): Promise<Unsaved | undefined> => {
    const id = !row.adapter ? PICKED_PROWLARR : (ids.current[row.key] ??= newTrackerId(row.name, row.adapter.id, taken()));
    const one = { id, line: row.key, typed: typed[row.key], input: offerSave(row, typed[row.key], id) };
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
  const theirs = list.find(({ id }) => id === PICKED_PROWLARR);
  const unsaved = unsavedTrackers(list, all);
  const given = JSON.stringify([unsaved, saved]);
  if (ready) counts.current = { ...unsaved, given };
  // Another Tracker in the list, or one saved meanwhile, can read one of its sites.
  const outdated = ready && !stored && theirs && typeof answer === "object" && answer.ok && sites.given !== given ? theirs : undefined;
  useEffect(() => {
    if (outdated) void ask(outdated.id, outdated.input);
  }, [outdated, given]);
  // The last ones it gave stay while it is asked again, and when that fails (D10).
  const listsSites = ready && theirs;
  const direct = listsSites ? directRows(sites.direct, here) : [];
  const names = [...(saved ?? []).map(({ item }) => item), ...list.flatMap(({ input }) => (input.config ?? []).map(({ item }) => item))].map((item) => String(at(item, "name")));
  const others = listsSites ? otherRows(sites.direct, sites.others, here, [...names, ...all.map(({ name }) => name)]) : [];
  // Next brings them in one by one, and they stay drawn until the next step opens.
  const drawn = useRef({ direct, others });
  if (!stored) drawn.current = { direct, others };
  /** Fills the form with the site; a key Prowlarr does not give is left to type. */
  const fillForm = (row: DirectRow) => {
    const id = newTrackerId(row.name, row.adapter.id, taken());
    const held = { name: row.name, ...(row.search_for.length > 0 && { search_for: row.search_for }) };
    // That Prowlarr is not saved yet.
    const from = theirs ? { prowlarr: row.prowlarr, ...prowlarrTyped(theirs.input) } : undefined;
    const { item, secrets: given } = directDraft(id, held, row.adapter, row.direct, from);
    draft.setItem("tracker", id, item, undefined);
    for (const [name, key] of Object.entries(given)) draft.setSecret(name, key);
    onPick(id);
    setTimeout(() => document.querySelector(".settings-form")?.scrollIntoView({ block: "center" }));
  };
  const formFree = picked === undefined && draft.changes === 0;
  // Until Prowlarr was read again, the list still has a site that just became a Tracker.
  const moveOff: Off | undefined = !formFree ? { tip: "setup.form_used" } : typeof answer === "object" && !answer.ok ? { tip: "tracker.connect_first" } : sites.given !== given ? { text: CHECKING_LABEL } : undefined;
  return { rows: all, ...drawn.current, fillForm, moveOff, listsProwlarr: !!theirs, leftOut: (ready && offers?.left_out) || [], ids: Object.values(ids.current), typed, lineOf, edited, waits, connected: ready && prowlarrUrl(settings.value.values) !== undefined, refused, type, drop, check, guard };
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
            <Th tip={found.direct.length > 0 ? "tracker.move" : undefined}>Adapter</Th>
            <th>
              Address
              <RequiredMark when={found.rows.length > 0} />
            </th>
            <th>
              Keys
              <RequiredMark when={found.rows.length > 0} />
            </th>
            <th>{found.rows.length + found.leftOut.length > 0 && "From"}</th>
            <th />
          </TableRow>
        </thead>
        <tbody>
          {found.rows.map((row) => (
            <FoundLine key={row.key} row={row} found={found} {...asking} />
          ))}
          {found.direct.map((row) => (
            <TableRow rowStyle="plain" key={row.prowlarr}>
              <td className="row-name">{row.name}</td>
              <td data-label="Adapter">
                <span className="adapter-pick">
                  {PROWLARR}
                  <ButtonSecondary label={`${MOVE_HERE}: ${row.name}`} off={found.moveOff} onClick={() => found.fillForm(row)}>
                    {MOVE_HERE}
                  </ButtonSecondary>
                </span>
              </td>
              <AddressCell url={row.direct.url} />
              <td />
              <td />
              <td />
            </TableRow>
          ))}
          {found.others.map(({ name, url, left_out, tracker }, at) => (
            <TableRow rowStyle={left_out ? "off" : "plain"} key={`${at} ${name}`}>
              <td className="row-name">{name}</td>
              <td data-label="Adapter">{PROWLARR}</td>
              {left_out ? (
                <td>
                  <span className="tag type-small tone-bad">{siteLeftOut(left_out, tracker)}</span>
                </td>
              ) : url ? (
                <AddressCell url={url} />
              ) : (
                <td />
              )}
              <td />
              <td />
              <td />
            </TableRow>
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
  const keyless = hasNoKey(row, typed);
  const [noUrl, leaveUrl] = useRefusal(url.trim() === "" ? REQUIRED : undefined, url);
  const keys = keysOf(row);
  const errors = found.refused[row.key] ?? [];
  const at = (name: string) => errors.filter(({ field }) => field.split(".").at(-1) === name);
  const elsewhere = errors.filter((error) => !["url", ...keys.map(({ name }) => name)].some((name) => at(name).includes(error)));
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
  const drop = () => {
    if (tested) forget([tested.id]);
    found.drop(row);
  };
  return (
    <TableRow rowStyle={found.waits(row) ? "changed" : "plain"}>
      <td className="row-name">{row.name}</td>
      <td data-label="Adapter">{row.adapter?.name ?? PROWLARR}</td>
      <td data-label="Address *" onBlur={leaveUrl}>
        <input type="text" className="text-long" inputMode="url" spellCheck={false} aria-label={`${row.name} address`} value={url} onChange={(event) => found.type(row, { url: event.target.value })} />
        <Said own={noUrl} theirs={at("url")} />
      </td>
      <td data-label={`Keys${keyless || keys.length === 0 ? "" : " *"}`}>
        {keys.map(({ name, label, help }) => (
          <FoundKey key={name} row={row} label={label} help={help} named={!!row.adapter && !row.tracker} off={keyless} typed={keyOf(typed, name)} errors={at(name)} onType={(key) => found.type(row, { keys: { ...typed?.keys, [name]: key } })} />
        ))}
        {row.tracker && (
          <label className="switch-word">
            <Checkbox type="inside-table-row" on={keyless} label={`${row.name}: ${NO_API_KEY}`} onChange={(no_key) => found.type(row, { no_key, keys: {} })} />
            {NO_API_KEY}
          </label>
        )}
        <Said theirs={elsewhere} />
      </td>
      <td data-label="From">{sourcesWords(row.from)}</td>
      <td className="row-actions">
        <ConnectButton name={row.name} itself={connectsItself(row, typed, tested !== undefined)} typed={typed} disabled={!isComplete(row, typed) || errors.length > 0} known={!tested || edited ? undefined : answers[tested.id]} connect={connect}>
          {!row.adapter && found.connected ? (
            <ProwlarrBin onDeleted={drop} />
          ) : tested?.saved ? (
            <RemoveItem kind="tracker" id={tested.id} name={row.name} text={<TrackerGoes prowlarr={found.listsProwlarr} />} onDeleted={drop} />
          ) : (
            <BinButton word="Remove" what={row.adapter ? `tracker ${row.name}` : `${PROWLARR} connection`} onDelete={async () => drop()} text={row.adapter && found.listsProwlarr ? COMES_BACK : undefined} />
          )}
        </ConnectButton>
      </td>
    </TableRow>
  );
}

function Said({ own, theirs }: { own?: string; theirs: SaveFieldError[] }) {
  return [...(own ? [own as AnyText] : []), ...theirs.map(({ message }) => message)].map((message, index) => <FieldError key={index}>{message}</FieldError>);
}

/** One key's box. `named`: its label shows, as an Adapter may ask for more than one. */
function FoundKey(props: { row: OfferRow; label: string; help?: string | null; named: boolean; off: boolean; typed: string; errors: SaveFieldError[]; onType: (key: string) => void }) {
  const { row, label, help, off, typed } = props;
  const [none, leave] = useRefusal(!off && typed === "" ? REQUIRED : undefined, typed);
  return (
    <div className={props.named ? "found-key" : undefined} onBlur={leave}>
      {props.named && (
        <span className="muted type-small">
          {label} {help && <Help text={help} about={label} />}
        </span>
      )}
      <SecretBox label={`${row.name} ${label}`} stored={false} typed={typed} disabled={off} onType={props.onType} />
      <Said own={none} theirs={props.errors} />
    </div>
  );
}

/** Each Tracker saved or tested in the form, those Radarr and Sonarr use, then Settings > Trackers' Site form for one more: one that answers its Connect joins the list. */
function Trackers({ onTyped, onGiven, applying, offers, answers, ask, forget, listing }: { listing: Listing; onTyped: () => void; /** Whether what is listed is connected. */ onGiven: (given: boolean) => void; /** Next is at work: nothing here can be pressed. */ applying: boolean; offers?: ImportOffers | null } & Asking) {
  const listed = useTrackerList();
  const configured = useConfigList("tracker");
  const feeds = useFeeds();
  const names = useNames();
  const draft = useDraft();
  const [picked, setPicked] = useState<string>();
  const form = useRef<HTMLFormElement>(null);
  useKeyColumn(form);
  const stored = configured.status === "ready" ? (configured.value.kinds[0]?.items ?? []) : undefined;
  const found = useFound(offers, stored, listing, ask, answers[PICKED_PROWLARR], picked, setPicked);
  const { list, setList, add } = listing;
  const inForm = list.filter(({ line }) => line === undefined);
  const listsProwlarr = list.some(({ id }) => id === PICKED_PROWLARR);
  // Once Next saved the list, what it brought in is not drawn twice.
  const drawn = useRef(stored);
  if (!listing.stored) drawn.current = stored;
  const saved = (drawn.current ?? []).filter((file) => !list.some(({ id }) => id === file.id));
  const leftOut = listed.status === "ready" && !listsProwlarr ? listed.value.left_out : [];
  const edited = draft.changes > 0;
  const typed = edited || found.rows.some((row) => !found.lineOf(row) || found.edited(row));
  useEffect(onTyped, [typed]);
  /** What a saved Tracker's line shows. */
  const lineOf = (file: NonNullable<typeof stored>[number]) => {
    const tracker = listed.status === "ready" ? listed.value.trackers.find((t) => t.id === file.id) : undefined;
    const feed = feeds.status === "ready" ? feeds.value.feeds.find((f) => f.tracker_id === file.id) : undefined;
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
    const asked = await listing.askInput(id, input);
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
  return (
    <form ref={form} noValidate onKeyDown={enterStays} onSubmit={(event) => event.preventDefault()}>
      <fieldset className="setup-trackers" disabled={applying}>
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
                      {throughProwlarr(file.item) ? <BinButton what={`tracker ${name}`} onDelete={() => undefined} off={{ tip: "tracker.from_prowlarr" }} /> : <RemoveItem kind="tracker" id={file.id} name={name} text={<TrackerGoes prowlarr={listsProwlarr} />} onDeleted={() => forget([file.id])} />}
                    </ConnectButton>
                  </td>
                </TableRow>
              );
            })}
            {leftOut.map(({ name, left_out, tracker }) => (
              <TableRow rowStyle="off" key={`${left_out} ${name}`}>
                <td className="row-name">{name}</td>
                <td data-label="Adapter">{PROWLARR}</td>
                <td className="row-actions">
                  <span className="tag type-small tone-bad">{siteLeftOut(left_out, tracker)}</span>
                </td>
              </TableRow>
            ))}
            {inForm.map(({ id, input, saved }) => {
              const item = input.config?.[0]?.item;
              const given = at(item, "name");
              const name = id === PICKED_PROWLARR ? PROWLARR : typeof given === "string" && given !== "" ? given : names.adapter(String(at(item, "adapter")));
              const drop = () => {
                forget([id]);
                setList((was) => was.filter((one) => one.id !== id));
              };
              return (
                <TableRow rowStyle={listing.stored || saved ? "plain" : "changed"} key={id}>
                  <td className="row-name">{name}</td>
                  <td data-label="Adapter">{id === PICKED_PROWLARR ? PROWLARR : <AdapterOf item={item} names={names} />}</td>
                  <td className="row-actions">
                    <ConnectButton name={name} known={answers[id]} connect={() => ask(id, input)}>
                      {id === PICKED_PROWLARR && found.connected ? (
                        <ProwlarrBin onDeleted={drop} />
                      ) : saved ? (
                        <RemoveItem kind="tracker" id={id} name={name} text={<TrackerGoes prowlarr={listsProwlarr} />} onDeleted={drop} />
                      ) : (
                        <BinButton word="Remove" what={id === PICKED_PROWLARR ? `${PROWLARR} connection` : `tracker ${name}`} onDelete={async () => drop()} text={id !== PICKED_PROWLARR && listsProwlarr ? COMES_BACK : undefined} />
                      )}
                    </ConnectButton>
                  </td>
                </TableRow>
              );
            })}
          </tbody>
        </ColumnTable>
      )}
      {found.guard}
      {found.rows.length + found.direct.length + found.others.length + found.leftOut.length > 0 && <FoundTrackers found={found} answers={answers} ask={ask} forget={forget} />}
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
      </fieldset>
    </form>
  );
}
