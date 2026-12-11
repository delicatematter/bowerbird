import { useEffect, useRef, useState, type ReactNode } from "react";
import { ApiError, call, type OperationError } from "./api";
import type {
  ConfigListOutput,
  DownloadProgress,
  Kind,
  Part,
  PartState,
  ProfileListOutput,
  ProfileSummary,
} from "./types";
import {
  type WantState,
  DOWNLOAD_STATE_LABEL,
  KIND_LABEL,
  PART_STATE_LABEL,
  durationLabel,
  percent,
  sizeLabel,
  tone,
} from "./words";

export type Loaded<T> =
  | { status: "loading" }
  | { status: "failed"; error: OperationError }
  | { status: "ready"; value: T };

export function toOperationError(error: unknown): OperationError {
  if (error instanceof ApiError) return error.error;
  return { kind: "unavailable", message: error instanceof Error ? error.message : String(error) };
}

/**
 * Reruns `load` when `deps` change; a stale answer never overwrites a newer one. While
 * `running` says the value is still changing, it reruns quietly every few seconds: the
 * page keeps what it shows, and a failed refresh waits for the next.
 */
export function useLoad<T>(
  load: () => Promise<T>,
  deps: unknown[],
  running?: (value: T) => boolean,
): Loaded<T> {
  const [state, setState] = useState<Loaded<T>>({ status: "loading" });
  const refresh = useRefresh(!!running && state.status === "ready" && running(state.value));
  const loadedDeps = useRef<unknown[] | undefined>(undefined);
  useEffect(() => {
    let current = true;
    // Quiet only when the tick alone changed; new deps show Loading and their errors.
    const quiet = !!loadedDeps.current && deps.every((dep, i) => Object.is(dep, loadedDeps.current?.[i]));
    loadedDeps.current = deps;
    if (!quiet) setState({ status: "loading" });
    load().then(
      (value) => current && setState({ status: "ready", value }),
      (error: unknown) => current && !quiet && setState({ status: "failed", error: toOperationError(error) }),
    );
    return () => {
      current = false;
    };
  }, [...deps, refresh]);
  return state;
}

const CHANGED = "bowerbird:changed";

/** Tells other parts of the page, such as the header's count, that state changed. */
export function announceChange() {
  window.dispatchEvent(new Event(CHANGED));
}

/** Counts up on each `announceChange`; a dependency for what should then reread. */
export function useChanged(): number {
  const [count, setCount] = useState(0);
  useEffect(() => {
    const bump = () => setCount((n) => n + 1);
    window.addEventListener(CHANGED, bump);
    return () => window.removeEventListener(CHANGED, bump);
  }, []);
  return count;
}

const REFRESH_MS = 4000;

/** Counts up every few seconds while `running` and the tab is visible. */
export function useRefresh(running: boolean): number {
  const [count, setCount] = useState(0);
  useEffect(() => {
    if (!running) return;
    let timer: ReturnType<typeof setInterval> | undefined;
    const sync = () => {
      clearInterval(timer);
      timer = undefined;
      if (document.visibilityState !== "visible") return;
      timer = setInterval(() => setCount((n) => n + 1), REFRESH_MS);
    };
    // Back on the tab, catch up at once rather than a full interval later.
    const onVisible = () => {
      if (document.visibilityState === "visible") setCount((n) => n + 1);
      sync();
    };
    sync();
    document.addEventListener("visibilitychange", onVisible);
    return () => {
      clearInterval(timer);
      document.removeEventListener("visibilitychange", onVisible);
    };
  }, [running]);
  return count;
}

