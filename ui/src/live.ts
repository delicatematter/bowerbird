// The Live stream (`/api/v1/live`): Events as they are logged, Nudges, and `reload`. Pages
// listen through `useLoad`; nothing here knows a page.
import { useEffect, useState } from "react";
import type { DownloadProgress, LoggedEvent } from "./types";

const LIVE = "/api/v1/live";

/** Mirrors `Nudge` in crates/bowerbird-core/src/event_bus.rs. */
export type Nudge =
  | { name: "download"; download: DownloadProgress }
  | { name: "job"; job_id: string }
  | { name: "feed"; indexer_id: string }
  | { name: "title"; title_id: string }
  | { name: "scan"; root_id: string; running: boolean }
  | { name: "sink"; kind: string; id: string };

/** `reload`: re-read everything; the stream cannot say what changed. */
export type LiveMessage = { kind: "event"; event: LoggedEvent } | { kind: "nudge"; nudge: Nudge } | { kind: "reload" };

const listeners = new Set<(change: LiveMessage) => void>();
// Newest progress per Download, newer than any page's copy while the stream is up.
const downloads = new Map<string, DownloadProgress & { at: number }>();

export function onChange(listener: (change: LiveMessage) => void): () => void {
  listeners.add(listener);
  return () => listeners.delete(listener);
}

export function emit(change: LiveMessage) {
  if (change.kind === "reload") downloads.clear();
  if (change.kind === "nudge" && change.nudge.name === "download") {
    downloads.set(change.nudge.download.client_download_id, { ...change.nudge.download, at: Date.now() });
  }
  for (const listener of listeners) listener(change);
}

/** The stream's copy of a Download when it has one, with when it arrived. */
export function liveDownload(download: DownloadProgress): DownloadProgress & { at?: number } {
  return downloads.get(download.client_download_id) ?? download;
}

/** While the stream is down, pages re-read this often instead. */
const FALLBACK_POLL_MS = 20_000;
/** A hidden tab lets go of its connection after this: browsers allow few per server. */
const HIDDEN_CLOSE_MS = 60_000;
const MAX_BACKOFF_MS = 30_000;

let source: EventSource | undefined;
let running = false;
// The last Event seen, so a reconnect resumes after it.
let cursor: string | undefined;
let backoff = 1000;
let retry: ReturnType<typeof setTimeout> | undefined;
let poll: ReturnType<typeof setInterval> | undefined;
let hiddenTimer: ReturnType<typeof setTimeout> | undefined;
let downSince: number | undefined;
const statusListeners = new Set<() => void>();

function setDown(down: boolean) {
  if (down === (downSince !== undefined)) return;
  downSince = down ? Date.now() : undefined;
  clearInterval(poll);
  poll = down ? setInterval(() => emit({ kind: "reload" }), FALLBACK_POLL_MS) : undefined;
  for (const listener of statusListeners) listener();
}

function connect() {
  clearTimeout(retry);
  source?.close();
  const opened = new EventSource(cursor ? `${LIVE}?after=${encodeURIComponent(cursor)}` : LIVE);
  source = opened;
  opened.onopen = () => {
    backoff = 1000;
    setDown(false);
  };
  opened.addEventListener("event", (message) => {
    cursor = message.lastEventId || cursor;
    emit({ kind: "event", event: JSON.parse(message.data) as LoggedEvent });
  });
  opened.addEventListener("nudge", (message) => {
    emit({ kind: "nudge", nudge: JSON.parse(message.data) as Nudge });
  });
  opened.addEventListener("reload", (message) => {
    cursor = message.lastEventId || undefined;
    emit({ kind: "reload" });
  });
  // Ours, not the browser's retry: it gives up for good on an HTTP error, and resuming
  // needs the cursor in the URL.
  opened.onerror = () => {
    opened.close();
    if (source !== opened) return;
    source = undefined;
    setDown(true);
    retry = setTimeout(connect, backoff);
    backoff = Math.min(backoff * 2, MAX_BACKOFF_MS);
  };
}

function onVisibility() {
  clearTimeout(hiddenTimer);
  if (document.visibilityState === "hidden") {
    hiddenTimer = setTimeout(() => {
      clearTimeout(retry);
      source?.close();
      source = undefined;
    }, HIDDEN_CLOSE_MS);
  } else if (running && !source) {
    connect();
  }
}

/** Opens the stream for a signed-in Shell; the returned function closes it. */
export function startLive(): () => void {
  running = true;
  connect();
  document.addEventListener("visibilitychange", onVisibility);
  return () => {
    running = false;
    document.removeEventListener("visibilitychange", onVisibility);
    clearTimeout(retry);
    clearTimeout(hiddenTimer);
    source?.close();
    source = undefined;
    setDown(false);
  };
}

/** Only a stream down for a while is worth mentioning; a blip reconnects unseen. */
const QUIET_MS = 15_000;

export function useLiveDown(): boolean {
  const [, render] = useState(0);
  useEffect(() => {
    const update = () => render((n) => n + 1);
    statusListeners.add(update);
    // Down already, or soon: look again once the quiet time has passed.
    const timer = setInterval(update, 5000);
    return () => {
      statusListeners.delete(update);
      clearInterval(timer);
    };
  }, []);
  return downSince !== undefined && Date.now() - downSince > QUIET_MS;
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

const clockListeners = new Set<() => void>();
let clock: ReturnType<typeof setInterval> | undefined;

/** The time, re-rendering every second: relative times and moving bars tick together. */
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
