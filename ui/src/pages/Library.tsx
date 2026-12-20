import { type ReactNode, useEffect, useId, useMemo, useState } from "react";
import { MAX_PAGE, call } from "../api";
import { Empty, ErrorBox, Loading, NoMatches, type Loaded, useChoices, useLoad, useWatchSync } from "../common";
import { rereadsLibrary } from "../live";
import { redirect, useLocation } from "../router";
import type { ListedTitle, MediaPathId, TitleId, TitleListOutput } from "../types";
import {
  KINDS,
  QUALITIES,
  FINDINGS_SORT,
  SORTS,
  STATES,
  WATCHED_SORT,
  addressOf,
  chipsOf,
  filterOf,
  libraryView,
  yearsOf,
  type LibraryFilter,
  type LibrarySort,
} from "../library-filter";
import { FilterChips, MoreOnScroll, TextFilter } from "../paged-list";
import { TitleCard } from "../title-card";
import { UnmatchedTab, useNoMatch, useUnmatched } from "../unmatched";
import { countOfWhole, unmatchedWords } from "../words";
import { tagSuggestions, tagsOf } from "../placement-rules";
import { ScanHead } from "../scan";
import { PageHead } from "../page-head";
import { useLeaveGuard } from "../fields";
import type { Marks } from "../organizer";
import { Check } from "../check";
import { Organizer } from "./Organizer";

const PAGE = 60;

/** The Library's Titles, read once; filters and sorts run on them in the page. `mediaPaths`: every Media path in order. */
type Listed = { rows: ListedTitle[]; mediaPaths: MediaPathId[] };

/**
 * Every held Title, page by page, as `title_list`'s limit caps every list. Read in the default order, Recently added,
 * so `arrived` sees the rows so far and the head of that order is true before the last page comes.
 * A Title added or removed between pages shifts the offsets: rows are kept by id, so none comes twice,
 * and a count that misses the last page's total reads the list once more.
 */
async function everyHeld(arrived: (rows: ListedTitle[]) => void, again = true): Promise<Listed> {
  const rows = new Map<TitleId, ListedTitle>();
  // Tabs are counted from the rows, so the first page skips placing every Title (#2842).
  const read = (offset: number, limit: number) => call<TitleListOutput>("title_list", { held: true, sort: "added", limit, offset, counts: false });
  const keep = (page: TitleListOutput) => {
    for (const row of page.items) if (!rows.has(row.title.id)) rows.set(row.title.id, row);
  };
  // A first page of one screen's cards draws them while the rest is read.
  let page = await read(0, PAGE);
  keep(page);
  for (let offset = 0; page.next_offset != null && page.next_offset > offset; ) {
    arrived([...rows.values()]);
    offset = page.next_offset;
    // The rest at once, in as few even pages as the limit allows, so the server reads them side by side (#2836).
    // The last takes all it may, as a lone page did, so a Title added meanwhile still comes.
    const count = Math.max(1, Math.ceil((page.total - offset) / MAX_PAGE));
    const limit = Math.ceil((page.total - offset) / count);
    const pages = await Promise.all(Array.from({ length: count }, (_, n) => read(offset + n * limit, n === count - 1 ? MAX_PAGE : limit)));
    pages.forEach(keep);
    page = pages[count - 1];
    offset += (count - 1) * limit;
  }
  if (again && rows.size !== page.total) return everyHeld(arrived, false);
  return { rows: [...rows.values()], mediaPaths: page.media_paths.map((tab) => tab.media_path_id) };
}

const DECADES = Array.from({ length: 11 }, (_, n) => `${2020 - n * 10}s`);

