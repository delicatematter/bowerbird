// Setup's Download client and Trackers step: Next saves what both halves hold, then tests them.
import { useEffect, useRef, useState, type ReactNode, type RefObject } from "react";
import { call } from "../api";
import { BinButton } from "../bin";
import { ButtonSecondary, type Asked } from "../button";
import { Checkbox } from "../checkbox";
import { ColumnTable, type Columns } from "../columns";
import { ErrorBox, Loading, announceChange, toOperationError, useLoad } from "../common";
import { ConnectButton } from "../connect-button";
import { DraftProvider, FieldError, RequiredMark, SecretNamesUnder, stopAt, useDraft, useLeaveGuard, useSecretList } from "../fields";
import { Refusals } from "../form";
import { FormHold, useFormHold, useRefusal } from "../form-hold";
import { Help, HintScope } from "../help";
import { hardlinkRefusals } from "../hardlink-check";
import { TORZNAB, clientFilled, hasNoKey, isComplete, offerRows, offerSave, sourcesWords, urlOf, type OfferRow, type OfferTyped } from "../import-offers";
import { useKeyColumn } from "../key-column";
import { enterStays } from "../modal";
import { ListHead } from "../page-head";
import { PICKED_PROWLARR, PROWLARR, throughProwlarr } from "../prowlarr";
import { say } from "../notice";
import { askRow } from "../reach";
import { SecretBox } from "../secret-box";
import { refusedFields, saveSettings } from "../settings-save";
import { API_KEY, PASSWORD, USERNAME } from "../sign-in-with";
import { StepButtons, useStepNext } from "../step-buttons";
import { TableRow } from "../table-row";
import { idsWithSecrets, newTrackerId } from "../tracker-add";
import { trackersFailing } from "../tracker-confirm";
import { Named, useAdapterList, useNames, useTrackerList } from "../tracker-names";
import { at } from "../tree";
import type { ClientOffer, ConfigListOutput, DownloadListOutput, FeedListOutput, ImportOffers, ProwlarrTestOutput, SaveFieldError, TrackerListOutput } from "../types";
import { trackerTroubleWord, CONNECTED_LABEL, DOWNLOAD_CLIENT_NAME, NO_API_KEY, NO_CLIENT, REQUIRED, trackerOn, trackerState } from "../words";
import { ClientConnect, type useClientState } from "./Downloads";
import { HardlinkChecks, useHardlinks } from "./HardlinkChecks";
import { importRunChanged, loadImport } from "./ImportStep";
import { RemoveItem, SettingValues, useSettings } from "./SettingsBlocks";
import { ProwlarrBin } from "./ProwlarrConnection";
import { NewSite, trackerAsked } from "./TrackerPage";
import { AdapterOf, StateWord, stateAsked, switchedOn, useConfigList, useFeeds } from "./Trackers";

/** What Next does with one half: `typed` holds a value not saved yet, `save` is false where it was refused. */
type Half = { typed: boolean; save: () => Promise<boolean> };
/** `complete`: every found line can be saved. `prowlarr`: one was saved here, whose Trackers may not be listed yet. */
type TrackersHalf = Half & { complete: () => boolean; prowlarr?: boolean };
/** What each Tracker answered on this page, by its id; a Prowlarr's is under `PICKED_PROWLARR`. */
type Answers = Record<string, Asked | "asking">;

/** The Prowlarr saved, asked whether it answers. */
const prowlarrAsked = askRow(
  () =>
    call<ProwlarrTestOutput>("prowlarr_test").then(
      (answer) => ({ answer }),
      (error: unknown) => ({ failed: toOperationError(error) }),
    ),
  (answer) => answer.prowlarr,
);
const EMPTY: Half = { typed: false, save: async () => true };

