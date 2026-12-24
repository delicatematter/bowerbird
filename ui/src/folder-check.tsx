// The folder check onboarding's Media paths step and the Media path dialog share.
import { useEffect, useRef, useState } from "react";
import { call } from "./api";
import { toOperationError } from "./common";
import { Help } from "./help";
import { afterPress } from "./press";
import type { MediaPathCheckOutput } from "./types";
import { FOLDER_STATE_LABEL, shownError } from "./words";

/** How long typing rests before the folder is checked. */
const PAUSE = 400;

/** A check's answer, or `failed` when the call itself failed and nothing was learned about the folder. */
export type Check = MediaPathCheckOutput & { failed?: boolean };

/** A folder as typed, without a trailing `/`. */
export const folderOf = (typed: string) => typed.trim().replace(/(?<=.)\/+$/, "");

/** What a Media path at the folder would overlap, as its field takes it. A saved folder overlaps nothing it is already beside. */
export const overlapOf = (check: Check | undefined, saved: boolean) => (saved ? undefined : (check?.overlaps ?? undefined));

/** Each of `folders` checked once typing rests; `check` asks at once, as leaving the field does. `idAt`: the Media path a folder is of, which it does not overlap. `downloads`: they are download folders, as qBittorrent sees them. */
export function useFolderCheck(folders: string[], idAt: (folder: string) => string | undefined, downloads = false) {
  const inputOf = (folder: string) => (downloads ? { path: folder, downloads } : { path: folder, media_path_id: idAt(folder) });
  const [checks, setChecks] = useState<Record<string, Check>>({});
  // Folders in flight or found, so the pause and leaving the field ask once. A folder not found
  // is dropped: made on the host after "No folder", the next pause or blur finds it. So is one
  // qBittorrent did not answer for.
  const asked = useRef(new Set<string>());
  const check = (folder: string) => {
    if (folder === "" || asked.current.has(folder)) return;
    asked.current.add(folder);
    const answered = (answer: Check) => {
      if (!answer.folder || answer.save_path_unknown) asked.current.delete(folder);
      afterPress(() => setChecks((was) => ({ ...was, [folder]: answer })));
    };
    void call<MediaPathCheckOutput>("media_path_check", inputOf(folder)).then(answered, (error: unknown) =>
      answered({ folder: false, failed: true, error: shownError(toOperationError(error).message) }),
    );
  };
  useEffect(() => {
    const timer = setTimeout(() => folders.forEach(check), PAUSE);
    return () => clearTimeout(timer);
  }, [folders.join("\n")]);
  // Made on the host meanwhile, a folder that was not there is found once the person is back.
  useEffect(() => {
    const again = () => folders.forEach(check);
    window.addEventListener("focus", again);
    return () => window.removeEventListener("focus", again);
  }, [folders.join("\n")]);
  /** Asks about each afresh, whatever it answered before. */
  const recheck = async (all: string[]): Promise<Record<string, Check>> => {
    const answers = await Promise.all(
      all.map(async (folder): Promise<[string, Check]> => [
        folder,
        await call<MediaPathCheckOutput>("media_path_check", inputOf(folder)).catch((error: unknown) => ({ folder: false, failed: true, error: shownError(toOperationError(error).message) })),
      ]),
    );
    const found = Object.fromEntries(answers);
    setChecks((was) => ({ ...was, ...found }));
    return found;
  };
  return { checks, check, recheck };
}

/** Found, with nothing wrong to say of it. */
export const folderFine = (check?: Check) => check?.folder === true && !check.overlaps && !check.error && !check.failed && !check.found?.read_only && !check.save_path_unknown;

/** Not picked, the check's word, or a saved folder's Found while its check is out. No method: placement uses the saved kind. */
export function FolderState({ folder, check, saved }: { folder: string; check?: Check; saved: boolean }) {
  if (folder === "") return <>{FOLDER_STATE_LABEL.unpicked}</>;
  if (!check) return <>{saved ? FOLDER_STATE_LABEL.found : FOLDER_STATE_LABEL.checking}</>;
  if (overlapOf(check, saved)) return <Worded word={FOLDER_STATE_LABEL.overlaps} />;
  if (check.failed) return <Worded word={FOLDER_STATE_LABEL.failed} tip={check.error ?? undefined} />;
  if (!check.folder) return <Worded word={FOLDER_STATE_LABEL.missing} tip={check.error ?? undefined} />;
  if (check.found?.read_only) return <Worded word={FOLDER_STATE_LABEL.read_only} tip={check.found.denied ?? undefined} />;
  if (check.error) return <Worded word={FOLDER_STATE_LABEL.failed} tip={check.error} />;
  if (check.save_path_unknown && !saved)
    return (
      <>
        {FOLDER_STATE_LABEL.found} <Worded word={FOLDER_STATE_LABEL.save_path_unknown} tip={shownError(check.save_path_unknown)} />
      </>
    );
  return <>{FOLDER_STATE_LABEL.found}</>;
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
