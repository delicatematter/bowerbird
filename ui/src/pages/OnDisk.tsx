import { useEffect, useState, type FormEvent } from "react";
import { call, type OperationError } from "../api";
import { Ago, Empty, ErrorBox, Loading, announceChange, toOperationError, useAction, useLoad } from "../common";
import { type LiveMessage, onChange } from "../live";
import { Candidates } from "../pick";
import type {
  EventListOutput,
  Kind,
  LibraryAdoptOutput,
  LibraryScanOutput,
  LibraryUnmatchedOutput,
  LoggedEvent,
  RootListOutput,
  TitleMetadata,
  TitleSearchOutput,
  Unmatchable,
  Unmatched,
} from "../types";
import { KIND_LABEL, UNMATCHABLE_LABEL, isShow, scanWords } from "../words";

const KINDS: Kind[] = ["film", "series", "daily_show", "anime"];

/** Only a video file can be said to be a film or an episode; the rest can only be ignored. */
const IDENTIFIABLE: Unmatchable[] = [
  "no_title",
  "no_year",
  "extra_video",
  "no_episode",
  "no_show_folder",
  "auto_import_off",
];

export const unmatchedChanged = (change: LiveMessage) =>
  change.kind === "event" && ["library_scanned", "library_adopted", "library_ignored"].includes(change.event.name);

export function loadUnmatched() {
  return call<LibraryUnmatchedOutput>("library_unmatched");
}

/** The places on disk: scanning them, and what the last scans could not place. */
export function OnDisk() {
  const unmatched = useLoad("library_unmatched", loadUnmatched, unmatchedChanged);
  const waiting =
    unmatched.status === "ready" ? Object.values(unmatched.value.roots).reduce((n, files) => n + files.length, 0) : 0;
  return (
    <section>
      <div className="page-head">
        <h1>On disk</h1>
        {unmatched.status === "ready" && <span className="count">{waiting} not recognised</span>}
      </div>
      <Scans />
      <h2 className="section-title">Not recognised</h2>
      {unmatched.status === "loading" && <Loading />}
      {unmatched.status === "failed" && <ErrorBox error={unmatched.error} />}
      {unmatched.status === "ready" &&
        (waiting === 0 ? (
          <Empty title="Everything on disk is recognised">
            Files the last scan could not place show here, so you can say what they are.
          </Empty>
        ) : (
          Object.entries(unmatched.value.roots)
            .filter(([, files]) => files.length > 0)
            .map(([rootId, files]) => (
              <div key={rootId} className="panel">
                <div className="panel-head">
                  <h2>{rootId}</h2>
                  <span className="muted">{files.length} not recognised</span>
                </div>
                <ul className="disk-files">
                  {files.map((file) => (
                    <FileRow key={file.path} rootId={rootId} file={file} />
                  ))}
                </ul>
              </div>
            ))
        ))}
    </section>
  );
}

type Running = Record<string, boolean>;

/** Which Roots are being scanned, from the Live stream's `scan` nudges. */
function useScanning(): Running {
  const [running, setRunning] = useState<Running>({});
  useEffect(
    () =>
      onChange((change) => {
        if (change.kind === "nudge" && change.nudge.name === "scan") {
          const { root_id, running: now } = change.nudge;
          setRunning((before) => ({ ...before, [root_id]: now }));
        }
      }),
    [],
  );
  return running;
}

type ScanEvent = Extract<LoggedEvent, { name: "library_scanned" }>;