export function ClientAndTrackersStep({ shown, onNext, skip }: { shown: ReturnType<typeof useClientState>; onNext: () => void; skip: ReactNode }) {
  const configured = useConfigList("tracker");
  const trackers = configured.status === "ready" ? (configured.value.kinds[0]?.items.length ?? 0) : 0;
  const hardlinks = useHardlinks();
  const next = useStepNext(onNext);
  const client = useRef<Half>(EMPTY);
  const tracker = useRef<TrackersHalf>({ ...EMPTY, complete: () => true });
  // What is typed and not saved yet, in either half.
  const [typed, setTyped] = useState({ client: false, tracker: false });
  const [held, setHeld] = useState(false);
  const [answers, setAnswers] = useState<Answers>({});
  /** The half left out, or why neither could be asked. */
  const [lacks, setLacks] = useState<string>();
  const ready = shown?.client === "ready";
  // Opened again past a client that answers, its check runs by itself.
  const asks = ready && !hardlinks.asked;
  useEffect(() => {
    if (asks) void hardlinks.run().catch(() => undefined);
  }, [asks]);
  // An edit is about to change what was left out.
  const edited = (now: Partial<typeof typed>) => {
    setTyped((was) => ({ ...was, ...now }));
    setLacks(undefined);
  };
  /** Asks a saved Tracker, or the Prowlarr, whether it answers; its line says so. */
  const ask = async (id: string): Promise<Asked> => {
    setAnswers((was) => ({ ...was, [id]: "asking" }));
    const asked = await (id === PICKED_PROWLARR ? prowlarrAsked() : trackerAsked(id));
    setAnswers((was) => ({ ...was, [id]: asked }));
    return asked;
  };
  const clientWorks = async () => {
    if (client.current.typed && !(await client.current.save())) return false;
    const { client: now } = await call<DownloadListOutput>("download_list", { limit: 1 });
    announceChange();
    if (now === "off") setLacks(NO_CLIENT);
    return now === "ready" && hardlinkRefusals(await hardlinks.run()).length === 0;
  };
  const trackersWork = async () => {
    if (tracker.current.typed && !(await tracker.current.save())) return false;
    if (tracker.current.prowlarr && !(await ask(PICKED_PROWLARR)).ok) return false;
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
      return { id: file.id, state, prowlarr: throughProwlarr(file.item) };
    });
    if (!all.some(({ state }) => state !== "off")) {
      setLacks("No Trackers");
      return false;
    }
    return (await trackersFailing(all, async (id) => (await ask(id)).ok)).length === 0;
  };
  const apply = async () => {
    setLacks(undefined);
    // Before the client is saved: nothing is, while a line lacks its key.
    if (!tracker.current.complete()) return false;
    const works = (await clientWorks()) && (await trackersWork());
    // The first line that says why, once drawn: the list may be longer than the window.
    if (!works) setTimeout(() => document.querySelector(".connect-why")?.scrollIntoView({ block: "center" }));
    return works;
  };
  const settings = useSettings();
  const imported = useLoad("import_get", loadImport, importRunChanged);
  const offers = imported.status === "ready" ? imported.value.offers : undefined;
  const filled = settings.status === "ready" ? clientFilled(offers, settings.value.values) : undefined;
  const set = (shown !== undefined && shown.client !== "off") || trackers > 0 || typed.client || typed.tracker;
  return (
    <>
      {settings.status === "loading" || imported.status === "loading" ? (
        <Loading />
      ) : (
        <DraftProvider inHead onSaved={() => undefined} suggested={filled}>
          <Client shown={shown} half={client} onTyped={(client) => edited({ client })} offer={filled && offers?.qbittorrent} />
        </DraftProvider>
      )}
      <DraftProvider inHead onSaved={() => undefined}>
        <Trackers answers={answers} ask={ask} half={tracker} onTyped={(tracker) => edited({ tracker })} onHeld={setHeld} offers={offers} loading={imported.status === "loading"} />
      </DraftProvider>
      {/* After both forms: it comes with Next, and moves neither (rule 34). */}
      <HardlinkChecks refusals={ready ? hardlinks.refusals : []} />
      {lacks && (
        <ErrorBox>
          <p>{lacks}</p>
        </ErrorBox>
      )}
      <StepButtons next={next} busy={hardlinks.running} disabled={!set || held} onNext={() => next.press(apply)} skip={skip} />
    </>
  );
}

