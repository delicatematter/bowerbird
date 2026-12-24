// The Library head's scan: whether it runs, when it last ran, a refusal, and Scan.
import { useEffect, useState } from "react";
import { call } from "./api";
import { When, useAction, useMediaPaths } from "./common";
import { Confirm, useConfirm } from "./confirm";
import { onChange } from "./live";
import { say } from "./notice";
import type { LibraryScanOutput, MediaPathStatus, ScanProgress, ScanRefusal } from "./types";
import { DOCTOR_RAN_LABEL, NOT_LOADED_LABEL, NO_FINDINGS, RUNNING_LABEL, SCANNED_LABEL, WARNING_KIND_LABEL, countOf, errorWords, scanWords, sizeTextLabel, sizeLabel } from "./words";

/** The newest progress the Live stream carried of each running scan, by Media path. */
export function useScanProgress(): ReadonlyMap<string, ScanProgress> {
  const [live, setLive] = useState<ReadonlyMap<string, ScanProgress>>(new Map());
  useEffect(
    () =>
      onChange((change) => {
        if (change.kind === "reload") return setLive(new Map());
        if (change.kind !== "nudge") return;
        const { nudge } = change;
        // At a start and an end what the last scan reached is over.
        if (nudge.name === "scan") setLive((now) => new Map([...now].filter(([id]) => id !== nudge.media_path_id)));
        if (nudge.name === "scan_progress") setLive((now) => new Map(now).set(nudge.media_path_id, { files: nudge.files, done: nudge.done ?? undefined }));
      }),
    [],
  );
  return live;
}

/** Why a scan changed nothing in a place: "None of 6 files found". */
export function refusalWords(refused: ScanRefusal): string {
  switch (refused.cause) {
    case "none_found":
      return refused.recorded === 1 ? "Its one file not found" : `None of ${countOf(refused.recorded, "file")} found`;
    case "missing":
      return "Folder missing";
    case "unreadable":
      return `Unreadable: ${refused.reason}`;
    case "overlap":
      return `Overlap: ${refused.reason}`;
    case "failed":
      return `Failed: ${refused.reason}`;
  }
}

/** A refusal's title: what is wrong with the Media path, else that its scan was refused. */
export function refusalLabel(refused: ScanRefusal): string {
  return ["none_found", "missing", "unreadable"].includes(refused.cause) ? NOT_LOADED_LABEL : WARNING_KIND_LABEL.scan_refused;
}

/** Each title and the Media paths it is about: "Media path not loaded" with "films, series", "Scan refused" with "anime". */
function refusalsNamed(media_paths: MediaPathStatus[]): [label: string, named: string][] {
  const named = new Map<string, string[]>();
  for (const { media_path_id, refused } of media_paths) {
    if (!refused) continue;
    const label = refusalLabel(refused);
    named.set(label, [...(named.get(label) ?? []), media_path_id]);
  }
  return [...named].map(([label, ids]) => [label, ids.join(", ")]);
}

const refusalsLine = (media_paths: MediaPathStatus[]) => refusalsNamed(media_paths).map((one) => one.join(": ")).join(" · ");

/**
 * The notice once every Media path a scan started shows its end in `media_path_list`: Scanned with
 * what it found, or the title of each refusal and what it refused. False while one has not ended. `findings`: Run Doctor's scan,
 * which says how many findings the Library holds now, none too.
 */
export function sayScanEnded(started: LibraryScanOutput, listed: MediaPathStatus[], findings?: () => Promise<number>): boolean {
  const scanned = started.media_paths.map((id) => listed.find((media_path) => media_path.media_path_id === id));
  const since = (at: string | undefined) => !!at && at >= started.started_at;
  const ended = (media_path: MediaPathStatus | undefined) =>
    !media_path || (!media_path.scanning && (since(media_path.last_scan?.at) || since(media_path.refused?.at)));
  if (!scanned.every(ended)) return false;
  const found = scanned.flatMap((media_path) => (media_path?.last_scan && since(media_path.last_scan.at) ? [media_path.last_scan] : []));
  const refused = scanned.flatMap((media_path) => (media_path && since(media_path.refused?.at) ? [media_path] : []));
  if (found.length === 0) {
    const [first, ...others] = refusalsNamed(refused);
    if (first) say({ word: first[0], answer: [first[1], ...others.map((one) => one.join(": "))].join(" · ") });
    return true;
  }
  const sum = (key: "adopted" | "known" | "unmatched" | "gone") => found.reduce((total, scan) => total + scan[key], 0);
  const name = started.media_paths.length === 1 ? started.media_paths[0] : undefined;
  const answer = (said: string) => [said, refusalsLine(refused)].filter(Boolean).join(" · ");
  const saySummed = () => say({ word: SCANNED_LABEL, name, answer: answer(scanWords({ adopted: sum("adopted"), known: sum("known"), unmatched: sum("unmatched"), gone: sum("gone") })) });
  if (findings) findings().then((count) => say({ word: DOCTOR_RAN_LABEL, answer: answer(count === 0 ? NO_FINDINGS : countOf(count, "finding")) }), saySummed);
  else saySummed();
  return true;
}

