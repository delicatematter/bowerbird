import { useState } from "react";
import { signOut } from "./auth";
import { forgetLoaded, toOperationError } from "./common";
import { Help } from "./help";
import { navigate } from "./router";

/** In the header; on a phone in Shadow, where that has no room, on the account's page (style.css). */
export function SignOut({ onDone }: { onDone: () => void }) {
  const [failed, setFailed] = useState<string>();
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
        <>
          <span className="trouble">Failed</span>
          <Help text={failed} about="Sign out" />
        </>
      )}
    </>
  );
}
