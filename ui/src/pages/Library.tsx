import { type ReactNode, useEffect, useId, useState } from "react";
import { call } from "../api";
import { Empty, ErrorBox, Loading, NoMatches, remember, remembered, useChoices, useMediaPaths, useWatchSync } from "../common";
import { rereadsLibrary } from "../live";
import { redirect, useLocation } from "../router";
import type { MediaPathTitles, TitleListOutput, TitleSort, TitleSummary } from "../types";
import {
  KINDS,
  QUALITIES,
  SORTS,
  STATES,
  WATCHED_SORT,
  addressOf,
  askOf,
  chipsOf,
  filterOf,
  yearsOf,
  type LibraryFilter,
} from "../library-filter";
import { FilterChips, MoreOnScroll, TextFilter, usePagedList } from "../paged-list";
import { TitleCard } from "../title-card";
import { UnmatchedTab, useNoMatch, useUnmatched } from "../unmatched";
import { HardErrors } from "../hard-errors";
import { countOfWhole, unmatchedWords } from "../words";
import { tagSuggestions, tagsOf } from "../placement-rules";
import { ScanHead } from "../scan";
import { PageHead } from "../page-head";
import { useLeaveGuard } from "../fields";
import type { Marks } from "../organizer";
import { Switch } from "../switch";
import { Organizer } from "./Organizer";

const PAGE = 60;
const TABS = "title_list:media_paths";

/** The tabs' counts as `title_list` last served them. */
type Tabs = { all: number; mediaPaths: MediaPathTitles[] };

/** `library`: the whole Library's count, read beside a narrowed list. */
type Answer = TitleListOutput & { library?: number };

const DECADES = Array.from({ length: 11 }, (_, n) => `${2020 - n * 10}s`);

