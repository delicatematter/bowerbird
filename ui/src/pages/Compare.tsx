// Shadow's Compare: a row per film or episode, what Sonarr or Radarr did beside what Bowerbird did, and why.
import { Segment, Segmented } from "../segmented";
import { Fragment, useState, type CSSProperties, type ReactNode } from "react";
import { call } from "../api";
import { ButtonPrimary } from "../button";
import { PageHead } from "../page-head";
import { useNow } from "../live";
import { Empty, ErrorBox, Loading, NoMatches, useLoad, ReleaseName, When, Year } from "../common";
import { type MoreList, MoreOnScroll, usePagedList } from "../paged-list";
import {
  OUTCOMES,
  SWITCH_PATH,
  COMPARE_SIDE_WORDS,
  addressOf,
  comparedLines,
  choiceWords,
  emptyOf,
  filterOf,
  firstWords,
  hdrWords,
  namedBefore,
  namedWords,
  openedJob,
  pairLines,
  readLines,
  rivalOf,
  rowKey,
  stacked,
  theirHead,
  theirQuality,
  theirSides,
  theirWhy,
  type CompareFilter,
  type LineSlot,
} from "../compare";
import { ChosenOver, Comparisons, HeldFacts } from "../comparison";
import { Help } from "../help";
import { JobStory } from "../job-story";
import { Link, navigate, redirect, useLocation } from "../router";
import { GridRow } from "../table-row";
import { openTasks, TASKS_PATH, useTaskRun } from "../task-bar";
import { TrackerName } from "../tracker-names";
import type {
  BowerbirdLine,
  BowerbirdNothing,
  CompareDiff,
  CompareListOutput,
  CompareRow,
  Hdr,
  JobGetOutput,
  Facts,
  TheirLine,
  TheirNothing,
} from "../types";
import {
  BOWERBIRD,
  BOWERBIRD_NOTHING_WORDS,
  COMPARE_OUTCOME_WORDS,
  SWITCH_TO_ACTIVE,
  NOTHING,
  NOTHING_YET,
  RECORD_KIND_WORDS,
  THEIR_NOTHING_WORDS,
  WOULD_TAKE,
  capitalized,
  compareVerdictWords,
  pillClass,
  momentLabel,
  priorityWords,
  sizeLabel,
  withoutYear,
  reasonWords,
} from "../words";

const PAGE = 100;

export function Compare() {
  const { query } = useLocation();
  const filter = filterOf(query);
  const list = usePagedList<CompareRow, CompareListOutput>({
    key: `compare_list:${filter.outcome ?? ""}`,
    page: PAGE,
    read: (offset, limit) =>
      call<CompareListOutput>("compare_list", {
        outcome: filter.outcome,
        offset,
        limit,
      }),
    rereadOn: (change) =>
      (change.kind === "event" && change.event.name === "title.shadow_matched") ||
      (change.kind === "nudge" && change.nudge.name === "compare"),
    idOf: rowKey,
  });
  const run = useTaskRun();
  const tasks = run.status === "ready" ? run.value : undefined;
  return (
    <section className="compare">
      <PageHead
        title="Compare"
        actions={
          <>
            {list.last && <Reads reads={list.last.reads} />}
            {list.last && list.last.warnings > 0 && (
              <Link to="/settings/warnings">
                Warnings <span className="figure">{list.last.warnings}</span>
              </Link>
            )}
            {tasks && tasks.total > 0 && (
              <Link to={TASKS_PATH}>
                Tasks <span className="figure">{openTasks(tasks)}</span>
              </Link>
            )}
            <ButtonPrimary onClick={() => navigate(SWITCH_PATH)}>{SWITCH_TO_ACTIVE}…</ButtonPrimary>
          </>
        }
      />
      {list.error && <ErrorBox error={list.error} />}
      {!list.last && list.loading && <Loading />}
      {list.last && list.items && (
        <Listed list={list.last} rows={list.items} scroll={list.scroll} filter={filter} onFilter={(next) => redirect(addressOf(next))} />
      )}
    </section>
  );
}

