import { MAX_PAGE, call } from "../api";
import {
  Ago,
  DownloadBar,
  Empty,
  ErrorBox,
  KindTag,
  Loading,
  Pager,
  ReadOnlyMediaPathLink,
  WantLine,
  WantPill,
  useLoad,
  useNameFilter,
  usePage,
} from "../common";
import { Link, redirect, useLocation } from "../router";
import { SearchLink } from "../search";
import type { DownloadProgress, JobListOutput, WantDetail, WantListOutput, WantSort, WantState } from "../types";
import { SHOWN, SORTS, addressOf, filterOf, statesOf, type Shown } from "../wants-filter";
import { WANT_STATE_LABEL, withoutYear } from "../words";

/** The queue: what is pending or on its way. A Want opens its own page; the Library is only what is held. */
const PAGE = 50;

const EVERY = Object.keys(WANT_STATE_LABEL) as WantState[];

/** The count beside the heading. */
const COUNTED: Record<Shown, string> = {
  open: "open",
  done: "done",
  cancelled: "cancelled",
  all: "in all",
};

export function Wants() {
  const { query } = useLocation();
  const page = usePage();
  const filter = filterOf(query);
  const { name, shown, sort } = filter;
  const { typed, setTyped, clear } = useNameFilter(name, (next) => redirect(addressOf({ ...filter, name: next })));
  const loaded = useLoad(
    `wants:${name}:${shown}:${sort}:${page}`,
    async () => {
      const states = statesOf(shown, EVERY);
      const [{ items: wants, total }, { items: jobs }] = await Promise.all([
        call<WantListOutput>("want_list", { name: name || undefined, states, sort, offset: page * PAGE, limit: PAGE }),
        call<JobListOutput>("job_list", { state: "running", limit: MAX_PAGE }),
      ]);
      const downloads = new Map<string, DownloadProgress[]>();
      for (const job of jobs) {
        if (job.download && job.want_id) {
          downloads.set(job.want_id, [...(downloads.get(job.want_id) ?? []), job.download]);
        }
      }
      return { wants, total, downloads };
    },
    (change, { downloads }) => {
      if (change.kind === "event") return change.event.name !== "feed_gap";
      if (change.kind !== "nudge") return false;
      if (change.nudge.name === "job") return true;
      // A Download not shown yet; a shown one moves by itself.
      const id = change.nudge.name === "download" ? change.nudge.download.client_download_id : undefined;
      return id !== undefined && ![...downloads.values()].flat().some((d) => d.client_download_id === id);
    },
  );
  const filtered = !!name || shown !== "open";

  return (
    <section>
      <div className="page-head">
        <h1>Wants</h1>
        {loaded.status === "ready" && (
          <span className="count">
            {loaded.value.total} {name ? "matching" : COUNTED[shown]}
          </span>
        )}
      </div>
      <div className="toolbar">
        <input
          type="search"
          aria-label="Filter by name"
          placeholder="Filter by name"
          value={typed}
          onChange={(event) => setTyped(event.target.value)}
        />
        <select
          aria-label="State"
          value={shown}
          onChange={(event) => redirect(addressOf({ ...filter, shown: event.target.value as Shown }))}
        >
          {SHOWN.map((option) => (
            <option key={option.value} value={option.value}>
              {option.label}
            </option>
          ))}
        </select>
        <select
          aria-label="Sort"
          value={sort}
          onChange={(event) => redirect(addressOf({ ...filter, sort: event.target.value as WantSort }))}
        >
          {SORTS.map((option) => (
            <option key={option.value} value={option.value}>
              {option.label}
            </option>
          ))}
        </select>
        {filtered && (
          <button
            type="button"
            className="link clear-filters"
            onClick={() => {
              clear();
              redirect(addressOf({ name: "", shown: "open", sort }));
            }}
          >
            Clear
          </button>
        )}
      </div>
      {loaded.status === "loading" && <Loading />}
      {loaded.status === "failed" && <ErrorBox error={loaded.error} />}
      {loaded.status === "ready" &&
        (loaded.value.total === 0 && filtered ? (
          <Empty title="Nothing matches" />
        ) : loaded.value.total === 0 ? (
          <Empty title="Nothing wanted">
            <SearchLink>Search</SearchLink>
          </Empty>
        ) : (
          <table className="list wants stack">
            <thead>
              <tr>
                <th>Name</th>
                <th>State</th>
                <th>Profile</th>
                <th>Added</th>
              </tr>
            </thead>
            <tbody>
              {loaded.value.wants.map((want) => (
                <WantRow key={want.id} want={want} downloads={loaded.value.downloads.get(want.id) ?? []} />
              ))}
            </tbody>
          </table>
        ))}
      {loaded.status === "ready" && <Pager path="/wants" page={page} pages={Math.ceil(loaded.value.total / PAGE)} />}
    </section>
  );
}

function WantRow({ want, downloads }: { want: WantDetail; downloads: DownloadProgress[] }) {
  const { title } = want;
  // The pill already says Queued; a show's many season Downloads would crowd the row, so one bar.
  const moving = downloads.filter((download) => download.state !== "queued").slice(0, 1);
  return (
    <tr>
      <td className="name">
        <Link to={`/wants/${want.id}`}>{withoutYear(title.name, title.year)}</Link>{" "}
        <span className="name-year">
          {title.year != null && <span className="muted">({title.year}) </span>}
          <KindTag kind={title.kind} />
        </span>
      </td>
      <td className="state" data-label="State">
        <div className="state-lines">
          <span>
            <WantPill state={want.state} />
            <ReadOnlyMediaPathLink media_path={want.read_only_media_path} />
          </span>
          {moving.map((download) => (
            <DownloadBar key={download.client_download_id} download={download} compact />
          ))}
          <WantLine want={want} />
        </div>
      </td>
      <td className="profile" data-label="Profile">
        {want.title.profile_id}
      </td>
      <td className="muted added" data-label="Added">
        <Ago at={want.added_at} />
      </td>
    </tr>
  );
}
