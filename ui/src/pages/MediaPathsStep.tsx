import { FormHold, SubmitButton } from "../form-hold";
import { useState, type CSSProperties } from "react";
import { ErrorBox, Loading, useAction, useLibraryConfig } from "../common";
import { FolderState, folderOf, overlapOf, useFolderCheck } from "../folder-check";
import { BrowseFolder } from "../folder-pick";
import { FieldError, RequiredMark } from "../fields";
import { Help } from "../help";
import { RULE_KINDS, defaultKey, kindsWord } from "../placement-rules";
import { atFields, saveSettings } from "../settings-save";
import { Checkbox } from "../checkbox";
import type { Arr, SavedPath } from "../setup-arr";
import { FilledPaths } from "./FilledPaths";
import { ItemErrors } from "./SettingsBlocks";
import type { SaveFieldError } from "../types";
import { capitalized, listWords, typedName } from "../words";

export const entriesOf = (item: Record<string, unknown>): SavedPath[] =>
  (Array.isArray(item.media_paths) ? item.media_paths : []).flatMap((entry: unknown) => {
    const { id, path } = (entry ?? {}) as Record<string, unknown>;
    return typeof id === "string" && typeof path === "string" ? [{ id, path }] : [];
  });

/**
 * Onboarding's Media paths step: the root folders Radarr and Sonarr have, or one folder for each kind's default, later
 * ones able to share the first's. `kinds` is the list of kinds, so a third adds a slot and nothing else. `onSaved` is
 * given the names saved, and what a person confirmed for each root folder.
 */
export function MediaPathsStep({ arr, onSaved, kinds = RULE_KINDS }: { arr: Arr; onSaved: (names: string[], folders?: Arr["folders"]) => Promise<void>; kinds?: readonly string[] }) {
  const library = useLibraryConfig();
  if (library.status === "failed") return <ErrorBox error={library.error} />;
  if (library.status !== "ready") return <Loading />;
  const saved = library.value.kinds[0]?.items.find((entry) => entry.id === "library")?.item;
  return arr.found ? <FilledPaths arr={arr} saved={saved} onSaved={onSaved} /> : <Slots saved={saved} kinds={kinds} onSaved={(names) => void onSaved(names)} />;
}

