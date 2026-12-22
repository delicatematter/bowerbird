// The one Save on every page, always with Cancel beside it (#1822).
// Once a save works it says so through the Notice (#1881): `onSave` must answer what it saved, or false.
import { useEffect, useRef, useState, type ReactNode } from "react";
import { AskedMark, type Asked } from "./button";
import { useHeld } from "./form-hold";
import { sayDone, type Saved, type Submit } from "./notice";
import { DOING_LABEL, DONE_LABEL } from "./words";

/** How long the check of a save that worked stands. */
const CHECK_MS = 2000;

/** What a save answers: what it saved, or that it was refused, with why where no field on the page says it. */
export type Outcome = Saved | { refused: ReactNode };

export type Saving = {
  /** Unset at rest; a refusal's cross stays until the next save. */
  now?: "running" | Asked;
  /** `before` is asked first, the button still at rest: false stops there, with nothing sent. */
  run: (work: () => Promise<Outcome>, before?: () => Promise<boolean>) => Promise<void>;
};

/** One save's state, for every button that sends it. The Notice says it worked, unless `quiet`. */
export function useSaving(submit: Submit = "Save", quiet = false): Saving {
  const [now, setNow] = useState<Saving["now"]>();
  const timer = useRef<ReturnType<typeof setTimeout>>(undefined);
  useEffect(() => () => clearTimeout(timer.current), []);
  const asking = useRef(false);
  const run: Saving["run"] = async (work, before) => {
    if (asking.current) return;
    if (before) {
      asking.current = true;
      const go = await before().finally(() => (asking.current = false));
      if (!go) return;
    }
    clearTimeout(timer.current);
    setNow("running");
    const outcome = await work().catch(() => false as const);
    if (!outcome || "refused" in outcome) {
      setNow({ ok: false, reason: outcome ? outcome.refused : undefined });
      return;
    }
    if (!quiet) void sayDone(submit, Promise.resolve(outcome));
    setNow({ ok: true });
    timer.current = setTimeout(() => setNow(undefined), CHECK_MS);
  };
  return { now, run };
}

/**
 * A Save or Apply, off while a field of its form is refused: `Saving…` while its request runs, then a check beside it, or a cross once refused. The button keeps
 * the width of its longer label, and the mark takes the free end of its row, so no button moves (rule 34). Without `onSave` it submits the form it sits in.
 */
export function SaveButton(props: {
  submit?: Submit;
  saving: Saving;
  disabled?: boolean;
  /** Nothing to save. */
  idle?: boolean;
  before?: () => Promise<boolean>;
  onSave?: () => Promise<Outcome>;
}) {
  const { submit = "Save", saving, onSave } = props;
  const { now } = saving;
  const held = useHeld();
  const running = now === "running";
  return (
    <span className="save-asked">
      {now && now !== "running" && (now.ok || !props.idle) && <AskedMark asked={now} done={DONE_LABEL[submit]} />}
      <button
        type={onSave ? "button" : "submit"}
        className="primary saving-button"
        disabled={props.disabled || held || props.idle || running}
        aria-busy={running || undefined}
        onClick={onSave && (() => void saving.run(onSave, props.before))}
      >
        <span className={running ? "off" : undefined}>{submit}</span>
        <span className={running ? undefined : "off"}>{DOING_LABEL[submit]}</span>
      </button>
    </span>
  );
}

/** `saving` where more than one bar sends the same save, or the form holds it; else its own. */
export function SaveCancel(props: {
  /** What Save reads. */
  submit?: Submit;
  saving?: Saving;
  disabled?: boolean;
  /** Nothing to save or cancel: both drawn disabled. */
  idle?: boolean;
  before?: () => Promise<boolean>;
  onSave?: () => Promise<Outcome>;
  onCancel: () => void;
  className?: string;
  children?: ReactNode;
}) {
  const own = useSaving(props.submit);
  const saving = props.saving ?? own;
  return (
    <div className={`save-cancel${props.className ? ` ${props.className}` : ""}`}>
      <SaveButton submit={props.submit} saving={saving} disabled={props.disabled} idle={props.idle} before={props.before} onSave={props.onSave} />
      <button type="button" disabled={props.idle || saving.now === "running"} onClick={props.onCancel}>
        Cancel
      </button>
      {props.children}
    </div>
  );
}