const SAVE_PATH = "qbittorrent.save_path";

const URL_KEY = "qbittorrent.url";

/** Settings > Downloads' address and sign-in fields. `offer`: what they were filled in with. */
function Client({ shown, half, onTyped, offer }: { shown: ReturnType<typeof useClientState>; half: RefObject<Half>; onTyped: (typed: boolean) => void; offer?: ClientOffer | null }) {
  const draft = useDraft();
  const form = useRef<HTMLFormElement>(null);
  // The fields are Settings > Downloads' own, drawn once settings load.
  const settings = useSettings();
  const drawn = settings.status === "ready";
  useEffect(() => {
    if (drawn) form.current?.querySelector("input")?.focus();
  }, [drawn]);
  const typed = draft.changes > 0;
  half.current = { typed, save: draft.save };
  useEffect(() => onTyped(typed), [typed]);
  // Kept once filled in, saved too: a Reset, an edit or Next moves nothing (rule 34). Another address saved elsewhere ends it.
  const [filledIn, setFilledIn] = useState<ClientOffer>();
  if (offer && !filledIn && draft.settings[URL_KEY] === offer.url) setFilledIn(offer);
  const saved = settings.status === "ready" ? at(settings.value.values, URL_KEY) : undefined;
  const theirs = !!filledIn && (saved ?? filledIn.url) === filledIn.url;
  // Radarr and Sonarr never give it. Its `*` stays; it is refused only beside a user name, and like any
  // refusal that goes once nothing is wrong (rule 60): a client that asks no sign-in has neither.
  // A client of theirs that takes an API key asks for that instead.
  const given = (key: string) => {
    if (!theirs || key !== (filledIn?.has_key ? API_KEY : PASSWORD)) return undefined;
    return !!draft.secrets[key] || (key === PASSWORD && !draft.settings[USERNAME]);
  };
  // Drawn once refused, and kept while it is answered: with none set, qBittorrent's own may be in a Media path.
  const refused = draft.errors.some((error) => error.field === SAVE_PATH);
  const [asksFolder, setAsksFolder] = useState(false);
  if (refused && !asksFolder) setAsksFolder(true);
  return (
    <form noValidate onKeyDown={enterStays} onSubmit={(event) => event.preventDefault()} ref={form}>
      <ListHead
        title={
          <>
            Download client <span className="type-body tone-info">{DOWNLOAD_CLIENT_NAME}</span>
          </>
        }
      />
      <SettingValues page="downloads" only={[URL_KEY, USERNAME, PASSWORD, API_KEY, ...(asksFolder ? [SAVE_PATH] : [])]} given={given} />
      <ClientConnect shown={shown} />
      {/* A client that does not answer says so above already. */}
      {!(shown?.error && draft.failed?.kind === "unavailable") && <Refusals />}
    </form>
  );
}

/** The offers a person removed, or added: a reload keeps them away. */
const REMOVED = "bowerbird.setup.dismissed_offers";
const removedOffers = (): string[] => JSON.parse(sessionStorage.getItem(REMOVED) ?? "[]") as string[];

const FOUND_COLUMNS: Columns = { name: "found-trackers", widths: ["120px", "96px", null, "200px", "110px", "380px"], narrow: ["96px", "84px", null, "150px", "90px", "250px"] };
const SAVED_COLUMNS: Columns = { name: "saved-trackers", widths: ["200px", null, "560px"], narrow: ["150px", null, "400px"] };

/**
 * Each Tracker Radarr and Sonarr use, whole: its address to change and its key to type. One saved here keeps its line,
 * so a key that was refused is typed again where it stands.
 */
