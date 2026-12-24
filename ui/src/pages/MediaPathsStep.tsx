import { FormHold } from "../form-hold";
import { useState, type CSSProperties, type ReactNode } from "react";
import { ColumnTable, type Columns } from "../columns";
import { ErrorBox, Loading, PathName, useAction, useLibraryConfig, useMediaPaths } from "../common";
import { FolderState, folderOf, overlapOf, useFolderCheck } from "../folder-check";
import { BrowseFolder } from "../folder-pick";
import { FieldError, RequiredMark } from "../fields";
import { Help } from "../help";
import { RULE_KINDS, defaultKey, kindsWord, libraryWithout } from "../placement-rules";
import { atFields, saveSettings } from "../settings-save";
import { Checkbox } from "../checkbox";
import { StepButtons, useStepNext } from "../step-buttons";
import type { Arr, SavedPath } from "../setup-arr";
import { FilledPaths } from "./FilledPaths";
import { ItemErrors, RemovePath } from "./SettingsBlocks";
import { TableRow } from "../table-row";
import type { SaveFieldError } from "../types";
import { capitalized, listWords, typedName } from "../words";

const SAVED: Columns = { name: "setup-saved-paths", widths: ["28%", null, "72px"], narrow: ["40%", null, "56px"] };

export const entriesOf = (item: Record<string, unknown>): SavedPath[] =>
  (Array.isArray(item.media_paths) ? item.media_paths : []).flatMap((entry: unknown) => {
    const { id, path } = (entry ?? {}) as Record<string, unknown>;
    return typeof id === "string" && typeof path === "string" ? [{ id, path }] : [];
  });

/**
 * Onboarding's Media paths step: the root folders Radarr and Sonarr have, or one folder for each kind's default, later
 * ones able to share the first's. `kinds` is the list of kinds, so a third adds a slot and nothing else. Next saves them,
 * then `onSaved` is given the names saved, and what a person confirmed for each root folder; `onNext` opens the following
 * step. `onRemoved` is given a Media path taken out of the Library.
 */
export function MediaPathsStep(props: {
  arr: Arr;
  onSaved: (names: string[], folders?: Arr["folders"]) => Promise<void>;
  onNext: () => void;
  onRemoved: (id: string) => void;
  skip: ReactNode;
  kinds?: readonly string[];
}) {
  const { arr, kinds = RULE_KINDS } = props;
  const library = useLibraryConfig();
  if (library.status === "failed") return <ErrorBox error={library.error} />;
  if (library.status !== "ready") return <Loading />;
  const saved = library.value.kinds[0]?.items.find((entry) => entry.id === "library")?.item;
  return arr.found ? <FilledPaths {...props} saved={saved} /> : <Slots {...props} saved={saved} kinds={kinds} />;
}

/** Remove for a Media path the Library has, saved at once. `onRemoved` is given the Library without it. */
export function RemoveSaved({ id, saved, onRemoved }: { id: string; saved: unknown; onRemoved: (library: Record<string, unknown>) => void }) {
  const media = useMediaPaths();
  const item = (saved ?? {}) as Record<string, unknown>;
  const status = media.status === "ready" ? media.value.media_paths.find((path) => path.media_path_id === id) : undefined;
  return (
    <RemovePath
      id={id}
      named=""
      others={entriesOf(item).filter((other) => other.id !== id)}
      defaultOf={RULE_KINDS.filter((kind) => item[defaultKey(kind)] === id)}
      status={status}
      onRemove={async (defaults) => {
        const library = libraryWithout(item, id, defaults);
        await saveSettings({ config: [{ kind: "library", id: "library", item: library, was: saved }] });
        onRemoved(library);
      }}
    />
  );
}

type SlotsProps = { saved: unknown; kinds: readonly string[]; onSaved: (names: string[]) => Promise<void>; onNext: () => void; onRemoved: (id: string) => void; skip: ReactNode };

