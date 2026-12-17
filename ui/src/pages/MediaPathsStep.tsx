import { useEffect, useRef, useState, type CSSProperties } from "react";
import { call } from "../api";
import { ErrorBox, Loading, toOperationError, useAction, useLibraryConfig } from "../common";
import { FieldError, RequiredMark } from "../fields";
import { Help } from "../help";
import { RULE_KINDS, defaultKey, kindsWord } from "../placement-rules";
import { Link } from "../router";
import { Switch } from "../switch";
import { ItemErrors } from "./SettingsBlocks";
import type { MediaPathCheckOutput, SaveFieldError, SettingsSaveOutput } from "../types";
import { FOLDER_STATE_LABEL, PLACEMENT_METHOD_LABEL, PLACEMENT_METHOD_WORDS, capitalized, listWords, typedName } from "../words";

/** How long typing rests before the folder is checked. */
const PAUSE = 400;

/** A check's answer, or `failed` when the call itself failed and nothing was learned about the folder. */
type Check = MediaPathCheckOutput & { failed?: boolean };

type Entry = { id: string; path: string };

const entriesOf = (item: Record<string, unknown>): Entry[] =>
  (Array.isArray(item.media_paths) ? item.media_paths : []).flatMap((entry: unknown) => {
    const { id, path } = (entry ?? {}) as Record<string, unknown>;
    return typeof id === "string" && typeof path === "string" ? [{ id, path }] : [];
  });

/** A folder as typed, without a trailing `/`. */
const folderOf = (typed: string) => typed.trim().replace(/(?<=.)\/+$/, "");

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
  const [checks, setChecks] = useState<Record<string, Check>>({});
  const [refused, setRefused] = useState<SaveFieldError[]>([]);
  const save = useAction();
  const folders = kinds.map((_, at) => folderOf(same[at] ? (typed[0] ?? "") : (typed[at] ?? "")));
  // Folders in flight or found, so the pause and leaving the field ask once. A folder not found
  // is dropped: made on the host after "No folder", the next pause or blur finds it.
  const asked = useRef(new Set<string>());
  const check = (folder: string) => {
    if (folder === "" || asked.current.has(folder)) return;
    asked.current.add(folder);
    const answered = (answer: Check) => {
      if (!answer.folder) asked.current.delete(folder);
      setChecks((was) => ({ ...was, [folder]: answer }));
    };
    void call<MediaPathCheckOutput>("media_path_check", { path: folder }).then(answered, (error: unknown) =>
      answered({ folder: false, failed: true, error: toOperationError(error).message }),
    );
  };
  useEffect(() => {
    const timer = setTimeout(() => folders.forEach(check), PAUSE);
    return () => clearTimeout(timer);
  }, [folders.join("\n")]);
  const nameOf = (folder: string) => entries.find((entry) => entry.path === folder)?.id ?? typedName(folder.split("/").at(-1) ?? "");
  const ready = (kind: string, folder: string) => folder !== "" && (folder === savedPath(kind) || checks[folder]?.folder === true);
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
    <div className="paths-step">
      <h2>Where your {listWords(plural)} live</h2>
      <p>
        Pick {listWords(plural.map((kind, at) => `${at === 0 ? "the folder" : "the one"} that holds your ${kind}`))}. They can be the same folder. Bowerbird
        files new downloads into them.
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
              </label>
              <p className="folder-state">
                <FolderState folder={folder} check={checks[folder]} saved={folder !== "" && folder === savedPath(kind)} />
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
      <div className="promise">
        <strong>Nothing already there is touched.</strong>
        <p>Adding a folder only reads it. Bowerbird never moves, renames or deletes the files already in it. New downloads go in beside them.</p>
      </div>
      <p>
        Folders for stand-up, documentaries or kids: add them after setup in <Link to="/settings/library">Settings › Library</Link>.
      </p>
      <ItemErrors errors={elsewhere} fields={[]} />
      {save.error && <ErrorBox error={save.error} />}
      <p className="actions">
        <button type="button" className="primary" disabled={!allReady || save.pending} onClick={next}>
          Next
        </button>
        {!allReady && <span className="muted">Pick a folder {listWords(plural.map((kind) => `for ${kind}`))}</span>}
      </p>
    </div>
  );
}

/** Not picked, the check's word and the first method, or a saved folder's Found while its check is out. */
function FolderState({ folder, check, saved }: { folder: string; check?: Check; saved: boolean }) {
  if (folder === "") return <>{FOLDER_STATE_LABEL.unpicked}</>;
  if (!check) return <>{saved ? FOLDER_STATE_LABEL.found : FOLDER_STATE_LABEL.checking}</>;
  if (check.failed) return <Worded word={FOLDER_STATE_LABEL.failed} tip={check.error ?? undefined} />;
  if (!check.folder) return <Worded word={FOLDER_STATE_LABEL.missing} tip={check.error ?? undefined} />;
  if (check.found?.read_only) return <Worded word={FOLDER_STATE_LABEL.read_only} />;
  if (check.error) return <Worded word={FOLDER_STATE_LABEL.failed} tip={check.error} />;
  const method = check.found?.methods[0];
  if (!method) return <>{FOLDER_STATE_LABEL.found}</>;
  return (
    <>
      {FOLDER_STATE_LABEL.found} · {PLACEMENT_METHOD_LABEL[method]}
      <Help text={PLACEMENT_METHOD_WORDS[method]} about={`${PLACEMENT_METHOD_LABEL[method]} in ${folder}`} />
    </>
  );
}

/** A state word that keeps nothing from the step, its cause behind a mark. */
function Worded({ word, tip }: { word: string; tip?: string }) {
  return (
    <span className="trouble">
      {word}
      {tip && <Help text={tip} about={word} />}
    </span>
  );
}
