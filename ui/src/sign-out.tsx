import { useState } from "react";
import { signOut } from "./auth";
import { forgetLoaded, toOperationError, whyWords } from "./common";
import type { FreeText } from "./free-text";
import { navigate } from "./router";

/** In the header; on a phone in Shadow, where that has no room, on the account's page (style.css). */
export function SignOut({ onDone }: { onDone: () => void }) {
  const [failed, setFailed] = useState<FreeText>();
  const run = () =>
    signOut().then(
      () => {
        forgetLoaded();
        navigate("/");
        onDone();
      },
      (e: unknown) => setFailed(toOperationError(e).message),
    );
  return (
    <>
      <button type="button" onClick={run}>
        Sign out
      </button>
      {failed && (
        <span className="tone-error type-small" role="alert">
          {whyWords(failed)}
        </span>
      )}
    </>
  );
}
