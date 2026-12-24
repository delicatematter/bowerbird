// Setup's Download client and Trackers step: each half is saved by its own button, and Next only goes on.
import { useEffect, useRef, useState, type ReactNode } from "react";
import { call } from "../api";
import { BinButton } from "../bin";
import { ButtonPrimary } from "../button";
import { DraftProvider, SaveBar, SecretNamesUnder, useDraft } from "../fields";
import { Refusals } from "../form";
import { hardlinkRefusals } from "../hardlink-check";
import { Help, HintScope } from "../help";
import { useKeyColumn } from "../key-column";
import { enterStays } from "../modal";
import { ListHead } from "../page-head";
import { PICKED_PROWLARR, PROWLARR, PROWLARR_KEYS, throughProwlarr } from "../prowlarr";
import { useSaving } from "../save-cancel";
import { TableRow } from "../table-row";
import { Named, useNames, useTrackerList } from "../tracker-names";
import { at } from "../tree";
import type { DownloadListOutput } from "../types";
import { countOf, trackerOn, trackerState } from "../words";
import { ClientHeadOf, type useClientState } from "./Downloads";
import { HardlinkChecks, useHardlinks } from "./HardlinkChecks";
import { RemoveItem, SettingValues, useSettings } from "./SettingsBlocks";
import { NewSite, TrackerTest } from "./TrackerPage";
import { StateWord, switchedOn, useConfigList, useFeeds } from "./Trackers";

/** `skip`'s argument is what stays as it is, for the Notice. */
export function ClientAndTrackersStep({ shown, onNext, skip }: { shown: ReturnType<typeof useClientState>; onNext: () => void; skip: (left?: string) => ReactNode }) {
  const configured = useConfigList("tracker");
  const trackers = configured.status === "ready" ? (configured.value.kinds[0]?.items.length ?? 0) : 0;
  const hardlinks = useHardlinks();
  const [checking, setChecking] = useState(false);
  // What is typed and not saved yet, in either half.
  const [client, setClient] = useState(false);
  const [tracker, setTracker] = useState(false);
  const ready = shown?.client === "ready";
  // Opened again past a client that answers, its check runs by itself.
  const asks = ready && !hardlinks.asked;
  useEffect(() => {
    if (asks) void hardlinks.run().catch(() => undefined);
  }, [asks]);
  /** A client that does not answer holds up nothing; one that does is asked for a file to hard link. */
  const saved = async () => {
    setChecking(true);
    const { client: now } = await call<DownloadListOutput>("download_list", { limit: 1 }).catch(() => ({ client: undefined }));
    if (now === "ready") await hardlinks.run().catch(() => undefined);
    setChecking(false);
  };
  const refused = ready && hardlinks.found !== undefined && hardlinkRefusals(hardlinks.found.checks).length > 0;
  const set = (shown !== undefined && shown.client !== "off") || trackers > 0;
  return (
    <>
      <DraftProvider inHead onSaved={() => void saved()}>
        <Client shown={shown} onTyped={setClient} />
      </DraftProvider>
      <DraftProvider inHead onSaved={() => undefined}>
        <Trackers onTyped={setTracker} />
      </DraftProvider>
      <p className="actions">
        <ButtonPrimary disabled={!set || client || tracker || checking || hardlinks.running || refused} onClick={onNext}>
          Next
        </ButtonPrimary>
        {skip(countOf(trackers, "Tracker"))}
      </p>
      {/* Last: it comes with the client's Save, and moves nothing (rule 34). */}
      {ready && <HardlinkChecks hardlinks={hardlinks} edited={client} />}
    </>
  );
}

const SAVE_PATH = "qbittorrent.save_path";

/** Settings > Downloads' address and sign-in fields, under its Test and Save. */
function Client({ shown, onTyped }: { shown: ReturnType<typeof useClientState>; onTyped: (typed: boolean) => void }) {
  const draft = useDraft();
  const form = useRef<HTMLFormElement>(null);
  // The fields are Settings > Downloads' own, drawn once settings load.
  const drawn = useSettings().status === "ready";
  useEffect(() => {
    if (drawn) form.current?.querySelector("input")?.focus();
  }, [drawn]);
  const typed = draft.changes > 0;
  useEffect(() => onTyped(typed), [typed]);
  // Drawn once refused, and kept while it is answered: with none set, qBittorrent's own may be in a Media path.
  const refused = draft.errors.some((error) => error.field === SAVE_PATH);
  const [asksFolder, setAsksFolder] = useState(false);
  if (refused && !asksFolder) setAsksFolder(true);
  return (
    <form noValidate onKeyDown={enterStays} onSubmit={(event) => event.preventDefault()} ref={form}>
      <ClientHeadOf title="Download client" shown={shown} save={draft.bar} />
      <SettingValues page="downloads" only={["qbittorrent.url", "qbittorrent.username", "qbittorrent.password", ...(asksFolder ? [SAVE_PATH] : [])]} />
      <Refusals />
    </form>
  );
}

/** Each Tracker saved, with its state, then Settings > Trackers' Site form. Add saves what it holds and empties it. */
function Trackers({ onTyped }: { onTyped: (typed: boolean) => void }) {
  const listed = useTrackerList();
  const configured = useConfigList("tracker");
  const feeds = useFeeds();
  const names = useNames();
  const draft = useDraft();
  const [picked, setPicked] = useState<string>();
  const saving = useSaving("Add");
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
