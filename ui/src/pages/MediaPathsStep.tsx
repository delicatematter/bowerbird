import { FormHold, SubmitButton } from "../form-hold";
import { useState, type CSSProperties } from "react";
import { call } from "../api";
import { ErrorBox, Loading, useAction, useLibraryConfig } from "../common";
import { FolderState, folderOf, overlapOf, useFolderCheck } from "../folder-check";
import { FieldError, RequiredMark } from "../fields";
import { Help } from "../help";
import { RULE_KINDS, defaultKey, kindsWord } from "../placement-rules";
import { Link } from "../router";
import { Switch } from "../switch";
import { ItemErrors, MediaPathPromise } from "./SettingsBlocks";
import type { SaveFieldError, SettingsSaveOutput } from "../types";
import { capitalized, listWords, typedName } from "../words";

type Entry = { id: string; path: string };

const entriesOf = (item: Record<string, unknown>): Entry[] =>
  (Array.isArray(item.media_paths) ? item.media_paths : []).flatMap((entry: unknown) => {
    const { id, path } = (entry ?? {}) as Record<string, unknown>;
    return typeof id === "string" && typeof path === "string" ? [{ id, path }] : [];
  });

/**
 * Onboarding's Media paths step: one folder for each kind's default, later ones able to share the first's (#2519).
 * `kinds` is the list of kinds, so a third adds a slot and nothing else.
 */
export function MediaPathsStep({ onNext, kinds = RULE_KINDS }: { onNext: () => void; kinds?: readonly string[] }) {
  const library = useLibraryConfig();
  if (library.status === "failed") return <ErrorBox error={library.error} />;
  if (library.status !== "ready") return <Loading />;
  const file = library.value.kinds[0]?.items.find((entry) => entry.id === "library");
  const item = (file?.item ?? {}) as Record<string, unknown>;
  return <Slots item={item} kinds={kinds} onNext={onNext} />;
}

function Slots({ item, kinds, onNext }: { item: Record<string, unknown>; kinds: readonly string[]; onNext: () => void }) {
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
  const next = () => {
    if (unchanged) return onNext();
    const added = [...new Set(folders)].filter((folder) => !entries.some((entry) => entry.path === folder)).map((folder) => ({ id: nameOf(folder), path: folder }));
    const defaults = Object.fromEntries(kinds.map((kind, at) => [defaultKey(kind), nameOf(folders[at] ?? "")]));
    const saving = { ...item, media_paths: [...(Array.isArray(item.media_paths) ? item.media_paths : []), ...added], ...defaults };
    setRefused([]);
    void save.run(
      () => call<SettingsSaveOutput>("settings_save", { values: {}, reset: [], config: [{ kind: "library", id: "library", item: saving }], secrets: {} }),
      (saved) => (saved.errors.length > 0 ? setRefused(saved.errors) : onNext()),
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
        <h2>Where your {listWords(plural)} live</h2>
        <p>
          Pick {listWords(plural.map((kind, at) => `${at === 0 ? "the folder" : "the one"} that holds your ${kind}`))}. They can be the same folder. Bowerbird
          files new downloads into them. Keep qBittorrent's downloads outside them. <Help tip="storage.downloads_apart" about="downloads outside them" />
        </p>
        <ol className="placement-order">
          <li>A {listWords(kinds, "or")} is added</li>
          <li>Folders for a Tag, such as stand-up, are tried first</li>
          <li>None fits: it goes to its default below</li>
        </ol>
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
                      <Switch on={same[at] ?? false} label={`Same folder as ${kindsWord(first)}`} onChange={(on) => setSame(same.map((was, i) => (i === at ? on : was)))} />{" "}
                      Same folder as {kindsWord(first)}
                    </label>
                  )}
                </div>
                <label className={errors.length > 0 ? "invalid" : undefined}>
                  <span>
                    Folder for {kindsWord(kind)} <RequiredMark when />
                  </span>
                  <input
                    type="text"
                    aria-label={`Folder for ${kindsWord(kind)}`}
                    autoFocus={at === 0}
                    spellCheck={false}
                    placeholder={`/media/${kindsWord(kind)}`}
                    disabled={same[at]}
                    value={same[at] ? (typed[0] ?? "") : (typed[at] ?? "")}
                    onChange={(event) => setTyped(typed.map((was, i) => (i === at ? event.target.value : was)))}
                    onBlur={() => check(folder)}
                  />
                  {errors.map((error) => (
                    <FieldError key={error.field + error.message}>{error.message}</FieldError>
                  ))}
                  {errors.length === 0 && overlapOf(checks[folder], held(folder)) && <FieldError>{overlapOf(checks[folder], held(folder))}</FieldError>}
                </label>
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
        <MediaPathPromise />
        <p>
          Folders for stand-up, documentaries or kids: add them after setup in <Link to="/settings/storage">Settings › Library</Link>.
        </p>
        <ItemErrors errors={elsewhere} fields={[]} />
        {save.error && <ErrorBox error={save.error} />}
        <p className="actions">
          <SubmitButton disabled={!allReady || save.pending} onClick={next}>
            Next
          </SubmitButton>
          {!allReady && <span className="muted">Pick a folder {listWords(plural.map((kind) => `for ${kind}`))}</span>}
        </p>
      </div>
    </FormHold>
  );
}
