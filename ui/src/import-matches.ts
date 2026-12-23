// The match the metadata source suggests for each row of the Import screen, asked a few at a time.
import { useEffect, useRef, useState } from "react";
import { call, type OperationError } from "./api";
import { toOperationError } from "./common";
import { asked, clues, hasId, matchOf, type Listed, type Match } from "./import-rows";
import type { TitleLookupOutput, TitleSearchOutput } from "./types";

const AT_ONCE = 4;
/** Answers are drawn together this often, so 2,000 rows are not drawn 2,000 times. */
const DRAWN_EVERY_MS = 250;

/** Kept while the app is open: another tab of the page asks nothing again. */
const answers = new Map<string, Match>();

async function suggest(row: Listed): Promise<Match> {
  const read = clues(row);
  if (!read) return { sure: "none" };
  const { kind, name, year, ids } = read;
  if (ids && hasId(ids)) {
    try {
      return { sure: "yes", title: (await call<TitleLookupOutput>("title_lookup", { kind, ids })).title };
    } catch (error) {
      if (toOperationError(error).kind !== "not_found") throw error;
    }
  }
  const match = matchOf(await call<TitleSearchOutput>("title_search", { kind, name, year }));
  // With no year, one film of that name is a guess, not the film.
  return kind === "film" && year === null && match.sure === "yes" ? { ...match, sure: "no" } : match;
}

/** `left`: rows still to be answered. A source that does not answer stops it, until `again`. */
export function useMatches(rows: Listed[]): { of: (row: Listed) => Match; left: number; error?: OperationError; again: () => void } {
  const [, draw] = useState(0);
  const [ended, setEnded] = useState(0);
  const [error, setError] = useState<OperationError>();
  const [tries, setTries] = useState(0);
  const latest = useRef(rows);
  latest.current = rows;
  const waiting = [...new Set(rows.map(asked))].filter((key) => key !== undefined && !answers.has(key)).length;

  useEffect(() => {
    if (waiting === 0) return;
    let stopped = false;
    const taken = new Set<string>();
    const next = () =>
      latest.current.find((row) => {
        const key = asked(row);
        return key !== undefined && !answers.has(key) && !taken.has(key);
      });
    const work = async () => {
      for (let row = next(); row && !stopped; row = next()) {
        const key = asked(row) as string;
        taken.add(key);
        try {
          answers.set(key, await suggest(row));
        } catch (failed) {
          if (stopped) return;
          stopped = true;
          setError(toOperationError(failed));
        }
      }
    };
    setError(undefined);
    const drawing = setInterval(() => draw((n) => n + 1), DRAWN_EVERY_MS);
    void Promise.all(Array.from({ length: AT_ONCE }, work)).then(() => {
      clearInterval(drawing);
      // Rows that came meanwhile are asked by the next round.
      if (!stopped) setEnded((n) => n + 1);
    });
    return () => {
      stopped = true;
      clearInterval(drawing);
    };
  }, [waiting === 0, tries, ended]);

  return {
    of: (row) => {
      const key = asked(row);
      return key === undefined ? { sure: "none" } : (answers.get(key) ?? {});
    },
    left: waiting,
    error,
    again: () => setTries(tries + 1),
  };
}
