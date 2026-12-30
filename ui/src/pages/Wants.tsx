import { Segment, Segmented } from "../segmented";
import { call } from "../api";
import { Empty, ErrorBox, Loading, NoMatches, remember, remembered } from "../common";
import { type LiveMessage, wordChanged } from "../live";
import { Choice, FilterBar, FilterChips, MoreOnScroll, TextFilter, usePagedList } from "../paged-list";
import { redirect, useLocation } from "../router";
import { SearchButton } from "../search";
import { TitleCard } from "../title-card";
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
import { countOf, countOfWhole } from "../words";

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
  // Filters and chips are not drawn before the tabs over them.
  const topDrawn = !!counts || !!list.error;
  // With no Want at all there is nothing to filter or sort.
  const none = !name && !!counts?.by_state.every((row) => row.wants === 0);

  return (
    <section>
      <PageHead
        title="Wants"
        summary={counts && total !== undefined && headCount(total, !!name || !!missing, tabOf(counts, none ? "all" : shown))}
        tabs={counts && !none && <StateCounts counts={counts} shown={shown} onShow={show} />}
      />
      {topDrawn && !none && (
        <FilterBar>
          <TextFilter label="Filter by name" value={name} onChange={(next) => redirect(addressOf({ ...filter, name: next }))} />
          <Choice label="Sort" value={sort} options={SORTS} onChange={(next: WantSort) => redirect(addressOf({ ...filter, sort: next }))} />
        </FilterBar>
      )}
      {topDrawn && <FilterChips chips={chips} />}
      {list.error && <ErrorBox error={list.error} />}
      {!list.error &&
        total === 0 &&
        !list.loading &&
        (filtered ? (
          <NoMatches clear={clearAll} />
        ) : (
          // Closed Wants exist, so the Open tab alone is empty.
          <Empty title={none ? "No wants" : "No open wants"}>
            <SearchButton>Search films and shows</SearchButton>
          </Empty>
        ))}
      {list.loading && wants.length === 0 && <Loading />}
      {wants.length > 0 && (
        <ul className="grid">
          {wants.map((want) => (
            <TitleCard key={want.id} summary={want.summary} want={want} />
          ))}
        </ul>
      )}
      {wants.length > 0 && <MoreOnScroll list={list.scroll} />}
    </section>
  );
}

function rereadsWants(change: LiveMessage, downloads: DownloadProgress[]): boolean {
  if (change.kind === "event") return true;
  if (change.kind !== "nudge") return false;
  // Its look-up's match writes no Event.
  if (change.nudge.name === "job" || change.nudge.name === "title") return true;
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
  return named ? countOfWhole(listed, tab.wants, "want") : countOf(tab.wants, "want");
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
