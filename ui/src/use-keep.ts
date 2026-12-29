import { useState } from "react";
import { call } from "./api";
import { toOperationError } from "./common";
import { HINTS } from "./hints";
import { cleanupName, shownError } from "./words";

/** Keep on a mark for cleanup: it acts at once, and `refused` says why it did not. */
export function useKeep(title: { id: string; name: string }, season: number | null) {
  const [refused, setRefused] = useState<string>();
  const ask = async () => {
    try {
      await call("title_update", { title_id: title.id, ...(season === null ? { keep: true } : { seasons_kept: [season] }) });
      setRefused(undefined);
    } catch (error) {
      setRefused(shownError(toOperationError(error).message));
    }
    return undefined;
  };
  return { refused, button: { label: `Keep ${cleanupName(title.name, season)}`, title: HINTS["cleanup.keep"], ask } };
}
