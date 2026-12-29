// What a Want offers in each state, and why a button of a Title's page is off: it stays in its place and says why.
import { STATES } from "./states.ts";
import type { DatedPart, NotSearched, TitleSeason, WantState } from "./types.ts";
import { ALREADY_RUNNING, KEEP_FIRST, NOTHING_WANTED, NO_MATCH_LABEL } from "./words.ts";

export type WantAction = "search" | "pick" | "forget" | "ask_again";

const OPEN: WantAction[] = ["search", "pick", "forget"];

/** A canceled Want asks again before anything else; a Done one reopens only by asking for more (BEHAVIORS.md 1.27). */
const BY_STATE: Partial<Record<WantState, WantAction[]>> = {
  canceled: ["ask_again"],
  available: ["pick"],
  not_loaded: ["forget"],
  read_only: ["forget"],
};

export function offers(state: WantState, action: WantAction): boolean {
  return (BY_STATE[state] ?? OPEN).includes(action);
}

/** Why a button is off, its tooltip: a hint, or a state's word. */
export type Off = { tip: string } | { text: string };

const word = (state: keyof typeof STATES): Off => ({ text: STATES[state].word });

type Asked = Pick<DatedPart, "id" | "state" | "choosing" | "out">;

export type At = {
  /** Marked for cleanup: only Keep asks for it again (BEHAVIORS.md 5.54). */
  marked: boolean;
  /** Its match is settled (`offersRematch`). */
  matched: boolean;
  state: WantState | undefined;
  locked: boolean;
  /** The search plan's. */
  notSearched: NotSearched | null | undefined;
  /** The Parts a search would search. */
  planned: string[];
  /** The Parts a running Job holds. */
  running: string[];
};

/** What stops a search and a pick alike. Asking for a season reopens a canceled Want (BEHAVIORS.md 4.8). */
function barred({ marked, matched, notSearched }: At, season: boolean): Off | undefined {
  if (marked) return { text: KEEP_FIRST };
  if (!matched) return { text: NO_MATCH_LABEL };
  return notSearched && !(season && notSearched === "canceled") ? word(notSearched) : undefined;
}

/** A choosing Part takes a search: asking ends a Feed's wait (BEHAVIORS.md 4.6). */
const searches = ({ state, planned }: At, parts: Asked[]) =>
  parts.some((part) => planned.includes(part.id) || (!!state && offers(state, "search") && (part.state === "missing" || part.choosing)));

const runs = ({ running }: At, parts: Asked[]) => parts.some((part) => running.includes(part.id));

/** Why the page's Search is off. `wanted`: whether anything of the Title is, a held film too. */
export function searchOff(at: At, parts: Asked[], wanted: boolean): Off | undefined {
  if (!wanted && at.matched && !at.marked) return { text: NOTHING_WANTED };
  const bar = barred(at, false);
  if (bar || searches(at, parts)) return bar;
  if (runs(at, parts)) return { text: ALREADY_RUNNING };
  if (parts.length > 0 && parts.every((part) => !part.out)) return word("unreleased");
  return at.locked ? { tip: "title.locked_search" } : undefined;
}

/** Whether something of a season is out: its counts leave out Specials nobody wants. */
const seasonOut = ({ parts_out_all, first_out_date }: TitleSeason, now: number) => parts_out_all > 0 || (!!first_out_date && Date.parse(first_out_date) <= now);

/** Why a season's Search is off; being not wanted is no reason. `changed`: it has an edit not saved. */
export function seasonSearchOff(at: At, group: TitleSeason, changed: boolean, now: number): Off | undefined {
  if (changed) return { tip: "season.save_first" };
  const bar = barred(at, true);
  if (bar) return bar;
  if (!seasonOut(group, now)) return word("unreleased");
  const parts = group.parts ?? [];
  if (searches(at, parts)) return undefined;
  if (runs(at, parts)) return { text: ALREADY_RUNNING };
  return at.locked && group.parts_available >= group.parts_out_all ? { tip: "title.locked_search" } : undefined;
}

/** Why a film's Choose is off. `replacing`: a better file downloads, which is canceled first. */
export function pickOff(at: At, film: { out: boolean; moving: boolean; replacing: boolean }): Off | undefined {
  const bar = barred(at, false);
  if (bar) return bar;
  if (film.moving) return word("processing");
  if (film.replacing) return { tip: "title.better_downloading" };
  if (!film.out) return word("unreleased");
  return at.state && !offers(at.state, "pick") ? word(at.state) : undefined;
}

/** Why a season's Choose is off. */
export function seasonPickOff(at: At, group: TitleSeason, now: number): Off | undefined {
  const bar = barred(at, true);
  if (bar) return bar;
  if (!seasonOut(group, now)) return word("unreleased");
  if (group.parts_processing > 0 && group.parts_processing >= group.parts_out_all) return word("processing");
  return at.state && at.state !== "canceled" && !offers(at.state, "pick") ? word(at.state) : undefined;
}

/** Why a season's Delete is off. */
export function deleteOff(group: Pick<TitleSeason, "parts_available">, shadow: boolean): Off | undefined {
  if (group.parts_available === 0) return { tip: "season.no_files" };
  return shadow ? { tip: "season.shadow" } : undefined;
}
