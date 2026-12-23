// The Library head's scan: whether it runs, when it last ran, a refusal, and Scan.
import { useEffect, useState } from "react";
import { call } from "./api";
import { When, useAction, useMediaPaths } from "./common";
import { Confirm, useConfirm } from "./confirm";
import { say } from "./notice";
import type { GoneCounts, LibraryScanOutput, MediaPathStatus, ScanRefusal } from "./types";
import { DOCTOR_RAN_LABEL, NO_FINDINGS, RUNNING_LABEL, SCANNED_LABEL, WARNING_KIND_LABEL, countOf, errorWords, scanWords, sizeTextLabel, sizeLabel } from "./words";

/** Why a scan changed nothing in a place: "4 of 6 files not found · limit 10% · nothing removed". */
export function refusalWords(refused: ScanRefusal): string {
  switch (refused.cause) {
    case "too_many_gone":
      return `${refused.gone} of ${refused.recorded} files not found · limit ${refused.max_gone} · nothing removed`;
    case "empty":
      return `Empty · ${countOf(refused.recorded, "file")} recorded · nothing removed`;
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

/**
 * The notice once every Media path a scan started shows its end in `media_path_list`: Scanned with
 * what it found, or Scan refused naming each it refused. False while one has not ended. `findings`: Run Doctor's scan,
 * which says how many findings the Library holds now, none too.
 */
export function sayScanEnded(started: LibraryScanOutput, listed: MediaPathStatus[], findings?: () => Promise<number>): boolean {
  const scanned = started.media_paths.map((id) => listed.find((media_path) => media_path.media_path_id === id));
  const since = (at: string | undefined) => !!at && at >= started.started_at;
  const ended = (media_path: MediaPathStatus | undefined) =>
    !media_path || (!media_path.scanning && (since(media_path.last_scan?.at) || since(media_path.refused?.at)));
  if (!scanned.every(ended)) return false;
  const found = scanned.flatMap((media_path) => (media_path?.last_scan && since(media_path.last_scan.at) ? [media_path.last_scan] : []));
  const refused = scanned.flatMap((media_path) => (media_path && since(media_path.refused?.at) ? [media_path.media_path_id] : []));
  if (found.length === 0) {
    if (refused.length > 0) say({ word: WARNING_KIND_LABEL.scan_refused, answer: refused.join(", ") });
    return true;
  }
  const refusedWords = refused.length > 0 ? `${WARNING_KIND_LABEL.scan_refused}: ${refused.join(", ")}` : undefined;
  const sum = (key: "adopted" | "known" | "unmatched" | "gone") => found.reduce((total, scan) => total + scan[key], 0);
  const name = started.media_paths.length === 1 ? started.media_paths[0] : undefined;
  const answer = (said: string) => [said, refusedWords].filter(Boolean).join(" · ");
  const saySummed = () => say({ word: SCANNED_LABEL, name, answer: answer(scanWords({ adopted: sum("adopted"), known: sum("known"), unmatched: sum("unmatched"), gone: sum("gone") })) });
  if (findings) findings().then((count) => say({ word: DOCTOR_RAN_LABEL, answer: answer(count === 0 ? NO_FINDINGS : countOf(count, "finding")) }), saySummed);
  else saySummed();
  return true;
}

/** Only a scan that saw files missing can be told to go on. */
const overridable = (refused: ScanRefusal): refused is ScanRefusal & GoneCounts =>
  refused.cause === "too_many_gone" || refused.cause === "empty";

/** Scan anyway…, then the confirm that marks the missing files gone. */
function ScanAnyway(props: { refused: GoneCounts; busy: boolean; onScanAnyway: () => void }) {
  const { refused, busy, onScanAnyway } = props;
  const confirm = useConfirm();
  return confirm.asking ? (
    <Confirm
      as="span"
      action={busy ? RUNNING_LABEL : refused.gone === 1 ? "Mark it gone" : "Mark them gone"}
      busy={busy}
      onConfirm={onScanAnyway}
      onBack={confirm.back}
    >
      Mark {countOf(refused.gone, "file")} gone? Each raises a File gone Warning.
    </Confirm>
  ) : (
    <button ref={confirm.opener} type="button" onClick={() => confirm.ask(true)}>
      Scan anyway…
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
        {counted && <>{countOf(held.files, "file")} · {sizeLabel(held.bytes)}</>}
        {!one && refusing.length > 0 ? (
          <>
            {counted && " · "}
            <span className="trouble">{WARNING_KIND_LABEL.scan_refused}: {refusing.map((media_path) => media_path.media_path_id).join(", ")}</span>
          </>
        ) : refused ? (
          <>
            {" · "}
            <span className="trouble">{WARNING_KIND_LABEL.scan_refused} · {refusalWords(refused)}</span>
            {one && (refused.cause === "missing" || refused.cause === "unreadable") && (
              <>
                {" "}
                <code>{one.path}</code>
              </>
            )}
            {one?.last_scan && (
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
 * Scan for one Media path, or with no `mediaPath` for all; Scan anyway… in its place while that
 * Media path's refused scan saw files missing. The Library head's and a `scan_refused` Warning's.
 */
export function ScanButton({ mediaPath }: { mediaPath: string }) {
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
      {refused && overridable(refused) ? (
        <ScanAnyway refused={refused} busy={scan.pending} onScanAnyway={() => start(true)} />
      ) : (
        <button type="button" disabled={scanning} onClick={() => start()}>
          {scanning ? RUNNING_LABEL : "Scan"}
        </button>
      )}
    </>
  );
}