/** Each source's last read, in the head as the Library's last scan is; late in red. */
function Reads({ reads }: { reads: CompareListOutput["reads"] }) {
  const now = useNow();
  return (
    <span className="library-scan-state">
      {readLines(reads, now).map(({ source, words, late }, index) => (
        <Fragment key={source}>
          {index > 0 && " · "}
          {source} {late ? <span className={pillClass("trouble")}>{words}</span> : words.replace(/^read to [^,]+, /, "read ")}
        </Fragment>
      ))}
    </span>
  );
}

function Listed(props: {
  /** The newest answer, for its counts; `rows` are every page read. */
  list: CompareListOutput;
  rows: CompareRow[];
  scroll: MoreList;
  filter: CompareFilter;
  onFilter: (next: CompareFilter) => void;
}) {
  const { list, rows, scroll, filter, onFilter } = props;
  const { counts } = list;
  const now = useNow();
  const theirs = theirHead(list.connected);
  const outcomes = [
    { outcome: null, label: "All", count: counts.matched + counts.differed },
    ...OUTCOMES.map((outcome) => ({ outcome, label: COMPARE_OUTCOME_WORDS[outcome], count: counts[outcome] })),
  ];
  return (
    <>
      <div className="compare-counts">
        <Segmented label="Outcome">
          {outcomes.map(({ outcome, label, count }) => (
            <Segment key={label} on={filter.outcome === outcome} count={count} onClick={() => onFilter({ outcome })}>
              {label}
            </Segment>
          ))}
        </Segmented>
      </div>
      {list.total === 0 ? (
        <Nothing empty={emptyOf(list.connected, filter)} clear={() => onFilter({ outcome: null })} />
      ) : (
        <div className="compare-rows">
          <GridRow grid="compare-row" rowStyle="head" aria-hidden="true">
            <span />
            <span>{theirs}</span>
            <span>{BOWERBIRD}</span>
          </GridRow>
          {rows.map((row) => (
            <Row key={rowKey(row)} row={row} theirs={theirs} now={now} />
          ))}
        </div>
      )}
      <MoreOnScroll list={scroll} />
    </>
  );
}

function Nothing({ empty, clear }: { empty: ReturnType<typeof emptyOf>; clear: () => void }) {
  if (empty === "no_matches") return <NoMatches clear={clear} />;
  if (empty === "no_rows") return <Empty title="No compare rows" />;
  return (
    <Empty title="Sonarr and Radarr are not connected">
      <Link className="button" to="/settings/connections">
        Settings › Connections
      </Link>
    </Empty>
  );
}

/** A part of a cell, highlighted when the row differs in it. */
function Part({ on, children }: { on: boolean; children: ReactNode }) {
  return <span className={on ? "differs" : undefined}>{children}</span>;
}

/** The present items, a dot between each. */
function Dots({ items }: { items: ReactNode[] }) {
  const shown = items.filter((item) => item != null && item !== false && item !== "");
  return (
    <>
      {shown.map((item, index) => (
        <Fragment key={index}>
          {index > 0 && " · "}
          {item}
        </Fragment>
      ))}
    </>
  );
}

