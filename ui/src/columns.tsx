import type { ReactNode } from "react";

/** A list's column widths; the one `null` takes what is left (ui.md, "A list keeps fixed columns"). */
export type Columns = { name: string; widths: readonly (string | null)[] };

/** A table whose columns keep their widths whatever a row holds, so tables drawn with the same `Columns` line up. */
export function ColumnTable({ columns, className, children }: { columns: Columns; className: string; children: ReactNode }) {
  return (
    <table className={`${className} columns`} data-columns={columns.name}>
      <colgroup>
        {columns.widths.map((width, index) => (
          <col key={index} style={width === null ? undefined : { width }} />
        ))}
      </colgroup>
      {children}
    </table>
  );
}
