/**
 * Every state the server names, with the word and the color each page shows for it. `StatePill`
 * (common.tsx) draws one. Which state a Download, a Job or a Title is in: `downloadState`,
 * `jobWord` and `titleState` (words.ts).
 */
import type { DownloadState, NotSearched, PartState, Stage, StuckKind, WantState } from "./types";

/** A state word is its own signal; only trouble and off color its pill. */
export type Tone = "trouble" | "difference" | "off" | undefined;

export type Said = { word: string; tone?: Tone };

/** A name two of the server's lists share reads the same in both. */
export type State = PartState | WantState | DownloadState | StuckKind | Stage | NotSearched | "seeding" | "checking" | "stopping" | "unconfirmed" | "received";

/** In the order the server decides a Want's one state. */
const WANT: Record<WantState, Said> = {
  needs_pick: { word: "Needs a match", tone: "trouble" },
  not_merged: { word: "Not merged", tone: "trouble" },
  not_matched: { word: "Looking up" },
  error: { word: "Error", tone: "trouble" },
  client_down: { word: "Client down", tone: "trouble" },
  no_tracker: { word: "No tracker", tone: "trouble" },
  not_loaded: { word: "Not loaded", tone: "trouble" },
  read_only: { word: "Read-only", tone: "trouble" },
  no_place: { word: "No place", tone: "trouble" },
  stalled: { word: "Stalled" },
  not_started: { word: "Not started" },
  paused: { word: "Paused", tone: "off" },
  downloading: { word: "Downloading" },
  queued: { word: "Queued" },
  /** A complete Download until its files are in the Library: nothing cancels it (BEHAVIORS.md 5.15). */
  processing: { word: "Moving…" },
  choosing: { word: "Choosing" },
  searching: { word: "Searching" },
  missing: { word: "Missing" },
  unreleased: { word: "Not out yet" },
  may_return: { word: "Ongoing" },
  off_target: { word: "In library" },
  available: { word: "In library" },
  canceled: { word: "Canceled", tone: "off" },
};

export const WANT_STATES = Object.keys(WANT) as WantState[];

export const STATES: Record<State, Said> = {
  ...WANT,
  /** An agent's report that no answer came for. */
  unconfirmed: { word: "No relay answer", tone: "trouble" },
  /** One the relay answered. */
  received: { word: "Received" },
  skipped: { word: "Not wanted", tone: "off" },
  quota_spent: { word: "Quota spent" },
  rate_limited: { word: "Waiting" },
  /** No tracker answers; the search waits for one. */
  unanswered: { word: "Waiting" },
  // A Download's own.
  completed: { word: "Downloaded" },
  seeding: { word: "Seeding" },
  /** Added over files another Download brought, while the client checks them (BEHAVIORS.md 5.51). */
  checking: { word: "Checking" },
  /** No Part wants it any more, until the worker removes it. */
  stopping: { word: "Stopping" },
  // A running Job's Stage.
  search: WANT.searching,
  decide: WANT.choosing,
  fetch: WANT.downloading,
  process: WANT.processing,
  place: WANT.processing,
  /** Move to: files on disk change their Media path. */
  move: { word: "Moving" },
};
