import { Fragment } from "react";
import { call } from "../api";
import { Ago, Empty, ErrorBox, Loading, useAction, useLoad, useMediaPaths } from "../common";
import { Link } from "../router";
import type { MediaPathHeld, MediaPathStatus } from "../types";
import { scanNews, sizeLabel, timeLabel, tookLabel, whenLabel } from "../words";
import { Refused, ScanState, useScanning } from "../scan";
import { loadSchedules, schedulesChanged } from "./Schedules";

/** The places on disk and their scans. */
export function OnDisk() {
  const media_paths = useMediaPaths();
  const none = media_paths.status === "ready" && media_paths.value.media_paths.length === 0;
  return (
    <section>
      <div className="page-head">
        <h1>On disk</h1>
      </div>
      {none ? (
        <Empty title="No Media path">
          <Link to="/settings/library">Library</Link>
        </Empty>
      ) : (
        <Scans />
      )}
    </section>
  );
}

function Scans() {
  const media_paths = useMediaPaths();
  const running = useScanning();
  const scan = useAction();
  const start = (mediaPathId?: string, confirmGone = false) =>
    scan.run(() =>
      call("library_scan", { ...(mediaPathId ? { media_path_id: mediaPathId } : {}), ...(confirmGone ? { confirm_gone: true } : {}) }),
    );
  if (media_paths.status === "loading") return <Loading />;
  if (media_paths.status === "failed") return <ErrorBox error={media_paths.error} />;
  const listed = media_paths.value.media_paths;
  // A refusal shows beside its place; the call's error would only repeat it.
  const anyRefused = listed.some((media_path) => media_path.refused);
  return (
    <div className="panel">
      <div className="panel-head">
        <h2>Scan</h2>
        <button type="button" className="primary" disabled={scan.pending} onClick={() => start()}>
          {scan.pending ? "Scanning…" : "Scan everything"}
        </button>
      </div>
      <ScanSchedule />
      <table className="data stack disk-media-paths">
        <thead>
          <tr>
            <th>Media path</th>
            <th className="num">Titles</th>
            <th className="num">Files</th>
            <th className="num">Size</th>
            <th className="num">Free</th>
            <th>Last scan</th>
            <th />
          </tr>
        </thead>
        <tbody>
          {listed.map((media_path) => {
            const id = media_path.media_path_id;
            const refused = running[id] ? undefined : media_path.refused;
            return (
              <Fragment key={id}>
                <tr>
                  <td>
                    <b>{id}</b>
                    <code className="cell-note">{media_path.path}</code>
                  </td>
                  <HeldCells held={media_path.held} />
                  <td className="num" data-label="Free">
                    {media_path.free_bytes != null && media_path.total_bytes != null && (
                      <>
                        {sizeLabel(media_path.free_bytes)} <span className="muted">of {sizeLabel(media_path.total_bytes)}</span>
                      </>
                    )}
                  </td>
                  <td data-label="Last scan" role="status">
                    <LastScanCell media_path={media_path} running={!!running[id]} />
                  </td>
                  <td>
                    <button type="button" disabled={scan.pending || running[id]} onClick={() => start(id)}>
                      Scan
                    </button>
                  </td>
                </tr>
                {refused && (
                  <tr>
                    <td colSpan={7}>
                      <Refused
                        media_path={media_path}
                        refused={refused}
                        busy={scan.pending}
                        onScanAnyway={() => start(id, true)}
                      />
                    </td>
                  </tr>
                )}
              </Fragment>
            );
          })}
        </tbody>
        {listed.length > 1 && (
          <tfoot>
            <tr>
              <td>
                <b>Total</b>
              </td>
              <HeldCells held={media_paths.value.held} />
              <td />
              <td />
              <td />
            </tr>
          </tfoot>
        )}
      </table>
      {scan.error && !anyRefused && <ErrorBox error={scan.error} />}
    </div>
  );
}

/** When and how fast; what the scan found only where it is news. */
function LastScanCell({ media_path, running }: { media_path: MediaPathStatus; running: boolean }) {
  const last = media_path.last_scan;
  if (running || media_path.refused || !last) return <ScanState media_path={media_path} running={running} />;
  const news = scanNews(last);
  return (
    <>
      <Ago at={last.at} /> <span className="muted">in {tookLabel(last.seconds)}</span>
      {news && <span className="cell-note">{news}</span>}
    </>
  );
}

function HeldCells({ held }: { held: MediaPathHeld }) {
  return (
    <>
      <td className="num" data-label="Titles">
        {held.titles}
      </td>
      <td className="num" data-label="Files">
        {held.files}
      </td>
      <td className="num" data-label="Size">
        {sizeLabel(held.bytes)}
      </td>
    </>
  );
}

/** `library_scan`'s Schedule: how often and when next, or Off. */
function ScanSchedule() {
  const loaded = useLoad("schedule_list", loadSchedules, schedulesChanged);
  if (loaded.status === "loading") return null;
  if (loaded.status === "failed") return <ErrorBox error={loaded.error} />;
  const scan = loaded.value.schedules.find((s) => s.name === "library_scan");
  if (!scan) return null;
  return (
    <dl className="fields">
      <dt>Schedule</dt>
      <dd>
        <Link to="/settings/schedules">{scan.on ? whenLabel(scan.when) : "Off"}</Link>
        {scan.next_run_at && (
          <span className="muted">
            {" "}
            · next <time dateTime={scan.next_run_at}>{timeLabel(scan.next_run_at)}</time>
          </span>
        )}
      </dd>
    </dl>
  );
}