/** A running Download: a bar, then percentage, speed and time left; or that it is queued. */
export function DownloadBar({ download, compact }: { download: DownloadProgress; compact?: boolean }) {
  const queued = download.state === "queued";
  const words = queued
    ? [DOWNLOAD_STATE_LABEL.queued]
    : [
        download.state === "downloading" ? percent(download.progress) : DOWNLOAD_STATE_LABEL[download.state],
        download.state === "downloading" && download.bytes_per_second
          ? `${sizeLabel(download.bytes_per_second)}/s`
          : undefined,
        download.state === "downloading" && download.seconds_left != null
          ? `${durationLabel(download.seconds_left)} left`
          : undefined,
        !compact && download.bytes ? sizeLabel(download.bytes) : undefined,
      ];
  return (
    <div className={compact ? "download compact" : "download"}>
      <div
        className="bar"
        role="progressbar"
        aria-valuemin={0}
        aria-valuemax={100}
        aria-valuenow={Math.round(download.progress * 100)}
      >
        <div
          className={queued ? "bar-fill queued" : "bar-fill moving"}
          style={{ width: `${download.progress * 100}%` }}
        />
      </div>
      <span className="download-words">{words.filter(Boolean).join(" · ")}</span>
      {!compact && download.message && <span className="muted"> {download.message}</span>}
    </div>
  );
}

/** A Part's pill, saying Queued while its Download waits in the client's queue. */
export function PartPill({ part, download }: { part: Part; download?: DownloadProgress }) {
  if (part.state === "downloading" && download?.state === "queued") {
    return <span className="pill pill-wait">{DOWNLOAD_STATE_LABEL.queued}</span>;
  }
  return <StatePill state={part.state} label={PART_STATE_LABEL[part.state]} />;
}

/** `kinds` absent means every Kind, as for a Library without the field. */
export type LibraryChoice = { id: string; path?: string; kinds?: Kind[] };

/** The Profiles and Libraries a Want can name. */
export function useChoices(): Loaded<{ profiles: ProfileSummary[]; libraries: LibraryChoice[] }> {
  return useLoad(async () => {
    const [profiles, libraries] = await Promise.all([
      call<ProfileListOutput>("profile_list"),
      call<ConfigListOutput>("config_list", { kind: "library" }),
    ]);
    return {
      profiles: profiles.profiles,
      libraries: libraries.items.map((item) => {
        // Config items are untyped JSON; the Library kind's schema is in `config_schema`.
        const library = item.item as { path?: string; kinds?: Kind[] } | undefined;
        return { id: item.id, path: library?.path, kinds: library?.kinds };
      }),
    };
  }, []);
}

export function ErrorBox({ error }: { error: OperationError }) {
  return (
    <div className="error-box" role="alert">
      <p className="error-message">{error.message}</p>
      {error.hint && <p className="error-hint">{error.hint}</p>}
    </div>
  );
}

export function Empty({ title, children }: { title: string; children?: ReactNode }) {
  return (
    <div className="empty">
      <p className="empty-title">{title}</p>
      {children && <div className="empty-body">{children}</div>}
    </div>
  );
}

export function Loading() {
  return <p className="loading">Loading…</p>;
}

export function StatePill({ state, label }: { state: PartState | WantState; label: string }) {
  return <span className={`pill pill-${tone(state)}`}>{label}</span>;
}

export function KindTag({ kind }: { kind: Kind }) {
  return <span className="kind">{KIND_LABEL[kind]}</span>;
}

/** The metadata source's poster; initials on a tint from the name when there is none or it fails. */
export function Poster({ name, url, small }: { name: string; url?: string | null; small?: boolean }) {
  const [broken, setBroken] = useState(false);
  const className = small ? "poster poster-small" : "poster";
  if (url && !broken) {
    return (
      <img className={className} src={url} alt="" loading="lazy" onError={() => setBroken(true)} />
    );
  }
  let hash = 0;
  for (const char of name) hash = (hash * 31 + char.charCodeAt(0)) | 0;
  const hue = 200 + (Math.abs(hash) % 50);
  // The article rule `title_list` sorts by, so The Godfather shows G and sits under G.
  const initials = name
    .replace(/^(the|a|an)\s+/i, "")
    .split(/\s+/)
    .filter(Boolean)
    .slice(0, 2)
    .map((word) => word[0]?.toUpperCase())
    .join("");
  return (
    <div
      className={className}
      style={{ background: `linear-gradient(160deg, hsl(${hue} 55% 30%), hsl(${hue} 60% 12%))` }}
      aria-hidden="true"
    >
      <span>{initials}</span>
    </div>
  );
}
