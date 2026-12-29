import { useState } from "react";
import { call } from "./api";
import { toOperationError } from "./common";
import { HINTS } from "./hints";
import type { Title } from "./types";
import { cleanupName, keepHint, shownError } from "./words";

/** Keep on a mark for cleanup: it acts at once, and `refused` says why it did not. */
export function useKeep(title: Pick<Title, "id" | "name" | "kind">, season: number | null) {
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
  return { refused, button: { label: `Keep ${cleanupName(title.name, season)}`, title: HINTS[keepHint(title, season)], ask } };
}