function Row({ row, theirs, now }: { row: CompareRow; theirs: string; now: number }) {
  const [open, setOpen] = useState(false);
  const job = openedJob(row);
  const pairs = pairLines(row.theirs.lines, row.bowerbird.lines);
  const compared = comparedLines(row);
  const differs = new Set<CompareDiff>(row.differs);
  const name = (
    <>
      {row.name != null ? withoutYear(row.name, row.year) : row.theirs.lines[0]?.release}
      {row.year != null && <span className="muted"> (<Year year={row.year} />)</span>}
      {row.parts && <span className="muted"> {row.parts}</span>}
    </>
  );
  // Their why takes a slot of its own when their first line is an import with no grab.
  const lead = row.theirs.nothing != null && pairs[0]?.theirs != null;
  const slots: LineSlot[] = lead ? [{ theirs: [] }, ...stacked(pairs)] : stacked(pairs);
  return (
    <GridRow grid="compare-row" rowStyle="plain" opens layout={{ "--lines": slots.length } as CSSProperties}>
      <div className="compare-name">
        <div className="compare-title">
          {job && (
            <button type="button" className="link fold" aria-expanded={open} aria-label="Open" onClick={() => setOpen(!open)}>
              <span className="caret" aria-hidden="true" />
            </button>
          )}
          {row.title_id ? <Link to={`/titles/${row.title_id}`}>{name}</Link> : <span>{name}</span>}
        </div>
        <div className="compare-word">
          <span className={pillClass(row.outcome === "differed" ? "trouble" : undefined)}>
            {COMPARE_OUTCOME_WORDS[row.outcome]}
          </span>
          <Help tip={`compare.${row.outcome}`} about={COMPARE_OUTCOME_WORDS[row.outcome]} />
          {row.first && <span className="muted compare-first">{firstWords(row.first)}</span>}
        </div>
      </div>
      <div className="compare-side">
        <span className="side-label">{theirSides(row) || theirs}</span>
        {slots.map((slot, index) => (
          <div key={index}>
            {slot.theirs.map((line, at) => (
              <div key={at} className="compare-line">
                <Theirs line={line} again={namedBefore(line, row.theirs.lines)} differs={line === compared.theirs ? differs : NONE} now={now} />
              </div>
            ))}
            {index === 0 && slot.theirs.length === 0 && row.theirs.nothing && (
              <div className="compare-line">
                <TheirsNothing nothing={row.theirs.nothing} on={differs.has("their_nothing")} />
              </div>
            )}
          </div>
        ))}
      </div>
      <div className="compare-side">
        <span className="side-label">{BOWERBIRD}</span>
        {slots.map((pair, index) => (
          <div key={index} className="compare-line">
            {pair.bowerbird ? (
              <Bowerbirds
                line={pair.bowerbird}
                their={pair.bowerbird === compared.bowerbird ? compared.theirs : undefined}
                differs={pair.bowerbird === compared.bowerbird ? differs : NONE}
                now={now}
              />
            ) : (
              index === 0 &&
              row.bowerbird.nothing && (
                <BowerbirdsNothing
                  nothing={row.bowerbird.nothing}
                  held={row.bowerbird.held}
                  on={differs.has("bowerbird_nothing")}
                />
              )
            )}
          </div>
        ))}
      </div>
      {open && job && (
        <div className="compare-opened">
          <Story jobId={job} />
        </div>
      )}
    </GridRow>
  );
}

const NONE = new Set<CompareDiff>();

function hdrPart(hdr: Hdr | null, differs: Set<CompareDiff>) {
  const word = hdrWords(hdr, differs.has("hdr"));
  return word && <Part on={differs.has("hdr")}>{word}</Part>;
}

function Theirs({ line, again, differs, now }: { line: TheirLine; again: boolean; differs: Set<CompareDiff>; now: number }) {
  return (
    <>
      <span className="compare-release">
        <span className="muted">{RECORD_KIND_WORDS[line.event]}</span>{" "}
        {!again && (
          <Part on={differs.has("release")}>
            <ReleaseName name={line.release} className="inline" />
          </Part>
        )}
      </span>
      <span className="muted compare-detail">
        <Dots
          items={[
            namedWords(line),
            line.quality && <Part on={differs.has("quality")}>{theirQuality(line.quality)}</Part>,
            hdrPart(line.hdr, differs),
            line.indexer && <Part on={differs.has("tracker")}>{line.indexer}</Part>,
            line.seen === false && BOWERBIRD_NOTHING_WORDS.not_seen,
            ...theirWhy(line),
            line.bytes != null && <Part on={differs.has("size")}>{sizeLabel(line.bytes)}</Part>,
            momentLabel(line.at, now),
          ]}
        />
      </span>
    </>
  );
}

