// What an action will do, before it is done: a row per group with its figures, opening to its lines (#3080).
import type { ReactNode } from "react";

export type ActionLine = { key: string; name: ReactNode; detail?: ReactNode };

/** Without `lines` the row does not open. */
export type ActionGroup = { key: string; head: ReactNode; figures?: string[]; lines?: ActionLine[]; open?: boolean };

export function ActionList({ groups }: { groups: ActionGroup[] }) {
  return (
    <div className="action-list">
      {groups.map((group) => {
        const head = (
          <>
            <span className="type-name tone-primary">{group.head}</span>
            {group.figures && <span className="type-body tone-info action-figures">{group.figures.join(" · ")}</span>}
          </>
        );
        if (!group.lines?.length) {
          return (
            <div key={group.key} className="action-group action-plain">
              {head}
            </div>
          );
        }
        return (
          <details key={group.key} className="action-group" open={group.open}>
            <summary>{head}</summary>
            <ul className="action-lines">
              {group.lines.map((line) => (
                <li key={line.key}>
                  <span className="type-body tone-primary">{line.name}</span>
                  {line.detail != null && <span className="type-small tone-info">{line.detail}</span>}
                </li>
              ))}
            </ul>
          </details>
        );
      })}
    </div>
  );
}
