// The header's Downloads: what Bowerbird holds in the download client, under the client's name and state.
import { useEffect, useRef, useState, type ReactNode } from "react";
import { call, type OperationError } from "../api";
import { PageHead } from "../page-head";
import { useCancelDownload } from "../cancel-download";
import { ClientWord, DownloadBar, Empty, ErrorBox, Loading, ReleaseName, SeedingWords, StatePill, announceChange, sameRelease, When, toOperationError } from "../common";
import { useDraft } from "../fields";
import { Help } from "../help";
import { liveSummary, rereadsDownloadList, useNow } from "../live";
import { MoreOnScroll, usePagedList } from "../paged-list";
import { Link } from "../router";
import { ButtonSecondary, type Asked } from "../button";
import { TableRow } from "../table-row";
import type { DownloadListOutput, DownloadSummary } from "../types";
import { CLIENT_SET_UP, CLIENT_STATE_WORDS, capitalized, DOWNLOAD_CLIENT_NAME, REMOVED_LABEL, clientTone, downloadState, nameAndYear, pillClass, shownError } from "../words";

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

/** The client's name beside its state, its reason behind a mark; `linked` makes the name a link to the client's settings. */
export function ClientPill({ client, linked }: { client?: Pick<DownloadListOutput, "client" | "error">; linked?: boolean }) {
  if (!client) return null;
  const word = CLIENT_STATE_WORDS[client.client];
  return (
    <span className="client-state">
      {linked ? <Link to={CLIENT_SETTINGS}>{DOWNLOAD_CLIENT_NAME}</Link> : DOWNLOAD_CLIENT_NAME}{" "}
      <span className={pillClass(clientTone(client.client))}>{word}</span>
      <Help text={shownError(client.error)} about={word} />
    </span>
  );
}

/** The client's state comes with the list: one call asks the client both. */
export function useClientState(): Pick<DownloadListOutput, "client" | "error"> | undefined {
  return useDownloads().last;
}

const isClientKey = (key: string) => key === "qbittorrent" || key.startsWith("qbittorrent.");

/** Under the client's fields: saves what is typed and asks the client. Its mark and the reason are the one place the client's state shows. Needs a DraftProvider. */
export function ClientConnect({ shown }: { shown: ReturnType<typeof useClientState> }) {
  const draft = useDraft();
  // Any Secret: the password or the API key is the only one on either page, and a custom name is keyed by that name.
  const edited = Object.keys(draft.settings).some(isClientKey) || Object.keys(draft.secrets).length > 0;
  const asking = useRef(false);
  // What Connect heard, until the page has read the client again.
  const [heard, setHeard] = useState<ReturnType<typeof useClientState>>();
  // A mark is about what was asked: an edit since takes it away.
  const [round, setRound] = useState(0);
  useEffect(() => {
    if (!edited || asking.current) return;
    setRound((n) => n + 1);
    setFailed(undefined);
  }, [edited, draft.settings, draft.secrets]);
  useEffect(() => setHeard(undefined), [shown?.client, shown?.error]);
  const [failed, setFailed] = useState<OperationError>();
  const connect = async (): Promise<Asked> => {
    asking.current = true;
    setFailed(undefined);
    try {
      if (draft.changes > 0 && !(await draft.save(true))) return { ok: false };
      // Why not stands beside the button.
      const { client, error } = await call<DownloadListOutput>("download_list", { limit: 1 });
      setHeard({ client, error });
      return { ok: client === "ready" };
    } catch (error: unknown) {
      setFailed(toOperationError(error));
      return { ok: false };
    } finally {
      asking.current = false;
      announceChange();
    }
  };
  const now = edited ? undefined : (heard ?? shown);
  const known: Asked | undefined = failed ? { ok: false } : !now || now.client === "off" ? undefined : { ok: now.client === "ready" };
  const why = failed?.message ?? (known?.ok === false ? (now?.error ?? (now && CLIENT_STATE_WORDS[now.client])) : undefined);
  return (
    <div className="actions">
      <ButtonSecondary key={round} disabled={draft.saving || !shown || (shown.client === "off" && !edited)} latest={known} ask={connect}>
        Connect
      </ButtonSecondary>
      {why && <span className="tone-error">{capitalized(shownError(why))}</span>}
    </div>
  );
}

export function Downloads() {
  const list = useDownloads();
  return (
    <section>
      <PageHead title="Downloads" summary={list.last && <ClientPill client={list.last} linked />} />
      <DownloadList list={list} />
    </section>
  );
}

function DownloadList({ list }: { list: ReturnType<typeof useDownloads> }) {
  // Each second, to draw the stream's newest figures.
  useNow();
  if (!list.items || !list.last) return list.error ? <ErrorBox error={list.error} /> : <Loading />;
  const { client, total } = list.last;
  // The head says the client's state and links to it; the list says only that it is empty.
  if (client === "off") {
    return (
      <Empty title="No downloads">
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
              <th>State</th>
              <th>Download</th>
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
  const { title, job_id: jobId, seeding_since: since, stopping, moving } = props.download;
  return title && jobId && !since && !stopping && !moving ? (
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
          <td colSpan={props.seeding ? 5 : 4}>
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
          <>
            <Link to={`/titles/${title.id}`}>
              {nameAndYear(title.name, title.year)}
            </Link>
            {title.removed && <>{" "}<span className="pill pill-off">{REMOVED_LABEL}</span></>}
            <DownloadName download={download} className="cell-note" />
          </>
        ) : (
          <DownloadName download={download} />
        )}
      </td>
      <td data-label="State">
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

