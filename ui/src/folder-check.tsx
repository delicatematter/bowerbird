// The folder check onboarding's Media paths step and the Media path dialog share.
import { useEffect, useRef, useState } from "react";
import { call } from "./api";
import { CheckedMark } from "./button";
import { toOperationError } from "./common";
import { folderAsked } from "./folder-mark";
import { shownError } from "./free-text";
import { afterPress } from "./press";
import type { MediaPathCheckInput, MediaPathCheckOutput } from "./types";

/** How long typing rests before the folder is checked. */
const PAUSE = 400;

/** The longest a page is held back for them: a mount that hangs never answers. */
const FIRST_ANSWERS = 2000;

/** A check's answer, or `failed` when the call itself failed and nothing was learned about the folder. */
export type Check = MediaPathCheckOutput & { failed?: boolean };

/** A folder as typed, without a trailing `/`. */
export const folderOf = (typed: string) => typed.trim().replace(/(?<=.)\/+$/, "");

/** Each Media path as an edit holds it, for a check to look at in place of those saved. */
type Edited = NonNullable<MediaPathCheckInput["media_paths"]>;

/** Each of `folders` checked once typing rests; `check` asks at once, as leaving the field does. `idAt`: the Media path a folder is of, which it does not overlap. `downloads`: they are download folders. `downloadsAt`: the download folder a Media path's folder is given, asked again with another. `edited`: every Media path as edited; each folder is asked again once one of them changes. */
export function useFolderCheck(folders: string[], edited: Edited, idAt: (folder: string) => string | undefined, downloads = false, downloadsAt: (folder: string) => string = () => "") {
  // By name: their order changes no answer.
  const media_paths = edited.filter((one) => one.path.startsWith("/")).sort((a, b) => a.id.localeCompare(b.id));
  const among = JSON.stringify(media_paths);
  const inputOf = (folder: string): MediaPathCheckInput => (downloads ? { path: folder, downloads, media_paths } : { path: folder, media_path_id: idAt(folder), download_folder: downloadsAt(folder), media_paths });
  const keyOf = (folder: string) => `${folder}\n${downloadsAt(folder)}`;
  const keys = [among, ...folders.map(keyOf)].join("\n");
  const [answers, setAnswers] = useState<Record<string, { among: string; answer: Check }>>({});
  const answersOf = (kept: typeof answers): Record<string, Check> => Object.fromEntries(Object.entries(kept).map(([folder, { answer }]) => [folder, answer]));
  /** The last answers, which rows keep while their folders are asked again, so none moves. */
  const checks = answersOf(answers);
  /** Those among the Media paths as they are now: a field shows the spinner until its next. */
  const fresh = answersOf(Object.fromEntries(Object.entries(answers).filter(([, one]) => one.among === among)));
  // By both folders, so an answer for the download folder typed before says nothing of this one.
  const [copied, setCopied] = useState<Record<string, boolean>>({});
  const keep = (key: string, folder: string, answer: Check) => {
    setAnswers((was) => ({ ...was, [folder]: { among, answer } }));
    setCopied((was) => ({ ...was, [key]: answer.copies }));
  };
  // Folders in flight or found, so the pause and leaving the field ask once. A folder not found
  // is dropped: made on the host after its cross, the next pause or blur finds it.
  const asked = useRef(new Map<string, string>());
  const check = (folder: string) => {
    const key = keyOf(folder);
    if (folder === "" || asked.current.get(key) === among) return;
    asked.current.set(key, among);
    const answered = (answer: Check) => {
      // Asked again among other Media paths meanwhile: that answer counts.
      if (asked.current.get(key) !== among) return;
      if (!answer.folder) asked.current.delete(key);
      afterPress(() => keep(key, folder, answer));
    };
    void call<MediaPathCheckOutput>("media_path_check", inputOf(folder)).then(answered, (error: unknown) =>
      answered({ folder: false, failed: true, copies: false, error: shownError(toOperationError(error).message) }),
    );
  };
  // Those it opened with are asked at once: nobody typed them.
  const opened = useRef({ keys, folders });
  useEffect(() => {
    const timer = setTimeout(() => folders.forEach(check), keys === opened.current.keys ? 0 : PAUSE);
    return () => clearTimeout(timer);
  }, [keys]);
  // Made on the host meanwhile, a folder that was not there is found once the person is back.
  useEffect(() => {
    const again = () => folders.forEach(check);
    window.addEventListener("focus", again);
    return () => window.removeEventListener("focus", again);
  }, [keys]);
  const [late, setLate] = useState(false);
  useEffect(() => {
    const timer = setTimeout(() => setLate(true), FIRST_ANSWERS);
    return () => clearTimeout(timer);
  }, []);
  /** Before the first answer about each folder it opened with: a page is drawn after it, so a refusal's line moves nothing (D10). */
  const waits = !late && opened.current.folders.some((folder) => folder !== "" && !checks[folder]);
  /** Asks about each afresh, whatever it answered before. */
  const recheck = async (all: string[]): Promise<Record<string, Check>> => {
    const answers = await Promise.all(
      all.map(async (folder): Promise<[string, Check]> => [
        folder,
        await call<MediaPathCheckOutput>("media_path_check", inputOf(folder)).catch((error: unknown) => ({ folder: false, failed: true, copies: false, error: shownError(toOperationError(error).message) })),
      ]),
    );
    for (const [folder, answer] of answers) keep(keyOf(folder), folder, answer);
    return Object.fromEntries(answers);
  };
  /** Whether files would be copied into the folder; absent until that is known. */
  const copiesInto = (folder: string) => copied[keyOf(folder)];
  return { checks, fresh, check, recheck, copiesInto, waits };
}

/** A folder's mark, after its field: the spinner while it is checked, then a check, or a cross. */
export function FolderMark({ folder, check, saved }: { folder: string; check?: Check; saved: boolean }) {
  return <CheckedMark asked={folderAsked(folder, check, saved)} />;
}
