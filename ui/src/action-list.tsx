// What an action will do, before it is done: a row per group with its figures, opening to its lines.
import type { ReactNode } from "react";
import { TableRow } from "./table-row";

/** `refused`: why this line will not be done. */
export type ActionLine = { key: string; name: ReactNode; detail?: ReactNode; refused?: string };

/** Without `lines` it is a plain row. */
export type ActionGroup = { key: string; head: ReactNode; figures?: string[]; lines?: ActionLine[]; open?: boolean };

/** `groups`: the hardest to undo first, so a delete leads. */
export function ActionList({ groups }: { groups: ActionGroup[] }) {
  return (
    <div className="action-list">
      {groups.map((group) => {
        const figures = group.figures && <span className="type-body tone-info action-figures">{group.figures.join(" · ")}</span>;
        if (!group.lines?.length) {
          return (
            <div key={group.key} className="action-group action-plain">
              <span className="type-body tone-primary">{group.head}</span>
              {figures}
            </div>
          );
        }
        return (
          <details key={group.key} className="action-group" open={group.open}>
            <summary>
              <span className="type-name tone-primary">{group.head}</span>
              {figures}
            </summary>
            <div className="action-lines">
              <table>
                <tbody>
                  {group.lines.map((line) => (
                    <TableRow rowStyle={line.refused ? "invalid" : "plain"} key={line.key}>
                      <td>{line.name}</td>
                      <td className="action-detail">
                        {line.detail != null && <span className="tone-info">{line.detail}</span>}
                        {line.refused && <span className="tone-error">{line.refused}</span>}
                      </td>
                    </TableRow>
                  ))}
                </tbody>
              </table>
            </div>
          </details>
        );
      })}
    </div>
  );
}
