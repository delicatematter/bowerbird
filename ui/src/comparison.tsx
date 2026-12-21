// #2488: a Release held against a file, everywhere one is shown: its line, and opened, the table.
// #2923: a video refused after download, held against the file it would replace, in the same table.
import type { ReactNode } from "react";
import type { Comparison, Fact, Facts, FileComparison } from "./types";
import { useNames } from "./tracker-names";
import {
  COMPARISON_COLUMN_LABEL,
  DECIDED_LABEL,
  FACT_LABEL,
  FACTS,
  FILE_FACT_LABEL,
  FILE_FACTS,
  factCell,
  fileFactLines,
  reasonLine,
  scoreParts,
  targetLabel,
} from "./words";

/** Each comparison's reason line; opened, held against the Release one row per fact, the deciding row marked. */
export function Comparisons({ compared }: { compared: Comparison[] }) {
  const names = useNames();
  if (compared.length === 0) return null;
  return (
    <div className="comparisons">
      {compared.map((comparison, index) => (
        <details key={index} className="comparison">
          <summary>
            <code>{reasonLine(comparison)}</code>
          </summary>
          <FactTable
            columns={[COMPARISON_COLUMN_LABEL.held, COMPARISON_COLUMN_LABEL.release]}
            rows={FACTS.map((fact) => ({
              label: FACT_LABEL[fact],
              cells: [comparison.held, comparison.release].map((side, at) => <Cell key={at} fact={fact} side={side} tracker={names.tracker} />),
              decided: comparison.decided === fact,
            }))}
          />
        </details>
      ))}
    </div>
  );
}

/** A refusal's `line`; opened, the held file against the downloaded video, the deciding row marked. Nothing held: the video alone. */
export function FileCompared({ compared, line }: { compared: FileComparison; line: string }) {
  const { held } = compared;
  const sides = held ? [held, compared.new] : [compared.new];
  return (
    <details className="comparison">
      <summary>
        <code>{line}</code>
      </summary>
      <FactTable
        columns={held ? [COMPARISON_COLUMN_LABEL.held, COMPARISON_COLUMN_LABEL.new] : [COMPARISON_COLUMN_LABEL.new]}
        rows={FILE_FACTS.map((fact) => ({
          label: FILE_FACT_LABEL[fact],
          cells: sides.map((side, at) => (
            <td key={at} className="side">
              {fileFactLines(fact, side).map((line, n) => (
                <div key={n}>{line}</div>
              ))}
            </td>
          )),
          decided: compared.decided === fact,
        }))}
      />
    </details>
  );
}

type Row = { label: string; cells: ReactNode[]; decided?: boolean };

/** The one comparison table: a row per fact, a column per side, the deciding row marked at its label. */
function FactTable({ columns, rows }: { columns: string[]; rows: Row[] }) {
  return (
    <div className="table-scroll">
      <table className="data comparison-table">
        {columns.length > 0 && (
          <thead>
            <tr>
              <th />
              {columns.map((column) => (
                <th key={column} className="side">
                  {column}
                </th>
              ))}
            </tr>
          </thead>
        )}
        <tbody>
          {rows.map((row) => (
            <tr key={row.label} className={row.decided ? "decided" : undefined}>
              <th scope="row">
                {row.label}
                {row.decided && <span className="decided-mark">{DECIDED_LABEL}</span>}
              </th>
              {row.cells}
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  );
}

/** One side's fact; a score lists its parts under its total (#2657), a size its own Level's target (#2889). */
function Cell({ fact, side, tracker }: { fact: Fact; side: Facts; tracker: (id: string) => string }) {
  return (
    <td className="side">
      {factCell(fact, side, tracker)}
      {fact === "score" && side.score && side.score.parts.length > 0 && <div className="muted">{scoreParts(side.score, side.level)}</div>}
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
      <FactTable
        columns={[]}
        rows={FACTS.map((fact) => ({
          label: FACT_LABEL[fact],
          cells: [<Cell key={fact} fact={fact} side={held} tracker={names.tracker} />],
        }))}
      />
    </details>
  );
}
