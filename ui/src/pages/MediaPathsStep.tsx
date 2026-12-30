// Setup's Media paths step: the table of Settings > Storage, with the root folders of Radarr and Sonarr filled in, and Next.
import { useState, type ReactNode } from "react";
import { anyLoading, ErrorBox, Loading, useLibraryConfig, useLoad, useMediaPaths } from "../common";
import { call } from "../api";
import { DraftProvider } from "../fields";
import { useFolderCheck } from "../folder-check";
import { folderAsked, overlapOf } from "../folder-mark";
import { folderTaken, pathsNow } from "../onboarding";
import { PageHead } from "../page-head";
import { lacking, libraryChanges } from "../placement-rules";
import { refusedFieldsOrThrow, saveSettings } from "../settings-save";
import { entriesOf, foldersConfirmed, libraryFilled, type Arr } from "../setup-arr";
import { StepButtons, useStepNext } from "../step-buttons";
import type { ConfigSchemaOutput, DownloadFolderListOutput, SaveFieldError } from "../types";
import { ItemErrors, MediaPaths, errorsAt, useDownloadChecks, useDownloadFolders, type SaidOfPath } from "./SettingsBlocks";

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
  const schema = useLoad("config_schema", () => call<ConfigSchemaOutput>("config_schema", {}), false);
  const waits = anyLoading(useMediaPaths(), schema);
  if (!waits && library.status === "ready" && downloads.known) return <Paths {...props} downloads={downloads.folders} saved={library.value.kinds[0]?.items.find((entry) => entry.id === "library")?.item} />;
  return <Waiting {...props}>{library.status === "failed" ? <ErrorBox error={library.error} /> : <Loading />}</Waiting>;
}

/** The step before its table can be drawn. */
function Waiting({ onNext, skip, children }: Pick<Props, "onNext" | "skip"> & { children: ReactNode }) {
  const next = useStepNext(onNext);
  return (
    <>
      <PageHead title="Media paths" />
      {children}
      <StepButtons next={next} now={{ given: false }} onNext={() => undefined} skip={skip} />
    </>
  );
}

/** What is filled in is saved by Next, and so is each change to it. With nothing filled in, each change saves at once, as in Settings. */
function Paths({ arr, saved, downloads, onSaved, onNext, onRemoved, skip }: Props & { saved: unknown; downloads?: DownloadFolderListOutput }) {
  const kept = (saved ?? {}) as Record<string, unknown>;
  const { item: filledIn, roots, filled } = libraryFilled(arr, kept, downloads);
  const [edited, setEdited] = useState<Record<string, unknown>>();
  const [refused, setRefused] = useState<SaveFieldError[]>([]);
  const next = useStepNext(onNext);
  const paths = entriesOf(edited ?? filledIn);
  const ids = paths.map((one) => one.id);
  const at = (folder: string) => paths.find((one) => one.path === folder);
  const { checks, recheck, copiesInto, waits } = useFolderCheck(paths.map((one) => one.path), paths.map(({ id, path, downloads }) => ({ id, path, download_folder: downloads })), (folder) => at(folder)?.id, false, (folder) => at(folder)?.downloads ?? "");
  const item = edited ?? filledIn;
  const folders = useDownloadChecks(item);
  const lacks = new Map((Array.isArray(item.media_paths) ? item.media_paths : []).map((one) => [one?.id, lacking(item, one ?? {})]));
  const held = edited || filled ? { item, from: filledIn, onChange: (now: Record<string, unknown>) => (setRefused([]), setEdited(now)) } : undefined;
  const changed = libraryChanges(filledIn, item).count;
  const placed = new Set(ids.flatMap((id) => refused.filter((error) => errorsAt([error], id).length > 0)));
  const said = (id: string): SaidOfPath => {
    const path = paths.find((one) => one.id === id)?.path;
    if (path === undefined) return {};
    const overlap = overlapOf(checks[path], false);
    const asked = folderAsked(path, checks[path], false);
    return {
      copies: copiesInto(path),
      failed: typeof asked === "object" && !asked.ok ? asked.reason : undefined,
      refused: [...(overlap ? [{ key: "path", why: overlap }] : []), ...errorsAt(refused, id)],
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
  if (waits || folders.waits) {
    return (
      <Waiting onNext={onNext} skip={skip}>
        <Loading />
      </Waiting>
    );
  }
  return (
    <div className="paths-step">
      <DraftProvider onSaved={() => undefined}>
        <MediaPaths page folders={folders} held={held} said={said} onRemoved={onRemoved} />
        <ItemErrors errors={refused.filter((error) => !placed.has(error))} fields={[]} />
        <StepButtons next={next} now={{ ...now, refused: now.refused || [...lacks.values()].some((keys) => keys.length > 0) }} onNext={() => next.press(apply)} note={changed > 0 && <span className="changed-count">{changed} changed</span>} skip={skip} />
      </DraftProvider>
    </div>
  );
}