function Scans() {
  const roots = useLoad(
    "root_list",
    () => call<RootListOutput>("root_list"),
    (change) => change.kind === "event" && change.event.name === "config_applied",
  );
  const last = useLoad(
    "library_scanned",
    async () => {
      const { events } = await call<EventListOutput>("event_list", { name: "library_scanned", limit: 100 });
      const byRoot: Record<string, ScanEvent> = {};
      for (const event of events) {
        if (event.name === "library_scanned") byRoot[event.root_id] ??= event;
      }
      return byRoot;
    },
    (change) => change.kind === "event" && change.event.name === "library_scanned",
  );
  const running = useScanning();
  // Refusals come back only to whoever started the scan: no Event records them.
  const [refused, setRefused] = useState<Record<string, string>>({});
  const scan = useAction();
  const start = (rootId?: string) =>
    scan.run(
      () => call<LibraryScanOutput>("library_scan", rootId ? { root_id: rootId } : {}),
      (output) => {
        const next: Record<string, string> = {};
        for (const [id, root] of Object.entries(output.roots)) if (root.refused) next[id] = root.refused;
        setRefused((before) => ({ ...before, ...next }));
      },
    );
  if (roots.status === "loading") return <Loading />;
  if (roots.status === "failed") return <ErrorBox error={roots.error} />;
  const ids = Object.keys(roots.value.roots);
  const scanned = last.status === "ready" ? last.value : {};
  return (
    <div className="panel">
      <div className="panel-head">
        <h2>Scan</h2>
        <button type="button" className="primary" disabled={scan.pending} onClick={() => start()}>
          {scan.pending ? "Scanning…" : "Scan everything"}
        </button>
      </div>
      <p className="muted">
        A scan takes in new films and episodes, notices files gone from disk, and never moves or renames anything.
      </p>
      <ul className="disk-roots">
        {ids.map((id) => {
          const event = scanned[id];
          return (
            <li key={id}>
              <span>
                <b>{id}</b>
                <code className="cell-note">{roots.value.roots[id]?.path}</code>
              </span>
              <span className="disk-root-state" role="status">
                {running[id] ? (
                  <span className="pill pill-busy">Scanning…</span>
                ) : event ? (
                  <>
                    {scanWords(event)} <span className="muted">· <Ago at={event.happened_at} /></span>
                  </>
                ) : (
                  <span className="muted">Not scanned yet</span>
                )}
                {!running[id] && refused[id] && <span className="trouble"> Refused: {refused[id]}</span>}
              </span>
              <button type="button" disabled={scan.pending || running[id]} onClick={() => start(id)}>
                Scan
              </button>
            </li>
          );
        })}
      </ul>
      {scan.error && <ErrorBox error={scan.error} />}
    </div>
  );
}

/** One file or folder the scan left alone, and what a person can say about it. */
function FileRow({ rootId, file }: { rootId: string; file: Unmatched }) {
  const [mode, setMode] = useState<"identify" | "ignore">();
  const ignore = useAction();
  const identifiable = IDENTIFIABLE.includes(file.reason);
  return (
    <li className="disk-file">
      <div className="disk-file-head">
        <span>
          <code>{file.path}</code>
          <span className="cell-note">{UNMATCHABLE_LABEL[file.reason]}</span>
        </span>
        {mode === undefined && (
          <span className="disk-file-actions">
            {identifiable && (
              <button type="button" className="primary" onClick={() => setMode("identify")}>
                Say what it is…
              </button>
            )}
            <button type="button" onClick={() => setMode("ignore")}>
              Ignore…
            </button>
          </span>
        )}
      </div>
      {mode === "ignore" && (
        <p className="confirm" role="alert">
          Never list or take in {file.path.includes("/") ? "this file" : "this"} again? Nothing on disk changes.{" "}
          <button
            type="button"
            className="danger"
            disabled={ignore.pending}
            onClick={() => ignore.run(() => call("library_ignore", { root_id: rootId, path: file.path }))}
          >
            {ignore.pending ? "Ignoring…" : "Ignore it"}
          </button>{" "}
          <button type="button" disabled={ignore.pending} onClick={() => setMode(undefined)}>
            Back
          </button>
        </p>
      )}
      {ignore.error && <ErrorBox error={ignore.error} />}
      {mode === "identify" && <Identify rootId={rootId} file={file} onBack={() => setMode(undefined)} />}
    </li>
  );
}

