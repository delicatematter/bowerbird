// The one dialog and the one form page: a list's Add and Edit open one of them, never a form on the list.
import { useRef, useState, type KeyboardEvent, type ReactNode } from "react";
import type { FreeText } from "./free-text";
import { useKeyColumn } from "./key-column";
import { ConfirmDialog } from "./confirm";
import { ErrorBox, Loading } from "./common";
import { PageHead } from "./page-head";
import { FormHold, useFormHold } from "./form-hold";
import { stopAt, useDraft } from "./fields";
import { enterStays, Modal } from "./modal";
import { Link, navigate } from "./router";
import type { Off } from "./want-actions";
import { isAdd, SaveCancel, useSaving, type Before, type Saving, type Submit } from "./save-cancel";

type FormProps = {
  /** What Save reads. */
  submit: Submit;
  /** False keeps Save disabled: what a refused field does by itself (`FormHold`) needs no word here. */
  ready?: boolean;
  /** It cannot save yet: its tooltip says why (rule 30). */
  off?: Off;
  busy?: boolean;
  /** Beside Save and Cancel: what refused the whole save. */
  actions?: ReactNode;
  /** What refused the whole save, beside Save itself. */
  why?: FreeText;
  /** Asked before a save. */
  before?: Before;
  /** Whether it saved. */
  onSubmit: () => Promise<boolean>;
  children: ReactNode;
};

/** Escape cancels; Enter submits nothing. */
const formKeys = (cancel: () => void) => (event: KeyboardEvent<HTMLFormElement>) => {
  if (event.key === "Escape" && !event.defaultPrevented) {
    event.preventDefault();
    event.stopPropagation();
    cancel();
    return;
  }
  enterStays(event);
};

/** A field typed in after a save that worked is judged anew. */
const send = (submit: FormProps["onSubmit"], hold: ReturnType<typeof useFormHold>) => async () => {
  const saved = await submit();
  if (saved) hold.attempt(false);
  return saved;
};

function Buttons(props: FormProps & { saving: Saving; changed?: boolean; onCancel: () => void; className?: string }) {
  return (
    <SaveCancel className={props.className ?? "actions form-actions"} submit={props.submit} saving={props.saving} disabled={props.busy || props.ready === false} idle={props.changed === false} off={props.off} before={props.before} why={props.why} onCancel={props.onCancel}>
      {props.actions}
    </SaveCancel>
  );
}

/**
 * Over the page, in a `Modal`: Cancel, Escape, Back and a click beside it close it, asking first when `dirty`; none does
 * while it saves.
 * `head` replaces the plain heading. While `loading` it shows only a Loading line, so it opens once, whole.
 */
export function Dialog(
  props: FormProps & { label: string; head?: ReactNode; className?: string; dirty?: boolean; loading?: boolean; onClose: () => void },
) {
  const saving = useSaving();
  const hold = useFormHold();
  const [asking, setAsking] = useState(false);
  const close = () => {
    // As its Cancel is off: closed now, a save on its way would show neither its end nor its refusal.
    if (props.busy || typeof saving.now === "string") return;
    if (props.dirty) setAsking(true);
    else props.onClose();
  };
  return (
    <Modal
      label={props.label}
      className={props.loading ? "dialog-waiting" : props.className}
      busy={props.loading}
      onClose={close}
      onSubmit={(event) => {
        event.preventDefault();
        hold.attempt(true);
        if (hold.held) setTimeout(stopAt); // Once React has drawn the refusals.
        else if (!props.busy && saving.now !== "running" && props.ready !== false) void saving.run(send(props.onSubmit, hold), props.before);
      }}
    >
      {props.loading ? (
        <Loading />
      ) : (
        <FormHold hold={hold}>
          {props.head ?? (
            <div className="dialog-head">
              <h2>{props.label}</h2>
            </div>
          )}
          <DialogScroll>{props.children}</DialogScroll>
          {/* The dialog's own className is not the buttons'. */}
          <Buttons {...props} saving={saving} className={undefined} onCancel={close} />
          {asking && <ConfirmDialog title="Close without saving?" action="Close" onConfirm={props.onClose} onClose={() => setAsking(false)} />}
        </FormHold>
      )}
    </Modal>
  );
}