function Slots({ saved, kinds, onSaved }: { saved: unknown; kinds: readonly string[]; onSaved: (names: string[]) => void }) {
  const item = (saved ?? {}) as Record<string, unknown>;
  const entries = entriesOf(item);
  const savedPath = (kind: string) => entries.find((entry) => entry.id === item[defaultKey(kind)])?.path ?? "";
  const first = kinds[0] ?? "";
  const [typed, setTyped] = useState<string[]>(() => kinds.map(savedPath));
  const [same, setSame] = useState<boolean[]>(() => kinds.map((kind, at) => at > 0 && savedPath(kind) !== "" && item[defaultKey(kind)] === item[defaultKey(first)]));
  const [refused, setRefused] = useState<SaveFieldError[]>([]);
  const save = useAction();
  const folders = kinds.map((_, at) => folderOf(same[at] ? (typed[0] ?? "") : (typed[at] ?? "")));
  const { checks, check } = useFolderCheck(folders);
  const nameOf = (folder: string) => entries.find((entry) => entry.path === folder)?.id ?? typedName(folder.split("/").at(-1) ?? "");
  // A folder a Media path already has overlaps nothing it is not already beside.
  const held = (folder: string) => entries.some((entry) => entry.path === folder);
  const ready = (kind: string, folder: string) =>
    folder !== "" && (folder === savedPath(kind) || (checks[folder]?.folder === true && !overlapOf(checks[folder], held(folder))));
  const allReady = kinds.every((kind, at) => ready(kind, folders[at] ?? ""));
  const unchanged = kinds.every((kind, at) => folders[at] === savedPath(kind));
  const type = (at: number, folder: string) => setTyped(typed.map((was, i) => (i === at ? folder : was)));
  const next = () => {
    const all = [...new Set([...entries.map((entry) => entry.id), ...folders.map(nameOf)])];
    if (unchanged) return onSaved(all);
    const added = [...new Set(folders)].filter((folder) => !entries.some((entry) => entry.path === folder)).map((folder) => ({ id: nameOf(folder), path: folder }));
    const defaults = Object.fromEntries(kinds.map((kind, at) => [defaultKey(kind), nameOf(folders[at] ?? "")]));
    const saving = { ...item, media_paths: [...(Array.isArray(item.media_paths) ? item.media_paths : []), ...added], ...defaults };
    setRefused([]);
    void save.run(
      () => saveSettings({ config: [{ kind: "library", id: "library", item: saving, was: saved }] }).catch(atFields(setRefused)),
      () => onSaved(all),
    );
  };
  const under = (folder: string) => {
    const id = nameOf(folder);
    return refused.filter((error) => error.field === `media_paths.${id}` || error.field.startsWith(`media_paths.${id}.`));
  };
  const placed = new Set(folders.flatMap((folder) => under(folder)));
  const elsewhere = refused.filter((error) => !placed.has(error));
  const plural = kinds.map(kindsWord);
  return (
    <FormHold>
      <div className="paths-step">
        <h2>
          Where your {listWords(plural)} live <Help tip="storage.downloads_apart" about="folders" />
        </h2>
        <div className="kind-slots" style={{ "--kinds": kinds.length } as CSSProperties}>
          {kinds.map((kind, at) => {
            const folder = folders[at] ?? "";
            const errors = under(folder);
            return (
              <section key={kind} className="kind-slot" data-kind={kind} aria-label={capitalized(kindsWord(kind))}>
                {/* The switch shares the heading's line, so every slot's input sits at one height. */}
                <div className="kind-slot-head">
                  <h3>
                    {capitalized(kindsWord(kind))} <span className="kind-slot-default">default</span>
                  </h3>
                  {at > 0 && (
                    <label className="check">
                      <Checkbox type="switch" on={same[at] ?? false} label={`Same folder as ${kindsWord(first)}`} onChange={(on) => setSame(same.map((was, i) => (i === at ? on : was)))} />{" "}
                      Same folder as {kindsWord(first)}
                    </label>
                  )}
                </div>
                <div className="kind-slot-folder">
                  <label htmlFor={`folder-${kind}`}>
                    <span>
                      Folder for {kindsWord(kind)} <RequiredMark when />
                    </span>
                  </label>
                  <span className="folder-field">
                    <input
                      id={`folder-${kind}`}
                      type="text"
                      className="text-long"
                      aria-label={`Folder for ${kindsWord(kind)}`}
                      autoFocus={at === 0}
                      spellCheck={false}
                      placeholder={`/media/${kindsWord(kind)}`}
                      disabled={same[at]}
                      value={same[at] ? (typed[0] ?? "") : (typed[at] ?? "")}
                      onChange={(event) => type(at, event.target.value)}
                      onBlur={() => check(folder)}
                    />
                    <BrowseFolder folder={folder} label={`Folder for ${kindsWord(kind)}`} disabled={same[at]} onPick={(picked) => type(at, picked)} />
                  </span>
                  {errors.map((error) => (
                    <FieldError key={error.field + error.message}>{error.message}</FieldError>
                  ))}
                  {errors.length === 0 && overlapOf(checks[folder], held(folder)) && <FieldError>{overlapOf(checks[folder], held(folder))}</FieldError>}
                </div>
                <p className="folder-state">
                  <FolderState folder={folder} check={checks[folder]} saved={folder !== "" && held(folder)} />
                </p>
                {folder !== "" && (
                  <p className="folder-name">
                    Name <code>{nameOf(folder)}</code>
                  </p>
                )}
              </section>
            );
          })}
        </div>
        <ItemErrors errors={elsewhere} fields={[]} />
        {save.error && refused.length === 0 && <ErrorBox error={save.error} />}
        <p className="actions">
          <SubmitButton disabled={!allReady || save.pending} onClick={next}>
            Save and scan
          </SubmitButton>
          <Help tip="storage.scan_reads_only" about="scan" />
          {!allReady && <span className="muted">Pick a folder {listWords(plural.map((kind) => `for ${kind}`))}</span>}
        </p>
      </div>
    </FormHold>
  );
}
