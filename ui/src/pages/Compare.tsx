// Shadow's Compare: Bowerbird's choices beside Sonarr's and Radarr's records, a row per film or episode.
import { useState, type CSSProperties } from "react";
import { call } from "../api";
import { useNow } from "../live";
import { Empty, ErrorBox, Loading, Pager, useLoad, usePage } from "../common";
import {
  COMPARE_PATH,
  GO_ACTIVE,
  OUTCOMES,
  addressOf,
  filterOf,
  firstWords,
  namedWords,
  openedJob,
  oursCounts,
  oursLevels,
  pairLines,
  readLines,
  rowKey,
  sinceDay,
  sinceInput,
  theirHead,
  theirSides,
  verdictCounts,
  type CompareFilter,
} from "../compare";
import { Help } from "../help";
import { JobStory } from "../job-story";
import { Link, navigate, redirect, useLocation } from "../router";
import type { CompareListOutput, CompareMissCause, CompareRow, JobGetOutput, OurLine, TheirLine } from "../types";
import {
  BOWERBIRD,
  COMPARE_OUTCOME_HELP,
  COMPARE_MISS_WORDS,
  COMPARE_OUTCOME_WORDS,
  CHOSE,
  OURS_KIND_WORDS,
  RECORD_KIND_WORDS,
  THEIR_CUTOFF_WORDS,
  WOULD_TAKE,
  compareMissWords,
  compareVerdictWords,
  pillClass,
  shortTimeLabel,
  sizeLabel,
  timeLabel,
  withoutYear,
} from "../words";

const PAGE = 100;

export function Compare() {
  const { query } = useLocation();
  const page = usePage();
  const filter = filterOf(query);
  const loaded = useLoad(
    `compare_list:${filter.since ?? ""}:${filter.outcome ?? ""}:${page}`,
    () =>
      call<CompareListOutput>("compare_list", {
        since: sinceInput(filter.since),
        outcome: filter.outcome,
        offset: page * PAGE,
        limit: PAGE,
      }),
    (change) =>
      (change.kind === "event" && change.event.name === "release_shadowed") ||
      (change.kind === "nudge" && change.nudge.name === "compare"),
  );
  const set = (next: Partial<CompareFilter>) => redirect(addressOf({ ...filter, ...next }));
  return (
    <section className="compare">
      <div className="page-head">
        <h1>Compare</h1>
        <label className="compare-since">
          Since
          <input
            type="date"
            value={sinceDay(filter, Date.now())}
            onChange={(event) => set({ since: event.target.value || null })}
          />
        </label>
        <button type="button" className="primary go-active" onClick={() => navigate(GO_ACTIVE)}>
          Go Active
        </button>
      </div>
      {loaded.status === "loading" && <Loading />}
      {loaded.status === "failed" && <ErrorBox error={loaded.error} />}
      {loaded.status === "ready" && <Listed list={loaded.value} filter={filter} page={page} onFilter={set} />}
    </section>
  );
}

