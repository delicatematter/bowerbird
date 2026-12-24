// Setup's Media paths step: the board of Settings > Storage, with the root folders of Radarr and Sonarr filled in, and Next.
import { useState, type ReactNode } from "react";
import { ErrorBox, KindMark, Loading, PathName, useLibraryConfig } from "../common";
import { DraftProvider, FieldError } from "../fields";
import { filesystemOf, withFilesystems } from "../filesystem-probe";
import { FolderState, folderFine, folderOf, overlapOf, useFolderCheck } from "../folder-check";
import { PageHead } from "../page-head";
import { libraryChanges } from "../placement-rules";
import { refusedFieldsOrThrow, saveSettings } from "../settings-save";
import { entriesOf, foldersConfirmed, libraryFilled, type Arr, type RootFolder } from "../setup-arr";
import { StepButtons, useStepNext } from "../step-buttons";
import type { SaveFieldError } from "../types";
import { wholeCountOf } from "../words";
import { ARR_SOURCES } from "./ImportStep";
import { ItemErrors, MediaPaths, type SaidOfPath } from "./SettingsBlocks";

type Props = {
  arr: Arr;
  /** Given the names saved and, after an import, the Media path of each root folder. */
  onSaved: (names: string[], folders?: Arr["folders"]) => Promise<void>;
  onNext: () => void;
  /** Given a Media path taken out of the saved Library. */
  onRemoved: (id: string) => void;
  skip: ReactNode;
};

export function MediaPathsStep(props: Props) {
  const library = useLibraryConfig();
  if (library.status === "ready") return <Paths {...props} saved={library.value.kinds[0]?.items.find((entry) => entry.id === "library")?.item} />;
  return (
    <>
      <PageHead title="Media paths" />
      {library.status === "failed" ? <ErrorBox error={library.error} /> : <Loading />}
    </>
  );
}

/** What Radarr or Sonarr has in a root folder, and its path there where it is another than here. */
function Theirs({ root, folder }: { root: RootFolder; folder: string }) {
  return (
    <span className="kind media-holds">
      <KindMark kind={root.kind} decorative />
      {ARR_SOURCES.find(({ source }) => source === root.source)?.name}
      {folderOf(root.path) !== folder && <PathName path={root.path} />} · {wholeCountOf(root.titles, root.kind)}
    </span>
  );
}

/** What is filled in is saved by Next, and so is each change to it. With nothing filled in, each change saves at once, as in Settings. */
function Paths({ arr, saved, onSaved, onNext, onRemoved, skip }: Props & { saved: unknown }) {
  const kept = (saved ?? {}) as Record<string, unknown>;
  const { item: filledIn, roots, filled } = libraryFilled(arr, kept);
  const [edited, setEdited] = useState<Record<string, unknown>>();
  const [refused, setRefused] = useState<SaveFieldError[]>([]);
  const next = useStepNext(onNext);
  const paths = entriesOf(edited ?? filledIn);
  const ids = paths.map((one) => one.id);
  const { checks, recheck } = useFolderCheck(paths.map((one) => one.path), (folder) => paths.find((one) => one.path === folder)?.id);
  // In both, so a filesystem found is no change of a person's.
  const from = withFilesystems(filledIn, checks);
  const item = withFilesystems(edited ?? filledIn, checks);
  const held = edited || filled ? { item, from, onChange: (now: Record<string, unknown>) => (setRefused([]), setEdited(now)) } : undefined;
  const changed = libraryChanges(from, item).count;
  const errorsOf = (id: string) => refused.filter((error) => error.field === `media_paths.${id}` || error.field.startsWith(`media_paths.${id}.`));
  const placed = new Set(ids.flatMap(errorsOf));
  const said = (id: string): SaidOfPath => {
    const path = paths.find((one) => one.id === id)?.path;
    if (path === undefined) return {};
    const theirs = roots.filter((root) => root.id === id);
    const overlap = overlapOf(checks[path], false);
    const errors = [...new Set([...(overlap ? [overlap] : []), ...errorsOf(id).map((error) => error.message)])];
    return {
      state: <FolderState folder={path} check={checks[path]} saved={false} />,
      filesystem: folderFine(checks[path]) ? filesystemOf(item, id) : undefined,
      theirs: theirs.length > 0 ? theirs.map((root) => <Theirs key={`${root.source} ${root.path}`} root={root} folder={path} />) : undefined,
      refused: errors.length > 0 ? errors.map((error) => <FieldError key={error}>{error}</FieldError>) : undefined,
    };
  };
  const apply = async () => {
    const answers = await recheck(paths.map((one) => one.path));
    if (Object.values(answers).some((answer) => !answer.folder || overlapOf(answer, false))) return false;
    const fields = held ? await saveSettings({ config: [{ kind: "library", id: "library", item: withFilesystems(item, answers), was: saved }] }).then(() => [], refusedFieldsOrThrow) : [];
    setRefused(fields);
    if (fields.length > 0) return false;
    await onSaved(ids, arr.found && foldersConfirmed(roots, ids));
    return true;
  };
  return (
    <div className="paths-step">
      <DraftProvider onSaved={() => undefined}>
        <MediaPaths page held={held} said={said} onRemoved={onRemoved} />
        <ItemErrors errors={refused.filter((error) => !placed.has(error))} fields={[]} />
        {/* In the form, so a refused folder holds Next. */}
        <StepButtons next={next} disabled={paths.length === 0} onNext={() => next.press(apply)} note={changed > 0 && <span className="changed-count">{changed} changed</span>} skip={skip} />
      </DraftProvider>
    </div>
  );
}
