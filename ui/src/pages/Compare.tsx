// Shadow's Compare: a line per film or episode, the score of what Sonarr or Radarr took beside Bowerbird's, and why.
import { readToday } from "../free-text";
import { Segment, Segmented } from "../segmented";
import { Fragment, useState, type ReactNode } from "react";
import { call } from "../api";
import { ButtonPrimary } from "../button";
import { PageHead } from "../page-head";
import { useNow } from "../live";
import { Empty, ErrorBox, Joined, Loading, NoMatches, useLoad, ReleaseName, When, Year } from "../common";
import { type MoreList, MoreOnScroll, usePagedList } from "../paged-list";
import {
  COMPARE_SOURCE_WORDS,
  OUTCOMES,
  SWITCH_PATH,
  addressOf,
  appOf,
  emptyOf,
  filterOf,
  latestGrab,
  namedWords,
  openedJob,
  readLines,
  rowKey,
  sidesOf,
  theirHead,
  theirLines,
  theirQuality,
  theirWhy,
  unexpected,
  whyOf,
  yourFileWords,
  type CompareFilter,
  type Side,
} from "../compare";
import { Help } from "../help";
import { wholeJob } from "../job-steps";
import { JobStory } from "../job-story";
import { Link, navigate, redirect, useLocation } from "../router";
import { GridRow } from "../table-row";
import { openTasks, TASKS_PATH, useTaskRun } from "../task-bar";
import { TrackerName, useNames } from "../tracker-names";
import type { BowerbirdLine, CompareListOutput, CompareRow, Facts, TheirLine } from "../types";
import {
  BOWERBIRD,
  COMPARE_OUTCOME_WORDS,
  COMPARE_WHY,
  COMPARISON_COLUMN_LABEL,
  FACT_LABEL,
  RECORD_KIND_WORDS,
  SWITCH_TO_ACTIVE,
  THEIR_NOTHING_WORDS,
  factCell,
  hdrLabel,
  pillClass,
  signed,
  sizeLabel,
  withoutYear,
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
                Tasks {openTasks(tasks) > 0 && <span className="figure">{openTasks(tasks)}</span>}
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

/** When each source was last read, in the head as the Library's last scan is; late in red. */
function Reads({ reads }: { reads: CompareListOutput["reads"] }) {
  const now = useNow();
  const lines = readLines(reads, now);
  if (lines.length === 0) return null;
  return (
    <span className="library-scan-state">
      Last read:{" "}
      {lines.map(({ source, words, late }, index) => (
        <Fragment key={source}>
          {index > 0 && " · "}
          {source} {late ? <span className={pillClass("trouble")}>{words}</span> : words}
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
  const { tracker } = useNames();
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
        <span className="muted">Last 7 days</span>
      </div>
      {list.total === 0 ? (
        <Nothing empty={emptyOf(list.connected, filter)} clear={() => onFilter({ outcome: null })} />
      ) : (
        <div className="compare-rows">
          <GridRow grid="compare-row" rowStyle="head">
            <span className="compare-title">Title</span>
            <span>
              Result <Help tip="compare.result" fill={{ films: String(list.upgrade_threshold.films), shows: String(list.upgrade_threshold.shows) }} about="Result" />
            </span>
            <span>{theirs}</span>
            <span>{BOWERBIRD}</span>
            <span className="num">
              {COMPARISON_COLUMN_LABEL.difference} <Help tip="compare.difference" about={COMPARISON_COLUMN_LABEL.difference} />
            </span>
            <span>Why</span>
          </GridRow>
          {rows.map((row) => (
            <Row key={rowKey(row)} row={row} tracker={tracker} />
          ))}
        </div>
      )}
      <MoreOnScroll list={scroll} />
    </>
  );
}

function Nothing({ empty, clear }: { empty: ReturnType<typeof emptyOf>; clear: () => void }) {
  if (empty === "no_matches") return <NoMatches clear={clear} />;
  if (empty === "no_rows") return <Empty title="No choices in the last 7 days" />;
  return (
    <Empty title="Sonarr and Radarr are not connected">
      <Link className="button" to="/settings/connections">
        Settings › Connections
      </Link>
    </Empty>
  );
}

function Row({ row, tracker }: { row: CompareRow; tracker: (id: string) => string }) {
  const alarming = unexpected(row);
  // A row starts open where Bowerbird did worse. A later answer opens and closes none, so nothing moves while a person reads.
  const [open, setOpen] = useState(alarming);
  const [byHand, setByHand] = useState(false);
  const toggle = () => {
    setOpen(!open);
    setByHand(true);
  };
  const { theirs, bowerbird, diff } = sidesOf(row);
  const why = whyOf(row, tracker);
  const name = (
    <>
      {row.name != null ? withoutYear(row.name, row.year) : row.theirs.lines[0]?.release}
      {row.year != null && <span className="muted"> (<Year year={row.year} />)</span>}
      {row.parts && <span className="muted"> {row.parts}</span>}
    </>
  );
  return (
    <GridRow grid="compare-row" rowStyle="plain" opens>
      <div className="compare-title">
        <button type="button" className="link fold" aria-expanded={open} aria-label="Open" onClick={toggle}>
          <span className="caret" aria-hidden="true" />
        </button>
        {row.title_id ? <Link to={`/titles/${row.title_id}`}>{name}</Link> : <span>{name}</span>}
      </div>
      <div className="compare-result">
        <span className={row.outcome === "matched" ? "muted" : pillClass(alarming ? "trouble" : "difference")}>{COMPARE_OUTCOME_WORDS[row.outcome]}</span>
      </div>
      <Score label={appOf(row)} side={theirs} row={row} />
      <Score label={BOWERBIRD} side={bowerbird} row={row} />
      <div className="num">
        <span className="side-label">{COMPARISON_COLUMN_LABEL.difference}</span>
        {diff != null && signed(diff)}
      </div>
      <div className={alarming ? "compare-why" : "compare-why muted"}>{why}</div>
      {open && <Opened row={row} why={why} steps={byHand} />}
    </GridRow>
  );
}

/** A side's score; its file's, said so, where it took nothing. */
function Score({ label, side, row }: { label: string; side: Side; row: CompareRow }) {
  return (
    <div>
      <span className="side-label">{label}</span>
      {side.words}
      {side.kept && <span className="muted"> {yourFileWords(row).toLowerCase()}</span>}
    </div>
  );
}

/** What each side took, a line each, and the file held; then the Job's steps, folded in a row that opened by itself. */
function Opened({ row, why, steps }: { row: CompareRow; why: string; steps: boolean }) {
  const app = appOf(row);
  const { theirs, bowerbird, your_file: held } = row;
  const grab = latestGrab(row);
  const beaten = bowerbird.lines.length === 0 && bowerbird.nothing?.cause === "ruled_out" ? bowerbird.nothing.beaten_by : null;
  const job = openedJob(row);
  return (
    <div className="compare-opened">
      <dl className="compare-lines">
        {theirLines(theirs.lines).map(({ line, imported }, index) => (
          <Line key={index} label={app}>
            <Theirs line={line} imported={imported} facts={line === grab ? theirs.facts : null} why={why} />
          </Line>
        ))}
        {theirs.nothing && <Line label={app}>{THEIR_NOTHING_WORDS[theirs.nothing](app)}</Line>}
        {bowerbird.lines.map((line, index) => (
          <Line key={index} label={BOWERBIRD}>
            <Bowerbirds line={line} />
          </Line>
        ))}
        {beaten && (
          <Line label={BOWERBIRD}>
            Chose <ReleaseName name={beaten} className="inline" />
          </Line>
        )}
        {held && (
          <Line label={yourFileWords(row)}>
            <Joined parts={present([perHour(held), held.score ? `${FACT_LABEL.score} ${factCell("score", held)}` : held.level == null && factCell("level", held)])} />
          </Line>
        )}
      </dl>
      {job && <Steps jobId={job} start={steps} />}
    </div>
  );
}

function Line({ label, children }: { label: string; children: ReactNode }) {
  return (
    <>
      <dt>{label}</dt>
      <dd>{children}</dd>
    </>
  );
}

const present = (parts: ReactNode[]) => parts.filter((part) => part != null && part !== false && part !== "");

const perHour = (facts: Facts | null) => facts?.bytes_per_hour != null && factCell("size", facts);

/** A line of theirs, without what the row's Why already says. */
function Theirs({ line, imported, facts, why }: { line: TheirLine; imported?: string; facts: Facts | null; why: string }) {
  const unlessSaid = (words: string | undefined) => (words && !why.includes(words) ? words : undefined);
  return (
    <>
      {line.event !== "grabbed" && `${RECORD_KIND_WORDS[line.event]} `}
      <ReleaseName name={line.release} className="inline" />{" "}
      <Joined
        parts={present([
          unlessSaid(namedWords(line)),
          line.quality && theirQuality(readToday(line.quality)),
          hdrLabel(line.hdr),
          line.indexer,
          line.seen === false && unlessSaid(COMPARE_WHY.neverSaw(COMPARE_SOURCE_WORDS[line.source])),
          ...theirWhy(line),
          line.bytes != null && sizeLabel(line.bytes),
          perHour(facts),
          <When at={line.at} />,
          imported && <>{RECORD_KIND_WORDS.imported} <When at={imported} /></>,
        ])}
      />
    </>
  );
}

function Bowerbirds({ line }: { line: BowerbirdLine }) {
  return (
    <>
      <ReleaseName name={line.release} className="inline" />{" "}
      <Joined
        parts={present([
          line.quality,
          hdrLabel(line.hdr),
          line.tracker_id && <TrackerName id={line.tracker_id} />,
          line.bytes != null && sizeLabel(line.bytes),
          perHour(line.facts),
          // Compare's own search ran after their grab, so its time says no more than that.
          line.job_id ? <When at={line.at} /> : <>Searched <When at={line.at} /></>,
        ])}
      />
    </>
  );
}

/** The Job's steps, read once they are opened. */
function Steps({ jobId, start }: { jobId: string; start: boolean }) {
  const [open, setOpen] = useState(start);
  return (
    <details open={open} onToggle={(event) => setOpen(event.currentTarget.open)}>
      <summary>{BOWERBIRD}'s job</summary>
      {open && <Story jobId={jobId} />}
    </details>
  );
}

function Story({ jobId }: { jobId: string }) {
  const loaded = useLoad(
    `job_get:${jobId}`,
    () => wholeJob(jobId),
    (change) => change.kind === "nudge" && change.nudge.name === "job" && change.nudge.job_id === jobId,
  );
  if (loaded.status === "loading") return <Loading />;
  if (loaded.status === "failed") return <ErrorBox error={loaded.error} />;
  return <JobStory steps={loaded.value.steps} held={loaded.value.held} />;
}