/** The files are really gone…, then the confirm that marks them gone. */
function ReallyGone(props: { recorded: number; busy: boolean; onGone: () => void }) {
  const { recorded, busy, onGone } = props;
  const confirm = useConfirm();
  return confirm.asking ? (
    <Confirm
      as="span"
      action={busy ? RUNNING_LABEL : recorded === 1 ? "Mark it gone" : "Mark them gone"}
      busy={busy}
      onConfirm={onGone}
      onBack={confirm.back}
    >
      Mark {countOf(recorded, "file")} gone? Each raises a File gone Warning.
    </Confirm>
  ) : (
    <button ref={confirm.opener} type="button" onClick={() => confirm.ask(true)}>
      The files are really gone, mark them…
    </button>
  );
}

/**
 * The Library head's scan: what one Media path holds, its free space and last scan, and Scan;
 * with no `mediaPath`, every Media path's totals, the oldest last scan and Scan for all. A
 * refusal shows until a scan of its Media path succeeds, its Warning dismissed or not: in full
 * on its own tab, by name with no `mediaPath`. Without `figures`, only a refusal, Scan and its
 * error; without `scan`, no Scan.
 */
export function ScanHead({ mediaPath, figures = true, scan = true }: { mediaPath: string; figures?: boolean; scan?: boolean }) {
  const loaded = useMediaPaths();
  if (loaded.status !== "ready") return null;
  const listed = loaded.value.media_paths;
  const one = mediaPath ? listed.find((media_path) => media_path.media_path_id === mediaPath) : undefined;
  if (listed.length === 0 || (mediaPath && !one)) return null;
  const covered = one ? [one] : listed;
  const held = one ? one.held : loaded.value.held;
  const refusing = covered.filter((media_path) => media_path.refused && !media_path.scanning);
  const refused = one && !one.scanning ? one.refused : undefined;
  // The oldest, so a Media path the last Scan left alone never reads scanned just now.
  const scans = covered.map((media_path) => media_path.last_scan?.at);
  const oldest = scans.every((at) => !!at) ? scans.sort().at(0) : undefined;
  // A first scan that found nothing yet has no figures, only its button's Running.
  const counted = figures && (held.files > 0 || !covered.some((media_path) => media_path.scanning));
  return (
    <div className="library-scan">
      <span className="library-scan-state" role="status">
        {counted && <>{sizeLabel(held.bytes)}</>}
        {!one && refusing.length > 0 ? (
          <>
            {counted && " · "}
            <span className="trouble">{refusalsLine(refusing)}</span>
          </>
        ) : one && refused ? (
          <>
            {" · "}
            <span className="trouble">
              {refusalLabel(refused)}
              {refusalLabel(refused) === NOT_LOADED_LABEL && (
                <>
                  : <code>{one.path}</code>
                </>
              )}{" "}
              · {refusalWords(refused)}
            </span>
            {one.last_scan && (
              <>
                {" "}
                · last good scan <When at={one.last_scan.at} />
              </>
            )}
          </>
        ) : (
          counted && <>
            {one?.free && one.total && (
              <> · {sizeTextLabel(one.free)} free of {sizeTextLabel(one.total)}</>
            )}
            {" · "}
            {oldest ? (
              <>
                scanned <When at={oldest} />
              </>
            ) : (
              "Not scanned"
            )}
          </>
        )}
      </span>
      {scan && <ScanButton mediaPath={mediaPath} />}
    </div>
  );
}

/**
 * Scan for one Media path, or with no `mediaPath` for all. With `answers`, on its Warning, The
 * files are really gone… in its place while its folder holds none of its files.
 */
export function ScanButton({ mediaPath, answers = false }: { mediaPath: string; answers?: boolean }) {
  const loaded = useMediaPaths();
  const scan = useAction();
  const [started, setStarted] = useState<LibraryScanOutput>();
  useEffect(() => {
    if (started && loaded.status === "ready" && sayScanEnded(started, loaded.value.media_paths)) setStarted(undefined);
  }, [started, loaded]);
  if (loaded.status !== "ready") return null;
  const listed = loaded.value.media_paths;
  const one = mediaPath ? listed.find((media_path) => media_path.media_path_id === mediaPath) : undefined;
  if (listed.length === 0 || (mediaPath && !one)) return null;
  const covered = one ? [one] : listed;
  const scanning = scan.pending || covered.some((media_path) => media_path.scanning);
  const refused = one && !scanning ? one.refused : undefined;
  const start = (confirmGone = false) =>
    scan.run(
      () => call<LibraryScanOutput>("library_scan", { ...(one ? { media_path_id: one.media_path_id } : {}), ...(confirmGone ? { confirm_gone: true } : {}) }),
      setStarted,
    );
  // A refusal already says why; the call's error would only repeat it.
  const error = scan.error && !covered.some((media_path) => media_path.refused) ? scan.error : undefined;
  return (
    <>
      {error && (
        <span className="trouble" role="alert">
          {errorWords(error)}
        </span>
      )}
      {answers && refused?.cause === "none_found" ? (
        <ReallyGone recorded={refused.recorded} busy={scan.pending} onGone={() => start(true)} />
      ) : (
        <button type="button" disabled={scanning} onClick={() => start()}>
          {scanning ? RUNNING_LABEL : "Scan"}
        </button>
      )}
    </>
  );
}
