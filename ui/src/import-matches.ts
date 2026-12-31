// The match the metadata source suggests for each row of the Import screen, asked a few at a time.
import { useEffect, useRef, useState } from "react";
import { call } from "./api";
import { toOperationError, type FailedRead } from "./common";
import { asked, clues, hasId, heldFiles, inLibrary, matchOf, rowId, type Listed, type Match } from "./import-rows";
import type { TitleReadOutput, MetadataLookupOutput, MetadataSearchOutput } from "./types";

const AT_ONCE = 4;
/** Answers are drawn together this often, so 2,000 rows are not drawn 2,000 times. */
const DRAWN_EVERY_MS = 250;

/** By what a row reads as. Kept while the app is open: another tab of the page searches nothing again. */
const searches = new Map<string, Promise<Match>>();
/** By the row and what is on disk there: of two folders of one show, the Library may hold one. */
const answers = new Map<string, Match>();
/** Those whose held files are read again: the last answer stands until then. */
const stale = new Set<string>();
const keyOf = (row: Listed) => `${rowId(row)}\n${JSON.stringify(row.found ?? null)}`;

/** An import changed what the Library holds, so every row still listed is asked again. */
export function forgetMatches() {
  searches.clear();
  answers.clear();
  stale.clear();
}

const isAnswered = (key: string) => answers.has(key) && !stale.has(key);

/** The held files are read again each time the list opens. */
function forgetHeld() {
  for (const [key, match] of answers) if (match.titleId) stale.add(key);
}

/** `match` with the files the Library holds of it already. */
export async function withHeld(row: Listed, match: Match): Promise<Match> {
  if (!match.titleId) return match;
  return { ...match, held: heldFiles(row, match.episode, await call<TitleReadOutput>("title_read", { title_id: match.titleId, held_or_wanted: true })) };
}

async function suggest(row: Listed): Promise<Match> {
  const key = asked(row);
  if (key === undefined) return { sure: "none" };
  const search = searches.get(key) ?? found(row);
  searches.set(key, search);
  try {
    return await withHeld(row, await search);
  } catch (error) {
    if (searches.get(key) === search) searches.delete(key);
    throw error;
  }
}

async function found(row: Listed): Promise<Match> {
  const read = clues(row);
  if (!read) return { sure: "none" };
  const { kind, name, year, ids } = read;
  if (ids && hasId(ids)) {
    try {
      const { title, known } = await call<MetadataLookupOutput>("metadata_lookup", { kind, ids });
      return { sure: "yes", title, ...inLibrary(known) };
    } catch (error) {
      if (toOperationError(error).kind !== "not_found") throw error;
    }
  }
  const match = matchOf(await call<MetadataSearchOutput>("metadata_search", { kind, name, year }));
  // With no year, one film of that name is a guess, not the film.
  return kind === "film" && year === null && match.sure === "yes" ? { ...match, sure: "no" } : match;
}

/** `left`: rows still to be answered. A source that does not answer stops it, until its Retry. */
export function useMatches(rows: Listed[]): { of: (row: Listed) => Match; left: number; error?: FailedRead } {
  useState(forgetHeld);
  const [, draw] = useState(0);
  const [ended, setEnded] = useState(0);
  const [error, setError] = useState<FailedRead>();
  const [tries, setTries] = useState(0);
  const latest = useRef(rows);
  latest.current = rows;
  const waiting = rows.filter((row) => !isAnswered(keyOf(row))).length;

  useEffect(() => {
    if (waiting === 0) return setError(undefined);
    let stopped = false;
    const taken = new Set<string>();
    const next = () =>
      latest.current.find((row) => {
        const key = keyOf(row);
        return !isAnswered(key) && !taken.has(key);
      });
    const work = async () => {
      for (let row = next(); row && !stopped; row = next()) {
        const key = keyOf(row);
        taken.add(key);
        try {
          answers.set(key, await suggest(row));
          stale.delete(key);
        } catch (failed) {
          if (stopped) return;
          stopped = true;
          setError({ ...toOperationError(failed), retry: () => setTries((n) => n + 1) });
        }
      }
    };
    setError((shown) => shown && { ...shown, retrying: true });
    const drawing = setInterval(() => draw((n) => n + 1), DRAWN_EVERY_MS);
    void Promise.all(Array.from({ length: AT_ONCE }, work)).then(() => {
      clearInterval(drawing);
      // Rows that came meanwhile are asked by the next round.
      if (stopped) return;
      setError(undefined);
      setEnded((n) => n + 1);
    });
    return () => {
      stopped = true;
      clearInterval(drawing);
    };
  }, [waiting === 0, tries, ended]);

  return {
    of: (row) => answers.get(keyOf(row)) ?? {},
    left: waiting,
    error,
  };
}
