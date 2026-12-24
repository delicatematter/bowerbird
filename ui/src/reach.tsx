// A stored connection's state, tested when its list opens, after a save, and by its Test button: Compare
// connections and Jellyfin servers (ui-settings.md, "Compare connections are rows, tested when the page opens").
import { useEffect, useRef, useState } from "react";
import { call, type OperationError } from "./api";
import type { Asked } from "./button";
import { toOperationError } from "./common";
import { tipText } from "./help";
import type { Reached } from "./types";
import { shownError } from "./words";

/** `operation`'s answer, asked once on mount and again by `test`. */
export function useReachTest<T>(operation: string) {
  const [answer, setAnswer] = useState<T>();
  const [testing, setTesting] = useState(false);
  const [failed, setFailed] = useState<OperationError>();
  // Only the newest test's answer shows: one started before a save would show the old state.
  const latest = useRef(0);
  const test = (): Promise<{ answer?: T; failed?: OperationError }> => {
    const run = ++latest.current;
    setTesting(true);
    setFailed(undefined);
    return call<T>(operation)
      .then(
        (answered) => {
          if (run === latest.current) setAnswer(answered);
          return { answer: answered };
        },
        (error: unknown) => {
          const refused = toOperationError(error);
          if (run === latest.current) setFailed(refused);
          return { failed: refused };
        },
      )
      .finally(() => run === latest.current && setTesting(false));
  };
  // A state shows without a click: the test only reads.
  useEffect(() => void test(), []);
  return { answer, testing, failed, test };
}

/** A row's state, drawn at its Test. `reached` is null with no key set, and undefined before the first answer. */
export function reachedAsked(reached: Reached | null | undefined, failed?: OperationError, testing = false): Asked | "asking" | undefined {
  if (failed) return { ok: false, reason: shownError(failed.message) };
  if (reached === undefined) return testing ? "asking" : undefined;
  return reached === "ready" ? { ok: true } : { ok: false, reason: tipText(`reached.${reached ?? "off"}`) };
}

/** A row's Test: the whole list is asked again, and the mark says this row's answer. An Invalid one has none. */
export const askRow =
  <T,>(test: () => Promise<{ answer?: T; failed?: OperationError }>, of: (answer: T) => Reached | null | undefined) =>
  () =>
    test().then(({ answer, failed }): Asked => {
      const asked = reachedAsked(answer && of(answer), failed);
      return typeof asked === "object" ? asked : { ok: false };
    });
