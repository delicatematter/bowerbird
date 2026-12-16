import { Fragment } from "react";
import { MAX_PAGE, call } from "../api";
import {
  Ago,
  DownloadBar,
  Empty,
  ErrorBox,
  KindTag,
  Loading,
  Poster,
  ReadOnlyMediaPathLink,
  WantLine,
  WantPill,
  remember,
  remembered,
  useLoad,
  useNameFilter,
} from "../common";
import { type LiveMessage, wordChanged, useNow } from "../live";
import { FilterChips, MoreOnScroll, usePagedList } from "../paged-list";
import { Link, redirect, useLocation } from "../router";
import { SearchLink } from "../search";
import { TrackerNames } from "../tracker-names";
import type {
  BestSeen,
  DownloadProgress,
  JobListOutput,
  StateCount,
  WantDetail,
  WantListOutput,
  WantSort,
  WantState,
} from "../types";
import { SORTS, addressOf, filterOf, statesOf, type Shown } from "../wants-filter";
import {
  ATTEMPT_OUTCOME_LABEL,
  WANT_STATE_LABEL,
  agoLabel,
  countOf,
  dateLabel,
  pillClass,
  qualityLead,
  seasonLabel,
  sizeLabel,
  tone,
  untilLabel,
  withoutYear,
} from "../words";

/** The queue: what is pending or on its way. A Want opens its own page; the Library is only what is held. */
const PAGE = 50;

const EVERY = Object.keys(WANT_STATE_LABEL) as WantState[];

const CLOSED: WantState[] = ["available", "canceled"];

/** The counts as `want_list` last served them, so they hold still while another filter loads. */
const COUNTS = "want_list:by_state";

export function Wants() {
  const { query } = useLocation();
  const filter = filterOf(query, EVERY);
  const { name, shown, sort } = filter;
  const { typed, setTyped, clear } = useNameFilter(name, (next) => redirect(addressOf({ ...filter, name: next })));
  const downloads = useRunningDownloads();
  const list = usePagedList<WantDetail, WantListOutput>({
    key: `want_list:${name}:${shown}:${sort}`,
    page: PAGE,
    read: (offset, limit) =>
      call<WantListOutput>("want_list", { name: name || undefined, states: statesOf(shown, EVERY), sort, offset, limit }).then(
        (listed) => {
          remember(`${COUNTS}:${name}`, listed.by_state);
          return listed;
        },
      ),
    rereadOn: (change) => rereadsWants(change, downloads),
    idOf: (want) => want.id,
  });
  const counts = remembered<StateCount[]>(`${COUNTS}:${name}`);
  const filtered = !!name || shown !== "open";
  const show = (next: Shown) => redirect(addressOf({ ...filter, shown: next }));
  const clearTo = (next: typeof filter) => () => {
    clear();
    redirect(addressOf(next));
  };
  // The state is shown by the counts, not a chip.
  const chips = name ? [{ key: "name", label: `“${name}”`, remove: clearTo({ ...filter, name: "" }) }] : [];
  const clearAll = clearTo({ name: "", shown: "open", sort });
  const wants = list.items ?? [];
  const total = list.total;

  return (
    <section>
      <div className="page-head">
        <h1>Wants</h1>
        {total !== undefined && <span className="count">{countOf(total, "want")}</span>}
      </div>
      {counts && <StateCounts counts={counts} shown={shown} onShow={show} />}
      <div className="toolbar">
        <input
          type="search"
          aria-label="Filter by name"
          placeholder="Filter by name"
          value={typed}
          onChange={(event) => setTyped(event.target.value)}
        />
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
      </div>
      <FilterChips chips={chips} clear={clearAll} />
      {list.error && <ErrorBox error={list.error} />}
      {!list.error &&
        total === 0 &&
        !list.loading &&
        (filtered ? (
          <Empty title="Nothing matches">
            <button type="button" onClick={clearAll}>
              Clear filters
            </button>
          </Empty>
        ) : (
          <Empty title="Nothing wanted">
            <SearchLink>Search</SearchLink>
          </Empty>
        ))}
      {wants.length > 0 && (
        <ul className="want-cards">
          {wants.map((want) => (
            <WantCard key={want.id} want={want} downloads={downloads.get(want.id) ?? []} />
          ))}
        </ul>
      )}
      {list.loading && wants.length === 0 && <Loading />}
      {wants.length > 0 && <MoreOnScroll list={list.scroll} />}
    </section>
  );
}

/** Running Downloads by Want, read apart from the list so a page read on scroll does not read them again. */
function useRunningDownloads(): Map<string, DownloadProgress[]> {
  const loaded = useLoad(
    "job_list:running:by_want",
    async () => {
      const { items: jobs } = await call<JobListOutput>("job_list", { state: "running", limit: MAX_PAGE });
      const downloads = new Map<string, DownloadProgress[]>();
      for (const job of jobs) {
        if (job.download && job.want_id) {
          downloads.set(job.want_id, [...(downloads.get(job.want_id) ?? []), job.download]);
        }
      }
      return downloads;
    },
    rereadsWants,
  );
  return loaded.status === "ready" ? loaded.value : NONE_RUNNING;
}

