// The header's Downloads: what Bowerbird holds in the download client, under the client's name and state.
import { call } from "../api";
import { CancelDownload } from "../cancel-download";
import { Empty, ErrorBox, Loading } from "../common";
import { liveSummary, rereadsDownloadList, useNow } from "../live";
import { MoreOnScroll, usePagedList } from "../paged-list";
import { Link } from "../router";
import type { ClientState, DownloadListOutput, DownloadSummary } from "../types";
import { CLIENT_STATE_WORDS, DOWNLOAD_CLIENT_NAME, DOWNLOAD_WORDS, PART_STATE_LABEL, type Tone, nameAndYear, percent, pillClass, seedingWords, sizeLabel, timeLabel } from "../words";

const CLIENT_TONE: Partial<Record<ClientState, Tone>> = { off: "off", refused: "trouble" };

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

/** The client's name beside its state; `linked` makes the name a link to the client's settings. */
export function ClientPill({ client, linked }: { client?: ClientState; linked?: boolean }) {
  if (!client) return null;
  return (
    <span className="client-state">
      {linked ? <Link to={CLIENT_SETTINGS}>{DOWNLOAD_CLIENT_NAME}</Link> : DOWNLOAD_CLIENT_NAME}{" "}
      <span className={pillClass(CLIENT_TONE[client])}>{CLIENT_STATE_WORDS[client]}</span>
    </span>
  );
}

/** The client's state comes with the list: one call asks the client both. */
export function useClientState(): ClientState | undefined {
  return useDownloads().last?.client;
}

export function Downloads() {
  const list = useDownloads();
  return (
    <section>
      <div className="page-head">
        <h1>Downloads</h1>
        <ClientPill client={list.last?.client} linked />
      </div>
      <DownloadList list={list} />
    </section>
  );
}

function DownloadList({ list }: { list: ReturnType<typeof useDownloads> }) {
  // Each second, to draw the stream's newest figures.
  useNow();
  if (!list.items || !list.last) return list.error ? <ErrorBox error={list.error} /> : <Loading />;
  const { client, total } = list.last;
  if (client !== "ready") return null;
  const downloads = list.items.map(liveSummary);
  if (total === 0) return <Empty title="No downloads" />;
  const seeding = downloads.some((download) => download.seeding_since);
  return (
    <>
      <div className="table-scroll">
        <table className="data stack">
          <thead>
            <tr>
              <th>Title</th>
              <th>State</th>
              <th className="num">Progress</th>
              <th className="num">Size</th>
              {seeding && <th>Seeding since</th>}
            </tr>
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

function Row({ download, seeding }: { download: DownloadSummary; seeding: boolean }) {
  const { title } = download;
  const word = download.stopping ? "stopping" : download.seeding_since && download.state === "completed" ? "seeding" : download.state;
  return (
    <tr>
      <td data-label="Title">
        {title ? (
          <>
            <Link to={`/titles/${title.id}`}>
              {nameAndYear(title.name, title.year)}
            </Link>
            <code className="release cell-note">{download.name}</code>
          </>
        ) : (
          <code className="release">{download.name}</code>
        )}
      </td>
      <td data-label="State">
        <span className={pillClass(DOWNLOAD_TONE[word])}>{DOWNLOAD_WORDS[word]}</span>
        {download.message && !download.stopping && <span className="cell-note">{download.message}</span>}
        {title && download.job_id && !download.seeding_since && !download.stopping && (
          <CancelDownload jobId={download.job_id} titleId={title.id} download={download} />
        )}
      </td>
      <td data-label="Progress" className="num">
        {percent(download.progress)}
      </td>
      <td data-label="Size" className="num">
        {download.bytes ? sizeLabel(download.bytes) : ""}
      </td>
      {seeding && (
        <td data-label="Seeding since">
          {download.seeding_since && timeLabel(download.seeding_since)}
          {download.seeding && (
            <span className="cell-note">{download.needs_help ? PART_STATE_LABEL.needs_help : seedingWords(download.seeding)}</span>
          )}
        </td>
      )}
    </tr>
  );
}

const DOWNLOAD_TONE: Partial<Record<keyof typeof DOWNLOAD_WORDS, Tone>> = { paused: "off", error: "trouble" };