function Slots({ saved, kinds, onSaved, onNext, onRemoved, skip }: SlotsProps) {
  const item = (saved ?? {}) as Record<string, unknown>;
  const entries = entriesOf(item);
  const savedPath = (kind: string) => entries.find((entry) => entry.id === item[defaultKey(kind)])?.path ?? "";
  const first = kinds[0] ?? "";
  const [typed, setTyped] = useState<string[]>(() => kinds.map(savedPath));
  const [same, setSame] = useState<boolean[]>(() => kinds.map((kind, at) => at > 0 && savedPath(kind) !== "" && item[defaultKey(kind)] === item[defaultKey(first)]));
  const [refused, setRefused] = useState<SaveFieldError[]>([]);
  const save = useAction();
  const next = useStepNext(onNext);
  const folders = kinds.map((_, at) => folderOf(same[at] ? (typed[0] ?? "") : (typed[at] ?? "")));
  const { checks, check, recheck } = useFolderCheck(folders);
  const nameOf = (folder: string) => entries.find((entry) => entry.path === folder)?.id ?? typedName(folder.split("/").at(-1) ?? "");
  // A folder a Media path already has overlaps nothing it is not already beside.
  const held = (folder: string) => entries.some((entry) => entry.path === folder);
  const picked = folders.every((folder) => folder !== "");
  const unchanged = kinds.every((kind, at) => folders[at] === savedPath(kind));
  const type = (at: number, folder: string) => setTyped(typed.map((was, i) => (i === at ? folder : was)));
  /** A slot that had the removed folder shows the Default picked in its place. */
  const removed = ({ id, path }: SavedPath, library: Record<string, unknown>) => {
    const now = kinds.map((kind) => library[defaultKey(kind)]);
    const had = kinds.map((_, at) => folders[at] === path);
    setTyped((all) => all.map((was, at) => (had[at] ? (entriesOf(library).find((entry) => entry.id === now[at])?.path ?? "") : was)));
    setSame((all) => all.map((was, at) => (had[at] ? at > 0 && now[at] === now[0] : was)));
    onRemoved(id);
  };
  const apply = async () => {
    if (!(await recheck([...new Set(folders)].filter((folder) => !held(folder))))) return false;
    const all = [...new Set([...entries.map((entry) => entry.id), ...folders.map(nameOf)])];
    if (unchanged) return save.run(() => onSaved(all));
    const added = [...new Set(folders)].filter((folder) => !entries.some((entry) => entry.path === folder)).map((folder) => ({ id: nameOf(folder), path: folder }));
    const defaults = Object.fromEntries(kinds.map((kind, at) => [defaultKey(kind), nameOf(folders[at] ?? "")]));
    const saving = { ...item, media_paths: [...(Array.isArray(item.media_paths) ? item.media_paths : []), ...added], ...defaults };
    setRefused([]);
    return save.run(async () => {
      await saveSettings({ config: [{ kind: "library", id: "library", item: saving, was: saved }] }).catch(atFields(setRefused));
      await onSaved(all);
    });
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
        {entries.length > 0 && (
          <ColumnTable columns={SAVED} className="saved-paths">
            <thead>
              <TableRow rowStyle="head">
                <th>Media path</th>
                <th>Folder</th>
                <th />
              </TableRow>
            </thead>
            <tbody>
              {entries.map((entry) => (
                <TableRow key={entry.id} rowStyle="plain">
                  <td>{entry.id}</td>
                  <td>
                    <PathName path={entry.path} />
                  </td>
                  <td className="row-actions">
                    <RemoveSaved id={entry.id} saved={saved} onRemoved={(library) => removed(entry, library)} />
                  </td>
                </TableRow>
              ))}
            </tbody>
          </ColumnTable>
        )}
        <ItemErrors errors={elsewhere} fields={[]} />
        {save.error && refused.length === 0 && <ErrorBox error={save.error} />}
        <StepButtons
          next={next}
          disabled={!picked}
          onNext={() => next.press(apply)}
          note={picked ? <Help tip="storage.scan_reads_only" about="Next" /> : <span className="muted">Pick a folder {listWords(plural.map((kind) => `for ${kind}`))}</span>}
          skip={skip}
        />
      </div>
    </FormHold>
  );
}
