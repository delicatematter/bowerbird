import { useEffect, useState } from "react";
import { call } from "../api";
import {
  Empty,
  ErrorBox,
  Loading,
  remember,
  remembered,
  useChoices,
  useLoad,
  useNameFilter,
} from "../common";
import { rereadsLibrary } from "../live";
import { Link, redirect, useLocation } from "../router";
import type { MediaPathTitles, TitleListOutput, TitleSort, TitleSummary } from "../types";
import {
  KINDS,
  QUALITIES,
  SORTS,
  STATES,
  addressOf,
  askOf,
  chipsOf,
  filterOf,
  yearsOf,
  type LibraryFilter,
} from "../library-filter";
import { FilterChips, MoreOnScroll, usePagedList } from "../paged-list";
import { TitleCard } from "../title-card";
import { UnmatchedTab, useUnmatched } from "../unmatched";
import { ONBOARDING_PATH } from "../onboarding";
import { loadOnboarding, onboardingChanged } from "./Onboarding";
import { WarningLines } from "./Warnings";
import { countOf, unmatchedWords } from "../words";
import { tagOf } from "../placement-rules";
import { ScanHead } from "../scan";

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
  const filtered = chipsOf(filters).length > 0 || !!filters.mediaPath;
  const setFilters = (next: Partial<LibraryFilter>) => redirect(addressOf({ ...filters, ...next }));
  const { typed, setTyped, clear: clearName } = useNameFilter(filters.name, (name) => setFilters({ name }));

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

  const onboarding = useLoad("onboarding_get", loadOnboarding, onboardingChanged);
  const choices = useChoices();
  const titles = list.items ?? [];
  // The last tabs served, so they hold still while another filter's list loads.
  const tabs = remembered<Tabs>(TABS);
  const total = list.total;
  const all = list.last?.library;
  const noMediaPath = onboarding.status === "ready" && onboarding.value.media_paths === 0 && total === 0 && !filtered;
  const clear = () => {
    clearName();
    redirect(addressOf({ ...filterOf(new URLSearchParams()), sort: filters.sort }));
  };
  const chips = chipsOf(filters).map((chip) => ({
    key: chip.key,
    label: chip.label,
    remove: () => {
      if (chip.key === "name") clearName();
      setFilters(chip.without);
    },
  }));

  const unmatched = useUnmatched();
  const onUnmatched = query.has("unmatched");
  // Adopting or ignoring the last of it empties the tab, which then goes.
  useEffect(() => {
    if (onUnmatched && unmatched.total === 0) redirect("/");
  }, [onUnmatched, unmatched.total]);
  const tabRow = (
    <div className="segmented media-path-tabs" role="group" aria-label="Media path">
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
            {tab.label}
            {tab.titles !== undefined && <span className="figure tab-count">{tab.titles}</span>}
          </button>
        );
      })}
      {!!unmatched.total && (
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
        <div className="page-head">
          <h1>Library</h1>
          <span className="count">{unmatchedWords(unmatched).join(" · ")}</span>
          <ScanHead mediaPath="" figures={false} />
        </div>
        <WarningLines />
        <UnmatchedTab tabs={tabRow} />
      </section>
    );
  }

  // Not `ProfileSelect`: a filter needs "Any profile". The one in the address stays offered
  // while the Profiles load, or after its Config item goes.
  const profiles = new Set(choices.status === "ready" ? choices.value.profiles.map((profile) => profile.id) : []);
  if (filters.profile) profiles.add(filters.profile);
  return (
    <section>
      <div className="page-head">
        <h1>Library</h1>
        {total !== undefined && (
          <span className="count">
            {filtered && all !== undefined ? `${total} of ${countOf(all, "title")}` : countOf(total, "title")}
          </span>
        )}
        <ScanHead key={filters.mediaPath} mediaPath={filters.mediaPath} />
      </div>
      <WarningLines />
      <div className="toolbar library-filters">
        {tabRow}
        <input
          type="search"
          aria-label="Filter by name"
          placeholder="Filter by name"
          value={typed}
          onChange={(event) => setTyped(event.target.value)}
        />
        <Choice label="Kind" value={filters.kind} options={KINDS} onChange={(kind) => setFilters({ kind })} />
        <Choice label="State" value={filters.state} options={STATES} onChange={(state) => setFilters({ state })} />
        <TagFilter
          tags={filters.tags}
          seen={titles.flatMap((summary) => summary.title.tags)}
          onChange={(tags) => setFilters({ tags })}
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
          options={[{ label: "Any profile", value: "" }, ...[...profiles].map((id) => ({ label: id, value: id }))]}
          onChange={(profile) => setFilters({ profile })}
        />
        <YearFilter year={filters.year} onChange={(year) => setFilters({ year })} />
        <div className="segmented" role="group" aria-label="Only">
          <Toggle
            label="Never upgrade"
            on={filters.neverUpgrade}
            onChange={(neverUpgrade) => setFilters({ neverUpgrade })}
          />
          <Toggle label="Warning" on={filters.warned} onChange={(warned) => setFilters({ warned })} />
        </div>
        <Choice
          label="Sort"
          value={filters.sort}
          options={SORTS}
          onChange={(sort: TitleSort) => setFilters({ sort })}
        />
      </div>
      <FilterChips chips={chips} clear={clear} />
      {list.error && <ErrorBox error={list.error} />}
      {noMediaPath && (
        <p className="no-media-path">
          No media path · <Link to={ONBOARDING_PATH}>Add one</Link>
        </p>
      )}
      {!list.error && !noMediaPath && total === 0 && !list.loading && (
        filtered ? (
          <Empty title="No matches">
            <button type="button" onClick={clear}>
              Clear filters
            </button>
          </Empty>
        ) : (
          <Empty title="Library empty" />
        )
      )}
      <ul className="grid">
        {titles.map((summary) => (
          <TitleCard key={summary.title.id} summary={summary} />
        ))}
      </ul>
      {list.loading && titles.length === 0 && <Loading />}
      {titles.length > 0 && <MoreOnScroll list={list.scroll} />}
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

/** `1994` or `1990s`, applied once the text reads as one. */
function YearFilter({ year, onChange }: { year: string; onChange: (year: string) => void }) {
  const [typed, setTyped] = useState(year);
  useEffect(() => setTyped(year), [year]);
  return (
    <>
      <input
        type="search"
        className="year-filter"
        aria-label="Year"
        placeholder="Year"
        list="library-decades"
        value={typed}
        aria-invalid={typed.trim() !== "" && !yearsOf(typed.trim())}
        onChange={(event) => {
          const text = event.target.value;
          setTyped(text);
          if (text.trim() === "" || yearsOf(text.trim())) onChange(text.trim());
        }}
      />
      <datalist id="library-decades">
        {DECADES.map((decade) => (
          <option key={decade} value={decade} />
        ))}
      </datalist>
    </>
  );
}

/** A field offering the Tags on the cards shown; the Tags chosen show among the filter chips. */
function TagFilter(props: { tags: string[]; seen: string[]; onChange: (tags: string[]) => void }) {
  const { tags, onChange } = props;
  const [typed, setTyped] = useState("");
  const offered = [...new Set(props.seen)].filter((tag) => !tags.includes(tag)).sort();
  const add = (text: string) => {
    const tag = tagOf(text);
    setTyped("");
    if (tag && !tags.includes(tag)) onChange([...tags, tag]);
  };
  return (
    <div className="tag-filter">
      <input
        type="search"
        aria-label="Filter by Tag"
        placeholder="Tag"
        list="library-tags"
        value={typed}
        onChange={(event) => {
          const text = event.target.value;
          // Picked from the list: a whole Tag at once, not typed letter by letter.
          if (offered.includes(text)) add(text);
          else setTyped(text);
        }}
        onKeyDown={(event) => {
          if (event.key !== "Enter") return;
          event.preventDefault();
          add(typed);
        }}
      />
      <datalist id="library-tags">
        {offered.map((tag) => (
          <option key={tag} value={tag} />
        ))}
      </datalist>
    </div>
  );
}
