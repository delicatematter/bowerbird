// A Media path's scan: whether it runs, what the last one found, a refusal, and Scan.
import { useEffect, useState } from "react";
import { call } from "./api";
import { Ago, useAction, useMediaPaths } from "./common";
import { Confirm, useConfirm } from "./confirm";
import { onChange } from "./live";
import type { GoneCounts, MediaPathStatus, ScanRefusal } from "./types";
import { countOf, errorWords, scanWords, sizeLabel } from "./words";

type Running = Record<string, boolean>;

/** Which Media paths are being scanned, from the Live stream's `scan` nudges. */
export function useScanning(): Running {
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

/** A Media path's scan: running, refused, or what the last one found. */
export function ScanState({ media_path, running }: { media_path: MediaPathStatus; running: boolean }) {
  const last = media_path.last_scan;
  if (running) return <span className="pill">Scanning…</span>;
  if (media_path.refused) {
    return (
      <span className="trouble">
        Scan refused <Ago at={media_path.refused.at} />
      </span>
    );
  }
  if (!last) return <span className="muted">Not scanned</span>;
  return (
    <>
      {scanWords(last)}{" "}
      <span className="muted">
        · scanned <Ago at={last.at} />
      </span>
    </>
  );
}

/** Why a scan changed nothing in a place: "4 of 6 files missing, limit 10%". */
function refusalWords(refused: ScanRefusal): string {
  switch (refused.cause) {
    case "too_many_gone":
      return `${refused.gone} of ${refused.recorded} files missing, limit ${refused.max_gone_percent}%`;
    case "empty":
      return `Empty, ${refused.recorded} files recorded`;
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
function ScanAnyway(props: { refused: GoneCounts; busy: boolean; onScanAnyway: () => void; as?: "p" | "span" }) {
  const { refused, busy, onScanAnyway, as } = props;
  const confirm = useConfirm();
  return confirm.asking ? (
    <Confirm back="Back" busy={busy} onBack={confirm.back} as={as}>
      Mark {refused.gone} files gone? Each raises a File gone Warning.{" "}
      <button type="button" className="danger" disabled={busy} onClick={onScanAnyway}>
        {busy ? "Scanning…" : "Mark them gone"}
      </button>
    </Confirm>
  ) : (
    <button ref={confirm.opener} type="button" onClick={() => confirm.ask(true)}>
      Scan anyway…
    </button>
  );
}

/** Why the latest scan of a place changed nothing there, and what to do about it. */
export function Refused(props: { media_path: MediaPathStatus; refused: ScanRefusal; busy: boolean; onScanAnyway: () => void }) {
  const { media_path, refused, busy, onScanAnyway } = props;
  const atPath = refused.cause === "missing" || refused.cause === "unreadable";
  return (
    <div className="disk-media-path-refused" role="alert">
      <p>
        {refusalWords(refused)}
        {atPath && (
          <>
            {" "}
            <code>{media_path.path}</code>
          </>
        )}
        {media_path.last_scan && (
          <span className="muted">
            {" "}
            · last good scan <Ago at={media_path.last_scan.at} />
          </span>
        )}
      </p>
      {overridable(refused) && (
        <p>
          <ScanAnyway refused={refused} busy={busy} onScanAnyway={onScanAnyway} />
        </p>
      )}
    </div>
  );
}

/**
 * The Library head's scan: what one Media path holds, its free space and last scan, and Scan;
 * with no `mediaPath`, every Media path's totals and Scan for all. A refusal shows on its own tab.
 */
export function ScanHead({ mediaPath }: { mediaPath: string }) {
  const loaded = useMediaPaths();
  const running = useScanning();
  const scan = useAction();
  if (loaded.status !== "ready") return null;
  const listed = loaded.value.media_paths;
  const one = mediaPath ? listed.find((media_path) => media_path.media_path_id === mediaPath) : undefined;
  if (listed.length === 0 || (mediaPath && !one)) return null;
  const covered = one ? [one] : listed;
  const scanning = scan.pending || covered.some((media_path) => running[media_path.media_path_id]);
  const held = one ? one.held : loaded.value.held;
  const refused = one && !scanning ? one.refused : undefined;
  const latest = covered
    .map((media_path) => media_path.last_scan?.at)
    .filter((at): at is string => !!at)
    .sort()
    .at(-1);
  const start = (confirmGone = false) =>
    scan.run(() => call("library_scan", { ...(one ? { media_path_id: one.media_path_id } : {}), ...(confirmGone ? { confirm_gone: true } : {}) }));
  // A refusal shows as the head's state, or on its tab from Everything; the call's error would only repeat it.
  const error = scan.error && !covered.some((media_path) => media_path.refused) ? scan.error : undefined;
  return (
    <div className="library-scan">
      <span className="library-scan-state" role="status">
        {countOf(held.files, "file")} · {sizeLabel(held.bytes)}
        {refused ? (
          <>
            {" · "}
            <span className="trouble">Scan refused · {refusalWords(refused)}</span>
            {one?.last_scan && (
              <>
                {" "}
                · last good scan <Ago at={one.last_scan.at} />
              </>
            )}
          </>
        ) : (
          <>
            {one?.free_bytes != null && one.total_bytes != null && (
              <> · {sizeLabel(one.free_bytes)} free of {sizeLabel(one.total_bytes)}</>
            )}
            {" · "}
            {latest ? (
              <>
                scanned <Ago at={latest} />
              </>
            ) : (
              "Not scanned"
            )}
          </>
        )}
        {error && <span className="trouble"> · {errorWords(error)}</span>}
      </span>
      {refused && overridable(refused) ? (
        <ScanAnyway refused={refused} busy={scan.pending} onScanAnyway={() => start(true)} as="span" />
      ) : (
        <button type="button" disabled={scanning} onClick={() => start()}>
          {scanning ? "Scanning…" : "Scan"}
        </button>
      )}
    </div>
  );
}
