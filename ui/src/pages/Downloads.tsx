// The header's Downloads: what Bowerbird holds in the download client, under the client's name and state.
import { type ReactNode } from "react";
import { call } from "../api";
import { PageHead } from "../page-head";
import { useCancelDownload } from "../cancel-download";
import { ClientWord, DownloadBar, Empty, ErrorBox, Loading, ReleaseName, SeedingWords, StatePill, sameRelease, When, toOperationError } from "../common";
import { saveInput } from "../draft";
import { useDraft } from "../fields";
import { Help } from "../help";
import { liveSummary, rereadsDownloadList, useNow } from "../live";
import { at } from "../tree";
import { MoreOnScroll, usePagedList } from "../paged-list";
import { Link } from "../router";
import { type Asked } from "../button";
import { ConnectButton } from "../connect-button";
import { testClient } from "../settings-save";
import { TableRow } from "../table-row";
import { CLIENT_NAMES, clientIn, isClientKey } from "../download-client";
import { useClientName, useSettings } from "../settings";
import { TrackerName } from "../tracker-names";
import type { DownloadClientKind, DownloadListOutput, DownloadSummary } from "../types";
import { CLIENT_SET_UP, CLIENT_STATE_WORDS, REMOVED_LABEL, downloadState, nameAndYear, NO_CLIENT, pillClass, shownError } from "../words";

const PAGE = 100;

function useDownloads() {
  return usePagedList<DownloadSummary, DownloadListOutput>({
    key: "download_list",
    page: PAGE,
    read: (offset, limit) => call<DownloadListOutput>("download_list", { offset, limit }),
    rereadOn: rereadsDownloadList,
    idOf: (download) => download.client_download_id,
  });
}

export const DOWNLOADS_PATH = "/downloads";
const CLIENT_SETTINGS = "/settings/downloads";

/** The client's name, its state where it does not work, the reason behind a mark, and a link to its settings. */
function ClientPill({ client: { client, error } }: { client: Pick<DownloadListOutput, "client" | "error"> }) {
  return (
    <span className="client-state">
      {useClientName()}
      {client !== "ready" && client !== "off" && (
        <>
          {" "}
          <span className={pillClass("trouble")}>{CLIENT_STATE_WORDS[client]}</span>
          <Help text={shownError(error)} about={CLIENT_STATE_WORDS[client]} />
        </>
      )}
      {client !== "off" && <Link to={CLIENT_SETTINGS}>Settings</Link>}
    </span>
  );
}

/** The client's state comes with the list: one call asks the client both. */
export function useClientState(): Pick<DownloadListOutput, "client" | "error"> | undefined {
  return useDownloads().last;
}

/** The client picked on this page, saved or not. Needs a DraftProvider. */
export function useChosenClient(): DownloadClientKind {
  const settings = useSettings();
  return clientIn(settings.status === "ready" ? settings.value.values : undefined, useDraft().settings);
}

/** Under the client's fields: asks the client with what is typed, and saves nothing. Needs a DraftProvider. */
export function ClientConnect({ shown, onMark }: { shown: ReturnType<typeof useClientState>; onMark?: (mark: Asked | undefined) => void }) {
  const draft = useDraft();
  const { settings, secrets } = draft;
  const chosen = useChosenClient();
  const saved = useSettings();
  const urlKey = `${chosen}.url`;
  const url = urlKey in settings ? settings[urlKey] : saved.status === "ready" && at(saved.value.values, urlKey);
  // Any Secret: the password and the API key are the only ones on either page, and a custom name is keyed by that name.
  const edited = Object.keys(settings).some(isClientKey) || Object.keys(secrets).length > 0;
  const connect = async () => {
    try {
      const none = { ok: false as const, reason: NO_CLIENT };
      // What a save would refuse stands at its field, and nothing was asked.
      if (edited && !(await draft.check())) return undefined;
      const tested = await testClient(saveInput(settings, {}, secrets));
      return (tested && clientAsked({ client: tested.state, error: tested.error })) ?? none;
    } catch (error: unknown) {
      return { ok: false as const, reason: toOperationError(error).message };
    }
  };
  return (
    <div className="actions">
      <ConnectButton name={CLIENT_NAMES[chosen]} typed={edited ? [settings, secrets] : undefined} saving={draft.saving} form disabled={draft.saving || !shown || !url} known={edited || !shown ? undefined : clientAsked(shown)} connect={connect} onMark={onMark} />
    </div>
  );
}

/** The client's state as its Connect marks it; undefined while there is no client. */
const clientAsked = ({ client, error }: Pick<DownloadListOutput, "client" | "error">): Asked | undefined =>
  client === "off" ? undefined : client === "ready" ? { ok: true } : { ok: false, reason: error ?? CLIENT_STATE_WORDS[client] };

