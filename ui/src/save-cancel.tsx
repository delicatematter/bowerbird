// The one Save on every page, always with Cancel beside it (#1822).
// Once a save works it says so through the Notice (#1881): `onSave` must answer what it saved, or false.
import type { ReactNode } from "react";
import { sayDone, type Saved, type Submit } from "./notice";

/** Without `onSave`, Save submits the form it sits in, whose submit says the Notice (`form.tsx`). */
export function SaveCancel(props: {
  /** What Save reads. */
  submit?: Submit;
  disabled?: boolean;
  /** Nothing to save or cancel: both drawn disabled. */
  idle?: boolean;
  onSave?: () => Promise<Saved>;
  onCancel: () => void;
  className?: string;
  children?: ReactNode;
}) {
  const { onSave } = props;
  const submit = props.submit ?? "Save";
  return (
    <div className={`save-cancel${props.className ? ` ${props.className}` : ""}`}>
      <button type={onSave ? "button" : "submit"} className="primary" disabled={props.disabled || props.idle} onClick={onSave && (() => void sayDone(submit, onSave()))}>
        {submit}
      </button>
      <button type="button" disabled={props.idle} onClick={props.onCancel}>
        Cancel
      </button>
      {props.children}
    </div>
  );
}
