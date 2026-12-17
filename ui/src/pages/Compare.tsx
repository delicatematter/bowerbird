// Shadow's Compare: a row per film or episode, what Sonarr or Radarr did beside what Bowerbird did, and why.
import { Fragment, useState, type CSSProperties, type ReactNode } from "react";
import { call } from "../api";
import { PageHead } from "../page-head";
import { useNow } from "../live";
import { Empty, ErrorBox, Loading, NoMatches, useLoad, ReleaseName, When, Year } from "../common";
import { type MoreList, MoreOnScroll, usePagedList } from "../paged-list";
import {
  GO_ACTIVE,
  OUTCOMES,
  addressOf,
  choiceCounts,
  choiceLevels,
  comparedLines,
  diffCounts,
  filterOf,
  firstWords,
  hdrWords,
  namedWords,
  openedJob,
  pairLines,
  readLines,
  rowKey,
  sinceDay,
  sinceInput,
  theirHead,
  theirNothingCounts,
  theirSides,
  theirWhy,
  verdictCounts,
  type CompareFilter,
  type LinePair,
} from "../compare";
import { Comparisons, HeldFacts } from "../comparison";
import { Help } from "../help";
import { JobStory } from "../job-story";
import { Link, navigate, redirect, useLocation } from "../router";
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
  BOWERBIRD_NOTHING_HELP,
  BOWERBIRD_NOTHING_WORDS,
  CHOICE_KIND_WORDS,
  CHOSE,
  COMPARE_DIFF_WORDS,
  COMPARE_OUTCOME_HELP,
  COMPARE_OUTCOME_WORDS,
  NOTHING,
  RECORD_KIND_WORDS,
  THEIR_NOTHING_WORDS,
  WOULD_TAKE,
  compareVerdictWords,
  pillClass,
  momentLabel,
  sizeLabel,
  withoutYear,
} from "../words";

const PAGE = 100;

export function Compare() {
  const { query } = useLocation();
  const filter = filterOf(query);
  const list = usePagedList<CompareRow, CompareListOutput>({
    key: `compare_list:${filter.since ?? ""}:${filter.outcome ?? ""}:${filter.differs ?? ""}`,
    page: PAGE,
    read: (offset, limit) =>
      call<CompareListOutput>("compare_list", {
        since: sinceInput(filter.since),
        outcome: filter.outcome,
        differs: filter.differs,
        offset,
        limit,
      }),
    rereadOn: (change) =>
      (change.kind === "event" && change.event.name === "release_shadowed") ||
      (change.kind === "nudge" && change.nudge.name === "compare"),
    idOf: rowKey,
  });
  const set = (next: Partial<CompareFilter>) => redirect(addressOf({ ...filter, ...next }));
  return (
    <section className="compare">
      <PageHead
        title="Compare"
        actions={
          <>
            <label className="compare-since">
              Since
              <input
                type="date"
                value={sinceDay(filter, Date.now())}
                onChange={(event) => set({ since: event.target.value || null })}
              />
            </label>
            <button type="button" className="primary" onClick={() => navigate(GO_ACTIVE)}>
              Go Active
            </button>
          </>
        }
      />
      {list.error && <ErrorBox error={list.error} />}
      {!list.last && list.loading && <Loading />}
      {list.last && list.items && (
        <Listed list={list.last} rows={list.items} scroll={list.scroll} filter={filter} onFilter={set} />
      )}
    </section>
  );
}

function Listed(props: {
  /** The newest answer, for its counts; `rows` are every page read. */
  list: CompareListOutput;
  rows: CompareRow[];
  scroll: MoreList;
  filter: CompareFilter;
  onFilter: (next: Partial<CompareFilter>) => void;
}) {
  const { list, rows, scroll, filter, onFilter } = props;
  const { counts } = list;
  const now = useNow();
  const theirs = theirHead(list.connected);
  const outcomes = [
    { outcome: null, label: "All", count: counts.matched + counts.differed },
    ...OUTCOMES.map((outcome) => ({ outcome, label: COMPARE_OUTCOME_WORDS[outcome], count: counts[outcome] })),
  ];
  const nothing = counts.bowerbird_nothing_by;
  const causes = (Object.keys(BOWERBIRD_NOTHING_WORDS) as BowerbirdNothing["cause"][]).filter((cause) => nothing[cause] > 0);
  return (
    <>
      <div className="compare-read">
        {readLines(list.reads, now).map(({ source, words, late }) => (
          <span key={source}>
            {source}{" "}
            {late ? <span className={pillClass("trouble")}>{words}</span> : <span className="muted">{words}</span>}
          </span>
        ))}
      </div>
      <div className="compare-counts">
        <div className="segmented" role="group" aria-label="Outcome">
          {outcomes.map(({ outcome, label, count }) => {
            const on = filter.outcome === outcome && filter.differs == null;
            return (
              <button
                key={label}
                className={on ? "on" : undefined}
                aria-pressed={on}
                onClick={() => onFilter({ outcome, differs: null })}
              >
                {label}
                <span className="figure tab-count">{count}</span>
              </button>
            );
          })}
        </div>
        <Link to="/settings/warnings" className="compare-warnings">
          Warnings <span className="figure">{list.warnings}</span>
        </Link>
      </div>
      {counts.differed > 0 && (
        <div className="segmented compare-diffs" role="group" aria-label="Differs">
          {diffCounts(counts).map(({ differs, label, count }) => {
            const on = filter.differs === differs;
            return (
              <button
                key={differs}
                className={on ? "on" : undefined}
                aria-pressed={on}
                onClick={() => onFilter({ outcome: null, differs: on ? null : differs })}
              >
                {label}
                <span className="figure tab-count">{count}</span>
              </button>
            );
          })}
        </div>
      )}
      {counts.differed_by.their_nothing > 0 && (
        <div className="compare-why" aria-label={COMPARE_DIFF_WORDS.their_nothing}>
          <span className="muted">{COMPARE_DIFF_WORDS.their_nothing}</span>
          {[...theirNothingCounts(counts.their_nothing_by), ...choiceCounts(counts.choice_by)].map(({ label, count }) => (
            <span key={label}>
              {label} <span className="figure">{count}</span>
            </span>
          ))}
        </div>
      )}
      {causes.length > 0 && (
        <div className="compare-why" aria-label={COMPARE_DIFF_WORDS.bowerbird_nothing}>
          <span className="muted">{COMPARE_DIFF_WORDS.bowerbird_nothing}</span>
          {causes.map((cause) => (
            <span key={cause}>
              {BOWERBIRD_NOTHING_WORDS[cause]} <span className="figure">{nothing[cause]}</span>
            </span>
          ))}
          {nothing.not_seen > 0 &&
            verdictCounts(nothing.not_seen_by).map(({ word, count, help }) => (
              <span key={word} className="compare-verdict">
                {word} <span className="figure">{count}</span>
                {help && <Help text={help} about={word} />}
              </span>
            ))}
        </div>
      )}
      {list.total === 0 ? (
        filter.outcome || filter.differs ? <NoMatches clear={() => onFilter({ outcome: null, differs: null })} /> : <Empty title="No Compare rows" />
      ) : (
        <div className="compare-rows">
          <div className="compare-row compare-heads" aria-hidden="true">
            <span />
            <span>{theirs}</span>
            <span>{BOWERBIRD}</span>
          </div>
          {rows.map((row) => (
            <Row key={rowKey(row)} row={row} theirs={theirs} now={now} />
          ))}
        </div>
      )}
      <MoreOnScroll list={scroll} />
    </>
  );
}

