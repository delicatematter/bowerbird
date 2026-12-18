// Explain… on Settings > Storage (#2520): one Title traced down its Kind's column to where it lands. Every verdict, the
// Default card's step and where it lands are `placement_explain`'s `by_rules`; the page never judges a rule (BEHAVIORS 5.35).
import { useState, type CSSProperties, type ReactNode } from "react";
import { call } from "./api";
import { ErrorBox, Loading, Tags, useLoad } from "./common";
import type { LiveMessage } from "./live";
import { TitleCard } from "./title-card";
import type { PlacementExplainOutput, PlacementRule, PlacementStep, TitleSummary } from "./types";
import { EXPLAIN_HEAD, EXPLAIN_STAGE, LANDS_BY, LANDS_NOWHERE, PLACEMENT_VERDICT_MARK, capitalized, everyOther, ordinal, placementVerdictWord } from "./words";

/** One Kind's column as the board draws it: its cards in order, then its Default. */
export type Lane = { kind: string; cards: { id: string; rules: PlacementRule[] }[]; defaultId?: string };

const configApplied = (change: LiveMessage) => change.kind === "event" && change.event.name === "config_applied";

export function ExplainPanel(props: { lanes: Lane[]; examples: TitleSummary[]; method: (id: string) => string | undefined }) {
  const { lanes, examples } = props;
  const [picked, setPicked] = useState(examples[0]?.title.id);
  const shown = examples.find((example) => example.title.id === picked) ?? examples[0];
  return (
    <section className="panel explain" aria-label={EXPLAIN_HEAD}>
      <div className="explain-head">
        <span className="explain-pick">
          <span className="muted">{EXPLAIN_STAGE.example}</span>
          <span className="segmented" role="group" aria-label={EXPLAIN_STAGE.example}>
            {examples.map(({ title }) => (
              <button key={title.id} type="button" className={title.id === shown?.title.id ? "on" : undefined} aria-pressed={title.id === shown?.title.id} onClick={() => setPicked(title.id)}>
                {title.name}
              </button>
            ))}
          </span>
        </span>
      </div>
      {shown && <Traced key={shown.title.id} summary={shown} lanes={lanes} method={props.method} />}
    </section>
  );
}

function Traced({ summary, lanes, method }: { summary: TitleSummary; lanes: Lane[]; method: (id: string) => string | undefined }) {
  const { title } = summary;
  const explained = useLoad(`placement_explain/${title.id}`, () => call<PlacementExplainOutput>("placement_explain", { title_id: title.id }), configApplied);
  if (explained.status === "failed") return <ErrorBox error={explained.error} />;
  if (explained.status !== "ready") return <Loading />;
  const { steps, default: fallback, lands, folder } = explained.value.by_rules;
  const stepOf = (id: string) => steps.find((step) => step.media_path_id === id);
  return (
    <div className="explain-diagram" style={{ "--lanes": lanes.length } as CSSProperties}>
      <div className="explain-left">
        <Stage n={1}>{EXPLAIN_STAGE.title}</Stage>
        <ul className="grid explain-title">
          <TitleCard summary={summary}>
            <Tags tags={title.tags} />
          </TitleCard>
        </ul>
        <Stage n={2}>{EXPLAIN_STAGE.kind}</Stage>
        <span className="explain-kinds">
          {lanes.map(({ kind }) => (
            <span key={kind} className={kind === title.kind ? "explain-kind lit" : "explain-kind"}>
              {capitalized(kind)}
            </span>
          ))}
        </span>
      </div>
      <div className="explain-mid">
        <Stage n={3}>
          {EXPLAIN_STAGE.tags}
          <span className="explain-n">4</span>
          {EXPLAIN_STAGE.default}
        </Stage>
        <div className="explain-lanes">
          {lanes.map((lane) =>
            lane.kind === title.kind ? (
              <section key={lane.kind} className="explain-lane" data-kind={lane.kind}>
                <h4>{capitalized(`${lane.kind}s`)}</h4>
                {lane.cards.map((card, index) => (
                  <Rung key={card.id} order={ordinal(index + 1)} id={card.id} rules={card.rules} kind={lane.kind} step={stepOf(card.id)} />
                ))}
                <Floor lane={lane} step={fallback ?? undefined} />
              </section>
            ) : (
              <section key={lane.kind} className="explain-lane off" data-kind={lane.kind}>
                <h4>{capitalized(`${lane.kind}s`)}</h4>
                {lane.cards.map((card, index) => (
                  <Rung key={card.id} order={ordinal(index + 1)} id={card.id} rules={card.rules} kind={lane.kind} />
                ))}
                <Floor lane={lane} />
              </section>
            ),
          )}
        </div>
      </div>
      <div className="explain-right">
        <Stage n={5}>{EXPLAIN_STAGE.lands}</Stage>
        {lands ? (
          <div className="explain-dest">
            <span className="explain-dest-head">
              <b className="row-name">{lands.media_path_id}</b>
              <span className="muted">{LANDS_BY[lands.by]}</span>
            </span>
            {folder && <code>{folder}</code>}
            <span className="muted">{method(lands.media_path_id)}</span>
          </div>
        ) : (
          <span className="pill pill-trouble">{LANDS_NOWHERE}</span>
        )}
      </div>
    </div>
  );
}

function Stage({ n, children }: { n: number; children: ReactNode }) {
  return (
    <span className="explain-stage">
      <span className="explain-n">{n}</span>
      {children}
    </span>
  );
}

const verdictClass = (step?: PlacementStep) => (step?.verdict === "takes" ? " lit" : step?.verdict === "not_reached" ? " dim" : "");

function Mark({ step, word }: { step: PlacementStep; word: string }) {
  return (
    <>
      <span className="explain-why">{word}</span>
      <span className={`explain-mark ${step.verdict}`} aria-hidden="true">
        {PLACEMENT_VERDICT_MARK[step.verdict]}
      </span>
    </>
  );
}

/** A card of the column; with its step, the verdict. */
function Rung(props: { order: string; id: string; rules: PlacementRule[]; kind: string; step?: PlacementStep }) {
  const { step } = props;
  const tags = props.rules.filter((rule) => rule.kind === props.kind).flatMap((rule) => rule.tags ?? []);
  return (
    <div className={`explain-rung${verdictClass(step)}`} data-media-path={props.id}>
      <span className="figure muted">{props.order}</span>
      <b className="row-name">{props.id}</b>
      <span className="media-tags">
        {[...new Set(tags)].map((tag) => (
          <span key={tag} className="tag rule">
            {tag}
          </span>
        ))}
      </span>
      {step && <Mark step={step} word={placementVerdictWord(step.verdict, step.tags, props.kind)} />}
    </div>
  );
}

/** The column's Default; with its step, the verdict. */
function Floor({ lane, step }: { lane: Lane; step?: PlacementStep }) {
  const word = step && placementVerdictWord(step.verdict, [], lane.kind);
  return (
    <div className={`explain-rung floor${verdictClass(step)}`} data-media-path={lane.defaultId}>
      <span className="explain-floor-name">
        {everyOther(lane.kind)} <span aria-hidden="true">→</span> <b className="row-name">{lane.defaultId ?? LANDS_NOWHERE}</b>
      </span>
      {step && word && <Mark step={step} word={word} />}
    </div>
  );
}
