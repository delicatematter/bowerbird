// The folder check onboarding's Media paths step and the Media path dialog share.
import { useEffect, useRef, useState } from "react";
import { call } from "./api";
import { CheckedMark } from "./button";
import { toOperationError } from "./common";
import { folderAsked } from "./folder-mark";
import { afterPress } from "./press";
import type { MediaPathCheckOutput } from "./types";
import { shownError } from "./words";

/** How long typing rests before the folder is checked. */
const PAUSE = 400;

/** A check's answer, or `failed` when the call itself failed and nothing was learned about the folder. */
export type Check = MediaPathCheckOutput & { failed?: boolean };

/** A folder as typed, without a trailing `/`. */
export const folderOf = (typed: string) => typed.trim().replace(/(?<=.)\/+$/, "");

/** Each of `folders` checked once typing rests; `check` asks at once, as leaving the field does. `idAt`: the Media path a folder is of, which it does not overlap. `downloads`: they are download folders, as qBittorrent sees them. `downloadsAt`: the download folder a Media path's folder is given, asked again with another. */
export function useFolderCheck(folders: string[], idAt: (folder: string) => string | undefined, downloads = false, downloadsAt: (folder: string) => string = () => "") {
  const inputOf = (folder: string) => (downloads ? { path: folder, downloads } : { path: folder, media_path_id: idAt(folder), download_folder: downloadsAt(folder) });
  const keyOf = (folder: string) => `${folder}\n${downloadsAt(folder)}`;
  const keys = folders.map(keyOf).join("\n");
  const [checks, setChecks] = useState<Record<string, Check>>({});
  // By both folders, so an answer for the download folder typed before says nothing of this one.
  const [copied, setCopied] = useState<Record<string, boolean>>({});
  const keep = (key: string, folder: string, answer: Check) => {
    setChecks((was) => ({ ...was, [folder]: answer }));
    setCopied((was) => ({ ...was, [key]: answer.copies }));
  };
  // Folders in flight or found, so the pause and leaving the field ask once. A folder not found
  // is dropped: made on the host after its cross, the next pause or blur finds it. So is one
  // qBittorrent did not answer for.
  const asked = useRef(new Set<string>());
  const check = (folder: string) => {
    const key = keyOf(folder);
    if (folder === "" || asked.current.has(key)) return;
    asked.current.add(key);
    const answered = (answer: Check) => {
      if (!answer.folder || answer.save_path_unknown) asked.current.delete(key);
      afterPress(() => keep(key, folder, answer));
    };
    void call<MediaPathCheckOutput>("media_path_check", inputOf(folder)).then(answered, (error: unknown) =>
      answered({ folder: false, failed: true, copies: false, error: shownError(toOperationError(error).message) }),
    );
  };
  useEffect(() => {
    const timer = setTimeout(() => folders.forEach(check), PAUSE);
    return () => clearTimeout(timer);
  }, [keys]);
  // Made on the host meanwhile, a folder that was not there is found once the person is back.
  useEffect(() => {
    const again = () => folders.forEach(check);
    window.addEventListener("focus", again);
    return () => window.removeEventListener("focus", again);
  }, [keys]);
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
  return { checks, check, recheck, copiesInto };
}

/** A folder's mark, after its field: the spinner while it is checked, then a check, or a cross with the reason. */
export function FolderMark({ folder, check, saved }: { folder: string; check?: Check; saved: boolean }) {
  return <CheckedMark asked={folderAsked(folder, check, saved)} />;
}
