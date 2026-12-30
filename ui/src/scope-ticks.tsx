// What a token may do: the five scopes, each with its tick.
import { Checkbox } from "./checkbox";
import { TableRow } from "./table-row";
import type { TokenScope } from "./types";

/** In the server's order, which every list of a token's scopes keeps. */
const SCOPES: Record<TokenScope, string> = {
  read: "See the library, settings and activity",
  request: "Ask for titles, pick releases, cancel",
  manage: "Change settings and trackers, move files",
  delete: "Delete files from the library",
  metrics: "Read the metrics for Prometheus",
};

/** Ticked for a new token, whatever its agent asks for. */
export const NEW_TOKEN_SCOPES: TokenScope[] = ["read", "request"];

/** `saved`: what is stored, so a row edited since is marked. `explained`: each scope has its line, for a person who has not seen them before. */
export function ScopeTicks({ scopes, saved = scopes, explained, disabled, onChange }: { scopes: TokenScope[]; saved?: TokenScope[]; explained?: boolean; disabled?: boolean; onChange: (scopes: TokenScope[]) => void }) {
  const all = Object.entries(SCOPES) as [TokenScope, string][];
  const set = (scope: TokenScope, on: boolean) => onChange(all.map(([one]) => one).filter((one) => (one === scope ? on : scopes.includes(one))));
  return (
    <table className="scope-ticks">
      <tbody>
        {all.map(([scope, line]) => (
          <TableRow rowStyle={scopes.includes(scope) === saved.includes(scope) ? "plain" : "changed"} key={scope} opens={disabled ? undefined : () => set(scope, !scopes.includes(scope))}>
            <td>
              <Checkbox type="inside-table-row" label={scope} on={scopes.includes(scope)} disabled={disabled} onChange={(on) => set(scope, on)} />
            </td>
            <td>
              <code>{scope}</code>
              {explained && <div className="muted type-small">{line}</div>}
            </td>
          </TableRow>
        ))}
      </tbody>
    </table>
  );
}
