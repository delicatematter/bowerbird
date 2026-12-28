// One line of an Automation's page: its word, its control and what is refused there.
import type { ReactNode } from "react";
import { FieldError, RequiredMark } from "../fields";
import { Help } from "../help";
import type { SaveFieldError } from "../types";

/** `wide`: it takes both columns. `inAction`: it is one of an action's own fields, inside the row of the actions. */
export function Row({ word, tip, changed, errors = [], required, wide, inAction, children }: { word: string; tip?: string; changed: boolean; errors?: Pick<SaveFieldError, "message">[]; required?: boolean; wide?: boolean; inAction?: boolean; children: ReactNode }) {
  return (
    <div className={`${inAction ? "action-field" : "field"}${wide ? " field-wide" : ""}${changed && !inAction ? " changed" : ""}`}>
      <span className={inAction ? "action-key" : "field-key"}>
        {word}
        {required && <RequiredMark when />}
        <Help tip={tip} about={word} />
        {changed && <span className="visually-hidden"> changed</span>}
      </span>
      <div className="field-value">
        {children}
        {errors.map((error, at) => (
          <FieldError key={at}>{error.message}</FieldError>
        ))}
      </div>
    </div>
  );
}
