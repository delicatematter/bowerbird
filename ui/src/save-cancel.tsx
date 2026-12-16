// The one Save on every page, always with Cancel beside it (#1822); `save-cancel.test.ts` fails on a Save drawn elsewhere.
import type { ReactNode } from "react";

/** Without `onSave`, Save submits the form it sits in. */
export function SaveCancel(props: {
  /** What Save reads: "Save", "Add". */
  submit?: string;
  disabled?: boolean;
  onSave?: () => void;
  onCancel: () => void;
  className?: string;
  children?: ReactNode;
}) {
  return (
    <div className={`save-cancel${props.className ? ` ${props.className}` : ""}`}>
      <button type={props.onSave ? "button" : "submit"} className="primary" disabled={props.disabled} onClick={props.onSave}>
        {props.submit ?? "Save"}
      </button>
      <button type="button" onClick={props.onCancel}>
        Cancel
      </button>
      {props.children}
    </div>
  );
}