// The Library is what is held (`title_list`'s default): a Want with nothing on disk is on
// Wants only, and joins the grid when its first file is placed. The filters live in the
// address, replaced rather than pushed, so a reload keeps them and Back from a Title
// returns to them. They run on the Titles read once, so a change sends no request.
export function Library() {
  const { query } = useLocation();
  const filters = filterOf(query);
  const address = addressOf(filters);
  // The Watched column, its filter and its sort exist only in Organize while a Jellyfin or Plex syncs (#2759).
  const watching = useWatchSync() && filters.organize;
  // A Media path's tab narrows the list but is no filter: an empty one reads Empty (#2454).
  const chipped = chipsOf(filters, watching).length > 0;
  // Chips or a tab: only decides whether the summary counts against the whole Library.
  const filtered = chipped || !!filters.mediaPath;
  const setFilters = (next: Partial<LibraryFilter>) => redirect(addressOf({ ...filters, ...next }));

  const [arrived, setArrived] = useState<ListedTitle[]>();
  const listed = useLoad("library:titles", () => everyHeld(setArrived), (change, { rows }) =>
    rereadsLibrary(change, (id) => rows.some((t) => t.downloads.some((d) => d.client_download_id === id))),
  );
  const whole = listed.status === "ready" ? listed.value.rows : undefined;
  // Before the last page, only the Recently added order is true: the rows come in it.
  const rows = whole ?? (filters.sort === "added" ? arrived : undefined);
  const view = useMemo(() => rows && libraryView(rows, filters, watching), [rows, address, watching]);
  const choices = useChoices();
  const total = whole && view?.shown.length;
  const clear = () => redirect(addressOf({ ...filterOf(new URLSearchParams()), sort: filters.sort, organize: filters.organize }));
  const chips = chipsOf(filters, watching).map((chip) => ({
    key: chip.key,
    label: chip.label,
    remove: () => setFilters(chip.without),
  }));
  // Every Tag some held Title shows: what the tag filter can find.
  const knownTags = useMemo(() => [...new Set(whole?.flatMap((row) => row.title.tags))].sort(), [whole]);

  const unmatched = useUnmatched();
  const noMatch = useNoMatch();
  const onUnmatched = query.has("unmatched");
  // Adopting the last of it, with nothing set aside, empties the tab, which then goes.
  useEffect(() => {
    if (onUnmatched && unmatched.shown === false) redirect("/");
  }, [onUnmatched, unmatched.shown]);
  const tabRow = (
    <div className="segmented" role="group" aria-label="Media path">
      {[
        { id: "", label: "Everything", titles: whole && view?.all },
        ...(listed.status === "ready" ? listed.value.mediaPaths : []).map((id) => ({ id, label: id, titles: view?.tabs.get(id) ?? 0 })),
      ].map((tab) => {
        const on = !onUnmatched && tab.id === filters.mediaPath;
        return (
          <button
            key={tab.id}
            className={on ? "on" : undefined}
            aria-pressed={on}
            onClick={() => setFilters({ mediaPath: tab.id })}
          >
            <span className="tab-name" title={tab.id || undefined}>
              {tab.label}
            </span>
            {tab.titles !== undefined && <span className="figure tab-count">{tab.titles}</span>}
          </button>
        );
      })}
      {unmatched.shown && (
        <button
          className={onUnmatched ? "on" : undefined}
          aria-pressed={onUnmatched}
          onClick={() => redirect("/?unmatched")}
        >
          Unmatched
          <span className="figure tab-count">{unmatched.total}</span>
        </button>
      )}
    </div>
  );

  if (onUnmatched) {
    return (
      <section>
        <PageHead
          title="Library"
          summary={unmatchedWords(unmatched).join(" · ")}
          actions={<ScanHead mediaPath="" figures={false} />}
          tabs={tabRow}
        />
        <UnmatchedTab total={unmatched.total} />
      </section>
    );
  }

  // Not `ProfileSelect`: a filter needs "Any Profile". The one in the address stays offered
  // while the Profiles load, or after its Config item goes.
  const profiles = new Set(choices.status === "ready" ? choices.value.profiles.map((profile) => profile.id) : []);
  if (filters.profile) profiles.add(filters.profile);
  // With no Title at all there is nothing to filter or sort (#2204).
  const none = total === 0 && !chipped;
  const summary = total !== undefined && countOfWhole(total, filtered ? whole?.length : undefined, "Title");
  // A sort only Organize or the Watched column has reads as the default without it.
  const sortKept = filters.sort === FINDINGS_SORT.value ? filters.organize : watching || filters.sort !== WATCHED_SORT.value;
  const sortShown = sortKept ? filters.sort : SORTS[0].value;
  const bar = (actions: ReactNode) =>
    !none && (
      <>
        <FilterBar
          actions={actions}
          filters={
            <>
              <Choice label="Kind" value={filters.kind} options={KINDS} onChange={(kind) => setFilters({ kind })} />
              <Choice label="State" value={filters.state} options={STATES} onChange={(state) => setFilters({ state })} />
              <TextFilter
                label="Tag"
                className="tag-filter"
                value={filters.tags.join(" ")}
                onChange={(tags) => setFilters({ tags: tagsOf(tags) })}
                read={(text) => (whole ? knownTagsOf(text, knownTags) : tagsOf(text).join(" "))}
                takes="a Tag some Title has"
                suggest={(typed) => tagSuggestions(typed, knownTags)}
              />
              <Choice
                label="Quality held"
                value={filters.quality}
                options={QUALITIES}
                onChange={(quality) => setFilters({ quality })}
              />
              <Choice
                label="Profile"
                value={filters.profile}
                options={[{ label: "Any Profile", value: "" }, ...[...profiles].map((id) => ({ label: id, value: id }))]}
                onChange={(profile) => setFilters({ profile })}
              />
              <TextFilter
                label="Year"
                className="year-filter"
                value={filters.year}
                onChange={(year) => setFilters({ year })}
                read={(text) => (text.trim() === "" || yearsOf(text.trim()) ? text.trim() : undefined)}
                takes="a year or a decade"
                suggest={(typed) => DECADES.filter((decade) => decade.startsWith(typed.trim()))}
              />
              <Check label="Locked" on={filters.locked} onChange={(locked) => setFilters({ locked })} />
              <Check label="Warning" on={filters.warned} onChange={(warned) => setFilters({ warned })} />
              {watching && <Check label="Never watched" on={filters.unwatched} onChange={(unwatched) => setFilters({ unwatched })} />}
            </>
          }
        >
          <TextFilter label="Filter by name" value={filters.name} onChange={(name) => setFilters({ name })} />
          <Choice
            label="Sort"
            value={sortShown}
            options={[...SORTS, ...(watching ? [WATCHED_SORT] : []), ...(filters.organize ? [FINDINGS_SORT] : [])]}
            onChange={(sort: LibrarySort) => setFilters({ sort })}
          />
        </FilterBar>
        <FilterChips chips={chips} clear={total ? clear : undefined} />
      </>
    );
  const shared: Shared = { listed, view, whole, summary, tabRow, bar, mediaPath: filters.mediaPath, setFilters };
  return filters.organize && !none ? (
    <OrganizeLibrary {...shared} watching={watching} onDoctor={() => setFilters({ sort: FINDINGS_SORT.value })} />
  ) : (
    <CardsLibrary {...shared} none={none} clear={chipped ? clear : undefined} address={address} noMatch={noMatch} />
  );
}

