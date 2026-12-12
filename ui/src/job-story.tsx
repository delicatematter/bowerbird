// A Job's step results as tables: what was seen, ruled out and picked, then the steps after.
// Ids and Step names stay in `job_get` for agents.
import { ChoosingTable } from "./choosing";
import type { Collecting, RuledOut, StepDetail, StepResult } from "./types";
import {
  DECIDED_BY_WORDS,
  RULE_WORDS,
  RULED_OUT_WORDS,
  WANT_STATE_LABEL,
  countOf,
  listWords,
  missedWords,
  sizeLabel,
  stepWords,
  timeLabel,
} from "./words";

type Judged = Extract<StepDetail, { name: "judged" }>;
type Chosen = Extract<StepDetail, { name: "chosen" }>;
type CollectingStep = Extract<StepDetail, { name: "collecting" }>;

/** An open Job collecting, with its Want's Profile for the Level words. */
export type Choosing = { collecting: Collecting; profileId: string | null };

/** One Release however many Indexers offered it: Decide judges each sighting alike. */
type Offered = { name: string; indexers: string[]; step: StepResult; judged: Judged };

/** A Search, its Decide, and what followed, up to the next Search after a give-up. */
type Attempt = { steps: StepResult[] };

/** Past this many rows, Seen starts folded. */
const SEEN_OPEN = 12;

export function JobStory({ steps, choosing }: { steps: StepResult[]; choosing?: Choosing }) {
  if (steps.length === 0) return <p className="muted story">No steps yet</p>;
  const attempts = split(steps);
  return (
    <div className="story">
      {attempts.map((attempt, index) => (
        <section key={index} className="attempt">
          {attempts.length > 1 && <h3>Try {index + 1}</h3>}
          <AttemptStory steps={attempt.steps} choosing={index === attempts.length - 1 ? choosing : undefined} />
        </section>
      ))}
    </div>
  );
}

function split(steps: StepResult[]): Attempt[] {
  const attempts: Attempt[] = [];
  let current: StepResult[] = [];
  for (const step of steps) {
    const restarts = step.stage === "search" && current.some((s) => s.stage !== "search");
    if (restarts) {
      attempts.push({ steps: current });
      current = [];
    }
    current.push(step);
  }
  if (current.length > 0) attempts.push({ steps: current });
  return attempts;
}

