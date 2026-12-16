import { useEffect, useLayoutEffect, useRef, useState, type ReactNode } from "react";
import { call } from "../api";
import {
  Bar,
  Empty,
  Frames,
  ErrorBox,
  KindTag,
  Loading,
  Poster,
  remember,
  remembered,
  useChoices,
  useLoad,
  useNameFilter,
} from "../common";
import { liveDownload, rereadsLibrary, useNow } from "../live";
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
import { UnmatchedTab, useUnmatched } from "../unmatched";
import { ONBOARDING_PATH } from "../onboarding";
import { loadOnboarding, onboardingChanged } from "./Onboarding";
import { WarningLines } from "./Warnings";
import {
  PART_STATE_LABEL,
  UNCHECKED_WORD,
  countOf,
  helpLabel,
  notFoundLabel,
  pillClass,
  sizeLabel,
  titleState,
  unmatchedWords,
  withoutYear,
} from "../words";
import { countedFrames } from "../frames";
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

function TitleCard({ summary }: { summary: TitleSummary }) {
  return summary.downloads.length > 0 ? <DownloadingCard summary={summary} /> : <Card summary={summary} />;
}

/** Re-draws as the Live stream brings each Download's progress. */
function DownloadingCard({ summary }: { summary: TitleSummary }) {
  useNow();
  return <Card summary={{ ...summary, downloads: summary.downloads.map(liveDownload) }} />;
}

function Card({ summary }: { summary: TitleSummary }) {
  const { title, parts_available: available, downloads } = summary;
  const film = title.kind === "film";
  const base = film ? summary.parts_out : summary.parts_out_all;
  const ratio = base === 0 ? 0 : available / base;
  // Parts the running Downloads carry, and how many of them they have fetched, as the client last
  // reported; a `processing` Part's Download is done and no longer on it.
  const running = downloads.filter((d) => d.state !== "queued");
  const processing = summary.parts_processing;
  const fetchingParts = running.reduce((sum, d) => sum + d.part_ids.length, processing);
  const fetched = running.reduce((sum, d) => sum + d.progress * d.part_ids.length, processing);
  const frames = countedFrames(base, available, fetchingParts, summary.want_state != null ? "wanted" : "empty");
  const state = titleState(summary);
  // A held film with no Want: its "In library" says nothing its file does not.
  const pill = !(film && state.word === PART_STATE_LABEL.available);
  return (
    <li>
      <Link to={`/titles/${title.id}`} className="card">
        <div className="gate">
          <Poster name={title.name} url={title.poster} />
        </div>
        <div className="card-body">
          <span className="card-name">{withoutYear(title.name, title.year)}</span>
          <span className="card-meta">
            <KindTag kind={title.kind} />
            {title.year != null ? <span className="figure">{title.year}</span> : "Year unknown"}
          </span>
          <span className="card-state">
            {pill && <span className={pillClass(state.tone)}>{state.word}</span>}
            {film
              ? summary.bytes > 0 && <FileLine summary={summary} />
              : base > 0 && (
                  <HeldOf key={`${available}/${base}/${summary.bytes}`} held={available} total={base} bytes={summary.bytes} />
                )}
          </span>
          {!film && summary.parts_needs_help > 0 && (
            <span className="card-note trouble">{helpLabel(summary.parts_needs_help)}</span>
          )}
          {summary.not_found > 0 && <span className="card-note">{notFoundLabel(title.kind, summary.not_found)}</span>}
          {!film && summary.parts_unreleased > 0 && (
            <span className="card-note">{summary.parts_unreleased} not out yet</span>
          )}
          {base > 0 &&
            (available < base || fetchingParts > 0) &&
            (frames ? (
              <Frames frames={frames} done={fetchingParts > 0 ? fetched / fetchingParts : undefined} />
            ) : (
              <Bar held={ratio} fetching={fetched / base} />
            ))}
        </div>
      </Link>
    </li>
  );
}

/**
 * "2160p · 2.7GB", or "cut short · 2.7GB"; the size alone when the line is short or the
 * resolution unknown.
 */
function FileLine({ summary }: { summary: TitleSummary }) {
  const size = sizeLabel(summary.bytes);
  const lead = summary.unchecked ? UNCHECKED_WORD[summary.unchecked] : summary.resolution;
  const forms = lead ? [`${lead} · ${size}`, size] : [size];
  return <Fitted key={forms[0]} forms={forms} />;
}

/** "7 of 120 · 41.2GB" on every card; the size drops when the line is short. */
function HeldOf({ held, total, bytes }: { held: number; total: number; bytes: number }) {
  const count = (
    <>
      <span className="figure">{held}</span> of {total}
    </>
  );
  const forms = bytes > 0 ? [<>{count} · {sizeLabel(bytes)}</>, count] : [count];
  return <Fitted forms={forms} />;
}

/** Beside the state, the longest of `forms` its line has room for, so the line never wraps. */
function Fitted({ forms }: { forms: ReactNode[] }) {
  const [at, setAt] = useState(0);
  const [resized, setResized] = useState(0);
  const ref = useRef<HTMLSpanElement>(null);
  useLayoutEffect(() => {
    const line = ref.current?.parentElement;
    if (line && at < forms.length && line.scrollWidth > line.clientWidth) setAt(at + 1);
  }, [at, resized]);
  useLayoutEffect(() => {
    const line = ref.current?.parentElement;
    if (!line) return;
    // A resize, or a web font loading after the first measure, starts over from the longest.
    let live = true;
    const restart = () => {
      if (!live) return;
      setAt(0);
      setResized((n) => n + 1);
    };
    const observer = new ResizeObserver(restart);
    observer.observe(line);
    void document.fonts?.ready.then(restart);
    return () => {
      live = false;
      observer.disconnect();
    };
  }, []);
  return (
    <span ref={ref} className="held-of">
      {forms[at]}
    </span>
  );
}