function Listed(props: {
  list: CompareListOutput;
  filter: CompareFilter;
  page: number;
  onFilter: (next: Partial<CompareFilter>) => void;
}) {
  const { list, filter, page, onFilter } = props;
  const { counts } = list;
  const now = useNow();
  const theirs = theirHead(list.connected);
  const all = counts.same + counts.different + counts.missed + counts.ours;
  const filters = [
    { outcome: null, label: "All", count: all },
    ...OUTCOMES.map((outcome) => ({ outcome, label: COMPARE_OUTCOME_WORDS[outcome], count: counts[outcome] })),
  ];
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
        <div className="segmented" role="group" aria-label="Word">
          {filters.map(({ outcome, label, count }) => {
            const on = filter.outcome === outcome;
            return (
              <button key={label} className={on ? "on" : undefined} aria-pressed={on} onClick={() => onFilter({ outcome })}>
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
      {counts.ours > 0 && (
        <div className="compare-ours" aria-label={COMPARE_OUTCOME_WORDS.ours}>
          {oursCounts(counts.ours_by).map(({ label, count }) => (
            <span key={label}>
              {label} <span className="figure">{count}</span>
            </span>
          ))}
        </div>
      )}
      {counts.missed_by.not_seen > 0 && (
        <div className="compare-verdicts" aria-label="Not seen">
          <span className="muted">{COMPARE_MISS_WORDS.not_seen}</span>
          {verdictCounts(counts.missed_by.not_seen_by).map(({ word, count, help }) => (
            <span key={word}>
              {word} <span className="figure">{count}</span>
              {help && <Help text={help} about={word} />}
            </span>
          ))}
        </div>
      )}
      {list.total === 0 ? (
        <Empty title={filter.outcome ? "Nothing matches" : "Nothing chosen"} />
      ) : (
        <div className="compare-rows">
          <div className="compare-row compare-heads" aria-hidden="true">
            <span />
            <span>{BOWERBIRD}</span>
            <span>{theirs}</span>
            <span />
          </div>
          {list.items.map((row) => (
            <Row key={rowKey(row)} row={row} theirs={theirs} now={now} />
          ))}
        </div>
      )}
      <Pager path={COMPARE_PATH} page={page} pages={Math.ceil(list.total / PAGE)} />
    </>
  );
}

function Row({ row, theirs, now }: { row: CompareRow; theirs: string; now: number }) {
  const [open, setOpen] = useState(false);
  const job = openedJob(row);
  const pairs = pairLines(row.ours, row.theirs);
  const name = (
    <>
      {row.name != null ? withoutYear(row.name, row.year) : row.theirs[0]?.release}
      {row.year != null && <span className="muted"> ({row.year})</span>}
      {row.parts && <span className="muted"> {row.parts}</span>}
    </>
  );
  return (
    <div className="compare-row" style={{ "--lines": pairs.length } as CSSProperties}>
      <div className="compare-name">
        {job && (
          <button type="button" className="link fold" aria-expanded={open} aria-label="Open" onClick={() => setOpen(!open)}>
            <span className="caret" aria-hidden="true" />
          </button>
        )}
        {row.title_id ? <Link to={`/titles/${row.title_id}`}>{name}</Link> : <span>{name}</span>}
      </div>
      <div className={`compare-side${row.ours.length ? "" : " none"}`}>
        <span className="side-label">{BOWERBIRD}</span>
        {pairs.map((pair, index) => (
          <div key={index} className="compare-line">
            {pair.ours && <Ours line={pair.ours} now={now} />}
          </div>
        ))}
      </div>
      <div className={`compare-side${row.theirs.length || row.their_cutoff ? "" : " none"}`}>
        <span className="side-label">{theirSides(row) || theirs}</span>
        {pairs.map((pair, index) => (
          <div key={index} className="compare-line">
            {pair.theirs && <Theirs line={pair.theirs} now={now} />}
            {index === 0 && row.their_cutoff && (
              <span className="compare-cutoff">{THEIR_CUTOFF_WORDS[row.their_cutoff]}</span>
            )}
          </div>
        ))}
      </div>
      <div className="compare-word">
        <span className={pillClass(row.outcome === "missed" ? "trouble" : undefined)}>
          {COMPARE_OUTCOME_WORDS[row.outcome]}
        </span>
        <Help text={COMPARE_OUTCOME_HELP[row.outcome]} about={COMPARE_OUTCOME_WORDS[row.outcome]} />
        {row.first && <span className="muted compare-first">{firstWords(row.first)}</span>}
        {row.missed && <Cause missed={row.missed} />}
      </div>
      {open && (
        <div className="compare-opened">
          {row.missed?.cause === "ruled_out" && <Judged missed={row.missed} now={now} />}
          {job && <Story jobId={job} />}
        </div>
      )}
    </div>
  );
}

function Cause({ missed }: { missed: CompareMissCause }) {
  const { word, help } = compareMissWords(missed);
  const verdict = missed.cause === "not_seen" && missed.verdict ? compareVerdictWords(missed.verdict) : undefined;
  return (
    <span className="compare-cause">
      {word}
      <Help text={help} about={word} />
      {verdict && (
        <span className="compare-verdict">
          {verdict.word}
          <Help text={verdict.help} about={verdict.word} />
        </span>
      )}
    </span>
  );
}

function Ours({ line, now }: { line: OurLine; now: number }) {
  return (
    <>
      <span className="compare-release">
        <span className="muted">{line.job_id ? CHOSE : WOULD_TAKE}</span> <code>{line.release}</code>
      </span>
      <span className="muted compare-detail">
        {line.kind && (
          <>
            <span className="compare-kind">
              {OURS_KIND_WORDS[line.kind]}
              {line.reason && <Help text={line.reason} about={OURS_KIND_WORDS[line.kind]} />}
            </span>
            {" · "}
          </>
        )}
        {[oursLevels(line), line.bytes != null && sizeLabel(line.bytes), shortTimeLabel(line.at, now)]
          .filter(Boolean)
          .join(" · ")}
      </span>
    </>
  );
}

function Theirs({ line, now }: { line: TheirLine; now: number }) {
  return (
    <>
      <span className="compare-release">
        <span className="muted">{RECORD_KIND_WORDS[line.event]}</span> <code>{line.release}</code>
      </span>
      <span className="muted compare-detail">
        {[namedWords(line), line.quality, line.indexer, line.seen === false && COMPARE_MISS_WORDS.not_seen, shortTimeLabel(line.at, now)]
          .filter(Boolean)
          .join(" · ")}
      </span>
    </>
  );
}

/** Their Release as its Job judged it, or as today's Rules judge a Feed's. */
function Judged({ missed, now }: { missed: Extract<CompareMissCause, { cause: "ruled_out" }>; now: number }) {
  return (
    <dl className="fields compare-judged">
      <dt>Judged</dt>
      <dd title={timeLabel(missed.judged_at)}>
        {shortTimeLabel(missed.judged_at, now)}
      </dd>
      {missed.reason && (
        <>
          <dt>Why</dt>
          <dd>{missed.reason}</dd>
        </>
      )}
      {missed.beaten_by && (
        <>
          <dt>Took</dt>
          <dd>
            <code>{missed.beaten_by}</code>
          </dd>
        </>
      )}
    </dl>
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