/** What both views take from the page: the Titles read once, the filters' view of them, and the head's tabs and filter bar. */
type Shared = {
  listed: Loaded<Listed>;
  view: ReturnType<typeof libraryView> | undefined;
  whole: ListedTitle[] | undefined;
  summary: ReactNode;
  tabRow: ReactNode;
  bar: (actions: ReactNode) => ReactNode;
  mediaPath: string;
  setFilters: (next: Partial<LibraryFilter>) => void;
};

/** The Library: the cards, Scan and Organize. `clear`: set while a filter is on. */
function CardsLibrary(props: Shared & { none: boolean; clear: (() => void) | undefined; address: string; noMatch: Set<string> }) {
  const { listed, view, whole, address } = props;
  // The cards drawn: a page more as the end nears, from the top again at each new view.
  const [drawn, setDrawn] = useState({ address, count: PAGE });
  const count = drawn.address === address ? drawn.count : PAGE;
  const more = { count, left: Math.max(0, (view?.shown.length ?? 0) - count), loading: false, more: () => setDrawn({ address, count: count + PAGE }) };
  const head = (
    <PageHead
      title="Library"
      summary={props.summary}
      actions={
        <>
          <ScanHead key={props.mediaPath} mediaPath={props.mediaPath} />
          {!props.none && (
            <button type="button" onClick={() => props.setFilters({ organize: true })}>
              Organize
            </button>
          )}
        </>
      }
      tabs={props.tabRow}
    />
  );
  if (listed.status === "failed") {
    return (
      <section>
        {head}
        <ErrorBox error={listed.error} />
      </section>
    );
  }
  const cards = view?.shown.slice(0, count) ?? [];
  const reading = listed.status === "loading" && cards.length < count;
  const empty = whole && view?.shown.length === 0;
  return (
    <section>
      {head}
      {props.bar(null)}
      {empty && (props.clear ? <NoMatches clear={props.clear} /> : <Empty title="No Titles" />)}
      <ul className="grid">
        {cards.map((summary) => (
          <TitleCard key={summary.title.id} summary={summary} noMatch={props.noMatch.has(summary.title.id)} />
        ))}
      </ul>
      {reading && <Loading />}
      {!reading && cards.length > 0 && <MoreOnScroll list={more} />}
    </section>
  );
}

