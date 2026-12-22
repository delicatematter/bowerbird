// Settings > Trackers, beside Adapters: the text that tells an agent how to add or change an Adapter.
import { useEffect, useRef, useState } from "react";
import { call } from "./api";
import { ButtonSecondary } from "./button";
import { ErrorBox, Loading, useCopy, useLoad } from "./common";
import { Modal } from "./modal";
import type { AdapterContractOutput } from "./types";
import { AGENT_INSTRUCTIONS, COPY_INSTRUCTIONS } from "./words";

export function AgentInstructions() {
  const [open, setOpen] = useState(false);
  return (
    <>
      <ButtonSecondary onClick={() => setOpen(true)}>{AGENT_INSTRUCTIONS}</ButtonSecondary>
      {open && <InstructionsDialog onClose={() => setOpen(false)} />}
    </>
  );
}

function InstructionsDialog({ onClose }: { onClose: () => void }) {
  const read = useLoad("adapter_contract:text", () => call<AdapterContractOutput>("adapter_contract", { text: true }), false);
  const text = read.status === "ready" ? (read.value.text ?? "") : undefined;
  const area = useRef<HTMLTextAreaElement>(null);
  // Selected as it opens, so the keyboard copies it where the browser refuses the clipboard.
  useEffect(() => {
    area.current?.focus({ preventScroll: true });
    area.current?.select();
  }, [text !== undefined]);
  const [copied, copy] = useCopy();
  return (
    <Modal label={AGENT_INSTRUCTIONS} className="instructions-dialog" busy={text === undefined && read.status !== "failed"} onClose={onClose}>
      <div className="dialog-head">
        <h2>{AGENT_INSTRUCTIONS}</h2>
      </div>
      <p>{COPY_INSTRUCTIONS}</p>
      {read.status === "failed" ? (
        <ErrorBox error={read.error} />
      ) : text === undefined ? (
        <Loading />
      ) : (
        <textarea ref={area} aria-label={AGENT_INSTRUCTIONS} readOnly spellCheck={false} value={text} />
      )}
      <div className="actions">
        <button type="button" className="primary saving-button" disabled={text === undefined} onClick={() => copy(() => text ?? "")}>
          {/* Both words hold the width, so Close never moves (rule 34). */}
          <span className={copied && "off"}>Copy</span>
          <span className={copied ? undefined : "off"} role="status">
            {copied ?? "Copied"}
          </span>
        </button>
        <button type="button" onClick={onClose}>
          Close
        </button>
      </div>
    </Modal>
  );
}
