// #2488: a Release held against a file, everywhere one is shown: its line, and opened, the table.
import type { Comparison, Facts } from "./types";
import { useNames } from "./tracker-names";
import { COMPARISON_COLUMN_LABEL, DECIDED_LABEL, FACT_LABEL, FACTS, comparisonLine, factCell, targetLabel } from "./words";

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
            <th>{COMPARISON_COLUMN_LABEL.candidate}</th>
            <th />
          </tr>
        </thead>
        <tbody>
          {FACTS.map((fact) => {
            const decided = comparison.decided === fact;
            return (
              <tr key={fact} className={decided ? "decided" : undefined}>
                <th scope="row">{FACT_LABEL[fact]}</th>
                <td>{factCell(fact, comparison.held, tracker)}</td>
                <td>{factCell(fact, comparison.candidate, tracker)}</td>
                <td className="muted">
                  {decided ? DECIDED_LABEL : fact === "size" && comparison.target ? targetLabel(comparison.target) : null}
                </td>
              </tr>
            );
          })}
        </tbody>
      </table>
    </div>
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
                <td>{factCell(fact, held, names.tracker)}</td>
              </tr>
            ))}
          </tbody>
        </table>
      </div>
    </details>
  );
}
