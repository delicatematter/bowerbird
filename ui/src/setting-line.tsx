// One setting or action to a line: its name, its value, its buttons at the right.
import type { ReactNode } from "react";
import { FieldError } from "./fields";
import type { AnyText } from "./free-text";

export function SettingLine({ label, changed, finding, error, actions, children }: { label?: ReactNode; /** Edited, not saved. */ changed?: boolean; /** It needs a look. */ finding?: boolean; /** Why a save refuses it. */ error?: AnyText; actions?: ReactNode; children?: ReactNode }) {
  return (
    <div className={`setting-line${changed ? " changed" : ""}${finding ? " finding" : ""}`}>
      {label && <span className="setting-line-name type-control">{label}</span>}
      <div className="setting-line-value">{children}</div>
      {actions && <div className="setting-line-actions">{actions}</div>}
      {error && <FieldError aside>{error}</FieldError>}
    </div>
  );
}
