// The Media paths step once Radarr or Sonarr answered: their root folders, each with the same folder as Bowerbird sees it.
import { useState, type ReactNode } from "react";
import { BinButton } from "../bin";
import { ButtonSecondary } from "../button";
import { ColumnTable, Th, type Columns } from "../columns";
import { ErrorBox, useAction } from "../common";
import { FieldError } from "../fields";
import { FolderState, folderOf, overlapOf, useFolderCheck } from "../folder-check";
import { BrowseFolder } from "../folder-pick";
import { FormHold } from "../form-hold";
import { Help } from "../help";
import { defaultKey, kindsWord } from "../placement-rules";
import { atFields, saveSettings } from "../settings-save";
import { folderNames, folderRows, foldersConfirmed, libraryWith, usualFolder, type Arr } from "../setup-arr";
import { StepButtons, useStepNext } from "../step-buttons";
import { TableRow } from "../table-row";
import type { Kind, SaveFieldError } from "../types";
import { countOf } from "../words";
import { ARR_SOURCES } from "./ImportStep";
import { RemoveSaved, entriesOf } from "./MediaPathsStep";
import { ItemErrors } from "./SettingsBlocks";

const COLUMNS: Columns = { name: "setup-paths", widths: ["28%", null, "150px", "200px", "72px"], narrow: ["22%", null, "110px", "120px", "56px"] };
const KINDS: Kind[] = ["film", "show"];

export function FilledPaths(props: {
  arr: Arr;
  saved: unknown;
  onSaved: (names: string[], folders: Arr["folders"]) => Promise<void>;
  onNext: () => void;
  onRemoved: (id: string) => void;
  skip: ReactNode;
}) {
  const { arr, saved, onSaved, onRemoved } = props;
  const item = (saved ?? {}) as Record<string, unknown>;
  const entries = entriesOf(item);
  const [rows, setRows] = useState(() => folderRows(arr, entries));
  const [usually, setUsually] = useState<Partial<Record<Kind, number>>>({});
  const [refused, setRefused] = useState<SaveFieldError[]>([]);
  const save = useAction();
  const next = useStepNext(props.onNext);
  const folders = rows.map((row) => folderOf(row.folder));
  const { checks, check, recheck } = useFolderCheck(folders);
  const names = folderNames(folders, entries);
  const held = (folder: string) => entries.some((entry) => entry.path === folder);
  // By row, so a default follows its folder while it is typed.
  const usual = (kind: Kind) => folders[usually[kind] ?? -1] ?? folderOf(usualFolder(kind, rows, item, entries) ?? "");
  const picked = rows.length > 0 && folders.every((folder) => folder !== "");
  const errorsOf = (folder: string) => {
    const id = names.get(folder);
    return refused.filter((error) => error.field === `media_paths.${id}` || error.field.startsWith(`media_paths.${id}.`));
  };
  const placed = new Set(folders.flatMap(errorsOf));
  const apply = async () => {
    if (!(await recheck([...new Set(folders)].filter((folder) => !held(folder))))) return false;
    setRefused([]);
    const library = libraryWith(item, folders, names, { film: usual("film"), show: usual("show") });
    const all = [...new Set([...entries.map((entry) => entry.id), ...folders.map((folder) => names.get(folder) ?? "")])];
    return save.run(async () => {
      await saveSettings({ config: [{ kind: "library", id: "library", item: library, was: saved }] }).catch(atFields(setRefused));
      await onSaved(
        all,
        foldersConfirmed(
          rows.map((row, at) => ({ ...row, folder: folders[at] ?? "" })),
          names,
        ),
      );
    });
  };
  const type = (at: number, folder: string) => setRows(rows.map((row, each) => (each === at ? { ...row, folder } : row)));
  const remove = (gone: (at: number) => boolean) => {
    setRows(rows.filter((_, at) => !gone(at)));
    setUsually({});
  };
  return (
    <FormHold>
      <div className="paths-step">
        <ColumnTable columns={COLUMNS} className="stack import-table">
          <thead>
            <TableRow rowStyle="head">
              <th>In Radarr and Sonarr</th>
              <Th tip="library.media_paths.path">Folder</Th>
              <th>State</th>
              <th>Name</th>
              <th />
            </TableRow>
          </thead>
          <tbody>
            {rows.map((row, at) => {
              const folder = folders[at] ?? "";
              const errors = errorsOf(folder);
              const label = `Folder for ${row.from?.path ?? `row ${at + 1}`}`;
              return (
                <TableRow key={at} rowStyle="plain">
                  <td>
                    {row.from && (
                      <span>
                        <code>{row.from.path}</code>
                        <span className="cell-note">
                          {ARR_SOURCES.find(({ source }) => source === row.from?.source)?.name} · {countOf(row.from.titles, "Title")}
                        </span>
                      </span>
                    )}
                  </td>
                  <td data-label="Folder">
                    <span className="folder-field">
                      <input type="text" className="text-long" aria-label={label} spellCheck={false} value={row.folder} onChange={(event) => type(at, event.target.value)} onBlur={() => check(folder)} />
                      <BrowseFolder folder={folder} label={label} onPick={(picked) => type(at, picked)} />
                    </span>
                    {errors.map((error) => (
                      <FieldError key={error.field + error.message}>{error.message}</FieldError>
                    ))}
                    {errors.length === 0 && overlapOf(checks[folder], held(folder)) && <FieldError>{overlapOf(checks[folder], held(folder))}</FieldError>}
                  </td>
                  <td data-label="State">
                    <span>
                      <FolderState folder={folder} check={checks[folder]} saved={held(folder)} />
                    </span>
                  </td>
                  <td data-label="Name">
                    <code>{names.get(folder)}</code>
                  </td>
                  <td className="row-actions">
                    {held(folder) ? (
                      <RemoveSaved
                        id={names.get(folder) ?? ""}
                        saved={saved}
                        onRemoved={() => {
                          remove((each) => folders[each] === folder);
                          onRemoved(names.get(folder) ?? "");
                        }}
                      />
                    ) : (
                      <BinButton what={`folder ${folder}`} word="Remove" remove onDelete={() => remove((each) => each === at)} />
                    )}
                  </td>
                </TableRow>
              );
            })}
          </tbody>
        </ColumnTable>
        <p className="actions import-add">
          <ButtonSecondary onClick={() => setRows([...rows, { folder: "" }])}>Add</ButtonSecondary>
        </p>
        <div className="import-defaults">
          {KINDS.map((kind) => (
            <label key={kind} className="field-over">
              <span className="tone-info">
                Default for {kindsWord(kind)} <Help tip={`library.${defaultKey(kind)}`} about={`Default for ${kindsWord(kind)}`} />
              </span>
              <select value={folders.indexOf(usual(kind))} onChange={(event) => setUsually({ ...usually, [kind]: Number(event.target.value) })}>
                {folders.map((folder, at) => folders.indexOf(folder) === at && names.has(folder) && (
                  <option key={folder} value={at}>
                    {names.get(folder)}
                  </option>
                ))}
              </select>
            </label>
          ))}
        </div>
        <ItemErrors errors={refused.filter((error) => !placed.has(error))} fields={[]} />
        {save.error && refused.length === 0 && <ErrorBox error={save.error} />}
        <StepButtons next={next} disabled={!picked} onNext={() => next.press(apply)} note={<Help tip="storage.scan_reads_only" about="Next" />} skip={props.skip} />
      </div>
    </FormHold>
  );
}
