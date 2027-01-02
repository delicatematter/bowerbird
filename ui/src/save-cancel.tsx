// The one Save on every page, always with Cancel beside it.
import { useEffect, useRef, useState, type ReactNode } from "react";
import { AskedMark, type Asked } from "./button";
import { cancelOff } from "./cancel-off";
import { useHeld } from "./form-hold";
import { capitalText, type FreeText, joinedText } from "./free-text";
import { Help } from "./help";
import type { Off } from "./want-actions";
import { ADDED_LABEL, ADDING_LABEL, CHECKING_LABEL, DOING_LABEL, DONE_LABEL, NOT_ADDED_LABEL, NOT_DONE_LABEL } from "./words";

/** How long the check of a save that worked stands. */
const CHECK_MS = 2000;

type Adds = `Add ${string}`;

/** What a Save button reads. One that adds names its thing (design language rule 10). */
export type Submit = keyof typeof DONE_LABEL | Adds;

export const isAdd = (submit: Submit): submit is Adds => submit.startsWith("Add ");

/**
 * Asked before a save: false stops there with nothing sent, "refused" with the cross of a refused save. The button reads
 * Checking… until `shown`: what it asks is on the page.
 */
export type Before = (shown: () => void) => Promise<boolean | "refused">;

export type Saving = {
  /** Unset at rest; a refusal's cross stays until the next save. */
  now?: "checking" | "running" | Asked;
  /** `before` is asked first. */
  run: (work: () => Promise<boolean>, before?: Before) => Promise<void>;
};

/** One save's state, for every button that sends it. `clear` takes a finished one's mark away. */
export function useSaving(): Saving & { clear: () => void } {
  const [now, setNow] = useState<Saving["now"]>();
  const timer = useRef<ReturnType<typeof setTimeout>>(undefined);
  useEffect(() => () => clearTimeout(timer.current), []);
  const asking = useRef(false);
  const run: Saving["run"] = async (work, before) => {
    if (asking.current) return;
    if (before) {
      asking.current = true;
      clearTimeout(timer.current);
      setNow("checking");
      const go = await before(() => setNow(undefined)).finally(() => (asking.current = false));
      setNow(go === "refused" ? { ok: false } : undefined);
      if (go !== true) return;
    }
    clearTimeout(timer.current);
    setNow("running");
    const saved = await work().catch(() => false);
    setNow({ ok: saved });
    if (!saved) return;
    timer.current = setTimeout(() => setNow(undefined), CHECK_MS);
  };
  return { now, run, clear: () => setNow((last) => (typeof last === "object" ? undefined : last)) };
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
  /** It cannot save the change made: its tooltip says why. */
  off?: Off;
  before?: Before;
  /** What refused the save, where no box says it. */
  why?: FreeText;
  onSave?: () => Promise<boolean>;
}) {
  const { submit = "Save", saving, onSave } = props;
  const { now } = saving;
  const held = useHeld();
  const doing = now === "checking" || now === "running" ? now : undefined;
  const words = (
    <>
      <span className={doing ? "off" : undefined}>{submit}</span>
      <span className={doing === "running" ? undefined : "off"}>{isAdd(submit) ? ADDING_LABEL : DOING_LABEL[submit]}</span>
      {props.before && <span className={`checking${doing === "checking" ? "" : " off"}`}>{CHECKING_LABEL}</span>}
    </>
  );
  return (
    <span className="save-asked">
      {now && typeof now === "object" && (now.ok || !props.idle) && <AskedMark asked={now.ok ? now : { ok: false, reason: joinedText([isAdd(submit) ? NOT_ADDED_LABEL : NOT_DONE_LABEL[submit], ...(props.why ? [capitalText(props.why)] : [])], ". ") }} done={isAdd(submit) ? ADDED_LABEL : DONE_LABEL[submit]} />}
      {props.off && !props.idle && !doing ? (
        <Help {...props.off} about="" head={<span className="saving-button">{words}</span>} off />
      ) : (
        <button
          type={onSave ? "button" : "submit"}
          className="primary saving-button"
          disabled={props.disabled || held || props.idle || !!doing}
          aria-busy={!!doing || undefined}
          onClick={onSave && (() => void saving.run(onSave, props.before))}
        >
          {words}
        </button>
      )}
    </span>
  );
}

/** `saving` where more than one bar sends the same save, or the form holds it; else its own. */
export function SaveCancel(props: {
  /** What Save reads. */
  submit?: Submit;
  saving?: Saving;
  disabled?: boolean;
  /** Nothing changed: both drawn disabled. Left out in a dialog, whose Cancel is the way out. */
  idle?: boolean;
  off?: Off;
  before?: Before;
  /** What refused the save, where no box says it. */
  why?: FreeText;
  onSave?: () => Promise<boolean>;
  onCancel: () => void;
  className?: string;
  children?: ReactNode;
}) {
  const own = useSaving();
  const saving = props.saving ?? own;
  return (
    <div className={`save-cancel${props.className ? ` ${props.className}` : ""}`}>
      <SaveButton submit={props.submit} saving={saving} disabled={props.disabled} idle={props.idle} off={props.off} before={props.before} why={props.why} onSave={props.onSave} />
      <button type="button" disabled={cancelOff(!!props.idle, typeof saving.now === "string" ? saving.now : "rest")} onClick={props.onCancel}>
        Cancel
      </button>
      {props.children}
    </div>
  );
}