// The Library is what is held (`title_list`'s default): a Want with nothing on disk is on
// Wants only, and joins the grid when its first file is placed. The filters live in the
// address, replaced rather than pushed, so a reload keeps them and Back from a Title
// returns to them.
export function Library() {
  const { query } = useLocation();
  const filters = filterOf(query);
  const address = addressOf(filters);
  // The Watched column, its filter and its sort exist only in Organize while a Jellyfin syncs (#2759).
  const watching = useWatchSync() && filters.organize;
  // A Media path's tab narrows the list but is no filter: an empty one reads Empty (#2454).
  const chipped = chipsOf(filters, watching).length > 0;
  // Chips or a tab: only decides whether the summary counts against the whole Library.
  const filtered = chipped || !!filters.mediaPath;
  const setFilters = (next: Partial<LibraryFilter>) => redirect(addressOf({ ...filters, ...next }));
  // Kept here, not in the Organizer, so Apply's list and the leave guard see them; Organize turned off drops them all.
  const marks = useState<Marks>({});
  const leaving = useLeaveGuard(Object.keys(marks[0]).length > 0);
  const dropMarks = marks[1];
  useEffect(() => {
    if (!filters.organize) dropMarks((kept) => (Object.keys(kept).length > 0 ? {} : kept));
  }, [filters.organize, dropMarks]);

  const list = usePagedList<TitleSummary, Answer>({
    key: `title_list:${address}`,
    page: PAGE,
    read: (offset, limit): Promise<Answer> => {
      // The whole Library's count is read with the first page; a later page keeps it.
      const library: Promise<number | undefined> =
        filtered && offset === 0
          ? call<TitleListOutput>("title_list", { held: true, limit: 1 }).then((every) => every.total)
          : Promise.resolve(filtered ? list.last?.library : undefined);
      const page = call<TitleListOutput>("title_list", { ...askOf(filters), offset, limit });
      return Promise.all([page, library]).then(([answer, every]) => {
        remember(TABS, { all: answer.all, mediaPaths: answer.media_paths } satisfies Tabs);
        return { ...answer, library: every };
      });
    },
    rereadOn: (change, titles) =>
      rereadsLibrary(change, (id) => titles.some((t) => t.downloads.some((d) => d.client_download_id === id))),
    idOf: (summary) => summary.title.id,
  });

  const choices = useChoices();
  const titles = list.items ?? [];
  // The last tabs served, so they hold still while another filter's list loads.
  const tabs = remembered<Tabs>(TABS);
  const total = list.total;
  const all = list.last?.library;
  const clear = () => redirect(addressOf({ ...filterOf(new URLSearchParams()), sort: filters.sort, organize: filters.organize }));
  const chips = chipsOf(filters, watching).map((chip) => ({
    key: chip.key,
    label: chip.label,
    remove: () => setFilters(chip.without),
  }));
  const mediaPaths = useMediaPaths();
  const knownTags = mediaPaths.status === "ready" ? mediaPaths.value.tags : [];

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
        { id: "", label: "Everything", titles: tabs?.all },
        ...(tabs?.mediaPaths ?? []).map((tab) => ({
          id: tab.media_path_id,
          label: tab.media_path_id,
          titles: tab.titles,
        })),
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
        <HardErrors />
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
  const organizing = filters.organize && !none;
  const head = (
    <>
      <PageHead
        title="Library"
        summary={total !== undefined && countOfWhole(total, filtered ? all : undefined, "Title")}
        actions={<ScanHead key={filters.mediaPath} mediaPath={filters.mediaPath} />}
        tabs={tabRow}
      />
      <HardErrors />
    </>
  );
  const bar = (actions: ReactNode) =>
    !none && (
      <>
        <FilterBar>
          <TextFilter label="Filter by name" value={filters.name} onChange={(name) => setFilters({ name })} />
          <Choice label="Kind" value={filters.kind} options={KINDS} onChange={(kind) => setFilters({ kind })} />
          <Choice label="State" value={filters.state} options={STATES} onChange={(state) => setFilters({ state })} />
          <TextFilter
            label="Tag"
            className="tag-filter"
            value={filters.tags.join(" ")}
            onChange={(tags) => setFilters({ tags: tagsOf(tags) })}
            read={(text) =>
              mediaPaths.status === "ready" ? knownTagsOf(text, knownTags) : tagsOf(text).join(" ")
            }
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
          <div className="segmented" role="group" aria-label="Only">
            <Toggle
              label="Locked"
              on={filters.locked}
              onChange={(locked) => setFilters({ locked })}
            />
            <Toggle label="Warning" on={filters.warned} onChange={(warned) => setFilters({ warned })} />
            {watching && <Toggle label="Never watched" on={filters.unwatched} onChange={(unwatched) => setFilters({ unwatched })} />}
          </div>
          <Choice
            label="Sort"
            value={askOf(filters, watching).sort}
            options={watching ? [...SORTS, WATCHED_SORT] : SORTS}
            onChange={(sort: TitleSort) => setFilters({ sort })}
          />
          <label className="organize-switch">
            Organize
            <Switch label="Organize" on={filters.organize} onChange={(organize) => setFilters({ organize })} />
          </label>
          {actions}
        </FilterBar>
        <FilterChips chips={chips} clear={total ? clear : undefined} />
      </>
    );
  if (organizing) {
    return (
      <section className="organizer-page fill-window">
        {head}
        <Organizer ask={askOf(filters, watching)} watching={watching} marks={marks} bar={bar} />
        {leaving}
      </section>
    );
  }
  return (
    <section>
      {head}
      {bar(null)}
      {list.error && <ErrorBox error={list.error} />}
      {!list.error && total === 0 && !list.loading && (
        chipped ? <NoMatches clear={clear} /> : <Empty title="No Titles" />
      )}
      <ul className="grid">
        {titles.map((summary) => (
          <TitleCard key={summary.title.id} summary={summary} noMatch={noMatch.has(summary.title.id)} />
        ))}
      </ul>
      {list.loading && titles.length === 0 && <Loading />}
      {titles.length > 0 && <MoreOnScroll list={list.scroll} />}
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

function Toggle(props: { label: string; on: boolean; onChange: (on: boolean) => void }) {
  return (
    <button
      type="button"
      className={props.on ? "on" : undefined}
      aria-pressed={props.on}
      onClick={() => props.onChange(!props.on)}
    >
      {props.label}
    </button>
  );
}

/** Typed Tags, each one some Title shows, as the address holds them; undefined when one is not. */
function knownTagsOf(text: string, known: string[]): string | undefined {
  const tags = tagsOf(text);
  return tags.every((tag) => known.includes(tag)) ? tags.join(" ") : undefined;
}

/**
 * A list's filters. Below 40rem they fold behind one Filters button, so the list starts on the
 * first screen (#2011); `FilterChips` still shows what is on.
 */
function FilterBar({ children }: { children: ReactNode }) {
  const [open, setOpen] = useState(false);
  const id = useId();
  return (
    <div className="toolbar">
      <button type="button" className="filters-fold" aria-expanded={open} aria-controls={id} onClick={() => setOpen(!open)}>
        Filters
      </button>
      <div id={id} className={open ? "filter-fields open" : "filter-fields"}>
        {children}
      </div>
    </div>
  );
}
