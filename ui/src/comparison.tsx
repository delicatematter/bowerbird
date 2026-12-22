// #2488: a Release held against a file, everywhere one is shown: its line, and opened, the table.
// #2923: a video refused after download, held against the file it would replace, in the same table.
import type { ReactNode } from "react";
import { bySeason, shownFacts } from "./comparison-season.ts";
import { TableRow } from "./table-row";
import type { Comparison, Fact, Facts, FileComparison } from "./types";
import {
  COMPARISON_COLUMN_LABEL,
  RELEASE_ROW_LABEL,
  comparisonWords,
  differenceCell,
  FACT_LABEL,
  FACTS,
  FILE_FACT_LABEL,
  FILE_FACTS,
  factCell,
  fileFactLines,
  reasonLine,
  targetLabel,
} from "./words";

/** Each comparison's reason line over its table, open: a show's one per season, only the facts that differ. `worded`: as Pick Release words it. */
export function Comparisons({ compared, worded }: { compared: Comparison[]; worded?: boolean }) {
  if (compared.length === 0) return null;
  return (
    <div className="comparisons">
      {bySeason(compared).map((comparison, index) => {
        const facts = shownFacts(comparison);
        const differences = facts.map((fact) => differenceCell(fact, comparison));
        const differ = differences.some((difference) => difference != null);
        const columns: string[] = [worded ? RELEASE_ROW_LABEL.held : COMPARISON_COLUMN_LABEL.held, COMPARISON_COLUMN_LABEL.release];
        return (
          <details key={index} className="comparison" open>
            <summary>{worded ? comparisonWords(comparison) : <code>{reasonLine(comparison)}</code>}</summary>
            <FactTable
              columns={differ ? [...columns, COMPARISON_COLUMN_LABEL.difference] : columns}
              rows={facts.map((fact, at) => {
                const target = fact === "size" ? sharedTarget(comparison.held, comparison.release) : undefined;
                const cells = [comparison.held, comparison.release].map((side, n) => <Cell key={n} fact={fact} side={side} target={!target} />);
                return {
                  label: FACT_LABEL[fact],
                  note: target,
                  cells: differ
                    ? [
                        ...cells,
                        <td key="difference" className="side">
                          {differences[at]}
                        </td>,
                      ]
                    : cells,
                  decided: comparison.decided === fact,
                };
              })}
            />
          </details>
        );
      })}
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

/** One target line for both sides when they share it. */
function sharedTarget(held: Facts, release: Facts): string | undefined {
  const [a, b] = [held.target && targetLabel(held.target), release.target && targetLabel(release.target)];
  return a && a === b ? a : undefined;
}

/** `note`: a line under the label that holds for every side. */
type Row = { label: string; note?: string; cells: ReactNode[]; decided?: boolean };

/** The one held-against table (docs/components.md): a row per fact, a column per side, the deciding row lit. */
export function FactTable({ columns, rows }: { columns: string[]; rows: Row[] }) {
  return (
    <div className="table-scroll">
      <table className="comparison-table">
        {columns.length > 0 && (
          <thead>
            <TableRow rowStyle="head">
              <th />
              {columns.map((column) => (
                <th key={column} className="side">
                  {column}
                </th>
              ))}
            </TableRow>
          </thead>
        )}
        <tbody>
          {rows.map((row) => (
            <TableRow rowStyle={row.decided ? "decided" : "plain"} key={row.label}>
              <th scope="row">
                {row.label}
                {row.note && <div className="muted comparison-target">{row.note}</div>}
              </th>
              {row.cells}
            </TableRow>
          ))}
        </tbody>
      </table>
    </div>
  );
}

/** One side's fact; a size with its own Level's target under it (#2889), unless the row says it once. */
function Cell({ fact, side, target = true }: { fact: Fact; side: Facts; target?: boolean }) {
  return (
    <td className="side">
      {factCell(fact, side)}
      {target && fact === "size" && side.target && <div className="muted comparison-target">{targetLabel(side.target)}</div>}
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