function useFound(offers: ImportOffers | null | undefined, saved: ConfigListOutput["kinds"][number]["items"] | undefined) {
  const settings = useSettings();
  const secrets = useSecretList();
  const adapters = useAdapterList();
  const hold = useFormHold();
  const [removed, setRemoved] = useState(removedOffers);
  const [typed, setTyped] = useState<Record<string, OfferTyped>>({});
  // By line: the id it was saved under, and what was typed then.
  const [kept, setKept] = useState<Record<string, { id: string; typed?: OfferTyped }>>({});
  const [refused, setRefused] = useState<Record<string, SaveFieldError[]>>({});
  const [saving, setSaving] = useState<string[]>([]);
  const torznab = adapters.status === "ready" ? adapters.value.adapters.find((one) => one.id === TORZNAB) : undefined;
  const all = saved && torznab && secrets.status === "ready" && settings.status === "ready" ? offerRows(offers, settings.value.values, saved.map((file) => file.item), removed, Object.keys(kept)) : [];
  const edited = (row: OfferRow) => {
    const [now, last] = [typed[row.key], kept[row.key]?.typed];
    return urlOf(row, now) !== urlOf(row, last) || (now?.api_key ?? "") !== (last?.api_key ?? "") || hasNoKey(row, now) !== hasNoKey(row, last);
  };
  const unsaved = all.filter((row) => !kept[row.key] || edited(row));
  const guard = useLeaveGuard(all.some(edited));
  const type = (row: OfferRow, now: OfferTyped) => {
    setTyped((was) => ({ ...was, [row.key]: { ...was[row.key], ...now } }));
    setRefused((was) => ({ ...was, [row.key]: [] }));
  };
  const leaveOut = (rows: OfferRow[]) => {
    const now = [...removedOffers(), ...rows.map((row) => row.key)];
    sessionStorage.setItem(REMOVED, JSON.stringify(now));
    setRemoved(now);
  };
  const drop = (row: OfferRow) => {
    leaveOut([row]);
    setKept((was) => Object.fromEntries(Object.entries(was).filter(([key]) => key !== row.key)));
  };
  /** Each line's Tracker id once all are saved; undefined where one was refused, which saves none (rule 60). */
  const save = async (rows: OfferRow[]): Promise<Record<string, string> | undefined> => {
    if (!torznab) return undefined;
    const taken = [...(saved ?? []).map((file) => file.id), ...Object.values(kept).map(({ id }) => id), ...(secrets.status === "ready" ? idsWithSecrets(secrets.value.secrets.map((secret) => secret.name)) : [])];
    const sent = rows.map((row) => {
      const id = !row.tracker ? PICKED_PROWLARR : (kept[row.key]?.id ?? newTrackerId(row.name, TORZNAB, taken));
      taken.push(id);
      return { row, id, input: offerSave(row, typed[row.key], id, torznab) };
    });
    const before = kept;
    setSaving(rows.map((row) => row.key));
    // Ahead of its answer: the lists may be read again first, and would show it twice.
    setKept((was) => ({ ...was, ...Object.fromEntries(sent.map(({ row, id }) => [row.key, { id, typed: typed[row.key] }])) }));
    try {
      await saveSettings({
        values: Object.assign({}, ...sent.map(({ input }) => input.values)),
        config: sent.flatMap(({ input }) => input.config ?? []),
        secrets: Object.assign({}, ...sent.map(({ input }) => input.secrets)),
      });
    } catch (thrown) {
      setKept(before);
      const errors = refusedFields(thrown);
      if (errors.length === 0) throw thrown;
      setRefused((was) => ({ ...was, ...Object.fromEntries(sent.map(({ row, id }) => [row.key, errors.filter((error) => (row.tracker ? error.id === id : error.kind == null))])) }));
      return undefined;
    } finally {
      setSaving([]);
    }
    leaveOut(rows);
    announceChange();
    return Object.fromEntries(sent.map(({ row, id }) => [row.key, id]));
  };
  /** Whether Next can save every line, or it stops at the first that lacks something. */
  const complete = () => {
    if (unsaved.every((row) => isComplete(row, typed[row.key]))) return true;
    hold.attempt(true);
    setTimeout(stopAt); // Once React has drawn the refusals.
    return false;
  };
  const saveAll = async () => {
    if (unsaved.length > 0 && !(await save(unsaved))) return false;
    hold.attempt(false);
    return true;
  };
  const keyLabel = torznab?.variables.find((one) => one.name === "api_key")?.label ?? "";
  const held = (hold.tried && hold.held) || all.some((row) => refused[row.key]?.length);
  return { rows: all, adapter: torznab?.name, hold, typed, kept, edited, held, keyLabel, refused, saving, unsaved, type, drop, save, complete, saveAll, guard };
}

