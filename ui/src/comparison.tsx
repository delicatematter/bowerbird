// #2488: a Release held against a file, everywhere one is shown: its line, and opened, the table.
import type { Comparison, Fact, Facts } from "./types";
import { useNames } from "./tracker-names";
import { COMPARISON_COLUMN_LABEL, DECIDED_LABEL, FACT_LABEL, FACTS, comparisonLine, factCell, scoreParts, targetLabel } from "./words";

/** Each comparison's line; opened, held against the Release one row per fact, the deciding row marked. */
export function Comparisons({ compared }: { compared: Comparison[] }) {
  const names = useNames();
  if (compared.length === 0) return null;
  return (
    <div className="comparisons">
      {compared.map((comparison, index) => (
        <details key={index} className="comparison">
          <summary>
            <code>
              {comparisonLine(comparison, names.tracker)}
            </code>
          </summary>
          <Table comparison={comparison} tracker={names.tracker} />
        </details>
      ))}
    </div>
  );
}

function Table({ comparison, tracker }: { comparison: Comparison; tracker: (id: string) => string }) {
  return (
    <div className="table-scroll">
      <table className="data comparison-table">
        <thead>
          <tr>
            <th />
            <th>{COMPARISON_COLUMN_LABEL.held}</th>
            <th>{COMPARISON_COLUMN_LABEL.release}</th>
            <th />
          </tr>
        </thead>
        <tbody>
          {FACTS.map((fact) => {
            const decided = comparison.decided === fact;
            return (
              <tr key={fact} className={decided ? "decided" : undefined}>
                <th scope="row">{FACT_LABEL[fact]}</th>
                <Cell fact={fact} side={comparison.held} tracker={tracker} />
                <Cell fact={fact} side={comparison.release} tracker={tracker} />
                <td className="muted">
                  {decided ? DECIDED_LABEL : null}
                </td>
              </tr>
            );
          })}
        </tbody>
      </table>
    </div>
  );
}

/** One side's fact; a score lists its parts under its total (#2657), a size its own Level's target (#2889). */
function Cell({ fact, side, tracker }: { fact: Fact; side: Facts; tracker: (id: string) => string }) {
  return (
    <td>
      {factCell(fact, side, tracker)}
      {fact === "score" && side.score && side.score.parts.length > 0 && <div className="muted">{scoreParts(side.score)}</div>}
      {fact === "size" && side.target && <div className="muted comparison-target">{targetLabel(side.target)}</div>}
    </td>
  );
}

/** What is held, where nothing was chosen to hold against it: the held column alone. */
export function HeldFacts({ held }: { held: Facts }) {
  const names = useNames();
  return (
    <details className="comparison">
      <summary>
        <code>{COMPARISON_COLUMN_LABEL.held}: {factCell("level", held)}</code>
      </summary>
      <div className="table-scroll">
        <table className="data comparison-table">
          <tbody>
            {FACTS.map((fact) => (
              <tr key={fact}>
                <th scope="row">{FACT_LABEL[fact]}</th>
                <Cell fact={fact} side={held} tracker={names.tracker} />
              </tr>
            ))}
          </tbody>
        </table>
      </div>
    </details>
  );
}
