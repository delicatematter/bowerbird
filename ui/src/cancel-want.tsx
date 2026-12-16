// The one confirm before a Want's cancel, on the Want page and a show's season switch (#1905). A cancel that
// worked says Canceled through the Notice (#1881), since both pages may leave or redraw what was canceled.
import { Confirm } from "./confirm";
import { say, titleNamed } from "./notice";
import type { DownloadProgress, Title } from "./types";
import { WANT_STATE_LABEL, cancelWantQuestion } from "./words";

export function CancelWantConfirm(props: {
  title: Title;
  downloads: DownloadProgress[];
  busy: boolean;
  onBack: () => void;
  /** True once the Want is canceled. */
  onCancel: () => Promise<boolean>;
}) {
  const { title, downloads, busy, onBack, onCancel } = props;
  const cancel = () =>
    void onCancel().then((worked) => {
      if (worked) say({ word: WANT_STATE_LABEL.canceled, ...titleNamed(title) });
    });
  return (
    <Confirm as="span" back="Keep want" busy={busy} onBack={onBack}>
      {cancelWantQuestion(downloads)}{" "}
      <button type="button" className="danger" disabled={busy} onClick={cancel}>
        Cancel want
      </button>
    </Confirm>
  );
}
