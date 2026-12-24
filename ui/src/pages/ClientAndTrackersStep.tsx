// Setup's Download client and Trackers step: Next saves what both halves hold, then tests them.
import { useEffect, useRef, useState, type ReactNode, type RefObject } from "react";
import { call } from "../api";
import { BinButton } from "../bin";
import { ErrorBox, announceChange, toOperationError } from "../common";
import { DraftProvider, SaveBar, SecretNamesUnder, useDraft } from "../fields";
import { Refusals } from "../form";
import { Help, HintScope } from "../help";
import { hardlinkRefusals } from "../hardlink-check";
import { useKeyColumn } from "../key-column";
import { enterStays } from "../modal";
import { ListHead } from "../page-head";
import { PICKED_PROWLARR, PROWLARR, PROWLARR_KEYS, throughProwlarr } from "../prowlarr";
import { useSaving } from "../save-cancel";
import { StepButtons, useStepNext } from "../step-buttons";
import { TableRow } from "../table-row";
import { trackersFailing } from "../tracker-confirm";
import { Named, useNames, useTrackerList } from "../tracker-names";
import { at } from "../tree";
import type { ConfigListOutput, DownloadListOutput, FeedListOutput, IndexerTestOutput, TrackerListOutput } from "../types";
import { shownError, trackerOn, trackerState } from "../words";
import { ClientHeadOf, type useClientState } from "./Downloads";
import { HardlinkChecks, useHardlinks } from "./HardlinkChecks";
import { RemoveItem, SettingValues, useSettings } from "./SettingsBlocks";
import { NewSite, TrackerTest } from "./TrackerPage";
import { StateWord, switchedOn, useConfigList, useFeeds } from "./Trackers";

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
  const set = (shown !== undefined && shown.client !== "off") || trackers > 0 || typed.client || typed.tracker;
  return (
    <>
      <DraftProvider inHead onSaved={() => undefined}>
        <Client shown={shown} half={client} onTyped={(client) => edited({ client })} />
      </DraftProvider>
      <DraftProvider inHead onSaved={() => undefined}>
        <Trackers half={tracker} onTyped={(tracker) => edited({ tracker })} />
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
      <StepButtons next={next} busy={hardlinks.running} disabled={!set} onNext={() => next.press(apply)} skip={skip} />
    </>
  );
}

const SAVE_PATH = "qbittorrent.save_path";

/** Settings > Downloads' address and sign-in fields. */
function Client({ shown, half, onTyped }: { shown: ReturnType<typeof useClientState>; half: RefObject<Half>; onTyped: (typed: boolean) => void }) {
  const draft = useDraft();
  const form = useRef<HTMLFormElement>(null);
  // The fields are Settings > Downloads' own, drawn once settings load.
  const drawn = useSettings().status === "ready";
  useEffect(() => {
    if (drawn) form.current?.querySelector("input")?.focus();
  }, [drawn]);
  const typed = draft.changes > 0;
  half.current = { typed, save: draft.save };
  useEffect(() => onTyped(typed), [typed]);
  // Drawn once refused, and kept while it is answered: with none set, qBittorrent's own may be in a Media path.
  const refused = draft.errors.some((error) => error.field === SAVE_PATH);
  const [asksFolder, setAsksFolder] = useState(false);
  if (refused && !asksFolder) setAsksFolder(true);
  return (
    <form noValidate onKeyDown={enterStays} onSubmit={(event) => event.preventDefault()} ref={form}>
      <ClientHeadOf title="Download client" shown={shown} section />
      <SettingValues page="downloads" only={["qbittorrent.url", "qbittorrent.username", "qbittorrent.password", ...(asksFolder ? [SAVE_PATH] : [])]} />
      {/* A client that does not answer says so above already. */}
      {!(shown?.error && draft.failed?.kind === "unavailable") && <Refusals />}
    </form>
  );
}

/** Each Tracker saved, with its state, then Settings > Trackers' Site form. Add saves what it holds and empties it. */
function Trackers({ half, onTyped }: { half: RefObject<Half>; onTyped: (typed: boolean) => void }) {
  const listed = useTrackerList();
  const configured = useConfigList("tracker");
  const feeds = useFeeds();
  const names = useNames();
  const draft = useDraft();
  const [picked, setPicked] = useState<string>();
  const saving = useSaving("Add", true);
  const form = useRef<HTMLFormElement>(null);
  useKeyColumn(form);
  const typed = draft.changes > 0;
  useEffect(() => onTyped(typed), [typed]);
  const saved = configured.status === "ready" ? (configured.value.kinds[0]?.items ?? []) : [];
  const item = draft.items[`tracker/${picked ?? ""}`]?.item;
  const add = async () => {
    const name = picked === PICKED_PROWLARR ? PROWLARR : String(at(item, "name") ?? names.adapter(String(at(item, "adapter"))));
    if (!(await draft.save())) return false;
    setPicked(undefined);
    return { name };
  };
  half.current = { typed, save: async () => !!(await add()) };
  const clear = () => {
    if (picked === PICKED_PROWLARR) for (const key of PROWLARR_KEYS) draft.setSetting(key, undefined, undefined);
    else if (picked !== undefined) draft.setItem("tracker", picked, null, null);
    for (const secret of Object.keys(draft.secrets)) draft.setSecret(secret, undefined);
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
        add={
          <SaveBar where="head" submit="Add" changes={draft.changes} saving={saving} disabled={draft.saving} onSave={add} onCancel={clear} />
        }
      />
      {saved.length > 0 && (
        <table className="stack">
          <thead>
            <TableRow rowStyle="head">
              <th>Name</th>
              <th>State</th>
              <th />
            </TableRow>
          </thead>
          <tbody>
            {saved.map((file) => {
              const tracker = listed.status === "ready" ? listed.value.trackers.find((t) => t.id === file.id) : undefined;
              const feed = feeds.status === "ready" ? feeds.value.feeds.find((f) => f.indexer_id === file.id) : undefined;
              const on = switchedOn(file.item);
              const name = names.tracker(file.id);
              return (
                <TableRow rowStyle="plain" key={file.id}>
                  <td className="row-name">
                    <Named id={file.id} name={name} />
                  </td>
                  <td data-label="State">
                    <StateWord file={file} listed={tracker} feed={feed} />
                  </td>
                  <td className="row-actions">
                    <TrackerTest id={file.id} name={name} disabled={!trackerOn(trackerState(tracker, feed, on))} />{" "}
                    {throughProwlarr(file.item) ? <BinButton what={`Tracker ${name}`} onDelete={() => undefined} disabled /> : <RemoveItem kind="tracker" id={file.id} name={name} />}
                  </td>
                </TableRow>
              );
            })}
          </tbody>
        </table>
      )}
      <SecretNamesUnder value={`tracker.${picked ?? ""}.`}>
        <HintScope value="tracker.">
          <div className="panel settings-form">
            <NewSite picked={picked} onPick={setPicked} />
          </div>
        </HintScope>
      </SecretNamesUnder>
      {picked !== undefined && <Refusals />}
    </form>
  );
}
