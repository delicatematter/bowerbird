import { Segment, Segmented } from "../segmented";
import { call } from "../api";
import { KindMark, WantPill, When, Year, DownloadBar, Empty, ErrorBox, Joined, Loading, NoMatches, remember, remembered } from "../common";
import { type LiveMessage, wordChanged } from "../live";
import { Choice, FilterBar, FilterChips, MoreOnScroll, TextFilter, usePagedList } from "../paged-list";
import { Link, redirect, useLocation } from "../router";
import { SearchButton } from "../search";
import { ColumnTable, type Columns } from "../columns";
import { TableRow } from "../table-row";
import { STATES, WANT_STATES } from "../states";
import type {
  DownloadProgress,
  ListedWant,
  TitleListWantedOutput,
  WantSort,
  WantState,
} from "../types";
import { SORTS, TAB_OF, addressOf, filterOf, statesOf, type Shown } from "../wants-filter";
import { PageHead } from "../page-head";
import {
  ATTEMPT_OUTCOME_LABEL,
  countOf,
  countOfWhole,
  isShow,
  sizeLabel,
  outOf,
  withoutYear,
} from "../words";

/** The queue: what is pending or on its way. A Want opens its own page; the Library is only what is held. */
const PAGE = 50;

/** The counts as `title_list_wanted` last served them, so they hold still while another filter loads. */
const COUNTS = "title_list_wanted:counts";

type Counts = Pick<TitleListWantedOutput, "by_state" | "open">;

export function Wants() {
  const { query } = useLocation();
  const filter = filterOf(query, WANT_STATES);
  const { name, shown, sort, missing } = filter;
  const list = usePagedList<ListedWant, TitleListWantedOutput>({
    key: `title_list_wanted:${name}:${shown}:${sort}:${missing}`,
    page: PAGE,
    read: (offset, limit): Promise<TitleListWantedOutput> => {
      const states = statesOf(shown, WANT_STATES);
      // Under a name, this read supplies only the tab counts, so a name never narrows them.
      const every: Promise<TitleListWantedOutput | undefined> =
        name && offset === 0 ? call<TitleListWantedOutput>("title_list_wanted", { states, limit: 1 }) : Promise.resolve(undefined);
      const page = call<TitleListWantedOutput>("title_list_wanted", { name: name || undefined, states, missing, sort, offset, limit });
      return Promise.all([page, every]).then(([listed, every]) => {
        const counted = name ? every : listed;
        if (counted) remember(COUNTS, { by_state: counted.by_state, open: counted.open });
        return listed;
      });
    },
    rereadOn: (change, wants) => rereadsWants(change, wants.flatMap((want) => want.summary.downloads)),
    idOf: (want) => want.id,
  });
  const counts = remembered<Counts>(COUNTS);
  const filtered = !!name || !!missing || shown !== "open";
  const show = (next: Shown) => redirect(addressOf({ ...filter, shown: next }));
  const clearTo = (next: typeof filter) => () => redirect(addressOf(next));
  // The state is shown by the counts, not a chip.
  const chips = [
    ...(name ? [{ key: "name", label: `“${name}”`, remove: clearTo({ ...filter, name: "" }) }] : []),
    ...(missing ? [{ key: "missing", label: STATES.missing.word, remove: clearTo({ ...filter, missing: false }) }] : []),
  ];
  const clearAll = clearTo({ name: "", shown: "open", sort });
  const wants = list.items ?? [];
  const total = list.total;
  // With no Want at all there is nothing to filter or sort.
  const none = !name && !!counts?.by_state.every((row) => row.wants === 0);

  return (
    <section>
      <PageHead
        title="Wants"
        summary={counts && total !== undefined && headCount(total, !!name || !!missing, tabOf(counts, none ? "all" : shown))}
        tabs={counts && !none && <StateCounts counts={counts} shown={shown} onShow={show} />}
      />
      {!none && (
        <FilterBar>
          <TextFilter label="Filter by name" value={name} onChange={(next) => redirect(addressOf({ ...filter, name: next }))} />
          <Choice label="Sort" value={sort} options={SORTS} onChange={(next: WantSort) => redirect(addressOf({ ...filter, sort: next }))} />
        </FilterBar>
      )}
      <FilterChips chips={chips} />
      {list.error && <ErrorBox error={list.error} />}
      {!list.error &&
        total === 0 &&
        !list.loading &&
        (filtered ? (
          <NoMatches clear={clearAll} />
        ) : (
          // Closed Wants exist, so the Open tab alone is empty.
          <Empty title={none ? "No Wants" : "No open Wants"}>
            <SearchButton>Search films and shows</SearchButton>
          </Empty>
        ))}
      {list.loading && wants.length === 0 && <Loading />}
      {wants.length > 0 && <WantTable wants={wants} />}
      {wants.length > 0 && <MoreOnScroll list={list.scroll} />}
    </section>
  );
}

