import type { CSSProperties, ReactNode } from "react";
import { Help } from "./help";

/**
 * A list's column widths; the one `null` takes what is left (ui.md, "A list keeps fixed columns"). `narrow`: the widths
 * on a narrow window, for a list whose `widths` would leave the `null` one too little there.
 */
export type Columns = { name: string; widths: readonly (string | null)[]; narrow?: readonly (string | null)[] };

/** A column of times: a date of another year, like "30 Sep 2026, 07:38", is the longest. */
export const WHEN_WIDTH = "176px";

/** A table whose columns keep their widths whatever a row holds, so tables drawn with the same `Columns` line up. */
export function ColumnTable({ columns, className, children }: { columns: Columns; className?: string; children: ReactNode }) {
  return (
    <table className={className ? `${className} columns` : "columns"} data-columns={columns.name}>
      <colgroup>
        {columns.widths.map((width, index) => (
          <col key={index} style={{ "--col": width ?? "auto", ...(columns.narrow && { "--col-narrow": columns.narrow[index] ?? "auto" }) } as CSSProperties} />
        ))}
      </colgroup>
      {children}
    </table>
  );
}

/** A column head; `tip` names the hint in hints.ts its question mark shows (design language rule 29). */
export function Th({ tip, className, children }: { tip?: string; className?: string; children: string }) {
  return (
    <th className={className}>
      {children} {tip && <Help tip={tip} about={children} />}
    </th>
  );
}

/** Name, Address and the actions, whose width holds a Connect's mark and reason; every connection list lines up. */
export const CONNECTION_COLUMNS: Columns = { name: "connections", widths: ["140px", null, "580px"], narrow: ["120px", null, "300px"] };