export function Downloads() {
  const list = useDownloads();
  return (
    <section>
      <PageHead title="Downloads" summary={list.last && <ClientPill client={list.last} />} />
      <DownloadList list={list} />
    </section>
  );
}

function DownloadList({ list }: { list: ReturnType<typeof useDownloads> }) {
  // Each second, to draw the stream's newest figures.
  useNow();
  if (!list.items || !list.last) return list.error ? <ErrorBox error={list.error} /> : <Loading />;
  const { client, total } = list.last;
  // The head says the state of a client that is set and links to its settings; the list says only that it is empty.
  if (client === "off") {
    return (
      <Empty title={NO_CLIENT}>
        <Link className="button" to={CLIENT_SETTINGS}>
          {CLIENT_SET_UP}
        </Link>
      </Empty>
    );
  }
  if (client !== "ready" || total === 0) return <Empty title="No downloads" />;
  const downloads = list.items.map(liveSummary);
  const seeding = downloads.some((download) => download.seeding_since);
  return (
    <>
      <div className="table-scroll">
        <table className="stack">
          <thead>
            <TableRow rowStyle="head">
              <th>Title</th>
              <th>Tracker</th>
              <th>State</th>
              <th className="download-cell">Download</th>
              {seeding && <th>Seeding since</th>}
              <th className="cancel-cell">
                <span className="visually-hidden">Cancel</span>
              </th>
            </TableRow>
          </thead>
          <tbody>
            {downloads.map((download) => (
              <Row key={download.client_download_id} download={download} seeding={seeding} />
            ))}
          </tbody>
        </table>
      </div>
      <MoreOnScroll list={list.scroll} />
    </>
  );
}

type RowProps = { download: DownloadSummary; seeding: boolean };

function Row(props: RowProps) {
  const { title, job_id: jobId, seeding_since: since, stopping, moving, checking } = props.download;
  return title && jobId && !since && !stopping && !moving && !checking ? (
    <CancelableRow {...props} jobId={jobId} titleId={title.id} />
  ) : (
    <TableRow rowStyle="plain" opens={!!title}>
      <Cells {...props} cancel={<td className="cancel-cell" />} />
    </TableRow>
  );
}

function CancelableRow(props: RowProps & { jobId: string; titleId: string }) {
  const { opener, asking, error } = useCancelDownload(props);
  // Hidden, not gone, while asked: its row keeps its height, and Keep gives it focus back.
  const cancel = (
    <td className="cancel-cell">
      <div className={asking ? "cancel-download asking" : "cancel-download"}>
        {opener}
        {!asking && error}
      </div>
    </td>
  );
  return (
    <>
      <TableRow rowStyle="plain" opens>
        <Cells {...props} cancel={cancel} />
      </TableRow>
      {asking && (
        <TableRow rowStyle="plain">
          <td colSpan={props.seeding ? 6 : 5}>
            {asking}
            {error}
          </td>
        </TableRow>
      )}
    </>
  );
}

/** Its Release's name, as the Want page names it; the client's own name behind the mark where it differs. */
function DownloadName({ download, className }: { download: DownloadSummary; className?: "cell-note" }) {
  const name = download.release_name ?? download.name;
  const mark = !sameRelease(name, download.name) && <Help details text={download.name} about={name} />;
  return <ReleaseName name={name} className={className} mark={mark} />;
}

function Cells({ download, seeding, cancel }: RowProps & { cancel?: ReactNode }) {
  const { title } = download;
  const seeds = !download.stopping && download.seeding_since && download.state === "completed";
  return (
    <>
      <td data-label="Title">
        {title ? (
          <div className="cell-lines">
            <Link to={`/titles/${title.id}`}>
              {nameAndYear(title.name, title.year)}
            </Link>
            {title.removed && <>{" "}<span className="pill pill-off">{REMOVED_LABEL}</span></>}
            <DownloadName download={download} className="cell-note" />
          </div>
        ) : (
          <DownloadName download={download} />
        )}
      </td>
      <td className="nowrap" data-label="Tracker">{download.indexer_id && <TrackerName id={download.indexer_id} />}</td>
      <td className="nowrap" data-label="State">
        <StatePill state={seeds ? "seeding" : downloadState(download)} />
        <ClientWord download={download} />
      </td>
      <td data-label="Download">
        <DownloadBar download={download} stated />
      </td>
      {seeding && (
        <td data-label="Seeding since">
          {download.seeding_since && <When at={download.seeding_since} />}
          {download.seeding && (
            <span className="cell-note">
              <SeedingWords rule={download.seeding} trackerId={download.indexer_id} />
            </span>
          )}
        </td>
      )}
      {cancel}
    </>
  );
}

