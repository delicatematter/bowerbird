// Setup's Media paths step: the board of Settings > Storage, with the root folders of Radarr and Sonarr filled in, and Next.
import { useState, type ReactNode } from "react";
import { ErrorBox, KindMark, Loading, PathName, useLibraryConfig } from "../common";
import { DraftProvider, FieldError } from "../fields";
import { FolderMark, folderOf, useFolderCheck } from "../folder-check";
import { overlapOf } from "../folder-mark";
import { folderTaken, pathsNow } from "../onboarding";
import { PageHead } from "../page-head";
import { lacking, libraryChanges } from "../placement-rules";
import { refusedFieldsOrThrow, saveSettings } from "../settings-save";
import { entriesOf, foldersConfirmed, libraryFilled, type Arr, type RootFolder } from "../setup-arr";
import { StepButtons, useStepNext } from "../step-buttons";
import type { DownloadFolderListOutput, SaveFieldError } from "../types";
import { LACKS, wholeCountOf } from "../words";
import { ARR_SOURCES } from "./ImportStep";
import { ItemErrors, MediaPaths, useDownloadFolders, type SaidOfPath } from "./SettingsBlocks";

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
  const downloads = useDownloadFolders();
  const next = useStepNext(props.onNext);
  if (library.status === "ready" && downloads.known) return <Paths {...props} downloads={downloads.folders} asked={downloads.asked} saved={library.value.kinds[0]?.items.find((entry) => entry.id === "library")?.item} />;
  return (
    <>
      <PageHead title="Media paths" />
      {library.status === "failed" ? <ErrorBox error={library.error} /> : <Loading />}
      <StepButtons next={next} now={{ given: false }} onNext={() => undefined} skip={props.skip} />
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
function Paths({ arr, saved, downloads, asked, onSaved, onNext, onRemoved, skip }: Props & { saved: unknown; downloads?: DownloadFolderListOutput; /** A download client is set. */ asked: boolean }) {
  const kept = (saved ?? {}) as Record<string, unknown>;
  const { item: filledIn, roots, filled } = libraryFilled(arr, kept, downloads);
  const [edited, setEdited] = useState<Record<string, unknown>>();
  const [refused, setRefused] = useState<SaveFieldError[]>([]);
  const next = useStepNext(onNext);
  const paths = entriesOf(edited ?? filledIn);
  const ids = paths.map((one) => one.id);
  const at = (folder: string) => paths.find((one) => one.path === folder);
  const { checks, recheck, copiesInto } = useFolderCheck(paths.map((one) => one.path), (folder) => at(folder)?.id, false, (folder) => at(folder)?.downloads ?? "");
  const item = edited ?? filledIn;
  const lacks = new Map((Array.isArray(item.media_paths) ? item.media_paths : []).map((one) => [one?.id, lacking(item, one ?? {}, asked)]));
  const held = edited || filled ? { item, from: filledIn, onChange: (now: Record<string, unknown>) => (setRefused([]), setEdited(now)) } : undefined;
  const changed = libraryChanges(filledIn, item).count;
  const errorsOf = (id: string) => refused.filter((error) => error.field === `media_paths.${id}` || error.field.startsWith(`media_paths.${id}.`));
  const placed = new Set(ids.flatMap(errorsOf));
  const said = (id: string): SaidOfPath => {
    const path = paths.find((one) => one.id === id)?.path;
    if (path === undefined) return {};
    const theirs = roots.filter((root) => root.id === id);
    const overlap = overlapOf(checks[path], false);
    const errors = [...new Set([...(overlap ? [overlap] : []), ...(lacks.get(id) ?? []).map((key) => LACKS[key]), ...errorsOf(id).map((error) => error.message)])];
    return {
      copies: copiesInto(path),
      state: <FolderMark folder={path} check={checks[path]} saved={false} />,
      theirs: theirs.length > 0 ? theirs.map((root) => <Theirs key={`${root.source} ${root.path}`} root={root} folder={path} />) : undefined,
      refused: errors.length > 0 ? errors.map((error) => <FieldError key={error}>{error}</FieldError>) : undefined,
    };
  };
  const now = pathsNow(paths.map((one) => checks[one.path]));
  const apply = async () => {
    const answers = await recheck(paths.map((one) => one.path));
    if (!Object.values(answers).every(folderTaken)) return false;
    const fields = held ? await saveSettings({ config: [{ kind: "library", id: "library", item, was: saved }] }).then(() => [], refusedFieldsOrThrow) : [];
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
        <StepButtons next={next} now={{ ...now, refused: now.refused || [...lacks.values()].some((keys) => keys.length > 0) }} onNext={() => next.press(apply)} note={changed > 0 && <span className="changed-count">{changed} changed</span>} skip={skip} />
      </DraftProvider>
    </div>
  );
}