function rereadsWants(change: LiveMessage, downloads: DownloadProgress[]): boolean {
  if (change.kind === "event") return change.event.name !== "feed_gap";
  if (change.kind !== "nudge") return false;
  if (change.nudge.name === "job") return true;
  // A shown Download's figures move by themselves; its new word moves the Want's state.
  return change.nudge.name === "download" && wordChanged(change.nudge.download, downloads);
}

type Tab = { value: Shown; label: string; wants: number; trouble?: boolean };

/** Open, as served, each state with its count, then All. */
function tabsOf({ by_state, open }: Counts): Tab[] {
  const states = new Map<WantState, Tab>();
  for (const row of by_state) {
    const state = TAB_OF[row.state] ?? row.state;
    const tab = states.get(state);
    if (tab) tab.wants += row.wants;
    else states.set(state, { value: state, label: STATES[state].word, wants: row.wants, trouble: STATES[state].tone === "trouble" });
  }
  return [
    { value: "open", label: "Open", wants: open },
    ...states.values(),
    { value: "all", label: "All", wants: by_state.reduce((total, row) => total + row.wants, 0) },
  ];
}

/** A state no Want is in has no row, so no tab: it counts 0. Open and All always have one, so the fallback is a state. */
function tabOf(counts: Counts, shown: Shown): Tab {
  return tabsOf(counts).find((tab) => tab.value === shown) ?? { value: shown, label: STATES[shown as WantState].word, wants: 0 };
}

/** The head's count. */
function headCount(listed: number, named: boolean, tab: Tab): string {
  return named ? countOfWhole(listed, tab.wants, "Want") : countOf(tab.wants, "Want");
}

function StateCounts({ counts, shown, onShow }: { counts: Counts; shown: Shown; onShow: (shown: Shown) => void }) {
  const buttons = tabsOf(counts);
  return (
    <Segmented label="State" className="want-counts">
      {buttons.map((button) => (
        <Segment key={button.value} on={button.value === shown} count={button.wants} onClick={() => onShow(button.value)}>
          <span className={button.trouble ? "trouble" : undefined}>{button.label}</span>
        </Segment>
      ))}
    </Segmented>
  );
}

const WANT_COLUMNS: Columns = { name: "wants", widths: [null, "130px", "120px", "150px", "290px", "130px"], narrow: [null, "19%", "12%", "13%", "18%", "17.5%"] };

/** A row per Want, the columns a person sorts and scans by; a running Download on a line of its own under it. */
function WantTable({ wants }: { wants: ListedWant[] }) {
  return (
    <ColumnTable columns={WANT_COLUMNS} className="stack">
      <thead>
        <TableRow rowStyle="head">
          <th>Title</th>
          <th>State</th>
          <th>Profile</th>
          <th className="num">In Library</th>
          <th>Last try</th>
          <th>Next try</th>
        </TableRow>
      </thead>
      <tbody>
        {wants.map((want) => (
          <WantRow key={want.id} want={want} />
        ))}
      </tbody>
    </ColumnTable>
  );
}

function WantRow({ want }: { want: ListedWant }) {
  const { title, summary, progress, last_attempt: attempt } = want;
  // A search, or a match while it is not matched yet.
  const last = attempt?.at ?? want.searched_at;
  const next = want.matched ? want.search_at : want.match_at;
  const held = isShow(title.kind) ? `${progress.available} of ${outOf(progress)}` : summary.bytes > 0 && sizeLabel(summary.bytes);
  return (
    <>
      <TableRow rowStyle="plain" opens>
        <td className="row-name">
          <KindMark kind={title.kind} /> <Link to={`/titles/${title.id}`}>{withoutYear(title.name, title.year)}</Link>{" "}
          <span className="muted">
            <Year year={title.year} />
          </span>
        </td>
        <td data-label="State">
          <WantPill state={want.state} kind={title.kind} />
        </td>
        <td data-label="Profile">{title.profile_id}</td>
        <td className="num" data-label="In Library">
          {held}
        </td>
        <td className="muted" data-label="Last try">
          {last && <Joined parts={[<When at={last} />, ...(attempt && attempt.outcome !== "shadowed" ? [ATTEMPT_OUTCOME_LABEL[attempt.outcome]] : [])]} />}
        </td>
        <td className="muted nowrap" data-label="Next try">
          {next && <When at={next} due />}
        </td>
      </TableRow>
      {summary.downloads.length > 0 && (
        <TableRow rowStyle="more">
          <td colSpan={6}>
            {summary.downloads.map((download) => (
              <div key={download.client_download_id} className="job-download">
                <DownloadBar download={download} />
              </div>
            ))}
          </td>
        </TableRow>
      )}
    </>
  );
}
