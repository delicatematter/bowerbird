// The folder check onboarding's Media paths step and the Add Media path dialog share (#2604).
import { useEffect, useRef, useState } from "react";
import { call } from "./api";
import { toOperationError } from "./common";
import { Help } from "./help";
import type { MediaPathCheckOutput } from "./types";
import { FOLDER_STATE_LABEL, PLACEMENT_METHOD_LABEL, PLACEMENT_METHOD_WORDS } from "./words";

/** How long typing rests before the folder is checked. */
const PAUSE = 400;

/** A check's answer, or `failed` when the call itself failed and nothing was learned about the folder. */
export type Check = MediaPathCheckOutput & { failed?: boolean };

/** A folder as typed, without a trailing `/`. */
export const folderOf = (typed: string) => typed.trim().replace(/(?<=.)\/+$/, "");

/** What a Media path at the folder would overlap, as its field takes it. A saved folder overlaps nothing it is already beside. */
export const overlapOf = (check: Check | undefined, saved: boolean) => (saved ? undefined : (check?.overlaps ?? undefined));

/** Each of `folders` checked once typing rests; `check` asks at once, as leaving the field does. */
export function useFolderCheck(folders: string[], moving?: string) {
  const [checks, setChecks] = useState<Record<string, Check>>({});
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
    void call<MediaPathCheckOutput>("media_path_check", { path: folder, media_path_id: moving }).then(answered, (error: unknown) =>
      answered({ folder: false, failed: true, error: toOperationError(error).message }),
    );
  };
  useEffect(() => {
    const timer = setTimeout(() => folders.forEach(check), PAUSE);
    return () => clearTimeout(timer);
  }, [folders.join("\n")]);
  return { checks, check };
}

/** Not picked, the check's word and the first method, or a saved folder's Found while its check is out. */
export function FolderState({ folder, check, saved }: { folder: string; check?: Check; saved: boolean }) {
  if (folder === "") return <>{FOLDER_STATE_LABEL.unpicked}</>;
  if (!check) return <>{saved ? FOLDER_STATE_LABEL.found : FOLDER_STATE_LABEL.checking}</>;
  if (overlapOf(check, saved)) return <Worded word={FOLDER_STATE_LABEL.overlaps} />;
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
