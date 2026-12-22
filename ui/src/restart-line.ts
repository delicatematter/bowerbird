import { durationLabel } from "./words.ts";

/** An unplanned loss stays unseen this long, so a blip passes quietly. */
const QUIET_MS = 15_000;
/** No answer this long after the loss reads as a failed restart. */
const OFFLINE_MS = 60_000;
const BACK_MS = 1_000;
const TICK_MS = 1_000;

type RestartState = {
  /** `started_at` of the process this page last heard from. */
  known?: string;
  /** The last `restarting` Nudge: its seconds, and when the server stops by it. */
  countdown?: { seconds: number; endsAt: number };
  /** When the Live stream went down. */
  lostAt?: number;
  /** When the server answered again. */
  backAt?: number;
};

type RestartInput =
  | { kind: "restarting"; seconds: number; at: number }
  | { kind: "down"; since: number | null; at: number }
  | { kind: "answer"; startedAt: string; at: number };

/** When the loss began: the stream going down, or the countdown's end. */
function lossStart(state: RestartState): number | undefined {
  const ends = state.countdown?.endsAt;
  if (state.lostAt === undefined) return ends;
  return ends === undefined ? state.lostAt : Math.min(state.lostAt, ends);
}

function shown(state: RestartState, at: number): boolean {
  const since = lossStart(state);
  if (since === undefined || at < since) return false;
  return state.countdown !== undefined || at - since >= QUIET_MS;
}

function step(state: RestartState, input: RestartInput): RestartState {
  switch (input.kind) {
    case "restarting":
      // The Nudge came, so the server is up.
      return { known: state.known, countdown: { seconds: input.seconds, endsAt: input.at + input.seconds * 1000 } };
    case "down":
      if (input.since !== null) return { ...state, lostAt: state.lostAt ?? input.since, backAt: undefined };
      // Back before anyone saw it.
      if (state.countdown === undefined && !shown(state, input.at)) return { ...state, lostAt: undefined };
      return state;
    case "answer": {
      if (state.countdown === undefined && state.lostAt === undefined) return { ...state, known: input.startedAt };
      // After a countdown only the new process counts.
      if (state.countdown !== undefined && input.startedAt === state.known) return state;
      // Not shown yet: keep the loss, since the hub sends `down` only when it changes.
      return shown(state, input.at) ? { known: input.startedAt, backAt: input.at } : { ...state, known: input.startedAt };
    }
  }
}

export const RESTART_WORDS = { back: "Back online", offline: "Offline", connecting: "Connecting…" } as const;

/** What the line says at `now`; undefined: no line. */
function words(state: RestartState, now: number): string | undefined {
  if (state.backAt !== undefined) return now - state.backAt < BACK_MS ? RESTART_WORDS.back : undefined;
  const since = lossStart(state);
  if (state.countdown && (since === undefined || now < since)) return `Restarting in ${durationLabel(state.countdown.seconds)}`;
  if (!shown(state, now) || since === undefined) return undefined;
  return now - since >= OFFLINE_MS ? RESTART_WORDS.offline : RESTART_WORDS.connecting;
}

/** Whether to ask `system_info` at `now`: only while the line waits for the server. */
function asks(state: RestartState, now: number): boolean {
  return state.backAt === undefined && shown(state, now);
}

function idle(state: RestartState, now: number): boolean {
  return state.countdown === undefined && state.lostAt === undefined && (state.backAt === undefined || now - state.backAt >= BACK_MS);
}

/**
 * Runs the line for one page, for a restart or any loss of the server. `ask` answers `system_info.started_at` or throws; `show` gets the
 * line's words; `back` runs once the server answers after a line was shown.
 */
export class RestartWatch {
  private state: RestartState = {};
  private timer: ReturnType<typeof setInterval> | undefined;
  private asking = false;
  private stopped = false;
  private said: string | undefined;
  private waiting: { resolve: () => void; reject: (error: Error) => void }[] = [];

  private readonly ask: () => Promise<string>;
  private readonly show: (words: string | undefined) => void;
  private readonly back: () => void;

  constructor(ask: () => Promise<string>, show: (words: string | undefined) => void, back: () => void) {
    this.ask = ask;
    this.show = show;
    this.back = back;
  }

  /** Reads `started_at` once, so a countdown can tell the new process from this one. */
  start() {
    this.poll();
  }

  stop() {
    this.stopped = true;
    this.pause();
  }

  private pause() {
    clearInterval(this.timer);
    this.timer = undefined;
  }

  restarting(seconds: number) {
    this.feed({ kind: "restarting", seconds, at: Date.now() });
  }

  down(since: number | null) {
    this.feed({ kind: "down", since, at: Date.now() });
    // A quiet blip may have been a fast restart: read `started_at` again.
    if (since === null) this.poll();
  }

  /**
   * Until a new process answers after the save's `restart_in`; rejects at Offline. The save's
   * answer can come before the first Nudge, so it starts the countdown too.
   */
  restarted(seconds: number): Promise<void> {
    const done = new Promise<void>((resolve, reject) => this.waiting.push({ resolve, reject }));
    if (!this.state.countdown) this.restarting(seconds);
    return done;
  }

  private feed(input: RestartInput) {
    if (this.stopped) return;
    const before = this.state;
    this.state = step(this.state, input);
    if (before.backAt === undefined && this.state.backAt !== undefined) {
      // From here, so "Back online" goes exactly BACK_MS later.
      this.pause();
      this.back();
    }
    if (before.countdown && !this.state.countdown) this.settle();
    this.tick();
  }

  private settle(error?: Error) {
    const waiting = this.waiting;
    this.waiting = [];
    for (const { resolve, reject } of waiting) {
      if (error) reject(error);
      else resolve();
    }
  }

  private tick() {
    const now = Date.now();
    const said = words(this.state, now);
    if (said !== this.said) {
      this.said = said;
      this.show(said);
      if (said === RESTART_WORDS.offline) this.settle(new Error("Restart failed"));
    }
    if (asks(this.state, now)) this.poll();
    if (idle(this.state, now)) this.pause();
    else this.timer ??= setInterval(() => this.tick(), TICK_MS);
  }

  private poll() {
    if (this.asking) return;
    this.asking = true;
    this.ask()
      .then(
        (startedAt) => this.feed({ kind: "answer", startedAt, at: Date.now() }),
        () => undefined,
      )
      .finally(() => {
        this.asking = false;
      });
  }
}
