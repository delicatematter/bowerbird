// A stored connection's state, tested when its list opens, after a save, and by its Test button: Compare
// connections and Jellyfin servers (ui.md, "Compare connections are rows, tested when the page opens").
import { useEffect, useRef, useState } from "react";
import { call, type OperationError } from "./api";
import { toOperationError } from "./common";
import type { Reached } from "./types";
import { ASKING_LABEL, CLIENT_STATE_WORDS, REACHED_WORDS, TEST_FAILED, pillClass } from "./words";

/** Null: no key is set. */
export const reachedWord = (reached: Reached | null) => (reached === null ? CLIENT_STATE_WORDS.off : REACHED_WORDS[reached]);

/** `operation`'s answer, asked once on mount and again by `test`. */
export function useReachTest<T>(operation: string) {
  const [answer, setAnswer] = useState<T>();
  const [testing, setTesting] = useState(false);
  const [failed, setFailed] = useState<OperationError>();
  // Only the newest test's answer shows: one started before a save would show the old state.
  const latest = useRef(0);
  /** Undefined when the call failed. */
  const test = (): Promise<T | undefined> => {
    const run = ++latest.current;
    setTesting(true);
    setFailed(undefined);
    return call<T>(operation)
      .then(
        (answered) => {
          if (run === latest.current) setAnswer(answered);
          return answered;
        },
        (error: unknown) => {
          if (run === latest.current) setFailed(toOperationError(error));
          return undefined;
        },
      )
      .finally(() => run === latest.current && setTesting(false));
  };
  // A state shows without a click: the test only reads.
  useEffect(() => void test(), []);
  return { answer, testing, failed, test };
}

/** The row's state word. The last answer stays while a Test asks again; its button reads Testing. */
export function ReachedState(props: { reached?: Reached | null; testing: boolean }) {
  const { reached } = props;
  if (reached === undefined) return props.testing ? <span className="pill pill-off">{ASKING_LABEL.Test}</span> : null;
  return <span className={pillClass(reached === null ? "off" : reached === "ready" ? undefined : "trouble")}>{reachedWord(reached)}</span>;
}

/** A row's Test: the whole list is asked again, and the Notice says this row's word. */
export const askRow =
  <T,>(test: () => Promise<T | undefined>, of: (answer: T) => Reached | null | undefined) =>
  () =>
    test().then((answer) => {
      if (answer === undefined) return TEST_FAILED;
      const reached = of(answer);
      return reached === undefined ? TEST_FAILED : reachedWord(reached);
    });