function AttemptStory({ steps, choosing }: { steps: StepResult[]; choosing?: Choosing }) {
  const offered = gather(steps);
  const chosenStep = steps.find((step) => step.detail?.name === "chosen");
  const chosen = chosenStep?.detail as Chosen | undefined;
  const collecting = steps.find((step) => step.detail?.name === "collecting")?.detail as CollectingStep | undefined;
  const picked = chosenStep && offered.find((o) => same(o.name, chosenStep.release_name));
  const ruledOut = offered.filter((o) => o.step.outcome !== "accepted");
  // Decide's own failures, then Fetch, Process and Place.
  const rest = steps.filter(
    (step) => step.detail == null || step.detail.name === "missed" || step.detail.name === "needs_help",
  );
  return (
    <>
      <Seen steps={steps} offered={offered} picked={picked} distinct={chosen?.distinct || offered.length} />
      {ruledOut.length > 0 && (
        <>
          <h4>Ruled out</h4>
          <div className="table-scroll">
            <table className="data stack">
              <thead>
                <tr>
                  <th>Release</th>
                  <th>Why</th>
                </tr>
              </thead>
              <tbody>
                {ruledOut.map((o) => (
                  <tr key={o.name}>
                    <td data-label="Release">
                      <code className="release">{o.name}</code>
                    </td>
                    <td data-label="Why">{whyWords(o)}</td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        </>
      )}
      {choosing ? (
        <>
          <h4>
            Choosing <span className="muted">{timeLabel(choosing.collecting.choose_at)}</span>
          </h4>
          <ChoosingTable collecting={choosing.collecting} profileId={choosing.profileId} />
        </>
      ) : (
        collecting && (
          <>
            <h4>Choosing</h4>
            <table className="data stack">
              <thead>
                <tr>
                  <th>Best</th>
                  <th>Level</th>
                  <th>Releases</th>
                  <th>Chooses</th>
                </tr>
              </thead>
              <tbody>
                <tr>
                  <td data-label="Best">
                    <code className="release">{collecting.best}</code>
                  </td>
                  <td data-label="Level">{collecting.level_name}</td>
                  <td data-label="Releases" className="num">
                    {collecting.releases}
                  </td>
                  <td data-label="Chooses">{timeLabel(collecting.choose_at)}</td>
                </tr>
              </tbody>
            </table>
          </>
        )
      )}
      {picked && chosen && (
        <>
          <h4>Picked</h4>
          <div className="table-scroll">
            <table className="data stack">
              <thead>
                <tr>
                  <th>Release</th>
                  <th>Size</th>
                  <th>GB/h</th>
                  <th>Level</th>
                  <th>Seeders</th>
                  <th>Won on</th>
                </tr>
              </thead>
              <tbody>
                <tr>
                  <td data-label="Release">
                    <code className="release">{picked.name}</code>
                  </td>
                  <td data-label="Size" className="num">{sizeWords(picked.judged)}</td>
                  <td data-label="GB/h" className="num">{perHourWords(picked.judged)}</td>
                  <td data-label="Level">
                    level {chosen.level} of {chosen.levels}
                    {chosen.largest ? ", largest" : chosen.on_target ? ", on target" : ", off target"}
                  </td>
                  <td data-label="Seeders" className="num">{picked.judged.seeders ?? "–"}</td>
                  <td data-label="Won on">{wonWords(chosen)}</td>
                </tr>
              </tbody>
            </table>
          </div>
        </>
      )}
      {rest.length > 0 && <Steps steps={rest} />}
    </>
  );
}

/** "only acceptable", or "closer to target of 4 releases". */
function wonWords(chosen: Chosen): string {
  if (chosen.decided_by === "only") return "only acceptable";
  const largest = chosen.largest && (chosen.decided_by === "distance" || chosen.decided_by === "size");
  return `${largest ? "largest" : DECIDED_BY_WORDS[chosen.decided_by]} of ${countOf(chosen.acceptable, "release")}`;
}

/** The whole Release: the size per Part times the Parts it holds. */
const sizeWords = (judged: Judged) =>
  judged.size == null ? "–" : sizeLabel(judged.size * Math.max(judged.parts, 1));

/** Marked when the metadata gave no running time and one was assumed. */
const perHourWords = (judged: Judged) =>
  judged.per_hour == null ? "–" : `${judged.per_hour.replace(/ GB\/h$/, "")}${judged.running_assumed ? " (assumed)" : ""}`;

/** "1 · 2160p, on target", or "none" for a Release meeting no Level. */
function levelWords(judged: Judged): string {
  if (judged.level == null) return "none";
  const resolution = judged.level_name?.replace(/^level \d+, /, "");
  return `${judged.level}${resolution ? ` · ${resolution}` : ""}${judged.on_target ? ", on target" : ""}`;
}

function Seen(props: { steps: StepResult[]; offered: Offered[]; picked?: Offered; distinct: number }) {
  const { steps, offered, picked, distinct } = props;
  const searched = steps.flatMap((step) => (step.detail?.name === "searched" ? [{ step, detail: step.detail }] : []));
  if (searched.length === 0 && offered.length === 0) return null;
  const ok = searched.filter(({ step }) => step.outcome === "ok");
  // Before Decide judged them, the sightings are all there is to count.
  const total = distinct || ok.reduce((sum, { detail }) => sum + detail.releases, 0);
  const feed = ok.some(({ detail }) => detail.feed);
  const failed = searched.filter(({ step }) => step.outcome !== "ok");
  const table = (
    <div className="table-scroll">
      <table className="data stack">
        <thead>
          <tr>
            <th>Release</th>
            <th>Size</th>
            <th>GB/h</th>
            <th>Level</th>
            <th>Seeders</th>
            <th>Indexer</th>
          </tr>
        </thead>
        <tbody>
          {offered.map((o) => (
            <tr key={o.name} className={o === picked ? "picked" : o.step.outcome !== "accepted" ? "off" : undefined}>
              <td data-label="Release">
                <code className="release">{o.name}</code>
              </td>
              <td data-label="Size" className="num">{sizeWords(o.judged)}</td>
              <td data-label="GB/h" className="num">{perHourWords(o.judged)}</td>
              <td data-label="Level">{levelWords(o.judged)}</td>
              <td data-label="Seeders" className="num">{o.judged.seeders ?? "–"}</td>
              <td data-label="Indexer">{o.indexers.join(", ")}</td>
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  );
  return (
    <>
      <h4>
        Seen <span className="muted">{countOf(total, "release")}{feed && " · feed"}</span>
      </h4>
      {failed.map(({ step, detail }) => (
        <p key={detail.indexer_ids.join()} className="trouble">
          Search failed on {listWords(detail.indexer_ids)}: {step.reason}
        </p>
      ))}
      {offered.length > SEEN_OPEN ? (
        <details>
          <summary>{offered.length} releases</summary>
          {table}
        </details>
      ) : (
        offered.length > 0 && table
      )}
    </>
  );
}

function Steps({ steps }: { steps: StepResult[] }) {
  return (
    <>
      <h4>Steps</h4>
      <div className="table-scroll">
        <table className="data story-steps stack">
          <tbody>
            {steps.map((step, index) => {
              const words = stepWords(step.step, step.stage);
              if (words == null || saidAgain(step, steps.slice(index + 1))) return null;
              return (
                <tr key={index} className={`step-${step.outcome}`}>
                  <td className="step-word">{step.detail?.name === "missed" ? WANT_STATE_LABEL.missing : words}</td>
                  <td>
                    <Outcome step={step} />
                  </td>
                  <td className="muted when">{timeLabel(step.happened_at)}</td>
                </tr>
              );
            })}
          </tbody>
        </table>
      </div>
    </>
  );
}

function Outcome({ step }: { step: StepResult }) {
  if (step.detail?.name === "missed") return <>{missedWords(step.detail.missed)}</>;
  if (step.detail?.name === "needs_help") {
    return (
      <>
        {step.reason}
        <details>
          <summary>{step.detail.release_names.length} releases</summary>
          <ul>
            {step.detail.release_names.map((name, at) => (
              <li key={at}>
                <code className="release">{name}</code>
              </li>
            ))}
          </ul>
        </details>
      </>
    );
  }
  if (step.step === "refuse") {
    return (
      <>
        <code className="release">{step.release_name}</code> {step.reason}
      </>
    );
  }
  return <>{step.reason}</>;
}

/** A Step that refused the Release says why; the give-up after it says it once. */
const saidAgain = (step: StepResult, later: StepResult[]) =>
  step.outcome === "rejected" && later.some((next) => next.step === "refuse" && next.reason === step.reason);

function gather(steps: StepResult[]): Offered[] {
  const offered: Offered[] = [];
  for (const step of steps) {
    if (step.detail?.name !== "judged" || !step.release_name) continue;
    const known = offered.find((o) => same(o.name, step.release_name));
    if (known) {
      if (!known.indexers.includes(step.detail.indexer_id)) known.indexers.push(step.detail.indexer_id);
      // Seeders differ per Indexer, so one copy can pass where another failed: the passing one speaks.
      if (known.judged.ruled_out != null && step.detail.ruled_out == null) {
        known.step = step;
        known.judged = step.detail;
      }
      continue;
    }
    offered.push({ name: step.release_name, indexers: [step.detail.indexer_id], step, judged: step.detail });
  }
  return offered;
}

const same = (a: string, b?: string | null) => b != null && a.toLowerCase() === b.toLowerCase();

/** Why a Release was ruled out: its Rules' words when Rules turned it down; a failed Rule keeps its error. */
function whyWords(offered: Offered): string {
  const ruledOut: RuledOut | null = offered.judged.ruled_out;
  if (ruledOut === "rule_failed" && offered.step.reason) return `${RULED_OUT_WORDS.rule_failed}: ${offered.step.reason}`;
  if (ruledOut !== "rules") return ruledOut ? RULED_OUT_WORDS[ruledOut] : "turned down";
  const rules = offered.judged.rules
    .filter((rule) => rule.verdict === "reject")
    .map((rule) => RULE_WORDS[rule.rule] ?? rule.rule);
  return listWords(rules) || RULED_OUT_WORDS.rules;
}