/** Organize Library: the table, its marks and Apply; Back to Library drops the marks. */
function OrganizeLibrary(props: Shared & { watching: boolean; onDoctor: () => void }) {
  const { listed, view, whole } = props;
  // Here, not in the Organizer, so the leave guard sees them; leaving the view drops them.
  const marks = useState<Marks>({});
  const leaving = useLeaveGuard(Object.keys(marks[0]).length > 0);
  return (
    <section className="organizer-page fill-window">
      <PageHead
        title="Organize Library"
        summary={props.summary}
        actions={
          <>
            <ScanHead key={props.mediaPath} mediaPath={props.mediaPath} scan={false} />
            <button type="button" onClick={() => props.setFilters({ organize: false })}>
              Back to Library
            </button>
          </>
        }
        tabs={props.tabRow}
      />
      {listed.status === "failed" ? (
        <ErrorBox error={listed.error} />
      ) : whole && view ? (
        <Organizer rows={whole} shown={view.shown} watching={props.watching} marks={marks} bar={props.bar} onDoctor={props.onDoctor} />
      ) : (
        <Loading />
      )}
      {leaving}
    </section>
  );
}

function Choice<V extends string>(props: {
  label: string;
  value: V;
  options: { label: string; value: V }[];
  onChange: (value: V) => void;
}) {
  return (
    <select aria-label={props.label} value={props.value} onChange={(event) => props.onChange(event.target.value as V)}>
      {props.options.map((option) => (
        <option key={option.value} value={option.value}>
          {option.label}
        </option>
      ))}
    </select>
  );
}

/** Typed Tags, each one some Title shows, as the address holds them; undefined when one is not. */
function knownTagsOf(text: string, known: string[]): string | undefined {
  const tags = tagsOf(text);
  return tags.every((tag) => known.includes(tag)) ? tags.join(" ") : undefined;
}

/** The toolbar: the name and the sort, then Filters, which opens one more row holding the other filters; `actions` at the end. */
function FilterBar({ children, filters, actions }: { children: ReactNode; filters: ReactNode; actions: ReactNode }) {
  const [open, setOpen] = useState(false);
  const id = useId();
  return (
    <div className="toolbar library-toolbar">
      <div className="toolbar-row">
        {children}
        <button type="button" className="filters-open" aria-expanded={open} aria-controls={id} onClick={() => setOpen(!open)}>
          <FilterGlyph />
          Filters
        </button>
        {actions && <span className="toolbar-end">{actions}</span>}
      </div>
      {open && (
        <div id={id} className="toolbar-row filter-fields">
          {filters}
        </div>
      )}
    </div>
  );
}

function FilterGlyph() {
  return (
    <svg viewBox="0 0 16 16" width="14" height="14" fill="none" stroke="currentColor" strokeWidth="1.4" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
      <path d="M2 3h12l-4.5 5.5V13L6.5 11.5V8.5L2 3z" />
    </svg>
  );
}
