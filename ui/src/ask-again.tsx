// A canceled Want's way back, in the search results.
import { call } from "./api";
import { ButtonPrimary } from "./button";
import { ErrorBox, useAction } from "./common";
import type { Scope, TitleMetadata, Want } from "./types";

/** Asks for the Scope the Want had before its cancel, as the server serves it. Reversible, so no confirm. */
export function AskAgain(props: { title: Pick<TitleMetadata, "kind" | "name" | "year" | "ids">; scope: Scope; onAsked?: () => void }) {
  const { title, scope, onAsked } = props;
  const { kind, name, year, ids } = title;
  const { pending: busy, error, run } = useAction();
  return (
    <>
      <ButtonPrimary
        disabled={busy}
        onClick={() => run(() => call<Want>("title_create", { kind, name, year, ids, scope }), onAsked)}
      >
        Ask again
      </ButtonPrimary>
      {error && <ErrorBox error={error} />}
    </>
  );
}
