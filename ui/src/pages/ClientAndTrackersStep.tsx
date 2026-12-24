// Setup's Download client and Trackers step: Next saves what both halves hold, then tests them.
import { useEffect, useRef, useState, type ReactNode, type RefObject } from "react";
import { call } from "../api";
import { BinButton } from "../bin";
import { ButtonSecondary } from "../button";
import { ColumnTable, type Columns } from "../columns";
import { ErrorBox, Loading, announceChange, toOperationError, useLoad } from "../common";
import { DraftProvider, FieldError, SecretNamesUnder, useDraft, useLeaveGuard, useSecretList } from "../fields";
import { Refusals } from "../form";
import { Help, HintScope } from "../help";
import { hardlinkRefusals } from "../hardlink-check";
import { TORZNAB, clientFilled, isComplete, needsKey, offerRows, offerSave, sourcesWords, type OfferRow, type OfferTyped } from "../import-offers";
import { useKeyColumn } from "../key-column";
import { enterStays } from "../modal";
import { ListHead } from "../page-head";
import { PICKED_PROWLARR, PROWLARR, throughProwlarr } from "../prowlarr";
import { SaveCancel, useSaving } from "../save-cancel";
import { SecretBox } from "../secret-box";
import { refusedFields, saveSettings } from "../settings-save";
import { API_KEY, PASSWORD, USERNAME } from "../sign-in-with";
import { StepButtons, useStepNext } from "../step-buttons";
import { TableRow } from "../table-row";
import { idsWithSecrets, newTrackerId } from "../tracker-add";
import { trackersFailing } from "../tracker-confirm";
import { Named, useAdapterList, useNames, useTrackerList } from "../tracker-names";
import { at } from "../tree";
import type { ClientOffer, ConfigListOutput, DownloadListOutput, FeedListOutput, ImportOffers, IndexerTestOutput, SaveFieldError, TrackerListOutput } from "../types";
import { DOWNLOAD_CLIENT_NAME, shownError, trackerOn, trackerState } from "../words";
import { ClientConnect, type useClientState } from "./Downloads";
import { HardlinkChecks, useHardlinks } from "./HardlinkChecks";
import { importRunChanged, loadImport } from "./ImportStep";
import { RemoveItem, SettingValues, useSettings } from "./SettingsBlocks";
import { NewSite, TrackerTest } from "./TrackerPage";
import { AdapterOf, StateWord, stateAsked, switchedOn, useConfigList, useFeeds } from "./Trackers";

/** What Next does with one half: `typed` holds a value not saved yet, `save` is false where it was refused. */
type Half = { typed: boolean; save: () => Promise<boolean> };
const EMPTY: Half = { typed: false, save: async () => true };

