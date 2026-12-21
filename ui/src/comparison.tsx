// #2488: a Release held against a file, everywhere one is shown: its line, and opened, the table.
// #2923: a video refused after download, held against the file it would replace, in the same table.
import type { ReactNode } from "react";
import { bySeason, shownFacts } from "./comparison-season.ts";
import type { Comparison, Fact, Facts, FileComparison } from "./types";
import {
  COMPARISON_COLUMN_LABEL,
  FACT_LABEL,
  FACTS,
  FILE_FACT_LABEL,
  FILE_FACTS,
  factCell,
  fileFactLines,
  reasonLine,
  targetLabel,
} from "./words";

/** Each comparison's reason line over its table, open: a show's one per season, only the facts that differ. */
export function Comparisons({ compared }: { compared: Comparison[] }) {
  if (compared.length === 0) return null;
  return (
    <div className="comparisons">
      {bySeason(compared).map((comparison, index) => (
        <details key={index} className="comparison" open>
          <summary>
            <code>{reasonLine(comparison)}</code>
          </summary>
          <FactTable
            columns={[COMPARISON_COLUMN_LABEL.held, COMPARISON_COLUMN_LABEL.release]}
            rows={shownFacts(comparison).map((fact) => ({
              label: FACT_LABEL[fact],
              cells: [comparison.held, comparison.release].map((side, at) => <Cell key={at} fact={fact} side={side} />),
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
  const lines = (fact: (typeof FILE_FACTS)[number], side: (typeof sides)[number]) => fileFactLines(fact, side).join("\n");
  // Beside a held file, only what differs and what decided; the video alone shows every fact.
  const facts = FILE_FACTS.filter((fact) => !held || fact === compared.decided || lines(fact, held) !== lines(fact, compared.new));
  return (
    <details className="comparison" open>
      <summary>
        <code>{line}</code>
      </summary>
      <FactTable
        columns={held ? [COMPARISON_COLUMN_LABEL.held, COMPARISON_COLUMN_LABEL.new] : [COMPARISON_COLUMN_LABEL.new]}
        rows={facts.map((fact) => ({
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

/** The one held-against table (docs/components.md): a row per fact, a column per side, the deciding row lit. */
function FactTable({ columns, rows }: { columns: string[]; rows: Row[] }) {
  return (
    <div className="table-scroll">
      <table className="comparison-table">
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
              <th scope="row">{row.label}</th>
              {row.cells}
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  );
}

/** One side's fact; a size with its own Level's target under it (#2889). */
function Cell({ fact, side }: { fact: Fact; side: Facts }) {
  return (
    <td className="side">
      {factCell(fact, side)}
      {fact === "size" && side.target && <div className="muted comparison-target">{targetLabel(side.target)}</div>}
    </td>
  );
}

/** What is held, where nothing was chosen to hold against it: the held column alone. */
export function HeldFacts({ held }: { held: Facts }) {
  return (
    <details className="comparison" open>
      <summary>
        <code>{COMPARISON_COLUMN_LABEL.held}: {factCell("level", held)}</code>
      </summary>
      <FactTable
        columns={[]}
        rows={FACTS.filter((fact) => fact !== "tracker").map((fact) => ({
          label: FACT_LABEL[fact],
          cells: [<Cell key={fact} fact={fact} side={held} />],
        }))}
      />
    </details>
  );
}
