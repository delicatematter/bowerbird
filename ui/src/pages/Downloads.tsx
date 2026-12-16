// The header's Downloads: what Bowerbird holds in the download client, under the client's name and state.
import { call } from "../api";
import { PageHead } from "../page-head";
import { CancelDownload } from "../cancel-download";
import { ClientWord, Empty, ErrorBox, Loading, ReleaseName, SeedingWords } from "../common";
import { Help } from "../help";
import { liveSummary, rereadsDownloadList, useNow } from "../live";
import { MoreOnScroll, usePagedList } from "../paged-list";
import { Link } from "../router";
import type { DownloadListOutput, DownloadSummary } from "../types";
import { CLIENT_STATE_WORDS, DOWNLOAD_CLIENT_NAME, DOWNLOAD_WORDS, PART_STATE_LABEL, clientTone, downloadTone, downloadWord, nameAndYear, percent, pillClass, sizeLabel, timeLabel } from "../words";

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
      <Help text={client.error ?? undefined} about={word} />
    </span>
  );
}

/** The client's state comes with the list: one call asks the client both. */
export function useClientState(): Pick<DownloadListOutput, "client" | "error"> | undefined {
  return useDownloads().last;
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
  const seeds = !download.stopping && download.seeding_since && download.state === "completed";
  return (
    <tr>
      <td data-label="Title">
        {title ? (
          <>
            <Link to={`/titles/${title.id}`}>
              {nameAndYear(title.name, title.year)}
            </Link>
            <ReleaseName name={download.name} className="cell-note" />
          </>
        ) : (
          <ReleaseName name={download.name} />
        )}
      </td>
      <td data-label="State">
        <span className={pillClass(downloadTone(download))}>{seeds ? DOWNLOAD_WORDS.seeding : downloadWord(download)}</span>
        <ClientWord download={download} />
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
            <span className="cell-note">
              {download.needs_help ? PART_STATE_LABEL.needs_help : <SeedingWords rule={download.seeding} trackerId={download.indexer_id} />}
            </span>
          )}
        </td>
      )}
    </tr>
  );
}

