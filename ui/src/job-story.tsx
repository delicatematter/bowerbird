// A Job's step results told as what happened: what was looked at, ruled out, picked and why,
// then fetched, checked and placed. Ids and Step names stay in `job_get` for agents.
import type { RuledOut, StepDetail, StepResult } from "./types";
import {
  DECIDED_BY_WORDS,
  RULE_WORDS,
  RULED_OUT_WORDS,
  SAYS_ITSELF,
  listWords,
  missedWords,
  releasesWords,
  seedersWords,
  sizeLabel,
  stepWords,
  timeLabel,
} from "./words";

type Judged = Extract<StepDetail, { name: "judged" }>;
type Chosen = Extract<StepDetail, { name: "chosen" }>;
type Collecting = Extract<StepDetail, { name: "collecting" }>;

/** One Release however many Indexers offered it: Decide judges each sighting alike. */
type Offered = { name: string; indexers: string[]; step: StepResult; judged: Judged };

/** A Search, its Decide, and what followed, up to the next Search after a give-up. */
type Attempt = { steps: StepResult[] };

export function JobStory({ steps }: { steps: StepResult[] }) {
  if (steps.length === 0) return <p className="muted story">Nothing has happened yet.</p>;
  const attempts = split(steps);
  return (
    <div className="story">
      {attempts.map((attempt, index) => (
        <section key={index} className="attempt">
          {attempts.length > 1 && <h3>{tryWords(index)}</h3>}
          <AttemptStory steps={attempt.steps} />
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

const tryWords = (index: number) =>
  ["First try", "Second try", "Third try", "Fourth try", "Fifth try"][index] ?? `Try ${index + 1}`;

function AttemptStory({ steps }: { steps: StepResult[] }) {
  const offered = gather(steps);
  const chosenStep = steps.find((step) => step.detail?.name === "chosen");
  const chosen = chosenStep?.detail as Chosen | undefined;
  const collecting = steps.find((step) => step.detail?.name === "collecting")?.detail as Collecting | undefined;
  const picked = chosenStep && offered.find((o) => same(o.name, chosenStep.release_name));
  const accepted = offered.filter((o) => o.step.outcome === "accepted" && o !== picked);
  const ruledOut = offered.filter((o) => o.step.outcome !== "accepted");
  // Decide's own failures, then Fetch, Process and Place.
  const rest = steps.filter(
    (step) => step.detail == null || step.detail.name === "missed" || step.detail.name === "needs_help",
  );
  return (
    <dl className="story-list">
      <Looked steps={steps} distinct={chosen?.distinct || offered.length} />
      {ruledOut.length > 0 && (
        <>
          <dt>Ruled out</dt>
          <dd>
            <RuledOutGroups offered={ruledOut} />
          </dd>
        </>
      )}
      {collecting && (
        <>
          <dt>Collecting</dt>
          <dd>
            {releasesWords(collecting.releases)} better than what is held so far; the best,{" "}
            <code className="release">{collecting.best}</code>, is {collecting.level_name}. It chooses among what it
            has collected at {timeLabel(collecting.choose_at)}.
          </dd>
        </>
      )}
      {picked && chosen && (
        <>
          <dt>Picked</dt>
          <dd>
            <code className="release">{picked.name}</code>
            <span className="muted"> from {listWords(picked.indexers)}</span>
            <p>
              {pickedSize(picked.judged)}At level {chosen.level} of {chosen.levels} of its Profile,{" "}
              {chosen.level_name.replace(/^level \d+, /, "")}
              {chosen.largest ? ", which takes the largest" : chosen.on_target ? ", on target" : ", off target"}
              {picked.judged.revision > 1 && `, a PROPER or REPACK`}
              {picked.judged.parts > 1 && `, holding ${picked.judged.parts} episodes`}
              {`, ${seedersWords(picked.judged.seeders)}`}.{" "}
              {chosen.decided_by === "only"
                ? "It was the only acceptable release."
                : `${chosen.acceptable - 1} other ${chosen.acceptable === 2 ? "release was" : "releases were"} acceptable; it won on ${wonOn(chosen)}.`}
            </p>
            {accepted.length > 0 && (
              <details>
                <summary>Also acceptable</summary>
                <Releases offered={accepted} />
              </details>
            )}
          </dd>
        </>
      )}
      {rest.length > 0 && (
        <>
          <dt>Then</dt>
          <dd>
            <ol className="story-steps">
              {rest.map((step, index) => {
                const words = stepWords(step.step, step.stage);
                if (words == null || saidAgain(step, rest.slice(index + 1))) return null;
                if (step.detail?.name === "missed") {
                  return (
                    <li key={index} className={`step-${step.outcome}`}>
                      <b>Took nothing</b> {missedWords(step.detail.missed)}
                    </li>
                  );
                }
                if (step.detail?.name === "needs_help") {
                  return (
                    <li key={index} className={`step-${step.outcome}`}>
                      <b>{words}</b> {step.reason}
                      <details>
                        <summary>Which releases</summary>
                        <ul>
                          {step.detail.release_names.map((name, at) => (
                            <li key={at}>
                              <code className="release">{name}</code>
                            </li>
                          ))}
                        </ul>
                      </details>
                    </li>
                  );
                }
                if (SAYS_ITSELF.has(step.step)) {
                  return (
                    <li key={index} className={`step-${step.outcome}`}>
                      {step.reason}
                    </li>
                  );
                }
                if (step.step === "refuse") {
                  return (
                    <li key={index} className={`step-${step.outcome}`}>
                      <b>{words}</b> on <code>{step.release_name}</code>: {step.reason}
                    </li>
                  );
                }
                return (
                  <li key={index} className={`step-${step.outcome}`}>
                    <b>{words}</b> {step.reason}
                  </li>
                );
              })}
            </ol>
          </dd>
        </>
      )}
    </dl>
  );
}

/** "18.0 GB, 9.0 GB/h. ", with "(running time assumed)" when the metadata gave none. */
function pickedSize(judged: Judged): string {
  const size = judged.size == null ? null : sizeLabel(judged.size * Math.max(judged.parts, 1));
  const words = [size, judged.per_hour].filter(Boolean).join(", ");
  if (!words) return "";
  return `${words}${judged.per_hour && judged.running_assumed ? " (running time assumed)" : ""}. `;
}

/** A Level that takes the largest has no target to be closer to. */
function wonOn(chosen: Chosen): string {
  if (chosen.largest && (chosen.decided_by === "distance" || chosen.decided_by === "size")) return "being the largest";
  return DECIDED_BY_WORDS[chosen.decided_by as Exclude<Chosen["decided_by"], "only">];
}

/** A Step that refused the Release says why; the give-up after it says it once. */
const saidAgain = (step: StepResult, later: StepResult[]) =>
  step.outcome === "rejected" && later.some((next) => next.step === "refuse" && next.reason === step.reason);

/**
 * "8 releases from alpha (6) and beta (4)", or what a Feed offered; and who could not be asked.
 * A Release two Indexers offered counts once: `distinct` is from Decide, the sightings per Indexer.
 */
function Looked({ steps, distinct }: { steps: StepResult[]; distinct: number }) {
  const searched = steps.flatMap((step) =>
    step.detail?.name === "searched" ? [{ step, detail: step.detail }] : [],
  );
  if (searched.length === 0) return null;
  const ok = searched.filter(({ step }) => step.outcome === "ok");
  const sightings = ok.reduce((sum, { detail }) => sum + detail.releases, 0);
  // Before Decide judged them, the sightings are all there is to count.
  const total = distinct || sightings;
  const feed = ok.some(({ detail }) => detail.feed);
  const from = ok.flatMap(({ detail }) =>
    detail.indexer_ids.map((id) => (ok.length > 1 && detail.releases !== total ? `${id} (${detail.releases})` : id)),
  );
  return (
    <>
      <dt>Looked at</dt>
      <dd>
        {ok.length > 0 &&
          (feed
            ? `${releasesWords(total)} the feed of ${listWords(from)} offered`
            : `${releasesWords(total)} from ${listWords(from)}`)}
        {searched
          .filter(({ step }) => step.outcome !== "ok")
          .map(({ step, detail }) => (
            <p key={detail.indexer_ids.join()} className="trouble">
              Could not search {listWords(detail.indexer_ids)}: {step.reason}
            </p>
          ))}
      </dd>
    </>
  );
}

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

/** A group per reason, opened to list its Releases. Turned down ones group by the Rule. */
function RuledOutGroups({ offered }: { offered: Offered[] }) {
  const groups = new Map<string, Offered[]>();
  for (const o of offered) {
    const key = groupWords(o.judged.ruled_out, o);
    groups.set(key, [...(groups.get(key) ?? []), o]);
  }
  return (
    <ul className="ruled-out">
      {[...groups].map(([words, members]) => (
        <li key={words}>
          <details>
            <summary>
              {releasesWords(members.length)}: {words}
            </summary>
            <Releases offered={members} why />
          </details>
        </li>
      ))}
    </ul>
  );
}

function groupWords(ruledOut: RuledOut | null, offered: Offered): string {
  if (ruledOut !== "rules") return ruledOut ? RULED_OUT_WORDS[ruledOut] : "turned down";
  const rules = offered.judged.rules.filter((rule) => rule.verdict === "reject").map((rule) => RULE_WORDS[rule.rule] ?? rule.rule);
  return listWords(rules) || RULED_OUT_WORDS.rules;
}

function Releases({ offered, why }: { offered: Offered[]; why?: boolean }) {
  return (
    <ul className="story-releases">
      {offered.map((o) => (
        <li key={o.name}>
          <code className="release">{o.name}</code>
          <span className="muted">
            {" "}
            from {listWords(o.indexers)}
            {o.judged.level_name && ` · ${o.judged.level_name}${o.judged.on_target ? ", on target" : ""}`}
            {o.judged.per_hour && ` · ${o.judged.per_hour}`}
            {why && o.judged.ruled_out !== "rules" && ` · ${o.step.reason}`}
            {why &&
              o.judged.ruled_out === "rules" &&
              ` · ${o.judged.rules
                .filter((rule) => rule.verdict === "reject")
                .map((rule) => rule.reason)
                .join("; ")}`}
          </span>
        </li>
      ))}
    </ul>
  );
}