/** A dialog's fields, their key column as wide as its widest key, as a Settings page's is. */
function DialogScroll({ children }: { children: ReactNode }) {
  const scroll = useRef<HTMLDivElement>(null);
  useKeyColumn(scroll);
  return (
    <div className="dialog-scroll" ref={scroll}>
      {children}
    </div>
  );
}

type PageParts = { title: ReactNode; summary?: ReactNode; /** Its button that can leave a mark calls `clearSave` when pressed: that mark would push the save's aside (rule 34). */ side?: (clearSave: () => void) => ReactNode; back: { to: string; label: string }; top?: boolean; /** False: only the head's Save and Cancel, so a page draws one set. */ bottom?: boolean; /** Puts a Connect before the bottom's `buttons`; it calls `clearSave` as `side` does. */ connect?: (clearSave: () => void, buttons: ReactNode) => ReactNode; /** Its Delete, last in the head. */ remove?: ReactNode };

/**
 * A thing with sections, on its own address: back to its list above the heading; Escape goes back there, and so does
 * the Cancel of a new one. `reset`: Cancel puts back a saved one's fields.
 * Until `changed`, Save and Cancel are off.
 * `top` puts Save and Cancel at the head's right end too.
 */
export function FormPage(props: FormProps & PageParts & { changed: boolean; reset?: () => void }) {
  const leave = () => navigate(props.back.to);
  const saving = useSaving();
  const hold = useFormHold();
  const { reset } = props;
  const cancel = reset
    ? () => {
        reset();
        hold.attempt(false);
      }
    : leave;
  return (
    <form
      className="form-page"
      noValidate
      onKeyDown={formKeys(leave)}
      onSubmit={(event) => {
        event.preventDefault();
        hold.attempt(true);
        if (hold.held) setTimeout(stopAt); // Once React has drawn the refusals.
        else if (!props.busy && saving.now !== "running" && props.ready !== false) void saving.run(send(props.onSubmit, hold), props.before);
      }}
    >
      <FormHold hold={hold}>
        <p className="form-page-back">
          <Link to={props.back.to}>← {props.back.label}</Link>
        </p>
        <PageHead
          title={props.title}
          summary={props.summary}
          actions={
            (props.side || props.top || props.remove) && (
              <>
                {props.side?.(saving.clear)}
                {props.top && <Buttons {...props} saving={saving} actions={undefined} className="page-head-save" onCancel={cancel} />}
                {props.remove}
              </>
            )
          }
        />
        {props.children}
        {props.connect ? (
          <div className="actions form-actions">
            {props.connect(saving.clear, <Buttons {...props} saving={saving} actions={undefined} className="" onCancel={cancel} />)}
            {props.actions}
          </div>
        ) : (
          props.bottom !== false && <Buttons {...props} saving={saving} onCancel={cancel} />
        )}
      </FormHold>
    </form>
  );
}

/** What refused a Draft's save as a whole. A refused field says so under its input, so no count repeats it. */
export function Refusals() {
  const draft = useDraft();
  return draft.failed ? <ErrorBox error={draft.failed} /> : null;
}

type DraftForm = Omit<FormProps, "busy" | "actions" | "onSubmit">;

/** A Dialog over a form `DraftProvider`: Save sends its Draft. */
export function DraftDialog(props: DraftForm & { label: string; head?: ReactNode; dirty?: boolean; loading?: boolean; onClose: () => void }) {
  const draft = useDraft();
  return (
    <Dialog
      {...props}
      dirty={props.dirty ?? draft.changes > 0}
      ready={props.ready !== false && draft.changes > 0}
      busy={draft.saving}
      actions={<Refusals />}
      onSubmit={() => draft.save()}
    />
  );
}

/** A FormPage over a form `DraftProvider`; leaving it unsaved asks through the Draft's guard. */
export function DraftPage(props: DraftForm & PageParts) {
  const draft = useDraft();
  return (
    <FormPage
      {...props}
      changed={draft.changes > 0}
      reset={isAdd(props.submit) ? undefined : draft.cancel}
      busy={draft.saving}
      actions={<Refusals />}
      why={props.bottom === false ? draft.failed?.message : undefined}
      onSubmit={() => draft.save()}
    />
  );
}
