// What a token may do: the five scopes, each with its tick.
import { useId, type ReactNode } from "react";
import { Checkbox } from "./checkbox";
import { LockedWhy } from "./fields";
import { TableRow } from "./table-row";
import type { TokenScope } from "./types";

/** What each allows, in the server's order, which every list of a token's scopes keeps. */
const SCOPES: Record<TokenScope, string> = {
  read: "See the library, settings and activity",
  request: "Ask for titles, pick releases, cancel downloads",
  manage: "Change settings and trackers, move files",
  delete: "Delete files from the library",
  metrics: "Read the metrics for Prometheus",
};

/** Ticked for a new token, whatever its agent asks for. */
export const NEW_TOKEN_SCOPES: TokenScope[] = ["read", "request"];

/** `saved`: what is stored, so a row edited since is marked. `locked`: why it can get no scope it has not. */
export function ScopeTicks({ scopes, saved = scopes, locked, disabled, onChange }: { scopes: TokenScope[]; saved?: TokenScope[]; locked?: ReactNode; disabled?: boolean; onChange: (scopes: TokenScope[]) => void }) {
  const why = useId();
  const all = Object.entries(SCOPES) as [TokenScope, string][];
  const set = (scope: TokenScope, on: boolean) => onChange(all.map(([one]) => one).filter((one) => (one === scope ? on : scopes.includes(one))));
  return (
    <div>
      <table className="scope-ticks">
        <tbody>
          {all.map(([scope, line]) => {
            const shut = !!locked && !saved.includes(scope);
            const off = disabled || shut;
            return (
              <TableRow rowStyle={scopes.includes(scope) === saved.includes(scope) ? "plain" : "changed"} key={scope} opens={off ? undefined : () => set(scope, !scopes.includes(scope))}>
                <td>
                  <Checkbox type="inside-table-row" label={scope} on={scopes.includes(scope)} disabled={off} describedBy={shut ? why : undefined} onChange={(on) => set(scope, on)} />
                </td>
                <td>
                  <code>{scope}</code>
                  <div className="muted type-small">{line}</div>
                </td>
              </TableRow>
            );
          })}
        </tbody>
      </table>
      {locked && <LockedWhy id={why}>{locked}</LockedWhy>}
    </div>
  );
}

/** Why the button is off, under it: a token has at least one scope. */
export const ScopeNeeded = ({ scopes }: { scopes: TokenScope[] }) => scopes.length === 0 && <LockedWhy>At least one scope</LockedWhy>;
