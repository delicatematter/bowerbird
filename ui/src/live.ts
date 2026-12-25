// The Live stream as a tab sees it: Events as they are logged, Nudges, and `reload`. Pages
// listen through `useLoad`; nothing here knows a page. The connection itself is shared by
// every tab (live-hub.ts).
import { useEffect, useState } from "react";
import { SESSION_KEY, call, sessionEnded, sessionValue } from "./api";
import { Hub, type HubMessage, type LiveMessage, type TabMessage } from "./live-hub";
import { keepDownloads, rereadsTitle } from "./live-downloads";
import { RestartWatch } from "./restart-line";
import type { LoggedEvent, SystemInfoOutput, TitleReadOutput } from "./types";

export type { LiveMessage } from "./live-hub";
export { liveDownload, liveSummary, wordChanged, rereadsDownloadList, rereadsLibrary, rereadsTitle } from "./live-downloads";

const listeners = new Set<(change: LiveMessage) => void>();

export function onChange(listener: (change: LiveMessage) => void): () => void {
  listeners.add(listener);
  return () => listeners.delete(listener);
}

export function emit(change: LiveMessage) {
  keepDownloads(change);
  for (const listener of listeners) listener(change);
}

let watch: RestartWatch | undefined;
let line: string | undefined;
const lineListeners = new Set<() => void>();

function receive(message: HubMessage) {
  if (message.kind === "live") {
    if (message.change.kind === "nudge" && message.change.nudge.name === "restarting") watch?.restarting(message.change.nudge.seconds);
    emit(message.change);
    return;
  }
  if (message.kind === "sessionRefused") {
    // Not when another tab has signed in since.
    if (sessionValue() === message.session) sessionEnded();
    return;
  }
  watch?.down(message.since);
}

function showLine(words: string | undefined) {
  line = words;
  for (const listener of lineListeners) listener();
}

const askStarted = () => call<SystemInfoOutput>("system_info", {}, AbortSignal.timeout(5000)).then((info) => info.started_at);

// A tab that missed the Nudges re-reads too; the stream may still be waiting out its backoff.
function backOnline() {
  emit({ kind: "reload" });
  followSession();
}

/** Where this tab's messages to the hub go: the SharedWorker's port, or an in-tab hub. */
function hubPort(): (message: TabMessage) => void {
  if (typeof SharedWorker !== "undefined") {
    const worker = new SharedWorker(new URL("./live-worker.ts", import.meta.url), {
      type: "module",
      name: "bowerbird-live",
    });
    worker.port.onmessage = ({ data }: MessageEvent<HubMessage>) => receive(data);
    return (message) => worker.port.postMessage(message);
  }
  // Chrome on Android has no SharedWorker; one tab there is in front at a time anyway.
  const hub = new Hub();
  let leave: (() => void) | undefined;
  return (message) => {
    if (message === "stop") {
      leave?.();
      leave = undefined;
    } else if (leave) hub.follow(message.start);
    else leave = hub.join(receive, message.start);
  };
}

let port: ((message: TabMessage) => void) | undefined;

const start = (): TabMessage => ({ start: sessionValue() ?? "" });

// A tab going away or into the back/forward cache lets go at once, not when the SharedWorker
// notices; one coming back from that cache re-reads what it missed. It takes a fresh port:
// a browser may have killed the SharedWorker meanwhile, and the old port would be silent.
function onPageHide() {
  port?.("stop");
}
function onPageShow(event: PageTransitionEvent) {
  if (!event.persisted || !port) return;
  port = hubPort();
  port(start());
  emit({ kind: "reload" });
}

/** This tab signed in again, which fires no storage event here. */
export function followSession() {
  if (sessionValue()) port?.(start());
}

// Another tab signed in: the stream follows its Session. A sign-out unmounts the Shell instead.
function onStorage(event: StorageEvent) {
  if (event.key === SESSION_KEY || event.key === null) followSession();
}

/** Joins the stream for a signed-in Shell; the returned function leaves it. */
export function startLive(): () => void {
  watch = new RestartWatch(askStarted, showLine, backOnline);
  watch.start();
  port ??= hubPort();
  port(start());
  window.addEventListener("pagehide", onPageHide);
  window.addEventListener("pageshow", onPageShow);
  window.addEventListener("storage", onStorage);
  return () => {
    window.removeEventListener("pagehide", onPageHide);
    window.removeEventListener("pageshow", onPageShow);
    window.removeEventListener("storage", onStorage);
    port?.("stop");
    watch?.stop();
    watch = undefined;
    showLine(undefined);
  };
}

/** The restart line's words; undefined: no line. */
export function useRestartLine(): string | undefined {
  const [, render] = useState(0);
  useEffect(() => {
    const update = () => render((n) => n + 1);
    lineListeners.add(update);
    return () => {
      lineListeners.delete(update);
    };
  }, []);
  return line;
}

/** Until the new process answers after a save that restarts; `seconds` is its `restart_in`. */
export function restarted(seconds: number): Promise<void> {
  if (!watch) throw new Error("restarted() outside a signed-in Shell");
  return watch.restarted(seconds);
}

/** The ids an Event names, so a page re-reads only what it shows. */
export function named(event: LoggedEvent): { titles: string[]; wants: string[]; jobs: string[] } {
  const titles: string[] = [];
  const wants: string[] = [];
  const jobs: string[] = [];
  const e = event as Record<string, unknown>;
  const title = (e.title ?? (e.want as { title?: unknown } | undefined)?.title ?? (e.warning as { title?: unknown } | undefined)?.title) as
    | { id: string }
    | undefined;
  if (title) titles.push(title.id);
  if (Array.isArray(e.title_ids)) titles.push(...(e.title_ids as string[]));
  const want = e.want as { id: string } | undefined;
  if (want) wants.push(want.id);
  if (typeof e.want_id === "string") wants.push(e.want_id);
  if (Array.isArray(e.want_ids)) wants.push(...(e.want_ids as string[]));
  const warningWant = (e.warning as { want_id?: string | null } | undefined)?.want_id;
  if (warningWant) wants.push(warningWant);
  if (typeof e.job_id === "string") jobs.push(e.job_id);
  return { titles, wants, jobs };
}

/** Whether a change from the Live stream is Config applied: what a page read from it is read again. */
export const configApplied = (change: LiveMessage) => change.kind === "event" && change.event.name === "config_applied";

/** Whether a change from the Live stream touches this Title: an Event naming it, or a Nudge `rereadsTitle` takes. */
export function touchesTitle(change: LiveMessage, got: TitleReadOutput): boolean {
  if (change.kind === "event") return named(change.event).titles.includes(got.title.id);
  return change.kind === "nudge" && rereadsTitle(change.nudge, got);
}

const clockListeners = new Set<() => void>();
let clock: ReturnType<typeof setInterval> | undefined;

/** The time, re-rendering every second: relative times tick, and bars pick up the stream's newest report. */
export function useNow(): number {
  const [now, setNow] = useState(Date.now);
  useEffect(() => {
    const tick = () => setNow(Date.now());
    clockListeners.add(tick);
    clock ??= setInterval(() => {
      for (const listener of clockListeners) listener();
    }, 1000);
    return () => {
      clockListeners.delete(tick);
      if (clockListeners.size === 0) {
        clearInterval(clock);
        clock = undefined;
      }
    };
  }, []);
  return now;
}
