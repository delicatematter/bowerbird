// Settings > Downloads: whether the download client answers, and what Bowerbird holds in it.
import { call } from "../api";
import { Empty, ErrorBox, Loading, Pager, useLoad } from "../common";
import { liveSummary, rereadsDownloadList, useNow } from "../live";
import { Link, useLocation } from "../router";
import type { ClientState, DownloadListOutput, DownloadSummary } from "../types";
import { CLIENT_STATE_WORDS, DOWNLOAD_WORDS, percent, seedRuleWords, sizeLabel, timeLabel } from "../words";

const CLIENT_PILL: Record<ClientState, string> = {
  off: "pill-off",
  down: "pill-wait",
  refused: "pill-trouble",
  ready: "pill-done",
};

const PAGE = 100;

function usePage(): number {
  const { query } = useLocation();
  return Math.max(0, Number(query.get("page") ?? 1) - 1) || 0;
}

function useDownloads(page: number) {
  return useLoad(
    `download_list:${page}`,
    () => call<DownloadListOutput>("download_list", { offset: page * PAGE, limit: PAGE }),
    rereadsDownloadList,
  );
}

/** The client's state, for the page's head. */
export function ClientPill() {
  const loaded = useDownloads(usePage());
  if (loaded.status !== "ready") return null;
  const { client } = loaded.value;
  return <span className={`pill ${CLIENT_PILL[client]}`}>{CLIENT_STATE_WORDS[client]}</span>;
}

export function Downloads() {
  const page = usePage();
  const loaded = useDownloads(page);
  // Each second, to draw the stream's newest figures.
  useNow();
  if (loaded.status === "loading") return <Loading />;
  if (loaded.status === "failed") return <ErrorBox error={loaded.error} />;
  const { client, total } = loaded.value;
  if (client !== "ready") return null;
  const downloads = loaded.value.items.map(liveSummary);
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
      <Pager path="/settings/downloads" page={page} pages={Math.ceil(total / PAGE)} />
    </>
  );
}

function Row({ download, seeding }: { download: DownloadSummary; seeding: boolean }) {
  const { title } = download;
  const word = download.seeding_since && download.state === "completed" ? "seeding" : download.state;
  return (
    <tr>
      <td data-label="Title">
        {title ? (
          <>
            <Link to={`/titles/${title.id}`}>
              {title.name}
              {title.year != null && ` (${title.year})`}
            </Link>
            <code className="release cell-note">{download.name}</code>
          </>
        ) : (
          <code className="release">{download.name}</code>
        )}
      </td>
      <td data-label="State">
        <span className={`pill ${DOWNLOAD_PILL[word]}`}>{DOWNLOAD_WORDS[word]}</span>
        {download.message && <span className="cell-note">{download.message}</span>}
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
          {download.seed_rule && <span className="cell-note">{seedRuleWords(download.seed_rule)}</span>}
        </td>
      )}
    </tr>
  );
}

const DOWNLOAD_PILL: Record<keyof typeof DOWNLOAD_WORDS, string> = {
  queued: "pill-wait",
  downloading: "pill-busy",
  paused: "pill-off",
  completed: "pill-done",
  seeding: "pill-done",
  failed: "pill-trouble",
};
