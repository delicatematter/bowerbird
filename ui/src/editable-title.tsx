// A title that opens into a field where it stands.
import { useEffect, useRef, useState } from "react";
import { toOperationError } from "./common";
import { AskedMark } from "./button";
import { FieldError } from "./fields";
import { FormHold } from "./form-hold";
import { SaveButton, useSaving } from "./save-cancel";
import { DONE_LABEL } from "./words";

/** Enter saves as Save does; Escape, or leaving it unchanged, puts the title back. */
export function EditableTitle(props: {
  title: string;
  /** What the field is, for a screen reader: `Profile name`. */
  label: string;
  /** What is typed, made valid as it is typed. */
  clean?: (typed: string) => string;
  /** Why a title cannot be saved. */
  refusal?: (title: string) => string | undefined;
  /** Answers why it was refused. Absent: a plain title. */
  onSave?: (title: string) => Promise<string | undefined>;
}) {
  const { title, label, clean, refusal, onSave } = props;
  const [typed, setTyped] = useState<string>();
  const [saved, setSaved] = useState<string>();
  const [refused, setRefused] = useState<string>();
  const saving = useSaving("Save", true);
  const busy = saving.now === "running";
  const opener = useRef<HTMLButtonElement>(null);
  const returning = useRef(false);
  // The saved title stands until the page has read it back.
  useEffect(() => setSaved(undefined), [title]);
  useEffect(() => {
    if (typed === undefined && returning.current) opener.current?.focus();
    returning.current = false;
  }, [typed]);
  const shown = saved ?? title;

  if (!onSave) return <h3 className="editable-title">{shown}</h3>;
  if (typed === undefined)
    return (
      <h3 className="editable-title">
        <button ref={opener} type="button" title="Rename" onClick={() => setTyped(shown)}>
          {shown}
        </button>
        {saving.now && saving.now !== "running" && saving.now.ok && <AskedMark asked={saving.now} done={DONE_LABEL.Save} />}
      </h3>
    );

  const changed = typed !== shown;
  const problem = (changed ? refusal?.(typed) : undefined) ?? refused;
  const close = (focus: boolean) => {
    returning.current = focus;
    setRefused(undefined);
    setTyped(undefined);
  };
  const save = async () => {
    if (!changed) return close(true);
    if (problem || busy) return;
    await saving.run(async () => {
      const answer = await onSave(typed).catch((error: unknown) => toOperationError(error).message);
      if (answer !== undefined) {
        setRefused(answer);
        return false;
      }
      setSaved(typed);
      close(true);
      return {};
    });
  };
  return (
    <form
      className="editable-title"
      onSubmit={(event) => {
        event.preventDefault();
        void save();
      }}
      onKeyDown={(event) => {
        if (event.key !== "Escape" || busy) return;
        event.preventDefault();
        event.stopPropagation();
        close(true);
      }}
      onBlur={(event) => {
        if (!changed && !event.currentTarget.contains(event.relatedTarget)) close(false);
      }}
    >
      {/* Its refusal is of the title alone, not of the page's draft. */}
      <FormHold>
        <input
          type="text"
          aria-label={label}
          aria-invalid={!!problem || undefined}
          autoFocus
          onFocus={(event) => event.target.select()}
          readOnly={busy}
          value={typed}
          onChange={(event) => {
            setTyped(clean ? clean(event.target.value) : event.target.value);
            setRefused(undefined);
          }}
        />
        <SaveButton saving={saving} idle={!changed} />
        {problem && <FieldError>{problem}</FieldError>}
      </FormHold>
    </form>
  );
}
