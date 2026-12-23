// A stored connection's state, tested when its list opens, after a save, and by its Test button: Compare
// connections and Jellyfin servers (ui-settings.md, "Compare connections are rows, tested when the page opens").
import { useEffect, useRef, useState } from "react";
import { call, type OperationError } from "./api";
import type { Asked } from "./button";
import { toOperationError } from "./common";
import { tipText } from "./help";
import type { Reached } from "./types";
import { ASKING_LABEL, CLIENT_STATE_WORDS, REACHED_WORDS, TEST_FAILED, pillClass, shownError } from "./words";

/** Null: no key is set. */
export const reachedWord = (reached: Reached | null) => (reached === null ? CLIENT_STATE_WORDS.off : REACHED_WORDS[reached]);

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

/** The row's state word. The last answer stays while a Test asks again. `failed`: the test itself was refused. */
export function ReachedState(props: { reached?: Reached | null; testing: boolean; failed?: OperationError }) {
  const { reached } = props;
  if (props.failed) return <span className={pillClass("trouble")}>{TEST_FAILED}</span>;
  if (reached === undefined) return props.testing ? <span className="pill pill-off">{ASKING_LABEL.Test}</span> : null;
  return <span className={pillClass(reached === null ? "off" : reached === "ready" ? undefined : "trouble")}>{reachedWord(reached)}</span>;
}

/** What the mark beside a row's Test shows; undefined before the first answer. */
export function reachedAsked(reached: Reached | null | undefined, failed?: OperationError): Asked | undefined {
  if (failed) return { ok: false, reason: shownError(failed.message) };
  if (reached === undefined) return undefined;
  return reached === "ready" ? { ok: true } : { ok: false, reason: tipText(`reached.${reached ?? "off"}`) };
}

/** A row's Test: the whole list is asked again, and the mark says this row's answer. An Invalid one has none. */
export const askRow =
  <T,>(test: () => Promise<{ answer?: T; failed?: OperationError }>, of: (answer: T) => Reached | null | undefined) =>
  () =>
    test().then(({ answer, failed }) => reachedAsked(answer && of(answer), failed) ?? { ok: false });
