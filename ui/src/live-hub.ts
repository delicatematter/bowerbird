// The one connection to the Live stream (`/api/v1/live`) for every tab of this browser. It
// runs in a SharedWorker (live-worker.ts); where there is none, in the tab itself.
import type { DownloadProgress, LoggedEvent } from "./types";

const LIVE = "/api/v1/live";

/** Mirrors `Nudge` in crates/bowerbird-core/src/event_bus.rs. */
export type Nudge =
  | { name: "download"; download: DownloadProgress }
  | { name: "job"; job_id: string }
  | { name: "feed"; indexer_id: string }
  | { name: "title"; title_id: string }
  | { name: "scan"; root_id: string; running: boolean }
  | { name: "import"; running: boolean }
  | { name: "sink"; kind: string; id: string }
  | { name: "schedule"; schedule_id: string; running: boolean };

/** `reload`: re-read everything; the stream cannot say what changed. */
export type LiveMessage = { kind: "event"; event: LoggedEvent } | { kind: "nudge"; nudge: Nudge } | { kind: "reload" };

/** Hub to tab: a message from the stream, since when the stream is down (null: up), or the
 * Session the stream refused. */
export type HubMessage =
  | { kind: "live"; change: LiveMessage }
  | { kind: "down"; since: number | null }
  | { kind: "sessionRefused"; session: string };

/** Tab to hub; `start` carries the Session, which a SharedWorker cannot read itself. A tab
 * already joined sends `start` again when another tab signs in. */
export type TabMessage = { start: string } | "stop";

/** While the stream is down, pages re-read this often instead. */
const FALLBACK_POLL_MS = 20_000;
const MAX_BACKOFF_MS = 30_000;

export class Hub {
  private readonly tabs = new Set<(message: HubMessage) => void>();
  private source: AbortController | undefined;
  private session = "";
  // Never tried again: a 401 does not pass with time.
  private refused: string | undefined;
  // The last Event seen, so a reconnect resumes after it.
  private cursor: string | undefined;
  private backoff = 1000;
  private retry: ReturnType<typeof setTimeout> | undefined;
  private poll: ReturnType<typeof setInterval> | undefined;
  private downSince: number | null = null;

  /** The stream is open while any tab has joined; the returned function leaves. */
  join(tab: (message: HubMessage) => void, session: string): () => void {
    this.tabs.add(tab);
    tab({ kind: "down", since: this.downSince });
    if (session === this.refused) tab({ kind: "sessionRefused", session });
    this.follow(session);
    return () => {
      if (!this.tabs.delete(tab) || this.tabs.size > 0) return;
      this.close();
      this.setDown(null);
    };
  }

  /** A new Session reconnects at once, as does a tab joining rather than waiting out the
   * backoff. */
  follow(session: string) {
    if (session === this.refused || (session === this.session && this.source)) return;
    this.session = session;
    this.connect();
  }

  private send(message: HubMessage) {
    for (const tab of this.tabs) tab(message);
  }

  private setDown(since: number | null) {
    if ((since === null) === (this.downSince === null)) return;
    this.downSince = since;
    clearInterval(this.poll);
    this.poll = since === null ? undefined : setInterval(() => this.send({ kind: "live", change: { kind: "reload" } }), FALLBACK_POLL_MS);
    this.send({ kind: "down", since });
  }

  private close() {
    clearTimeout(this.retry);
    this.retry = undefined;
    this.source?.abort();
    this.source = undefined;
  }

  // A streamed fetch, not EventSource, which cannot send the Session's Authorization header.
  private connect() {
    // Never two at once: the old one would hold a connection out of the browser's six.
    this.close();
    const opened = new AbortController();
    this.source = opened;
    const session = this.session;
    void this.read(opened, session).finally(() => {
      if (this.source !== opened) return;
      this.source = undefined;
      if (this.refused === session) return;
      this.setDown(this.downSince ?? Date.now());
      this.retry = setTimeout(() => {
        this.retry = undefined;
        this.connect();
      }, this.backoff);
      this.backoff = Math.min(this.backoff * 2, MAX_BACKOFF_MS);
    });
  }

  /** Until the stream ends or fails. */
  private async read(opened: AbortController, session: string) {
    try {
      const response = await fetch(this.cursor ? `${LIVE}?after=${encodeURIComponent(this.cursor)}` : LIVE, {
        headers: { authorization: `Bearer ${session}` },
        signal: opened.signal,
      });
      if (response.status === 401) {
        this.refused = session;
        this.send({ kind: "sessionRefused", session });
      }
      if (!response.ok || !response.body) return;
      this.backoff = 1000;
      this.setDown(null);
      const reader = response.body.pipeThrough(new TextDecoderStream()).getReader();
      let buffer = "";
      for (;;) {
        const { value, done } = await reader.read();
        if (done) return;
        buffer += value;
        let end: number;
        while ((end = buffer.indexOf("\n\n")) >= 0) {
          this.dispatch(buffer.slice(0, end));
          buffer = buffer.slice(end + 2);
        }
      }
    } catch {
      // Aborted, or the connection dropped: either way the stream is over.
    }
  }

  /** One server-sent event: `event`, `id` and `data` lines, as axum writes them. */
  private dispatch(block: string) {
    let name = "";
    let id: string | undefined;
    const data: string[] = [];
    for (const line of block.split("\n")) {
      const colon = line.indexOf(":");
      const field = colon < 0 ? line : line.slice(0, colon);
      const value = colon < 0 ? "" : line.slice(colon + 1).replace(/^ /, "");
      if (field === "event") name = value;
      else if (field === "id") id = value;
      else if (field === "data") data.push(value);
    }
    if (name === "event") {
      this.cursor = id || this.cursor;
      this.send({ kind: "live", change: { kind: "event", event: JSON.parse(data.join("\n")) as LoggedEvent } });
    } else if (name === "nudge") {
      this.send({ kind: "live", change: { kind: "nudge", nudge: JSON.parse(data.join("\n")) as Nudge } });
    } else if (name === "reload") {
      this.cursor = id || undefined;
      this.send({ kind: "live", change: { kind: "reload" } });
    }
  }
}
