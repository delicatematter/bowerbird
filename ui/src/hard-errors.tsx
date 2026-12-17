import { call } from "./api";
import { useLoad } from "./common";
import type { LiveMessage } from "./live";
import { kindsWord } from "./placement-rules";
import { Link } from "./router";
import type { HardError, HardErrorKind, SystemInfoOutput } from "./types";
import { CLIENT_STATE_WORDS, NO_MEDIA_PATH_LABEL, listWords } from "./words";

/** `unset`: the words when nothing is set, so no Warning stands behind it. */
const HARD_ERROR: Record<HardErrorKind, { broken: string; unset?: string; to: string; fix: string }> = {
  download_client: { broken: "Download client unavailable", to: "/settings/downloads", fix: "Downloads" },
  media_paths: { broken: "No Media path usable", unset: NO_MEDIA_PATH_LABEL, to: "/settings/library", fix: "Media paths" },
  trackers: { broken: "No Tracker working", unset: "No Tracker on", to: "/settings/trackers", fix: "Trackers" },
  media_path_defaults: { broken: "No default", to: "/settings/library", fix: "Media paths" },
};

function hardErrorWords({ kind, warning_ids, missing, client }: HardError): string {
  const { broken, unset } = HARD_ERROR[kind];
  // #2208
  if (client) return `Download client ${CLIENT_STATE_WORDS[client].toLowerCase()}`;
  if (missing.length > 0) return `${broken} for ${listWords(missing.map(kindsWord), "or")}`;
  return warning_ids.length === 0 && unset ? unset : broken;
}

// A Hard error is read off open Warnings and Config, so either changing may change it.
const changed = (change: LiveMessage) =>
  change.kind === "event" && (change.event.name.startsWith("warning_") || change.event.name === "config_applied");

/** The Library's top: what keeps Bowerbird from its work, each linked to where it is fixed. */
export function HardErrors() {
  const info = useLoad("system_info", () => call<SystemInfoOutput>("system_info", {}), changed);
  const errors = info.status === "ready" ? info.value.hard_errors : [];
  if (errors.length === 0) return null;
  return (
    <ul className="hard-errors" aria-label="Hard errors">
      {errors.map((error) => (
        <li key={error.kind} className="hard-error" role="alert">
          <span>{hardErrorWords(error)}</span>
          <Link to={HARD_ERROR[error.kind].to}>{HARD_ERROR[error.kind].fix}</Link>
        </li>
      ))}
    </ul>
  );
}
