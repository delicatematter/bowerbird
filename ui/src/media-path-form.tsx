import { useState, type FormEvent, type ReactNode } from "react";
import { DEFAULT_TAKES, TAKES, rulesOf, type Takes } from "./media-path-takes";
import type { FilesystemPreset, PlacementRule, SaveFieldError } from "./types";

const FILESYSTEMS: FilesystemPreset[] = ["zfs", "btrfs", "xfs", "plain"];

/** A Media path as the Library item's `media_paths` list holds it. */
export type NewMediaPath = { id: string; path: string; placement: PlacementRule[]; storage?: { filesystem: FilesystemPreset } };

/** A Media path's name from its folder's, in the names' charset. */
export const nameOf = (path: string) =>
  (path.split("/").filter(Boolean).pop() ?? "")
    .toLowerCase()
    .replace(/[^a-z0-9._-]+/g, "-")
    .replace(/^-+|-+$/g, "");

/** A Name as typed, lowercase and a space as `-`: `Films` is `films`. */
export const typedName = (typed: string) => typed.toLowerCase().replace(/\s/g, "-");

/** Why the server would refuse `name` as a `ConfigItemId` (Rust `is_file_stem`), in words for a page. */
export function nameProblem(name: string): string | undefined {
  if (name.length > 100) return "too long";
  if (name === "" || /^[a-z0-9][a-z0-9._-]*$/.test(name)) return undefined;
  return /^[a-z0-9]/.test(name) ? "only a-z 0-9 . _ -" : "starts with a-z or 0-9";
}

/** A placement rule as a chip reads it: `film · comedy · horror`. */
export const ruleWords = (rule: PlacementRule) => [rule.kind, ...(rule.tags ?? [])].join(" · ");

/** Placement rules as chips, in order. */
export function RuleChips({ rules }: { rules: PlacementRule[] }) {
  if (rules.length === 0) return <span className="muted">—</span>;
  return (
    <ul className="tags">
      {rules.map((rule, index) => (
        <li key={`${index} ${ruleWords(rule)}`} className="tag">
          {ruleWords(rule)}
        </li>
      ))}
    </ul>
  );
}

/** Where a refusal of the Library item shows on the form: `media_paths.<id>.path` beside Path. */
function placeOf(error: SaveFieldError, mediaPathId: string): string | undefined {
  const own = `media_paths.${mediaPathId}`;
  if (error.field === own) return "media_path_id";
  const inside = error.field.startsWith(`${own}.`) ? error.field.slice(own.length + 1).split(".")[0] : undefined;
  return inside && ["path", "placement", "storage"].includes(inside) ? inside : undefined;
}

/**
 * Path first, then a Name proposed from its folder, then what it takes, saved as placement rules.
 * `refused`: the save's errors; those about no field here show under the form.
 */
export function MediaPathForm(props: {
  className: string;
  taken: string[];
  refused: SaveFieldError[];
  disabled?: boolean;
  autoFocus?: boolean;
  onAdd: (mediaPath: NewMediaPath) => void;
  children?: ReactNode;
}) {
  const [path, setPath] = useState("");
  const [name, setName] = useState<string>();
  const [filesystem, setFilesystem] = useState<FilesystemPreset | "">("");
  const [takes, setTakes] = useState<Takes>(DEFAULT_TAKES);
  const mediaPathId = name ?? nameOf(path);
  const taken = props.taken.includes(mediaPathId);
  const problem = taken ? "taken" : nameProblem(mediaPathId);
  // A refusal is about what was sent: an edit since drops it.
  const typed = JSON.stringify([path, mediaPathId, takes, filesystem]);
  const [sent, setSent] = useState<string>();
  const refused = sent === typed ? props.refused : [];
  const beside = (key: string) => {
    const found = problem && key === "media_path_id" ? problem : refused.find((e) => placeOf(e, mediaPathId) === key)?.message;
    return found ? <span className="field-error">{found}</span> : null;
  };
  const submit = (event: FormEvent) => {
    event.preventDefault();
    if (problem) return;
    setSent(typed);
    props.onAdd({
      id: mediaPathId,
      path: path.trim(),
      placement: rulesOf(takes),
      ...(filesystem ? { storage: { filesystem } } : {}),
    });
  };
  const elsewhere = refused.filter((e) => placeOf(e, mediaPathId) === undefined);
  return (
    <form className={props.className} onSubmit={submit}>
      <label className="path">
        Path
        <input required autoFocus={props.autoFocus} placeholder="/srv/media" value={path} onChange={(e) => setPath(e.target.value)} />
        {beside("path")}
      </label>
      <label>
        Name
        <input required value={mediaPathId} onChange={(e) => setName(typedName(e.target.value))} />
        {beside("media_path_id")}
      </label>
      <label>
        Takes
        <select value={takes} onChange={(e) => setTakes(e.target.value as Takes)}>
          {Object.entries(TAKES).map(([value, { words }]) => (
            <option key={value} value={value}>
              {words}
            </option>
          ))}
        </select>
        {beside("placement")}
      </label>
      <label>
        Storage
        <select value={filesystem} onChange={(e) => setFilesystem(e.target.value as FilesystemPreset | "")}>
          <option value="">Probe</option>
          {FILESYSTEMS.map((fs) => (
            <option key={fs} value={fs}>
              {fs}
            </option>
          ))}
        </select>
        {beside("storage")}
      </label>
      {elsewhere.map((e) => (
        <p key={e.field} className="field-error">
          {e.field && <code>{e.field}</code>} {e.message}
        </p>
      ))}
      {props.children}
      <button type="submit" disabled={props.disabled || problem !== undefined}>
        Add
      </button>
    </form>
  );
}
