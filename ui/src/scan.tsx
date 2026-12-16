// The Library head's scan: whether it runs, when it last ran, a refusal, and Scan.
import { useEffect, useState } from "react";
import { call } from "./api";
import { When, useAction, useMediaPaths } from "./common";
import { Confirm, useConfirm } from "./confirm";
import { onChange } from "./live";
import type { GoneCounts, ScanRefusal } from "./types";
import { RUNNING_LABEL, WARNING_KIND_LABEL, countOf, errorWords, sizeTextLabel, sizeLabel } from "./words";

type Running = Record<string, boolean>;

/** Which Media paths are being scanned, from the Live stream's `scan` nudges. */
function useScanning(): Running {
  const [running, setRunning] = useState<Running>({});
  useEffect(
    () =>
      onChange((change) => {
        if (change.kind === "nudge" && change.nudge.name === "scan") {
          const { media_path_id, running: now } = change.nudge;
          setRunning((before) => ({ ...before, [media_path_id]: now }));
        }
      }),
    [],
  );
  return running;
}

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

/** Only a scan that saw files missing can be told to go on. */
const overridable = (refused: ScanRefusal): refused is ScanRefusal & GoneCounts =>
  refused.cause === "too_many_gone" || refused.cause === "empty";

/** Scan anyway…, then the confirm that marks the missing files gone. */
function ScanAnyway(props: { refused: GoneCounts; busy: boolean; onScanAnyway: () => void }) {
  const { refused, busy, onScanAnyway } = props;
  const confirm = useConfirm();
  return confirm.asking ? (
    <Confirm back="Back" busy={busy} onBack={confirm.back} as="span">
      Mark {countOf(refused.gone, "file")} gone? Each raises a File gone Warning.{" "}
      <button type="button" className="danger" disabled={busy} onClick={onScanAnyway}>
        {busy ? RUNNING_LABEL : refused.gone === 1 ? "Mark it gone" : "Mark them gone"}
      </button>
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
 * error.
 */
export function ScanHead({ mediaPath, figures = true }: { mediaPath: string; figures?: boolean }) {
  const loaded = useMediaPaths();
  const running = useScanning();
  if (loaded.status !== "ready") return null;
  const listed = loaded.value.media_paths;
  const one = mediaPath ? listed.find((media_path) => media_path.media_path_id === mediaPath) : undefined;
  if (listed.length === 0 || (mediaPath && !one)) return null;
  const covered = one ? [one] : listed;
  const held = one ? one.held : loaded.value.held;
  const refusing = covered.filter((media_path) => media_path.refused && !running[media_path.media_path_id]);
  const refused = one && !running[one.media_path_id] ? one.refused : undefined;
  // The oldest, so a Media path the last Scan left alone never reads scanned just now.
  const scans = covered.map((media_path) => media_path.last_scan?.at);
  const oldest = scans.every((at) => !!at) ? scans.sort().at(0) : undefined;
  return (
    <div className="library-scan">
      <span className="library-scan-state" role="status">
        {figures && <>{countOf(held.files, "file")} · {sizeLabel(held.bytes)}</>}
        {!one && refusing.length > 0 ? (
          <>
            {figures && " · "}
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
          figures && <>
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
      <ScanButton mediaPath={mediaPath} />
    </div>
  );
}

/**
 * Scan for one Media path, or with no `mediaPath` for all; Scan anyway… in its place while that
 * Media path's refused scan saw files missing. The Library head's and a `scan_refused` Warning's.
 */
export function ScanButton({ mediaPath }: { mediaPath: string }) {
  const loaded = useMediaPaths();
  const running = useScanning();
  const scan = useAction();
  if (loaded.status !== "ready") return null;
  const listed = loaded.value.media_paths;
  const one = mediaPath ? listed.find((media_path) => media_path.media_path_id === mediaPath) : undefined;
  if (listed.length === 0 || (mediaPath && !one)) return null;
  const covered = one ? [one] : listed;
  const scanning = scan.pending || covered.some((media_path) => running[media_path.media_path_id]);
  const refused = one && !scanning ? one.refused : undefined;
  const start = (confirmGone = false) =>
    scan.run(() => call("library_scan", { ...(one ? { media_path_id: one.media_path_id } : {}), ...(confirmGone ? { confirm_gone: true } : {}) }));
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
