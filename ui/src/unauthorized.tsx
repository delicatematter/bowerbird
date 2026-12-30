// The one dialog for a call refused for a missing scope, over whatever page sent it.
import { useEffect, useState } from "react";
import { SCOPE_REFUSED } from "./api";
import { whyWords } from "./common";
import { ConfirmDialog } from "./confirm";
import type { OperationError } from "./types";
import { UNAUTHORIZED } from "./words";

/** One at a time: a page's other refused reads say nothing more. */
export function Unauthorized() {
  const [error, setError] = useState<OperationError>();
  useEffect(() => {
    const show = (event: Event) => setError((shown) => shown ?? (event as CustomEvent<OperationError>).detail);
    window.addEventListener(SCOPE_REFUSED, show);
    return () => window.removeEventListener(SCOPE_REFUSED, show);
  }, []);
  const close = () => setError(undefined);
  return error && <ConfirmDialog title={UNAUTHORIZED} text={whyWords(error.message)} cancel="Close" onConfirm={close} onClose={close} />;
}