function TheirsNothing({ nothing, on }: { nothing: TheirNothing; on: boolean }) {
  return (
    <span>
      <Part on={on}>{nothing === "not_met" ? NOTHING_YET : NOTHING}</Part>
      {/* The column's head already says Not connected. */}
      {nothing !== "not_connected" && (
        <>
          {" "}
          <span className="muted">·</span> {THEIR_NOTHING_WORDS[nothing]}
        </>
      )}
    </span>
  );
}

function Bowerbirds({ line, their, differs, now }: { line: BowerbirdLine; their?: TheirLine; differs: Set<CompareDiff>; now: number }) {
  const rival = rivalOf(line, their);
  const ruledOut = line.theirs?.ruled_out;
  return (
    <>
      <span className="compare-release">
        <span className="muted">{WOULD_TAKE}</span>{" "}
        <Part on={differs.has("release")}>
          <ReleaseName name={line.release} className="inline" />
        </Part>
      </span>
      <span className="muted compare-detail">
        <Dots
          items={[
            line.level && priorityWords(line.level),
            <Part on={differs.has("quality")}>{line.quality}</Part>,
            hdrPart(line.hdr, differs),
            line.indexer_id && (
              <Part on={differs.has("tracker")}>
                <TrackerName id={line.indexer_id} />
              </Part>
            ),
            line.bytes != null && <Part on={differs.has("size")}>{sizeLabel(line.bytes)}</Part>,
            momentLabel(line.at, now),
          ]}
        />
      </span>
      <Comparisons compared={line.compared} />
      {line.facts && rival ? (
        <ChosenOver facts={line.facts} theirs={rival} />
      ) : (
        line.compared.length === 0 && <span className="muted compare-reason">{choiceWords(line)}</span>
      )}
      {their && ruledOut && (
        <span className="muted compare-reason">
          {COMPARE_SIDE_WORDS[their.source]}'s release ruled out · {capitalized(reasonWords(ruledOut))}
        </span>
      )}
    </>
  );
}

function BowerbirdsNothing({ nothing, held, on }: { nothing: BowerbirdNothing; held: Facts | null; on: boolean }) {
  const judged = nothing.cause === "not_seen" ? nothing.verdict : undefined;
  const compared = judged && "compared" in judged ? judged.compared : undefined;
  const verdict = judged ? compareVerdictWords(judged) : undefined;
  const word = BOWERBIRD_NOTHING_WORDS[nothing.cause];
  return (
    <>
      <span>
        <Part on={on}>{NOTHING}</Part> <span className="muted">·</span> {word}
        <Help tip={`compare.nothing.${nothing.cause}`} about={word} />
        {verdict && <span className="compare-verdict">{verdict.word}</span>}
      </span>
      {compared ? (
        <Comparisons compared={[compared]} />
      ) : (
        <>
          {verdict?.help && <span className="muted compare-reason">{capitalized(reasonWords(verdict.help))}</span>}
          {held && <HeldFacts held={held} />}
        </>
      )}
      {nothing.cause === "ruled_out" && (
        <>
          <span className="muted compare-detail">
            <Dots
              items={[
                nothing.beaten_by && (
                  <>
                    Took <code>{nothing.beaten_by}</code>
                  </>
                ),
                <span>
                  Judged <When at={nothing.judged_at} />
                </span>,
              ]}
            />
          </span>
          {nothing.reason && <span className="muted compare-reason">{capitalized(reasonWords(nothing.reason))}</span>}
        </>
      )}
    </>
  );
}

function Story({ jobId }: { jobId: string }) {
  const loaded = useLoad(
    `job_get:${jobId}`,
    () => call<JobGetOutput>("job_get", { job_id: jobId }),
    (change) => change.kind === "nudge" && change.nudge.name === "job" && change.nudge.job_id === jobId,
  );
  if (loaded.status === "loading") return <Loading />;
  if (loaded.status === "failed") return <ErrorBox error={loaded.error} />;
  return <JobStory steps={loaded.value.steps} held={loaded.value.held} />;
}
