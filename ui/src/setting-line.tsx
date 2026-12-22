// One setting or action to a line: its name, its value, its buttons at the right.
import type { ReactNode } from "react";
import { FieldError } from "./fields";

export function SettingLine({ label, changed, error, actions, children }: { label?: ReactNode; /** Edited, not saved. */ changed?: boolean; /** Why the last save refused it. */ error?: string; actions?: ReactNode; children?: ReactNode }) {
  return (
    <div className={`setting-line${changed ? " changed" : ""}`}>
      {label && <span className="setting-line-name type-control">{label}</span>}
      <div className="setting-line-value">
        {children}
        {error && <FieldError aside>{error}</FieldError>}
      </div>
      {actions && <div className="setting-line-actions">{actions}</div>}
    </div>
  );
}
