// A canceled Want's way back, in the search results (#1863).
import { call } from "./api";
import { ButtonPrimary } from "./button";
import { ErrorBox, useAction } from "./common";
import type { Scope, Want, WantRescopeOutput } from "./types";

/** Asks for the Scope the Want had before its cancel, as the server serves it. Reversible, so no confirm. */
export function AskAgain(props: { want: Pick<Want, "id">; scope: Scope; onAsked?: () => void }) {
  const { want, scope, onAsked } = props;
  const { pending: busy, error, run } = useAction();
  return (
    <>
      <ButtonPrimary
        disabled={busy}
        onClick={() => run(() => call<WantRescopeOutput>("want_rescope", { want_id: want.id, scope }), onAsked)}
      >
        Ask again
      </ButtonPrimary>
      {error && <ErrorBox error={error} />}
    </>
  );
}
