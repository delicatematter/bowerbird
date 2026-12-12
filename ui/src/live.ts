// The Live stream as a tab sees it: Events as they are logged, Nudges, and `reload`. Pages
// listen through `useLoad`; nothing here knows a page. The connection itself is shared by
// every tab (live-hub.ts).
import { useEffect, useState } from "react";
import { SESSION_KEY, sessionEnded, sessionValue } from "./api";
import { Hub, type HubMessage, type LiveMessage, type TabMessage } from "./live-hub";
import type { DownloadProgress, LoggedEvent } from "./types";

export type { LiveMessage, Nudge } from "./live-hub";

const listeners = new Set<(change: LiveMessage) => void>();
// Newest progress per Download, newer than any page's copy while the stream is up.
const downloads = new Map<string, DownloadProgress>();

export function onChange(listener: (change: LiveMessage) => void): () => void {
  listeners.add(listener);
  return () => listeners.delete(listener);
}

export function emit(change: LiveMessage) {
  if (change.kind === "reload") downloads.clear();
  if (change.kind === "nudge" && change.nudge.name === "download") {
    downloads.set(change.nudge.download.client_download_id, change.nudge.download);
  }
  for (const listener of listeners) listener(change);
}

/** The stream's copy of a Download when it has one. */
export function liveDownload(download: DownloadProgress): DownloadProgress {
  return downloads.get(download.client_download_id) ?? download;
}

let downSince: number | null = null;
const statusListeners = new Set<() => void>();

function receive(message: HubMessage) {
  if (message.kind === "live") {
    emit(message.change);
    return;
  }
  if (message.kind === "sessionRefused") {
    // Not when another tab has signed in since.
    if (sessionValue() === message.session) sessionEnded();
    return;
  }
  downSince = message.since;
  notifyStatus();
}

function notifyStatus() {
  for (const listener of statusListeners) listener();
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

// Another tab signed in: the stream follows its Session. A sign-out unmounts the Shell instead.
function onStorage(event: StorageEvent) {
  if ((event.key === SESSION_KEY || event.key === null) && sessionValue()) port?.(start());
}

/** Joins the stream for a signed-in Shell; the returned function leaves it. */
export function startLive(): () => void {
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
    downSince = null;
    notifyStatus();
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
  return downSince !== null && Date.now() - downSince > QUIET_MS;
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
