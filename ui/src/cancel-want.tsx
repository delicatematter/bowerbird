// The one confirm before a Want's cancel, on the Want page and a show's season switch (#1905).
import { Confirm } from "./confirm";
import type { DownloadProgress } from "./types";
import { cancelWantQuestion } from "./words";

export function CancelWantConfirm(props: { downloads: DownloadProgress[]; busy: boolean; onBack: () => void; onCancel: () => void }) {
  const { downloads, busy, onBack, onCancel } = props;
  return (
    <Confirm as="span" back="Keep want" busy={busy} onBack={onBack}>
      {cancelWantQuestion(downloads)}{" "}
      <button type="button" className="danger" disabled={busy} onClick={onCancel}>
        Cancel want
      </button>
    </Confirm>
  );
}