type Found = ReturnType<typeof useFound>;
type Asking = { answers: Answers; ask: (id: string) => Promise<Asked> };

function FoundTrackers({ found, ...asking }: { found: Found } & Asking) {
  return (
    <FormHold hold={found.hold}>
      <ColumnTable columns={FOUND_COLUMNS} className="stack found-trackers">
        <thead>
          <TableRow rowStyle="head">
            <th>Name</th>
            <th>Adapter</th>
            <th>Address</th>
            <th>
              {found.keyLabel}
              <RequiredMark when />
            </th>
            <th>Found In</th>
            <th />
          </TableRow>
        </thead>
        <tbody>
          {found.rows.map((row) => (
            <FoundLine key={row.key} row={row} found={found} {...asking} />
          ))}
        </tbody>
      </ColumnTable>
    </FormHold>
  );
}

function FoundLine({ row, found, answers, ask }: { row: OfferRow; found: Found } & Asking) {
  const typed = found.typed[row.key];
  const url = typed?.url ?? row.url;
  const key = typed?.api_key ?? "";
  const keyless = hasNoKey(row, typed);
  const [noUrl, leaveUrl] = useRefusal(url.trim() === "" ? REQUIRED : undefined, url);
  const [noKey, leaveKey] = useRefusal(!keyless && key === "" ? REQUIRED : undefined, key);
  const errors = found.refused[row.key] ?? [];
  const atUrl = errors.filter(({ field }) => field.endsWith("url"));
  const said = (own: string | undefined, theirs: SaveFieldError[]) => [...(own ? [own] : []), ...theirs.map(({ message }) => message)].map((message) => <FieldError key={message}>{message}</FieldError>);
  const id = found.kept[row.key]?.id;
  const edited = found.edited(row);
  const connect = async (): Promise<Asked | undefined> => {
    if (id !== undefined && !edited) return ask(id);
    try {
      const saved = await found.save([row]);
      return saved ? await ask(saved[row.key]!) : undefined;
    } catch (error: unknown) {
      return { ok: false, reason: toOperationError(error).message };
    }
  };
  return (
    <TableRow rowStyle={edited || found.saving.includes(row.key) ? "changed" : "plain"}>
      <td className="row-name">{row.name}</td>
      <td data-label="Adapter">{row.tracker ? found.adapter : PROWLARR}</td>
      <td data-label="Address" onBlur={leaveUrl}>
        <input type="text" className="text-long" inputMode="url" spellCheck={false} aria-label={`${row.name} address`} value={url} onChange={(event) => found.type(row, { url: event.target.value })} />
        {said(noUrl, atUrl)}
      </td>
      <td data-label={`${found.keyLabel}${keyless ? "" : " *"}`} onBlur={leaveKey}>
        <SecretBox label={`${row.name} ${found.keyLabel}`} stored={false} typed={key} disabled={keyless} onType={(api_key) => found.type(row, { api_key })} />
        {row.tracker && (
          <span className="switch-word">
            <Checkbox type="inside-table-row" on={keyless} label={`${row.name}: ${NO_API_KEY}`} onChange={(no_key) => found.type(row, { no_key, api_key: "" })} />
            {NO_API_KEY}
          </span>
        )}
        {said(noKey, errors.filter((error) => !atUrl.includes(error)))}
      </td>
      <td data-label="Found In">{sourcesWords(row.from)}</td>
      <td className="row-actions">
        <ConnectButton name={row.name} typed={typed} disabled={!isComplete(row, typed) || errors.length > 0} known={id === undefined || edited ? undefined : answers[id]} connect={connect}>
          {id === undefined ? (
            <BinButton word="Remove" what={row.name} onDelete={async () => found.drop(row)} />
          ) : row.tracker ? (
            <BinButton
              what={`Tracker ${row.name}`}
              onDelete={async () => {
                await saveSettings({ config: [{ kind: "tracker", id, item: null }] });
                found.drop(row);
              }}
            />
          ) : (
            <ProwlarrBin onDeleted={() => found.drop(row)} />
          )}
        </ConnectButton>
      </td>
    </TableRow>
  );
}

