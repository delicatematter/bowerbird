import { useState, type FormEvent, type ReactNode } from "react";
import { Switch } from "./switch";
import type { FilesystemPreset, SaveFieldError } from "./types";

const FILESYSTEMS: FilesystemPreset[] = ["zfs", "btrfs", "xfs", "plain"];

/** A Media path as the Library item holds it. */
export type NewMediaPath = { path: string; holds?: string; storage?: { filesystem: FilesystemPreset } };

/** A Media path's name from its folder's, in the names' charset. */
export const nameOf = (path: string) =>
  (path.split("/").filter(Boolean).pop() ?? "")
    .toLowerCase()
    .replace(/[^a-z0-9._-]+/g, "-")
    .replace(/^-+|-+$/g, "");

/** Where a refusal of the Library item shows on the form: `media_paths.<id>.path` beside Path. */
function placeOf(error: SaveFieldError, mediaPathId: string): string | undefined {
  const own = `media_paths.${mediaPathId}`;
  if (error.field === own) return "media_path_id";
  const inside = error.field.startsWith(`${own}.`) ? error.field.slice(own.length + 1).split(".")[0] : undefined;
  return inside && ["path", "holds", "storage"].includes(inside) ? inside : undefined;
}

/**
 * Path first, then a Name proposed from its folder. Holds suggests `film`, `show` and `tags` (the Tags in
 * use), less `held`: those another Media path holds. `refused`: the save's errors; those about no field
 * here show under the form.
 */
export function MediaPathForm(props: {
  className: string;
  taken: string[];
  held: string[];
  tags: string[];
  offerDefault: boolean;
  refused: SaveFieldError[];
  disabled?: boolean;
  autoFocus?: boolean;
  onAdd: (id: string, mediaPath: NewMediaPath, isDefault: boolean) => void;
  children?: ReactNode;
}) {
  const [path, setPath] = useState("");
  const [name, setName] = useState<string>();
  const [filesystem, setFilesystem] = useState<FilesystemPreset | "">("");
  const [holds, setHolds] = useState("");
  const [isDefault, setDefault] = useState(false);
  const mediaPathId = name ?? nameOf(path);
  const taken = props.taken.includes(mediaPathId);
  // A refusal is about what was sent: an edit since drops it.
  const typed = JSON.stringify([path, mediaPathId, holds, filesystem]);
  const [sent, setSent] = useState<string>();
  const refused = sent === typed ? props.refused : [];
  const beside = (key: string) => {
    const found = taken && key === "media_path_id" ? "taken" : refused.find((e) => placeOf(e, mediaPathId) === key)?.message;
    return found ? <span className="field-error">{found}</span> : null;
  };
  const submit = (event: FormEvent) => {
    event.preventDefault();
    if (taken) return;
    setSent(typed);
    props.onAdd(
      mediaPathId,
      { path: path.trim(), holds: holds.trim() || undefined, storage: filesystem ? { filesystem } : undefined },
      isDefault,
    );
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
        <input required value={mediaPathId} onChange={(e) => setName(e.target.value)} />
        {beside("media_path_id")}
      </label>
      <label>
        Holds
        <input list="holds-tags" value={holds} onChange={(e) => setHolds(e.target.value)} />
        <datalist id="holds-tags">
          {[...new Set(["film", "show", ...props.tags])]
            .filter((tag) => !props.held.includes(tag))
            .map((tag) => (
              <option key={tag} value={tag} />
            ))}
        </datalist>
        {beside("holds")}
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
      {props.offerDefault && (
        <label className="check">
          <Switch on={isDefault} label="Default" onChange={setDefault} /> Default
        </label>
      )}
      {elsewhere.map((e) => (
        <p key={e.field} className="field-error">
          {e.field && <code>{e.field}</code>} {e.message}
        </p>
      ))}
      {props.children}
      <button type="submit" disabled={props.disabled || taken}>
        Add
      </button>
    </form>
  );
}