function rereadsWants(change: LiveMessage, downloads: Map<string, DownloadProgress[]>): boolean {
  if (change.kind === "event") return change.event.name !== "feed_gap";
  if (change.kind !== "nudge") return false;
  if (change.nudge.name === "job") return true;
  // A shown Download's figures move by themselves; its new word moves the Want's state.
  return change.nudge.name === "download" && wordChanged(change.nudge.download, [...downloads.values()].flat());
}

const NONE_RUNNING = new Map<string, DownloadProgress[]>();

/** Open, each state with its count, then All: each a filter. */
function StateCounts({ counts, shown, onShow }: { counts: StateCount[]; shown: Shown; onShow: (shown: Shown) => void }) {
  const sum = (rows: StateCount[]) => rows.reduce((total, row) => total + row.wants, 0);
  const open = counts.filter((row) => !CLOSED.includes(row.state));
  const buttons: { value: Shown; label: string; wants: number; trouble?: boolean }[] = [
    { value: "open", label: "Open", wants: sum(open) },
    ...counts.map((row) => ({
      value: row.state,
      label: WANT_STATE_LABEL[row.state],
      wants: row.wants,
      trouble: tone(row.state) === "trouble",
    })),
    { value: "all", label: "All", wants: sum(counts) },
  ];
  return (
    <div className="segmented want-counts" role="group" aria-label="State">
      {buttons.map((button) => {
        const on = button.value === shown;
        return (
          <button key={button.value} className={on ? "on" : undefined} aria-pressed={on} onClick={() => onShow(button.value)}>
            <span className={button.trouble ? "trouble" : undefined}>{button.label}</span>
            <span className="figure tab-count">{button.wants}</span>
          </button>
        );
      })}
    </div>
  );
}

function WantCard({ want, downloads }: { want: WantDetail; downloads: DownloadProgress[] }) {
  const { title } = want;
  const to = `/wants/${want.id}`;
  // The pill already says Queued; a show's many season Downloads would crowd the card, so one bar.
  const moving = downloads.filter((download) => download.state !== "queued").slice(0, 1);
  return (
    <li className="want-card">
      <Link to={to} className="gate" pointerOnly>
        <Poster name={title.name} url={title.poster} />
      </Link>
      <div className="card-body">
        <Link to={to} className="card-name">
          {withoutYear(title.name, title.year)}
        </Link>
        <span className="card-meta">
          <KindTag kind={title.kind} />
          {title.year != null ? <span className="figure">{title.year}</span> : "Year unknown"}
        </span>
        <span className="want-state">
          <WantPill state={want.state} />
          <ReadOnlyMediaPathLink media_path={want.read_only_media_path} />
        </span>
        {moving.map((download) => (
          <DownloadBar key={download.client_download_id} download={download} compact />
        ))}
        <WantLine want={want} searched={false} />
        <WantFacts want={want} />
      </div>
    </li>
  );
}

/** Each value with its label: Profile, dates, the last and next search or match, and the best Release seen. */
function WantFacts({ want }: { want: WantDetail }) {
  const now = useNow();
  const tried = want.matched ? "search" : "match";
  const next = want.matched ? want.search_at : want.match_at;
  const attempt = want.last_attempt;
  return (
    <dl className="want-facts">
      <dt>Profile</dt>
      <dd>{want.title.profile_id}</dd>
      <dt>Added</dt>
      <dd>
        <Ago at={want.added_at} />
      </dd>
      {want.released && (
        <>
          <dt>Release date</dt>
          <dd>{dateLabel(want.released)}</dd>
        </>
      )}
      {(attempt || want.matched) && (
        <>
          <dt>Last {tried}</dt>
          <dd>
            {attempt ? (
              <>
                <time dateTime={attempt.at}>{agoLabel(attempt.at, now)}</time> · {ATTEMPT_OUTCOME_LABEL[attempt.outcome]}
              </>
            ) : (
              "Never"
            )}
          </dd>
        </>
      )}
      {next && (
        <>
          <dt>Next {tried}</dt>
          <dd>
            <time dateTime={next}>{untilLabel(next, now)}</time>
          </dd>
        </>
      )}
      {want.best_seen.map((seen) => (
        <Fragment key={seen.season ?? "film"}>
          <dt>{seen.season == null ? "Best seen" : `Best seen, ${seasonLabel(seen.season)}`}</dt>
          <dd>
            <BestSeenWords seen={seen} />
          </dd>
        </Fragment>
      ))}
    </dl>
  );
}

/** "WEB-DL 1080p · 7.1GB · North · Few seeders", the Release's name behind its quality. */
function BestSeenWords({ seen }: { seen: BestSeen }) {
  const size = seen.quality.size;
  return (
    <>
      <span title={seen.release_name}>{qualityLead(seen.quality)}</span>
      {size != null && size > 0 && ` · ${sizeLabel(size)}`}
      {seen.indexers.length > 0 && (
        <>
          {" · "}
          <TrackerNames ids={seen.indexers} />
        </>
      )}
      {" · "}
      <span className={pillClass("trouble")}>{seen.why}</span>
    </>
  );
}