export function ClientAndTrackersStep({ shown, onNext, skip }: { shown: ReturnType<typeof useClientState>; onNext: () => void; skip: ReactNode }) {
  const configured = useConfigList("tracker");
  const trackers = configured.status === "ready" ? (configured.value.kinds[0]?.items.length ?? 0) : 0;
  const names = useNames();
  const hardlinks = useHardlinks();
  const next = useStepNext(onNext);
  const client = useRef<Half>(EMPTY);
  const tracker = useRef<Half>(EMPTY);
  // What is typed and not saved yet, in either half.
  const [typed, setTyped] = useState({ client: false, tracker: false });
  const [held, setHeld] = useState(false);
  const [failing, setFailing] = useState<{ name: string; why: string }[]>([]);
  /** The half left out, or why neither could be asked. */
  const [lacks, setLacks] = useState<string>();
  const ready = shown?.client === "ready";
  // Opened again past a client that answers, its check runs by itself.
  const asks = ready && !hardlinks.asked;
  useEffect(() => {
    if (asks) void hardlinks.run().catch(() => undefined);
  }, [asks]);
  // An edit is about to change what failed.
  const edited = (now: Partial<typeof typed>) => {
    setTyped((was) => ({ ...was, ...now }));
    setLacks(undefined);
    setFailing([]);
  };
  const test = (id: string) =>
    call<IndexerTestOutput>("indexer_test", { indexer_id: id, feed: true }).then(
      () => undefined,
      (failed: unknown) => shownError(toOperationError(failed).message),
    );
  const clientWorks = async () => {
    if (client.current.typed && !(await client.current.save())) return false;
    const { client: now } = await call<DownloadListOutput>("download_list", { limit: 1 });
    announceChange();
    if (now === "off") setLacks("No download client");
    return now === "ready" && hardlinkRefusals(await hardlinks.run()).length === 0;
  };
  const trackersWork = async () => {
    if (tracker.current.typed && !(await tracker.current.save())) return false;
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
      return { id: file.id, name: seen?.name ?? names.tracker(file.id), state, prowlarr: throughProwlarr(file.item) };
    });
    if (!all.some(({ state }) => state !== "off")) {
      setLacks("No Trackers");
      return false;
    }
    const failed = await trackersFailing(all, test);
    announceChange();
    setFailing(failed);
    return failed.length === 0;
  };
  const apply = async () => {
    setLacks(undefined);
    setFailing([]);
    return (await clientWorks()) && (await trackersWork());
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
        <Trackers half={tracker} onTyped={(tracker) => edited({ tracker })} onHeld={setHeld} offers={offers} loading={imported.status === "loading"} />
      </DraftProvider>
      {/* After both forms: it comes with Next, and moves neither (rule 34). */}
      <HardlinkChecks refusals={ready ? hardlinks.refusals : []} />
      {failing.length > 0 && (
        <ErrorBox>
          {failing.map(({ name, why }) => (
            <p key={name}>
              <strong>{name}</strong> {why}
            </p>
          ))}
        </ErrorBox>
      )}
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

/** The offers a person dismissed: a reload keeps them away. */
const DISMISSED = "bowerbird.setup.dismissed_offers";
const dismissedOffers = (): string[] => JSON.parse(sessionStorage.getItem(DISMISSED) ?? "[]") as string[];

const FOUND_COLUMNS: Columns = { name: "found-trackers", widths: ["170px", "110px", null, "250px", "180px", "110px"], narrow: ["110px", "90px", null, "150px", "100px", "100px"] };

/** Each Tracker Radarr and Sonarr use, whole: its address to change and the key left to type. Next saves each that is complete. */
function useFound(offers: ImportOffers | null | undefined, saved: ConfigListOutput["kinds"][number]["items"] | undefined) {
  const settings = useSettings();
  const secrets = useSecretList();
  const adapters = useAdapterList();
  const [dismissed, setDismissed] = useState(dismissedOffers);
  const [typed, setTyped] = useState<Record<string, OfferTyped>>({});
  const [refused, setRefused] = useState<Record<string, SaveFieldError[]>>({});
  const torznab = adapters.status === "ready" ? adapters.value.adapters.find((one) => one.id === TORZNAB) : undefined;
  const all = saved && torznab && secrets.status === "ready" && settings.status === "ready" ? offerRows(offers, settings.value.values, saved.map((file) => file.item), dismissed) : [];
  const edited = (row: OfferRow) => Object.entries(typed[row.key] ?? {}).some(([key, text]) => text !== (key === "url" ? row.url : ""));
  const complete = all.filter((row) => isComplete(row, typed[row.key]));
  const guard = useLeaveGuard(all.some(edited));
  const type = (row: OfferRow, now: OfferTyped) => {
    setTyped((was) => ({ ...was, [row.key]: { ...was[row.key], ...now } }));
    setRefused((was) => ({ ...was, [row.key]: [] }));
  };
  /** Saved or dismissed: an address corrected before no longer matches its offer. */
  const drop = (...rows: OfferRow[]) => {
    const now = [...dismissedOffers(), ...rows.map((row) => row.key)];
    sessionStorage.setItem(DISMISSED, JSON.stringify(now));
    setDismissed(now);
  };
  /** All or nothing: one refused saves none (rule 60). */
  const save = async () => {
    if (!torznab || complete.length === 0) return true;
    const taken = [...(saved ?? []).map((file) => file.id), ...(secrets.status === "ready" ? idsWithSecrets(secrets.value.secrets.map((secret) => secret.name)) : [])];
    const sent = complete.map((row) => {
      const id = newTrackerId(row.name, TORZNAB, taken);
      taken.push(id);
      return { row, id, input: offerSave(row, typed[row.key], id, torznab) };
    });
    try {
      await saveSettings({
        values: Object.assign({}, ...sent.map(({ input }) => input.values)),
        config: sent.flatMap(({ input }) => input.config ?? []),
        secrets: Object.assign({}, ...sent.map(({ input }) => input.secrets)),
      });
    } catch (thrown) {
      const errors = refusedFields(thrown);
      if (errors.length === 0) throw thrown;
      setRefused(Object.fromEntries(sent.map(({ row, id }) => [row.key, errors.filter((error) => (row.tracker ? error.id === id : error.kind == null))])));
      return false;
    }
    drop(...complete);
    announceChange();
    return true;
  };
  const keyLabel = torznab?.variables.find((one) => one.name === "api_key")?.label ?? "";
  const held = all.some((row) => refused[row.key]?.length);
  return { rows: all, adapter: torznab?.name, typed, edited, held, keyLabel, refused, complete: complete.length, type, drop, save, guard };
}

function FoundTrackers({ found }: { found: ReturnType<typeof useFound> }) {
  return (
    <ColumnTable columns={FOUND_COLUMNS} className="stack">
      <thead>
        <TableRow rowStyle="head">
          <th>Name</th>
          <th>Adapter</th>
          <th>Address</th>
          <th>{found.keyLabel}</th>
          <th>Found In</th>
          <th />
        </TableRow>
      </thead>
      <tbody>
        {found.rows.map((row) => {
          const typed = found.typed[row.key];
          const errors = found.refused[row.key] ?? [];
          const atUrl = errors.filter(({ field }) => field.endsWith("url"));
          const atKey = errors.filter((error) => !atUrl.includes(error));
          return (
            <TableRow rowStyle={found.edited(row) ? "changed" : "plain"} key={row.key}>
              <td className="row-name">{row.name}</td>
              <td data-label="Adapter">{row.tracker ? found.adapter : PROWLARR}</td>
              <td data-label="Address">
                <input type="text" className="text-long" inputMode="url" spellCheck={false} aria-label={`${row.name} address`} value={typed?.url ?? row.url} onChange={(event) => found.type(row, { url: event.target.value })} />
                {atUrl.map(({ message }) => (
                  <FieldError key={message}>{message}</FieldError>
                ))}
              </td>
              <td data-label={found.keyLabel}>
                {needsKey(row) ? <SecretBox label={`${row.name} ${found.keyLabel}`} stored={false} typed={typed?.api_key ?? ""} onType={(api_key) => found.type(row, { api_key })} /> : <span className="muted">None</span>}
                {atKey.map(({ message }) => (
                  <FieldError key={message}>{message}</FieldError>
                ))}
              </td>
              <td data-label="Found In">{sourcesWords(row.from)}</td>
              <td className="row-actions">
                <ButtonSecondary label={`Dismiss ${row.name}`} onClick={() => found.drop(row)}>
                  Dismiss
                </ButtonSecondary>
              </td>
            </TableRow>
          );
        })}
      </tbody>
    </ColumnTable>
  );
}

/** Each Tracker saved, with its state at its Test, those Radarr and Sonarr use, then Settings > Trackers' Site form, whose Add saves what it holds and empties it. */
function Trackers({ half, onTyped, onHeld, offers, loading }: { half: RefObject<Half>; onTyped: (typed: boolean) => void; /** A found line shows a refusal. */ onHeld: (held: boolean) => void; offers?: ImportOffers | null; loading: boolean }) {
  const listed = useTrackerList();
  const configured = useConfigList("tracker");
  const feeds = useFeeds();
  const names = useNames();
  const draft = useDraft();
  const [picked, setPicked] = useState<string>();
  const saving = useSaving("Add", true);
  const form = useRef<HTMLFormElement>(null);
  useKeyColumn(form);
  const stored = configured.status === "ready" ? (configured.value.kinds[0]?.items ?? []) : undefined;
  const saved = stored ?? [];
  const found = useFound(offers, stored);
  const typed = draft.changes > 0 || found.complete > 0;
  useEffect(() => onTyped(typed), [typed]);
  useEffect(() => onHeld(found.held), [found.held]);
  const item = draft.items[`tracker/${picked ?? ""}`]?.item;
  const add = async () => {
    const name = picked === PICKED_PROWLARR ? PROWLARR : String(at(item, "name") ?? names.adapter(String(at(item, "adapter"))));
    if (!(await draft.save())) return false;
    setPicked(undefined);
    return { name };
  };
  half.current = {
    typed,
    save: async () => (await found.save()) && (draft.changes === 0 || !!(await add())),
  };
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
        <table className="stack">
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
              const state = trackerState(tracker, feed, switchedOn(file.item));
              const known = stateAsked(state, feed);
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
                    {listed.status === "ready" && !known && <StateWord file={file} listed={tracker} feed={feed} />}
                    <TrackerTest id={file.id} name={name} disabled={!trackerOn(state)} known={known} />{" "}
                    {throughProwlarr(file.item) ? <BinButton what={`Tracker ${name}`} onDelete={() => undefined} disabled /> : <RemoveItem kind="tracker" id={file.id} name={name} />}
                  </td>
                </TableRow>
              );
            })}
          </tbody>
        </table>
      )}
      {loading && <Loading />}
      {found.guard}
      {found.rows.length > 0 && <FoundTrackers found={found} />}
      <SecretNamesUnder value={`tracker.${picked ?? ""}.`}>
        <HintScope value="tracker.">
          <div className="panel settings-form">
            <NewSite picked={picked} onPick={setPicked} />
          </div>
        </HintScope>
      </SecretNamesUnder>
      {/* The check of an Add that worked stands on it, with nothing left to add. */}
      {(picked !== undefined || saving.now) && <SaveCancel className="actions form-actions" submit="Add" saving={saving} disabled={draft.saving} idle={picked === undefined} onSave={add} onCancel={clear} />}
      {picked !== undefined && <Refusals />}
    </form>
  );
}
