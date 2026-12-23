import { useEffect, useState } from "react";
import { call } from "./api";
import { ButtonPrimary, ButtonSecondary } from "./button";
import { ErrorBox, Loading, Poster, useLoad } from "./common";
import { FieldError } from "./fields";
import { useRefusal } from "./form-hold";
import { guess, type Match } from "./import-rows";
import { Modal } from "./modal";
import { Segment, Segmented } from "./segmented";
import type { Kind, MediaPathUnmatched, PartNumber, TitleMetadata, TitleSearchOutput } from "./types";
import { isShow, kindWord, MATCHED_NOW, withoutYear } from "./words";

const KINDS: Kind[] = ["film", "show"];

/** Which film or show a path is: the Title page's Change match, with Film or Show, and the episode of a lone video. */
export function ImportMatchDialog(props: {
  row: MediaPathUnmatched;
  now: Match;
  onChoose: (title: TitleMetadata, episode?: PartNumber) => void;
  onClose: () => void;
}) {
  const { row, now, onChoose, onClose } = props;
  const read = now.title ?? row.found ?? guess(row.path);
  const [kind, setKind] = useState<Kind>(isShow(read.kind) ? "show" : "film");
  const [typed, setTyped] = useState(read.name);
  const [name, setName] = useState(read.name);
  const [picked, setPicked] = useState<TitleMetadata>();
  const [season, setSeason] = useState(now.episode?.season.toString() ?? "");
  const [number, setNumber] = useState(now.episode?.number.toString() ?? "");
  useEffect(() => {
    const timer = setTimeout(() => setName(typed.trim()), 400);
    return () => clearTimeout(timer);
  }, [typed]);
  const found = useLoad(
    `title_search:import:${kind}:${name}`,
    async () => (name ? (await call<TitleSearchOutput>("title_search", { kind, name })).titles : []),
    false,
  );
  // A show's folder says its episodes; a lone video may not.
  const folder = row.found?.kind === "show";
  const lone = !folder && kind === "show";
  const blank = season.trim() === "" && number.trim() === "";
  const whole = /^\d+$/.test(season.trim()) && /^\d+$/.test(number.trim());
  const [refused, leave] = useRefusal(lone && !blank && !whole ? "Season and episode, each a whole number" : undefined, [season, number]);
  const heading = now.title ? "Change the match" : "Choose the match";
  const choose = picked ?? (now.title && kind === now.title.kind ? now.title : undefined);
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
            {found.value.map(({ title: one, known }) => {
              const current = JSON.stringify(now.title?.ids) === JSON.stringify(one.ids);
              return (
                <button key={JSON.stringify(one.ids)} type="button" className="match-row" aria-pressed={picked ? picked === one : current} onClick={() => setPicked(one)}>
                  <Poster url={one.poster} small />
                  <span>
                    <span className="type-control">{withoutYear(one.name, one.year)}</span>
                    <span className="type-small tone-info">
                      {[`${kindWord(one.kind)} ${one.year ?? ""}`.trim(), current ? MATCHED_NOW : known && !known.removed && (known.held ? "in the Library" : "wanted")].filter(Boolean).join(", ")}
                    </span>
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
          onClick={() => choose && onChoose(choose, lone && whole ? { season: Number(season), number: Number(number) } : undefined)}
        >
          Choose
        </ButtonPrimary>
        <ButtonSecondary onClick={onClose}>Cancel</ButtonSecondary>
      </div>
    </Modal>
  );
}