/** A name and year to search by, from what the path says before release words begin. */
export function guess(path: string): { name: string; year: string; kind: Kind } {
  const parts = path.split("/");
  const file = (parts[parts.length - 1] ?? "").replace(/\.[^.]+$/, "");
  const episode = /\bS\d{1,2}E\d{1,3}\b|\b\d{1,2}x\d{2}\b/i.test(file);
  // A folder with a year in it names the film; otherwise the file is the better clue.
  const folder = parts.length > 1 ? (parts[0] ?? "") : "";
  const words = (/\b(19|20)\d\d\b/.test(folder) ? folder : file).replace(/[._]+/g, " ");
  const year = /\b(19\d\d|20\d\d)\b/.exec(words)?.[1] ?? "";
  const cut = words.search(/[([]|\b(19|20)\d\d\b|\b(480|576|720|1080|2160)p\b|\bS\d{1,2}E\d{1,3}\b|\bseason\b/i);
  const name = (cut > 0 ? words.slice(0, cut) : words).trim();
  return { name, year, kind: episode ? "series" : "film" };
}

/** Search as on the add page, pick, and the file is adopted as that film or show. */
function Identify({ rootId, file, onBack }: { rootId: string; file: Unmatched; onBack: () => void }) {
  const first = guess(file.path);
  const [kind, setKind] = useState<Kind>(first.kind);
  const [name, setName] = useState(first.name);
  const [year, setYear] = useState(first.year);
  const [season, setSeason] = useState("");
  const [episode, setEpisode] = useState("");
  const [results, setResults] = useState<TitleSearchOutput["titles"]>();
  const [searching, setSearching] = useState(false);
  const [error, setError] = useState<OperationError>();
  const [adopting, setAdopting] = useState(false);
  const typedYear = /^\d{4}$/.test(year.trim()) ? Number(year.trim()) : undefined;

  const search = (event?: FormEvent) => {
    event?.preventDefault();
    if (!name.trim()) return;
    setSearching(true);
    setError(undefined);
    setResults(undefined);
    call<TitleSearchOutput>("title_search", { kind, name: name.trim(), year: typedYear })
      .then((found) => setResults(found.titles))
      .catch((e: unknown) => setError(toOperationError(e)))
      .finally(() => setSearching(false));
  };
  // The guess is usually right: search at once.
  useEffect(() => search(), []);

  const numbered = /^\d+$/.test(season.trim()) && /^\d+$/.test(episode.trim());
  const adopt = (title: TitleMetadata) => {
    setAdopting(true);
    setError(undefined);
    call<LibraryAdoptOutput>("library_adopt", {
      root_id: rootId,
      path: file.path,
      kind: title.kind,
      name: title.name,
      year: title.year ?? undefined,
      ids: title.ids,
      episode: isShow(title.kind) && numbered ? { season: Number(season), number: Number(episode) } : undefined,
    })
      .then(async (adopted) => {
        // The poster and Tags; the file is in the library either way.
        if (adopted.title.ids.tmdb_id != null) {
          await call("title_refresh", { title_id: adopted.title.id }).catch(() => undefined);
        }
        announceChange();
      })
      .catch((e: unknown) => {
        setError(toOperationError(e));
        setAdopting(false);
      });
  };

  return (
    <div className="identify">
      <form className="toolbar" onSubmit={search}>
        <div className="segmented" role="group" aria-label="Kind">
          {KINDS.map((k) => (
            <button key={k} type="button" className={kind === k ? "on" : undefined} onClick={() => setKind(k)}>
              {KIND_LABEL[k]}
            </button>
          ))}
        </div>
        <input
          type="search"
          aria-label="Name"
          placeholder={`${KIND_LABEL[kind]} name`}
          value={name}
          onChange={(event) => setName(event.target.value)}
        />
        <input
          className="year"
          inputMode="numeric"
          aria-label="Year"
          placeholder="Year"
          value={year}
          onChange={(event) => setYear(event.target.value)}
        />
        <button type="submit" disabled={!name.trim() || searching}>
          Search
        </button>
        <button type="button" className="link" onClick={onBack}>
          Back
        </button>
      </form>
      {isShow(kind) && (
        <p className="toolbar">
          <span className="muted">Episode, if the file name does not say:</span>
          <input
            className="year"
            inputMode="numeric"
            aria-label="Season"
            placeholder="Season"
            value={season}
            onChange={(e) => setSeason(e.target.value)}
          />
          <input
            className="year"
            inputMode="numeric"
            aria-label="Episode"
            placeholder="Episode"
            value={episode}
            onChange={(e) => setEpisode(e.target.value)}
          />
        </p>
      )}
      {(searching || adopting) && <Loading />}
      {error && <ErrorBox error={error} />}
      {results && results.length === 0 && <p className="muted">Nothing found. Try another spelling, or leave the year out.</p>}
      {results && results.length > 0 && !adopting && (
        <>
          <p className="muted">Pick what {file.path} is:</p>
          <Candidates found={results} onPick={adopt} />
        </>
      )}
    </div>
  );
}
