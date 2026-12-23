// One setting or action to a line: its name, its value, its buttons at the right.
import type { ReactNode } from "react";
import { FieldError } from "./fields";

export function SettingLine({ label, changed, error, room, actions, children }: { label?: ReactNode; /** Edited, not saved. */ changed?: boolean; /** Why the last save refused it. */ error?: string; /** Holds an error's room before it shows, so nothing below moves (rule 34). */ room?: boolean; actions?: ReactNode; children?: ReactNode }) {
  return (
    <div className={`setting-line${changed ? " changed" : ""}`}>
      {label && <span className="setting-line-name type-control">{label}</span>}
      <div className="setting-line-value">{children}</div>
      {actions && <div className="setting-line-actions">{actions}</div>}
      {error ? (
        <FieldError aside>{error}</FieldError>
      ) : (
        room && (
          <FieldError aside held>
            {"\u00a0"}
          </FieldError>
        )
      )}
    </div>
  );
}