/** A part of a cell, highlighted when the row differs in it. */
function Part({ on, children, className }: { on: boolean; children: ReactNode; className?: string }) {
  const classes = [className, on ? "differs" : undefined].filter(Boolean).join(" ");
  return <span className={classes || undefined}>{children}</span>;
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
  const slots: LinePair[] = lead ? [{}, ...pairs] : pairs;
  return (
    <div className={`compare-row ${row.outcome}`} style={{ "--lines": slots.length } as CSSProperties}>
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
          <Help text={COMPARE_OUTCOME_HELP[row.outcome]} about={COMPARE_OUTCOME_WORDS[row.outcome]} />
          {row.first && <span className="muted compare-first">{firstWords(row.first)}</span>}
        </div>
      </div>
      <div className="compare-side">
        <span className="side-label">{theirSides(row) || theirs}</span>
        {slots.map((pair, index) => (
          <div key={index} className="compare-line">
            {pair.theirs ? (
              <Theirs line={pair.theirs} differs={pair.theirs === compared.theirs ? differs : NONE} now={now} />
            ) : (
              index === 0 &&
              row.theirs.nothing && <TheirsNothing nothing={row.theirs.nothing} on={differs.has("their_nothing")} />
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
    </div>
  );
}

const NONE = new Set<CompareDiff>();

function hdrPart(hdr: Hdr | null, differs: Set<CompareDiff>) {
  const word = hdrWords(hdr, differs.has("hdr"));
  return word && <Part on={differs.has("hdr")}>{word}</Part>;
}

function Theirs({ line, differs, now }: { line: TheirLine; differs: Set<CompareDiff>; now: number }) {
  return (
    <>
      <span className="compare-release">
        <span className="muted">{RECORD_KIND_WORDS[line.event]}</span>{" "}
        <Part on={differs.has("release")}>
          <ReleaseName name={line.release} className="inline" />
        </Part>
      </span>
      <span className="muted compare-detail">
        <Dots
          items={[
            namedWords(line),
            line.quality && <Part on={differs.has("quality")}>{line.quality}</Part>,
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
    <span className="compare-nothing">
      <Part on={on}>{NOTHING}</Part> <span className="muted">·</span> {THEIR_NOTHING_WORDS[nothing]}
    </span>
  );
}

function Bowerbirds({ line, differs, now }: { line: BowerbirdLine; differs: Set<CompareDiff>; now: number }) {
  return (
    <>
      <span className="compare-release">
        <span className="muted">{line.job_id ? CHOSE : WOULD_TAKE}</span>{" "}
        <Part on={differs.has("release")}>
          <ReleaseName name={line.release} className="inline" />
        </Part>
      </span>
      <span className="muted compare-detail">
        <Dots
          items={[
            line.kind && <span className="compare-kind">{CHOICE_KIND_WORDS[line.kind]}</span>,
            choiceLevels(line),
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
      <span className="compare-nothing">
        <Part on={on}>{NOTHING}</Part> <span className="muted">·</span> {word}
        <Help text={BOWERBIRD_NOTHING_HELP[nothing.cause]} about={word} />
        {verdict && <span className="compare-verdict">{verdict.word}</span>}
      </span>
      {compared ? (
        <Comparisons compared={[compared]} />
      ) : (
        <>
          {verdict?.help && <span className="muted compare-reason">{verdict.help}</span>}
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
                    took <code>{nothing.beaten_by}</code>
                  </>
                ),
                <span>
                  judged <When at={nothing.judged_at} />
                </span>,
              ]}
            />
          </span>
          {nothing.reason && <span className="muted compare-reason">{nothing.reason}</span>}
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
  return <JobStory steps={loaded.value.steps} />;
}
