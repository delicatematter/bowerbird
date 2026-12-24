import { useEffect, useState } from "react";
import { call } from "./api";
import { ButtonPrimary, ButtonSecondary } from "./button";
import { ErrorBox, Loading, Poster, useLoad } from "./common";
import { FieldError } from "./fields";
import { useRefusal } from "./form-hold";
import { guess, inLibrary, type Match } from "./import-rows";
import { Modal } from "./modal";
import { Lengths } from "./pick";
import { Segment, Segmented } from "./segmented";
import type { Found, Kind, LibraryUnmatchedOutput, MediaPathUnmatched, MetadataSearchOutput } from "./types";
import { isShow, kindWord, MATCHED_NOW, withoutYear } from "./words";

const KINDS: Kind[] = ["film", "show"];

/** Which film or show a path is: the Title page's Change match, with Film or Show, and the episode of a lone video. */
export function ImportMatchDialog(props: {
  row: MediaPathUnmatched;
  now: Match;
  onChoose: (match: Match) => void;
  onClose: () => void;
}) {
  const { row, now, onChoose, onClose } = props;
  const read = now.title ?? row.found ?? guess(row.path);
  const [kind, setKind] = useState<Kind>(isShow(read.kind) ? "show" : "film");
  const [typed, setTyped] = useState(read.name);
  const [name, setName] = useState(read.name);
  const [picked, setPicked] = useState<Found>();
  const [season, setSeason] = useState(now.episode?.season.toString() ?? "");
  const [number, setNumber] = useState(now.episode?.number.toString() ?? "");
  useEffect(() => {
    const timer = setTimeout(() => setName(typed.trim()), 400);
    return () => clearTimeout(timer);
  }, [typed]);
  const { media_path_id, path } = row;
  const film = kind === "film";
  const file = useLoad(
    `library_unmatched:running:${media_path_id}/${path}:${film}`,
    async () => (film ? (await call<LibraryUnmatchedOutput>("library_unmatched", { media_path_id, reasons: [row.reason], under: path, running: true, limit: 1 })).items[0]?.running_seconds : undefined),
    false,
  );
  const held = film && file.status === "ready" ? file.value ?? undefined : undefined;
  const reading = film && file.status === "loading";
  const search = useLoad(
    `metadata_search:import:${kind}:${name}:${reading ? "reading" : !!held}`,
    async () => (name && !reading ? (await call<MetadataSearchOutput>("metadata_search", { kind, name, running: held ? true : undefined })).titles : []),
    false,
  );
  const found = reading ? ({ status: "loading" } as const) : search;
  // A show's folder says its episodes; a lone video may not.
  const folder = row.found?.kind === "show";
  const lone = !folder && kind === "show";
  const blank = season.trim() === "" && number.trim() === "";
  const whole = /^\d+$/.test(season.trim()) && /^\d+$/.test(number.trim());
  const [refused, leave] = useRefusal(lone && !blank && !whole ? "Season and episode, each a whole number" : undefined, [season, number]);
  const heading = now.title ? "Change the match" : "Choose the match";
  const choose: Match | undefined = picked ? { title: picked.title, ...inLibrary(picked.known) } : now.title && kind === now.title.kind ? { title: now.title, titleId: now.titleId } : undefined;
  return (
    <Modal label={heading} className="match-dialog" busy={found.status === "loading"} onClose={onClose}>
      <div className="dialog-head">
        <h2>{heading}</h2>
      </div>
      <p>
        <code>
          {row.media_path_id}/{row.path}
        </code>
      </p>
      <div className="toolbar">
        {!folder && <Segmented label="Kind" radio>
          {KINDS.map((one) => (
            <Segment
              key={one}
              on={kind === one}
              onClick={() => {
                setKind(one);
                setPicked(undefined);
              }}
            >
              {kindWord(one)}
            </Segment>
          ))}
        </Segmented>}
        <input type="search" aria-label="Name" autoFocus value={typed} onChange={(event) => setTyped(event.target.value)} />
      </div>
      {lone && (
        <div className="toolbar" onBlur={leave}>
          <input className="year" inputMode="numeric" aria-label="Season" placeholder="Season" value={season} onChange={(event) => setSeason(event.target.value)} />
          <input className="year" inputMode="numeric" aria-label="Episode" placeholder="Episode" value={number} onChange={(event) => setNumber(event.target.value)} />
          {refused && <FieldError>{refused}</FieldError>}
        </div>
      )}
      <div className="dialog-scroll">
        {found.status === "loading" && <Loading />}
        {found.status === "failed" && <ErrorBox error={found.error} />}
        {found.status === "ready" && found.value.length === 0 && name && <p className="tone-info">Nothing found</p>}
        {found.status === "ready" && (
          <div className="match-list">
            {found.value.map((result) => {
              const { title: one, known } = result;
              const listed = held ? one.parts[0]?.running_minutes : undefined;
              const current = JSON.stringify(now.title?.ids) === JSON.stringify(one.ids);
              return (
                <button key={JSON.stringify(one.ids)} type="button" className="match-row" aria-pressed={picked ? picked === result : current} onClick={() => setPicked(result)}>
                  <Poster url={one.poster} small />
                  <span>
                    <span className="type-control">{withoutYear(one.name, one.year)}</span>
                    <span className="type-small tone-info">
                      {[`${kindWord(one.kind)} ${one.year ?? ""}`.trim(), current ? MATCHED_NOW : known && !known.removed && (known.held ? "in the Library" : "wanted")].filter(Boolean).join(", ")}
                    </span>
                    {held && listed ? (
                      <span className="type-small tone-info">
                        <Lengths held={held} listed={listed} />
                      </span>
                    ) : null}
                  </span>
                </button>
              );
            })}
          </div>
        )}
      </div>
      <div className="actions">
        <ButtonPrimary
          disabled={!choose || (lone && !blank && !whole)}
          onClick={() => choose && onChoose({ ...choose, sure: "picked", episode: lone && whole ? { season: Number(season), number: Number(number) } : undefined })}
        >
          Choose
        </ButtonPrimary>
        <ButtonSecondary onClick={onClose}>Cancel</ButtonSecondary>
      </div>
    </Modal>
  );
}