/** Each Tracker saved, those Radarr and Sonarr use, then Settings > Trackers' Site form for one more: Connect saves it, and one that answers joins the list. */
function Trackers({ half, onTyped, onHeld, offers, loading, answers, ask }: { half: RefObject<TrackersHalf>; onTyped: (typed: boolean) => void; /** A found line shows a refusal. */ onHeld: (held: boolean) => void; offers?: ImportOffers | null; loading: boolean } & Asking) {
  const listed = useTrackerList();
  const configured = useConfigList("tracker");
  const feeds = useFeeds();
  const names = useNames();
  const draft = useDraft();
  const [picked, setPicked] = useState<string>();
  const form = useRef<HTMLFormElement>(null);
  useKeyColumn(form);
  const stored = configured.status === "ready" ? (configured.value.kinds[0]?.items ?? []) : undefined;
  const found = useFound(offers, stored);
  // One on a found line or in the form below shows there alone.
  const elsewhere = [picked, ...Object.values(found.kept).map(({ id }) => id)];
  const saved = (stored ?? []).filter((file) => !elsewhere.includes(file.id));
  const edited = draft.changes > 0;
  const typed = edited || found.unsaved.length > 0;
  useEffect(() => onTyped(typed), [typed]);
  useEffect(() => onHeld(found.held), [found.held]);
  const answered = picked === undefined ? undefined : answers[picked];
  const works = !edited && typeof answered === "object" && answered.ok;
  // It is in the list above now, and the form is free for one more.
  useEffect(() => {
    if (!works || !picked) return;
    say({ word: CONNECTED_LABEL, name: picked === PICKED_PROWLARR ? PROWLARR : names.tracker(picked) });
    setPicked(undefined);
  }, [works]);
  half.current = {
    typed,
    complete: found.complete,
    save: async () => (await found.saveAll()) && (!edited || (await draft.save(true))),
    prowlarr: elsewhere.includes(PICKED_PROWLARR),
  };
  const connect = async (id: string) => (edited && !(await draft.save(true)) ? undefined : ask(id));
  const clear = () => {
    draft.cancel();
    setPicked(undefined);
  };
  return (
    <form ref={form} noValidate onKeyDown={enterStays} onSubmit={(event) => event.preventDefault()}>
      <ListHead
        title={
          <>
            Trackers <Help tip="setup.trackers" about="Trackers" />
          </>
        }
      />
      {saved.length > 0 && (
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
              const tracker = listed.status === "ready" ? listed.value.trackers.find((t) => t.id === file.id) : undefined;
              const feed = feeds.status === "ready" ? feeds.value.feeds.find((f) => f.indexer_id === file.id) : undefined;
              const state = trackerState(tracker, feed, switchedOn(file.item), !!trackerTroubleWord(file));
              const known = answers[file.id] ?? stateAsked(state, feed);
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
                      {throughProwlarr(file.item) ? <BinButton what={`Tracker ${name}`} onDelete={() => undefined} disabled /> : <RemoveItem kind="tracker" id={file.id} name={name} />}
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
      {found.rows.length > 0 && <FoundTrackers found={found} answers={answers} ask={ask} />}
      <SecretNamesUnder value={`tracker.${picked ?? ""}.`}>
        <HintScope value="tracker.">
          <div className="panel settings-form">
            <NewSite picked={picked} onPick={setPicked} />
          </div>
        </HintScope>
      </SecretNamesUnder>
      {picked !== undefined && (
        <div className="actions form-actions">
          <ConnectButton typed={[draft.items, draft.secrets, draft.settings]} form disabled={draft.saving} known={edited ? undefined : answered} connect={() => connect(picked)}>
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
