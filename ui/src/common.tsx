import { useEffect, useState, type ReactNode } from "react";
import { ApiError, call, type OperationError } from "./api";
import type {
  ConfigListOutput,
  Kind,
  PartState,
  ProfileListOutput,
  ProfileSummary,
  WantState,
} from "./types";
import { KIND_LABEL, tone } from "./words";

export type Loaded<T> =
  | { status: "loading" }
  | { status: "failed"; error: OperationError }
  | { status: "ready"; value: T };

export function toOperationError(error: unknown): OperationError {
  if (error instanceof ApiError) return error.error;
  return { kind: "unavailable", message: error instanceof Error ? error.message : String(error) };
}

/** Reruns `load` when `deps` change; a stale answer never overwrites a newer one. */
export function useLoad<T>(load: () => Promise<T>, deps: unknown[]): Loaded<T> {
  const [state, setState] = useState<Loaded<T>>({ status: "loading" });
  useEffect(() => {
    let current = true;
    setState({ status: "loading" });
    load().then(
      (value) => current && setState({ status: "ready", value }),
      (error: unknown) => current && setState({ status: "failed", error: toOperationError(error) }),
    );
    return () => {
      current = false;
    };
  }, deps);
  return state;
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
