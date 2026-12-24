// The Download client's check in setup: whether each Media path takes files, and the client's can be hard linked into it.
import { useRef, useState } from "react";
import { call } from "../api";
import { ButtonSecondary, type Asked } from "../button";
import { ErrorBox, Loading, toOperationError } from "../common";
import { hardlinkRefusals, type HardlinkFound } from "../hardlink-check";
import { Help } from "../help";
import { say } from "../notice";
import { ListHead } from "../page-head";
import { WARNING_CLOSED_LABEL, WARNING_KIND_LABEL, capitalized, shownError } from "../words";
import type { MediaPathCheckOutput, MediaPathListOutput } from "../types";

/** `run` asks for every Media path; only the newest run counts, and the last refusals stay meanwhile. `running` leaves out Check again, whose button shows its own. */
export function useHardlinks() {
  const [refusals, setRefusals] = useState<ReturnType<typeof hardlinkRefusals>>([]);
  const [running, setRunning] = useState(false);
  const [asked, setAsked] = useState(false);
  const latest = useRef(0);
  const run = async (again = false) => {
    const mine = ++latest.current;
    setAsked(true);
    setRunning(!again);
    try {
      const { media_paths } = await call<MediaPathListOutput>("media_path_list");
      const found = await Promise.all(
        media_paths.map(async ({ media_path_id, path }): Promise<HardlinkFound> => {
          const check = await call<MediaPathCheckOutput>("media_path_check", { path, media_path_id, hardlink: true }).catch((error: unknown) => ({ hardlink: undefined, error: shownError(toOperationError(error).message) }));
          return { id: media_path_id, path, hardlink: check.hardlink, error: check.error };
        }),
      );
      if (mine === latest.current) setRefusals(hardlinkRefusals(found));
      return found;
    } finally {
      if (mine === latest.current) setRunning(false);
    }
  };
  return { refusals, asked, running, run };
}

/** Drawn only for a Media path that takes no file, or whose files would be copied: which, why, and how to fix it, in the Warning's words. */
export function HardlinkChecks({ hardlinks, edited }: { hardlinks: ReturnType<typeof useHardlinks>; edited: boolean }) {
  const { refusals, running, run } = hardlinks;
  if (refusals.length === 0) return running ? <Loading /> : null;
  const again = (): Promise<Asked> =>
    run(true).then(
      (found) => {
        if (hardlinkRefusals(found).length > 0) return { ok: false, reason: WARNING_KIND_LABEL.hardlink_refused };
        // The block goes with its button and mark, so a Notice says it.
        const unknown = found.find(({ hardlink }) => !hardlink || hardlink.state === "not_checked");
        say(unknown ? { word: "Unchecked", name: "Hardlinks", answer: unknown.hardlink?.reason ?? unknown.error ?? undefined } : { word: capitalized(WARNING_CLOSED_LABEL.hardlink_refused) });
        return { ok: true };
      },
      (error: unknown) => ({ ok: false, reason: shownError(toOperationError(error).message) }),
    );
  return (
    <>
      <ListHead
        title={
          <>
            Hardlinks <Help tip="storage.hardlinks" about="Hardlinks" />
          </>
        }
        add={
          <ButtonSecondary disabled={running || edited} ask={again}>
            Check again
          </ButtonSecondary>
        }
      />
      {refusals.map(({ fix, mediaPaths }) => (
        <ErrorBox key={fix}>
          {mediaPaths.map(({ id, path }) => (
            <p key={id}>
              <strong>{id}</strong> <code>{path}</code>
            </p>
          ))}
          <p>{fix}</p>
        </ErrorBox>
      ))}
      {running && <Loading />}
    </>
  );
}
