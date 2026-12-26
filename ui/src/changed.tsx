import type { ReactNode } from "react";

/** A cell of an edited row (rule 78): what it held struck out, then what it holds, both marked; plain where this column did not change. `lines`: one under the other. */
export function Changed({ on, was, lines, children }: { on: boolean; was?: ReactNode; lines?: boolean; children: ReactNode }) {
  if (!on) return children;
  return (
    <span className={lines ? "rule-lines changed-cell" : "changed-cell"}>
      {was !== undefined && <s>{was}</s>} <span>{children}</span>
    </span>
  );
}
